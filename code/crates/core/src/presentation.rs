//! Extract slide text in presentation order and keep the same snapshot for native layout preview.
use crate::{
    Document, WorkspaceFile,
    formats::Slides,
    office::{attr, check_type, invalid, main_part, ns_is, related_path},
};
use quick_xml::{NsReader, events::Event};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::Path,
};
use zip::ZipArchive;

const MAX_FILE: u64 = 128 * 1024 * 1024;
const MAX_XML: usize = 8 * 1024 * 1024;
const MAX_ALL_XML: usize = 32 * 1024 * 1024;
const REL: &[u8] = b"http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_REL: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";

fn over_limit() -> io::Error {
    invalid(crate::ui_format!(
        "演示文稿超过预览大小限制",
        "Presentation exceeds preview limits"
    ))
}

fn part(
    zip: &mut ZipArchive<File>,
    name: &str,
    budget: &mut usize,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<String> {
    let entry = zip.by_name(name)?;
    let limit = MAX_XML.min(*budget);
    if entry.size() > limit as u64 {
        return Err(over_limit());
    }
    let bytes = crate::office::read_part_checked(entry.take(limit as u64 + 1), check)?;
    *budget = budget
        .checked_sub(bytes.len())
        .filter(|_| bytes.len() <= limit)
        .ok_or_else(over_limit)?;
    String::from_utf8(bytes).map_err(invalid)
}

fn slide_order(xml: &str) -> io::Result<Vec<String>> {
    let mut order = Vec::new();
    let mut reader = NsReader::from_str(xml);
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        match event {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == b"sldId"
                    && (ns_is(
                        &ns,
                        b"http://schemas.openxmlformats.org/presentationml/2006/main",
                    ) || ns_is(&ns, b"http://purl.oclc.org/ooxml/presentationml/main")) =>
            {
                let mut id = None;
                for a in e.attributes() {
                    let a = a.map_err(invalid)?;
                    let (ns, key) = reader.resolver().resolve_attribute(a.key);
                    if key.as_ref() == b"id"
                        && (ns_is(&ns, OFFICE_REL.as_bytes()) || ns_is(&ns, STRICT_REL.as_bytes()))
                    {
                        id = Some(a.unescape_value().map_err(invalid)?.into_owned());
                    }
                }
                order.push(id.ok_or_else(|| invalid(crate::i18n::tr("未找到文档引用的部件")))?);
                if order.len() > 512 {
                    return Err(over_limit());
                }
            }
            Event::Eof => return Ok(order),
            _ => {}
        }
    }
}

fn text(xml: &str) -> io::Result<String> {
    let mut reader = NsReader::from_str(xml);
    let mut output = String::new();
    let mut in_text = false;
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let drawing = ns_is(
            &ns,
            b"http://schemas.openxmlformats.org/drawingml/2006/main",
        ) || ns_is(&ns, b"http://purl.oclc.org/ooxml/drawingml/main");
        match event {
            Event::Start(e) if drawing && e.local_name().as_ref() == b"t" => in_text = true,
            Event::End(e) if drawing && e.local_name().as_ref() == b"t" => in_text = false,
            Event::End(e) if drawing && e.local_name().as_ref() == b"p" => output.push('\n'),
            Event::Empty(e) if drawing && e.local_name().as_ref() == b"br" => output.push('\n'),
            Event::Text(t) if in_text => output.push_str(&t.decode().map_err(invalid)?),
            Event::CData(t) if in_text => output.push_str(&t.decode().map_err(invalid)?),
            Event::GeneralRef(t) if in_text => {
                let raw = format!("&{};", t.decode().map_err(invalid)?);
                output.push_str(&quick_xml::escape::unescape(&raw).map_err(invalid)?);
            }
            Event::Eof => return Ok(output.trim_end_matches('\n').to_owned()),
            _ => {}
        }
    }
}

pub(crate) fn open(
    path: &Path,
    check: &dyn Fn() -> io::Result<()>,
    directory: Option<&Path>,
) -> io::Result<(WorkspaceFile, String)> {
    let path = path.canonicalize()?;
    if !crate::formats::has_adapter(&path, crate::formats::Adapter::Presentation) {
        return Err(invalid(crate::i18n::tr("Titora 暂不支持此文件格式")));
    }
    let file = crate::external::open_regular(&path)?;
    if file.metadata()?.len() > MAX_FILE {
        return Err(over_limit());
    }
    let mut builder = tempfile::Builder::new();
    builder.suffix(".pptx");
    let mut snapshot = match directory {
        Some(dir) => builder.tempfile_in(dir)?,
        None => builder.tempfile()?,
    };
    let digest =
        crate::file_snapshot::copy_and_hash(file.take(MAX_FILE + 1), &mut snapshot, check)?;
    if snapshot.as_file().metadata()?.len() > MAX_FILE {
        return Err(over_limit());
    }
    let mut archive = ZipArchive::new(snapshot.reopen()?)?;
    let mut budget = MAX_ALL_XML;
    let main = main_part(
        &part(&mut archive, "_rels/.rels", &mut budget, check)?,
        false,
    )?;
    check_type(
        &part(&mut archive, "[Content_Types].xml", &mut budget, check)?,
        &main,
        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
    )?;
    let order = slide_order(&part(&mut archive, &main, &mut budget, check)?)?;
    let (dir, file) = main.rsplit_once('/').unwrap_or(("", &main));
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let mut targets = HashMap::new();
    if !order.is_empty() {
        let rels = part(
            &mut archive,
            &format!("{prefix}_rels/{file}.rels"),
            &mut budget,
            check,
        )?;
        let mut reader = NsReader::from_str(&rels);
        loop {
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            match event {
                Event::Start(e) | Event::Empty(e)
                    if ns_is(&ns, REL) && e.local_name().as_ref() == b"Relationship" =>
                {
                    if let Some(kind) = attr(&e, b"Type")?
                        && kind.rsplit_once('/').is_some_and(|(base, rel)| {
                            matches!(base, OFFICE_REL | STRICT_REL) && rel == "slide"
                        })
                    {
                        let id = attr(&e, b"Id")?
                            .ok_or_else(|| invalid(crate::i18n::tr("未找到文档引用的部件")))?;
                        if targets.insert(id, related_path(&e, dir)?).is_some() {
                            return Err(invalid(crate::i18n::tr("关联部件标识重复")));
                        }
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    let mut pages = Vec::new();
    for id in order {
        check()?;
        let target = targets
            .get(&id)
            .ok_or_else(|| invalid(crate::i18n::tr("未找到文档引用的部件")))?;
        pages.push(text(&part(&mut archive, target, &mut budget, check)?)?);
    }
    let outline = pages
        .iter()
        .enumerate()
        .map(|(i, page)| {
            let number = i + 1;
            format!(
                "{}\n{page}",
                crate::ui_format!("幻灯片 {number}", "Slide {number}")
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok((
        WorkspaceFile::Text(Document::presentation(
            path,
            digest,
            Slides {
                pages,
                snapshot: snapshot.into(),
            },
        )),
        outline,
    ))
}

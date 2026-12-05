//! Resolve print-only references against the document's footnotes part.
use super::{WordDocument, attribute, invalid, word};
use crate::{
    word_markdown::xml::{self, Node},
    word_style::Font,
};
use quick_xml::{NsReader, events::Event};
use std::{collections::BTreeMap, io};

pub(crate) struct Reference {
    pub offset: usize,
    pub id: i64,
    pub number: usize,
}

pub(super) fn superscript(n: usize) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    n.to_string()
        .bytes()
        .map(|b| DIGITS[(b - b'0') as usize])
        .collect()
}

pub(crate) struct Run {
    pub text: String,
    pub font: Font,
}
pub(crate) type Notes = BTreeMap<i64, Vec<Vec<Run>>>;

fn check_properties(xml: &str, check: &dyn Fn() -> io::Result<()>) -> io::Result<()> {
    let mut reader = NsReader::from_str(xml);
    let mut inside = false;
    let mut next_check = 0;
    loop {
        let pos = reader.buffer_position();
        if pos >= next_check {
            check()?;
            next_check = pos.saturating_add(65536);
        }
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        if matches!(event, Event::Eof) {
            return Ok(());
        }
        if !word(&ns) {
            continue;
        }
        match event {
            Event::Start(ref e) if e.local_name().as_ref() == b"footnotePr" => inside = true,
            Event::End(ref e) if e.local_name().as_ref() == b"footnotePr" => inside = false,
            Event::Start(e) | Event::Empty(e) if inside => {
                let value = attribute(&reader, &e, b"val")?;
                let ok = match e.local_name().as_ref() {
                    b"numFmt" => value.as_deref() == Some("decimal"),
                    b"numStart" => value.as_deref() == Some("1"),
                    b"numRestart" => value.as_deref() == Some("continuous"),
                    b"pos" => value.as_deref() == Some("pageBottom"),
                    b"footnote" => true,
                    _ => false,
                };
                if !ok {
                    return Err(invalid(crate::i18n::tr(
                        "当前脚注排印支持连续十进制编号与页底位置",
                    )));
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn load(doc: &WordDocument, check: &dyn Fn() -> io::Result<()>) -> io::Result<Notes> {
    let mut wanted = BTreeMap::new();
    for (p, para) in doc.paragraphs().iter().enumerate() {
        for reference in &para.footnotes {
            if wanted
                .insert(reference.id, (reference.number, p + 1))
                .is_some()
            {
                return Err(invalid(crate::i18n::tr("脚注引用编号重复")));
            }
        }
    }
    let mut notes = Notes::new();
    let Some(&(_, first)) = wanted.values().min_by_key(|(n, _)| n) else {
        return Ok(notes);
    };
    let Some((_, source)) = doc.package.named_related_xml_checked(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes",
        "http://purl.oclc.org/ooxml/officeDocument/relationships/footnotes",
        check,
    )?
    else {
        return Err(invalid(crate::ui_format!(
            "正文第 {first} 段含脚注引用，但文档缺少脚注部件，暂不支持排印",
            "Paragraph {first} references a footnote but the footnotes part is missing. Printing is unavailable."
        )));
    };
    if let Some(settings) = doc.package.related_xml(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings",
        "http://purl.oclc.org/ooxml/officeDocument/relationships/settings",
    )? {
        check_properties(&settings, check)?;
    }
    check_properties(&doc.xml, check)?;
    xml::visit(&source, "footnotes", |node| {
        check()?;
        if node.name != "footnote" {
            return Ok(());
        }
        let id = node
            .attr("id")
            .ok_or_else(|| invalid(crate::i18n::tr("脚注缺少编号")))?
            .parse::<i64>()
            .map_err(invalid)?;
        if matches!(
            node.attr("type"),
            Some("separator" | "continuationSeparator" | "continuationNotice")
        ) && node.descendants().any(|n| {
            matches!(
                n.name.as_str(),
                "drawing" | "pict" | "fldSimple" | "instrText"
            ) || n.name == "t" && !n.text.trim().is_empty()
        }) {
            return Err(invalid(crate::i18n::tr(
                "当前排印无法还原自定义脚注分隔文字或图形",
            )));
        }
        let Some(&(number, paragraph)) = wanted.get(&id) else {
            return Ok(());
        };
        if node.attr("type").is_some_and(|v| v != "normal") {
            return Err(invalid(crate::i18n::tr("脚注引用指向分隔符")));
        }
        let mut note = Vec::new();
        let mut marker = false;
        for p in &node.children {
            if p.name != "p" {
                return Err(invalid(crate::ui_format!(
                    "正文第 {paragraph} 段的脚注含暂不支持的 {}",
                    "Footnote in paragraph {paragraph} contains unsupported {}",
                    p.name
                )));
            }
            let base = doc
                .styles
                .paragraph(
                    p.child("pPr").and_then(|n| n.val("pStyle")),
                    Default::default(),
                )?
                .font;
            let mut lines = vec![Vec::new()];
            for run in &p.children {
                if run.name == "pPr" {
                    if run.descendants().any(|n| {
                        matches!(
                            n.name.as_str(),
                            "pPrChange"
                                | "rPrChange"
                                | "del"
                                | "ins"
                                | "numPr"
                                | "sectPr"
                                | "pageBreakBefore"
                        )
                    }) {
                        return Err(invalid(crate::i18n::tr("脚注包含段落修订、列表或分页设置")));
                    }
                    continue;
                }
                if run.name != "r" {
                    return Err(invalid(crate::ui_format!(
                        "脚注含暂不支持的 {}",
                        "Footnote contains unsupported {}",
                        run.name
                    )));
                }
                let props = run.child("rPr");
                let font = run_font(doc, base, props)?;
                for child in &run.children {
                    let text = match child.name.as_str() {
                        "rPr" => continue,
                        "footnoteRef" if !marker => {
                            marker = true;
                            superscript(number)
                        }
                        "t" => child.text.clone(),
                        "tab" => "\t".into(),
                        "br" | "cr" if child.attr("type").is_none_or(|v| v == "textWrapping") => {
                            lines.push(Vec::new());
                            continue;
                        }
                        name => {
                            return Err(invalid(crate::ui_format!(
                                "脚注含暂不支持的 {name}",
                                "Footnote contains unsupported {name}"
                            )));
                        }
                    };
                    lines.last_mut().unwrap().push(Run { text, font });
                }
            }
            note.extend(lines);
        }
        if !marker {
            return Err(invalid(crate::ui_format!(
                "正文第 {paragraph} 段的脚注缺少标号",
                "Footnote in paragraph {paragraph} is missing its marker"
            )));
        }
        if notes.insert(id, note).is_some() {
            return Err(invalid(crate::i18n::tr("脚注编号重复")));
        }
        Ok(())
    })?;
    if let Some((id, (_, p))) = wanted.iter().find(|(id, _)| !notes.contains_key(id)) {
        return Err(invalid(crate::ui_format!(
            "正文第 {p} 段的脚注 {id} 缺失",
            "Missing footnote {id} in paragraph {p}"
        )));
    }
    Ok(notes)
}

fn run_font(doc: &WordDocument, base: Font, props: Option<&Node>) -> io::Result<Font> {
    let mut direct = Font::default();
    if let Some(props) = props {
        for prop in &props.children {
            match prop.name.as_str() {
                "rStyle" | "rFonts" | "lang" | "vertAlign" => {}
                "vanish" if !props.enabled("vanish") => {}
                "b" | "i" | "color" | "sz" | "strike" => {
                    direct.property(prop.name.as_bytes(), &|k| {
                        Ok(prop
                            .attr(std::str::from_utf8(k).map_err(invalid)?)
                            .map(str::to_owned))
                    })?
                }
                name => {
                    return Err(invalid(crate::ui_format!(
                        "脚注含暂不支持的文字属性 {name}",
                        "Footnote has unsupported text property {name}"
                    )));
                }
            }
        }
    }
    doc.styles
        .run(base, props.and_then(|p| p.val("rStyle")), direct)
}

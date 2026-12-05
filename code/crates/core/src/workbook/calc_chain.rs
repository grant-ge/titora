//! Excel rebuilds its optional calculation chain when formula dependencies change.
use super::{Package, attr, invalid, ns_is};
use crate::office::related_path;
use quick_xml::{NsReader, events::Event};
use std::io;
use zip::ZipArchive;

fn is_chain(kind: &str) -> bool {
    matches!(
        kind,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain"
            | "http://purl.oclc.org/ooxml/officeDocument/relationships/calcChain"
    )
}

pub(super) fn part(package: &Package) -> io::Result<Option<String>> {
    let mut target = None;
    package.visit_relationships(&mut ZipArchive::new(package.open_snapshot()?)?, |e, dir| {
        if attr(e, b"Type")?.is_some_and(|k| is_chain(&k))
            && target.replace(related_path(e, dir)?).is_some()
        {
            return Err(invalid(crate::i18n::tr("工作簿含多个计算链")));
        }
        Ok(())
    })?;
    Ok(target)
}

pub(super) fn remove_reference(xml: &str, relationships: bool, part: &str) -> io::Result<String> {
    let mut reader = NsReader::from_str(xml);
    let mut out = String::new();
    let mut copied = 0;
    let mut depth = 0;
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let remove = depth == 1
                    && if relationships {
                        ns_is(
                            &ns,
                            b"http://schemas.openxmlformats.org/package/2006/relationships",
                        ) && e.local_name().as_ref() == b"Relationship"
                            && attr(&e, b"Type")?.is_some_and(|k| is_chain(&k))
                    } else {
                        ns_is(
                            &ns,
                            b"http://schemas.openxmlformats.org/package/2006/content-types",
                        ) && e.local_name().as_ref() == b"Override"
                            && attr(&e, b"PartName")?
                                .is_some_and(|p| p.strip_prefix('/') == Some(part))
                    };
                if remove {
                    if !empty {
                        reader.read_to_end(e.name()).map_err(invalid)?;
                    }
                    out.push_str(&xml[copied..start]);
                    copied = reader.buffer_position() as usize;
                } else if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => depth -= 1,
            Event::Eof => break,
            _ => {}
        }
    }
    out.push_str(&xml[copied..]);
    Ok(out)
}

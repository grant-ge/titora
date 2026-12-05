//! Build a print-only appendix for comments referenced by the main document.
mod content;
mod threads;
use super::{Package, attribute, invalid, word};
use crate::word_markdown::xml::{self, Node};
use quick_xml::{NsReader, escape::escape, events::Event, name::ResolveResult};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    io,
    sync::Arc,
};

#[derive(Default)]
struct Anchor {
    paragraph: usize,
    quote: String,
    length: usize,
}

impl Anchor {
    fn append(&mut self, text: &str) {
        const LIMIT: usize = 120;
        for c in text.chars().take((LIMIT + 1).saturating_sub(self.length)) {
            self.quote.push(if self.length == LIMIT { '…' } else { c });
            self.length += 1;
        }
    }
}

struct References {
    anchors: BTreeMap<String, Anchor>,
    order: Vec<String>,
    insert_at: usize,
    namespace: String,
}

fn references(xml: &str, check: &dyn Fn() -> io::Result<()>) -> io::Result<References> {
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0usize;
    let (mut body, mut deleted, mut text_depth) = (None, None, None);
    let mut section = None;
    let mut end = None;
    let mut namespace = String::new();
    let mut paragraph = 0;
    let mut anchors = BTreeMap::<String, Anchor>::new();
    let mut active = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    let mut next_check = 0;
    loop {
        let pos = reader.buffer_position() as usize;
        if pos >= next_check {
            check()?;
            next_check = pos.saturating_add(32 * 1024);
        }
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if word(&ns) {
                    let name = e.local_name();
                    let tag = name.as_ref();
                    if depth == 1 && tag == b"body" {
                        body = Some(depth);
                        if let ResolveResult::Bound(n) = ns {
                            namespace = String::from_utf8(n.as_ref().to_vec()).map_err(invalid)?;
                        }
                    } else if let Some(body_depth) = body {
                        if depth == body_depth + 1 && tag == b"sectPr" {
                            section = Some(pos);
                        }
                        if tag == b"del" && deleted.is_none() && !empty {
                            deleted = Some(depth);
                        }
                        if deleted.is_none() {
                            match tag {
                                b"p" => {
                                    paragraph += 1;
                                    for id in &active {
                                        if let Some(a) = anchors.get_mut(id) {
                                            a.append(" ");
                                        }
                                    }
                                }
                                b"commentRangeStart" | b"commentRangeEnd" | b"commentReference" => {
                                    let id = attribute(&reader, &e, b"id")?.ok_or_else(|| {
                                        invalid(crate::i18n::tr("批注标记缺少编号"))
                                    })?;
                                    let anchor = anchors.entry(id.clone()).or_default();
                                    if tag == b"commentRangeStart" {
                                        if anchor.paragraph != 0 || !active.insert(id) {
                                            return Err(invalid(crate::i18n::tr(
                                                "批注范围起点重复",
                                            )));
                                        }
                                        anchor.paragraph = paragraph;
                                    } else if tag == b"commentRangeEnd" {
                                        active.remove(&id);
                                    } else if seen.insert(id.clone()) {
                                        if anchor.paragraph == 0 {
                                            anchor.paragraph = paragraph;
                                        }
                                        order.push(id);
                                    }
                                }
                                b"t" if !empty => text_depth = Some(depth),
                                b"br" | b"cr" | b"tab" => {
                                    for id in &active {
                                        if let Some(a) = anchors.get_mut(id) {
                                            a.append(" ");
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid(crate::i18n::tr("正文 XML 层级无效")))?;
                if body == Some(depth) {
                    end = Some(pos);
                    body = None;
                }
                if deleted == Some(depth) {
                    deleted = None;
                }
                if text_depth == Some(depth) {
                    text_depth = None;
                }
            }
            Event::Eof => break,
            _ if text_depth.is_some() && !active.is_empty() => {
                let value = match event {
                    Event::Text(t) => t.xml10_content().map_err(invalid)?.into_owned(),
                    Event::CData(t) => t.decode().map_err(invalid)?.into_owned(),
                    Event::GeneralRef(t) => {
                        quick_xml::escape::unescape(&format!("&{};", t.decode().map_err(invalid)?))
                            .map_err(invalid)?
                            .into_owned()
                    }
                    _ => continue,
                };
                for id in &active {
                    if let Some(a) = anchors.get_mut(id) {
                        a.append(&value);
                    }
                }
            }
            _ => {}
        }
    }
    // An unpaired start denotes a point anchor, not a selection through EOF.
    for id in active {
        if let Some(anchor) = anchors.get_mut(&id) {
            anchor.quote.clear();
        }
    }
    anchors.retain(|id, _| seen.contains(id));
    Ok(References {
        anchors,
        order,
        namespace,
        insert_at: section
            .or(end)
            .ok_or_else(|| invalid(crate::i18n::tr("未找到正文结束位置")))?,
    })
}

pub(crate) struct Appendix {
    pub source: String,
    pub span: std::ops::Range<usize>,
}

pub(crate) fn with_appendix(
    package: &Package,
    body: &str,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<(Arc<str>, Option<Appendix>)> {
    let refs = references(body, check)?;
    if refs.order.is_empty() {
        return Ok((body.into(), None));
    }
    let (source, xml) = package
        .named_related_xml_checked(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/comments",
            check,
        )?
        .ok_or_else(|| invalid(crate::i18n::tr("正文引用的批注部件缺失，可仅导出正文")))?;
    let threads = threads::read(package, &xml, &refs.order, check)?;
    let mut xml = String::with_capacity(body.len());
    xml.push_str(&body[..refs.insert_at]);
    paragraph(
        &mut xml,
        &refs.namespace,
        crate::i18n::tr("批注"),
        true,
        true,
    );
    for (i, thread) in threads.into_iter().enumerate() {
        let anchor = &refs.anchors[&thread.root];
        for (position, message) in thread.messages.into_iter().enumerate() {
            check()?;
            let mut label = match message.parent {
                None => crate::ui_format!("批注 {}", "Comment {}", i + 1),
                Some(0) => crate::ui_format!("回复 {position}", "Reply {position}"),
                Some(parent) => crate::ui_format!(
                    "回复 {position}（回应回复 {parent}）",
                    "Reply {position} (to reply {parent})"
                ),
            };
            if !message.author.is_empty() {
                write!(label, " · {}", message.author).unwrap();
            }
            if message.parent.is_none() {
                write!(label, " · 正文第 {} 段", anchor.paragraph).unwrap();
            }
            if message.done == Some(true) {
                label.push_str(crate::i18n::tr(" · 已解决"));
            } else if message.done == Some(false) && message.parent.is_none() {
                label.push_str(crate::i18n::tr(" · 待处理"));
            }
            paragraph(&mut xml, &refs.namespace, &label, false, true);
            if message.parent.is_none() && !anchor.quote.trim().is_empty() {
                paragraph(
                    &mut xml,
                    &refs.namespace,
                    &format!("「{}」", anchor.quote.trim()),
                    false,
                    false,
                );
            }
            message.body.write(&mut xml, &refs.namespace);
        }
    }
    let span = refs.insert_at..xml.len();
    xml.push_str(&body[refs.insert_at..]);
    Ok((xml.into(), Some(Appendix { source, span })))
}

fn paragraph(xml: &mut String, namespace: &str, text: &str, first: bool, bold: bool) {
    write!(xml, "<w:p xmlns:w=\"{}\">", namespace).unwrap();
    if first {
        xml.push_str(
            r#"<w:pPr><w:keepNext/><w:pageBreakBefore/><w:spacing w:after="180"/></w:pPr>"#,
        );
    } else if bold {
        xml.push_str(r#"<w:pPr><w:keepNext/><w:spacing w:before="180" w:after="60"/></w:pPr>"#);
    }
    xml.push_str("<w:r>");
    if first {
        xml.push_str(r#"<w:rPr><w:b/><w:sz w:val="36"/></w:rPr>"#);
    } else if bold {
        xml.push_str("<w:rPr><w:b/></w:rPr>");
    }
    write!(
        xml,
        "<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        escape(text)
    )
    .unwrap();
}

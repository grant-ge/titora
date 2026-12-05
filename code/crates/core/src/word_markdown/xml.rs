//! Read one direct child of a WordprocessingML container at a time.
use crate::{office::invalid, word::word};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::{collections::BTreeMap, io};
#[derive(Default)]
pub(crate) struct Node {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub text: String,
    pub children: Vec<Node>,
    pub picture: Option<Box<Result<crate::word_image::EmbeddedPicture, &'static str>>>,
}
impl Node {
    pub fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|n| n.name == name)
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }
    pub fn val(&self, name: &str) -> Option<&str> {
        self.child(name)?.attr("val")
    }
    pub fn enabled(&self, name: &str) -> bool {
        self.child(name)
            .is_some_and(|n| !matches!(n.attr("val"), Some("false" | "0" | "off")))
    }
    pub fn descendants(&self) -> impl Iterator<Item = &Node> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let n = stack.pop()?;
            stack.extend(n.children.iter().rev());
            Some(n)
        })
    }
}
fn key(ns: &ResolveResult<'_>, name: &[u8]) -> String {
    let prefix = match ns {
        ns if word(ns) => "",
        ResolveResult::Bound(n) => match n.as_ref() {
            b"http://schemas.microsoft.com/office/word/2010/wordml" => "w14:",
            b"http://schemas.microsoft.com/office/word/2012/wordml" => "w15:",
            b"http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            | b"http://purl.oclc.org/ooxml/officeDocument/relationships" => "r:",
            b"http://schemas.openxmlformats.org/drawingml/2006/main"
            | b"http://purl.oclc.org/ooxml/drawingml/main" => "a:",
            b"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            | b"http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing" => "wp:",
            b"http://schemas.openxmlformats.org/drawingml/2006/picture"
            | b"http://purl.oclc.org/ooxml/drawingml/picture" => "pic:",
            b"http://schemas.openxmlformats.org/markup-compatibility/2006" => "mc:",
            _ => "other:",
        },
        _ => "plain:",
    };
    format!("{prefix}{}", String::from_utf8_lossy(name))
}
fn make_node(name: String, e: &BytesStart<'_>, r: &NsReader<&[u8]>) -> io::Result<Node> {
    let mut attrs = BTreeMap::new();
    for a in e.attributes() {
        let a = a.map_err(invalid)?;
        let (ns, k) = r.resolver().resolve_attribute(a.key);
        attrs.insert(
            key(&ns, k.as_ref()),
            a.unescape_value().map_err(invalid)?.into_owned(),
        );
    }
    Ok(Node {
        name,
        attrs,
        ..Node::default()
    })
}
pub fn visit(
    xml: &str,
    container: &str,
    visit: impl FnMut(Node) -> io::Result<()>,
) -> io::Result<()> {
    visit_nodes(xml, container, false, visit)
}

pub(crate) fn visit_comments(
    xml: &str,
    visit: impl FnMut(Node) -> io::Result<()>,
) -> io::Result<()> {
    visit_nodes(xml, "comments", true, visit)
}

fn visit_nodes(
    xml: &str,
    container: &str,
    read_pictures: bool,
    mut visit: impl FnMut(Node) -> io::Result<()>,
) -> io::Result<()> {
    let mut r = NsReader::from_str(xml);
    let mut depth = 0;
    let mut inside = None;
    let mut found = false;
    let mut stack = Vec::new();
    fn finish(
        node: Node,
        stack: &mut [Node],
        visit: &mut impl FnMut(Node) -> io::Result<()>,
    ) -> io::Result<()> {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
            Ok(())
        } else {
            visit(node)
        }
    }
    loop {
        let (ns, event) = r.read_resolved_event().map_err(invalid)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if depth > 256 {
                    return Err(invalid(crate::i18n::tr("Word XML 嵌套过深")));
                }
                let name = key(&ns, e.local_name().as_ref());
                if inside.is_some() {
                    let mut n = make_node(name, &e, &r)?;
                    if read_pictures && n.name == "drawing" && !empty {
                        n.picture = Some(Box::new(crate::word_image::read_inline(&mut r, 0)?));
                        finish(n, &mut stack, &mut visit)?;
                        continue;
                    }
                    if empty {
                        finish(n, &mut stack, &mut visit)?;
                    } else {
                        stack.push(n);
                    }
                } else if name == container {
                    found = true;
                    if !empty {
                        inside = Some(depth);
                    }
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth -= 1;
                if inside == Some(depth) {
                    inside = None;
                } else if let Some(n) = stack.pop() {
                    finish(n, &mut stack, &mut visit)?;
                }
            }
            Event::Text(t) => {
                if let Some(n) = stack.last_mut().filter(|n| n.name == "t") {
                    n.text.push_str(&t.decode().map_err(invalid)?);
                }
            }
            Event::CData(t) => {
                if let Some(n) = stack.last_mut().filter(|n| n.name == "t") {
                    n.text.push_str(&t.decode().map_err(invalid)?);
                }
            }
            Event::GeneralRef(t) => {
                if let Some(n) = stack.last_mut().filter(|n| n.name == "t") {
                    let raw = format!("&{};", t.decode().map_err(invalid)?);
                    n.text
                        .push_str(&quick_xml::escape::unescape(&raw).map_err(invalid)?);
                }
            }
            Event::Eof => {
                return if found && stack.is_empty() && inside.is_none() {
                    Ok(())
                } else {
                    Err(invalid(crate::ui_format!(
                        "无法读取 Word 部件 {container}",
                        "Could not read Word part {container}"
                    )))
                };
            }
            _ => {}
        }
    }
}

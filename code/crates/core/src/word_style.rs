//! Word's document defaults, named styles and direct formatting.
use crate::{office::invalid, word::word};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
};
use std::{
    collections::{HashMap, HashSet},
    io,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Font {
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub color: Option<u32>,
    pub mono: bool,
    pub strike: Option<bool>,
    pub italic: Option<bool>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}
#[derive(Clone, Copy, Default)]
pub(crate) enum LineRule {
    #[default]
    Auto,
    Exact,
    AtLeast,
}
#[derive(Clone, Copy, Default)]
pub(crate) struct ParagraphFormat {
    pub before: Option<f64>,
    pub line: Option<u32>,
    pub rule: Option<LineRule>,
    pub after: Option<f64>,
    pub alignment: Option<Alignment>,
    pub break_before: Option<bool>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
}
#[derive(Clone, Default)]
pub(crate) struct Formatting {
    pub font: Font,
    pub paragraph: ParagraphFormat,
}

impl Font {
    pub fn apply(&mut self, rhs: Self, named: bool) {
        self.size = rhs.size.or(self.size);
        self.color = rhs.color.or(self.color);
        self.mono |= rhs.mono;
        for (field, value) in [
            (&mut self.bold, rhs.bold),
            (&mut self.italic, rhs.italic),
            (&mut self.strike, rhs.strike),
        ] {
            if let Some(value) = value {
                *field = Some(if named {
                    field.unwrap_or(false) ^ value
                } else {
                    value
                });
            }
        }
    }
    pub fn property(
        &mut self,
        tag: &[u8],
        attr: &impl Fn(&[u8]) -> io::Result<Option<String>>,
    ) -> io::Result<()> {
        match tag {
            b"sz" => {
                self.size = attr(b"val")?
                    .and_then(|v| v.parse::<u16>().ok())
                    .filter(|v| *v > 0)
                    .map(|v| v as f64 / 2.)
            }
            b"b" | b"i" | b"strike" => {
                let field = match tag {
                    b"b" => &mut self.bold,
                    b"i" => &mut self.italic,
                    _ => &mut self.strike,
                };
                *field = Some(!matches!(
                    attr(b"val")?.as_deref(),
                    Some("0" | "false" | "off")
                ))
            }
            b"color" => {
                self.color = attr(b"val")?.and_then(|v| {
                    if v == "auto" {
                        Some(0)
                    } else if v.len() == 6 {
                        u32::from_str_radix(&v, 16).ok()
                    } else {
                        None
                    }
                })
            }
            _ => {}
        }
        Ok(())
    }
}
impl ParagraphFormat {
    pub fn apply(&mut self, rhs: Self) {
        self.before = rhs.before.or(self.before);
        self.line = rhs.line.or(self.line);
        self.rule = rhs.rule.or(self.rule);
        self.after = rhs.after.or(self.after);
        self.alignment = rhs.alignment.or(self.alignment);
        self.break_before = rhs.break_before.or(self.break_before);
        self.keep_next = rhs.keep_next.or(self.keep_next);
        self.keep_lines = rhs.keep_lines.or(self.keep_lines);
    }
    pub fn property(
        &mut self,
        tag: &[u8],
        attr: &impl Fn(&[u8]) -> io::Result<Option<String>>,
    ) -> io::Result<()> {
        match tag {
            b"pageBreakBefore" | b"keepNext" | b"keepLines" => {
                let property = match tag {
                    b"keepNext" => &mut self.keep_next,
                    b"keepLines" => &mut self.keep_lines,
                    _ => &mut self.break_before,
                };
                *property = Some(!matches!(
                    attr(b"val")?.as_deref(),
                    Some("0" | "false" | "off")
                ))
            }
            b"spacing" => {
                let points = |v: Option<String>| {
                    v.and_then(|s| s.parse::<u32>().ok())
                        .map(|n| n as f64 / 20.)
                };
                self.line = attr(b"line")?
                    .and_then(|v| v.parse::<u32>().ok())
                    .or(self.line);
                self.rule = match attr(b"lineRule")?.as_deref() {
                    Some("auto") => Some(LineRule::Auto),
                    Some("atLeast") => Some(LineRule::AtLeast),
                    Some("exact") => Some(LineRule::Exact),
                    _ => self.rule,
                };
                self.before = points(attr(b"before")?).or(self.before);
                self.after = points(attr(b"after")?).or(self.after);
            }
            b"jc" => {
                self.alignment = match attr(b"val")?.as_deref() {
                    Some("both") => Some(Alignment::Justify),
                    Some("center") => Some(Alignment::Center),
                    Some("right" | "end") => Some(Alignment::Right),
                    Some("left" | "start") => Some(Alignment::Left),
                    _ => None,
                }
            }
            _ => {}
        }
        Ok(())
    }
}
pub(crate) fn attribute(
    reader: &NsReader<&[u8]>,
    el: &BytesStart<'_>,
    wanted: &[u8],
) -> io::Result<Option<String>> {
    for a in el.attributes() {
        let a = a.map_err(invalid)?;
        let (ns, key) = reader.resolver().resolve_attribute(a.key);
        if word(&ns) && key.as_ref() == wanted {
            return Ok(Some(a.unescape_value().map_err(invalid)?.into_owned()));
        }
    }
    Ok(None)
}
#[derive(Default)]
struct Named {
    name: Option<String>,
    parent: Option<String>,
    format: Formatting,
}
#[derive(Default)]
pub(crate) struct Styles {
    defaults: Formatting,
    paragraphs: HashMap<String, Named>,
    characters: HashMap<String, Named>,
    normal: Option<String>,
}
impl Styles {
    pub fn parse(xml: &str) -> io::Result<Self> {
        let mut reader = NsReader::from_str(xml);
        let mut out = Self::default();
        let mut stack: Vec<Vec<u8>> = vec![];
        let mut current: Option<(String, bool, Named)> = None;
        loop {
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            let w = word(&ns);
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(el) | Event::Empty(el) => {
                    let local = el.local_name();
                    let tag = if w { local.as_ref() } else { b"?" };
                    let attr = |k: &[u8]| attribute(&reader, &el, k);
                    let parent = stack.last().map(Vec::as_slice);
                    if parent == Some(b"styles") && tag == b"style" {
                        let kind = attr(b"type")?;
                        if let Some(id) = attr(b"styleId")?
                            && matches!(kind.as_deref(), Some("paragraph" | "character"))
                        {
                            let paragraph = kind.as_deref() == Some("paragraph");
                            if paragraph
                                && matches!(attr(b"default")?.as_deref(), Some("true" | "on" | "1"))
                            {
                                out.normal = Some(id.clone());
                            }
                            current = Some((id, paragraph, Named::default()));
                        }
                    }
                    if let Some((_, _, named)) = &mut current {
                        match (stack.len(), parent, tag) {
                            (2, Some(b"style"), b"name") => named.name = attr(b"val")?,
                            (2, Some(b"style"), b"basedOn") => named.parent = attr(b"val")?,
                            (3, Some(b"rPr"), _) => named.format.font.property(tag, &attr)?,
                            (3, Some(b"pPr"), _) => named.format.paragraph.property(tag, &attr)?,
                            _ => {}
                        }
                    } else if stack.len() == 4 && stack[1] == b"docDefaults" {
                        match (stack[2].as_slice(), parent) {
                            (b"rPrDefault", Some(b"rPr")) => {
                                out.defaults.font.property(tag, &attr)?
                            }
                            (b"pPrDefault", Some(b"pPr")) => {
                                out.defaults.paragraph.property(tag, &attr)?
                            }
                            _ => {}
                        }
                    }
                    if empty && tag == b"style" {
                        out.finish(&mut current);
                    }
                    if !empty {
                        stack.push(tag.to_vec());
                    }
                }
                Event::End(_) if stack.pop().as_deref() == Some(b"style") => {
                    out.finish(&mut current)
                }
                Event::DocType(_) => return Err(invalid(crate::i18n::tr("文档样式含 DTD"))),
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(out)
    }
    pub fn options(&self) -> Vec<(&str, &str)> {
        let mut options: Vec<_> = self
            .paragraphs
            .iter()
            .map(|(id, style)| {
                (
                    id.as_str(),
                    style
                        .name
                        .as_deref()
                        .filter(|n| !n.is_empty())
                        .unwrap_or(id),
                )
            })
            .collect();
        options.sort_unstable_by(|(a, na), (b, nb)| na.cmp(nb).then_with(|| a.cmp(b)));
        options
    }
    pub fn has_paragraph(&self, id: &str) -> bool {
        self.paragraphs.contains_key(id)
    }
    pub fn label(&self, id: &str) -> Option<&str> {
        self.paragraphs.get(id)?.name.as_deref()
    }
    pub fn default_id(&self) -> Option<&str> {
        self.normal.as_deref()
    }
    fn finish(&mut self, style: &mut Option<(String, bool, Named)>) {
        if let Some((id, paragraph, named)) = style.take() {
            (if paragraph {
                &mut self.paragraphs
            } else {
                &mut self.characters
            })
            .insert(id, named);
        }
    }
    fn inherit(
        map: &HashMap<String, Named>,
        id: Option<&str>,
        out: &mut Formatting,
    ) -> io::Result<()> {
        let mut current = id;
        let mut chain = vec![];
        let mut visited = HashSet::new();
        while let Some(id) = current
            && let Some(style) = map.get(id)
        {
            if !visited.insert(id) {
                return Err(invalid(crate::i18n::tr("文档样式存在循环引用")));
            }
            chain.push(style);
            current = style.parent.as_deref();
        }
        for style in chain.into_iter().rev() {
            out.font.apply(style.format.font, true);
            out.paragraph.apply(style.format.paragraph);
        }
        Ok(())
    }
    pub fn paragraph(&self, id: Option<&str>, direct: ParagraphFormat) -> io::Result<Formatting> {
        let mut out = self.defaults.clone();
        Self::inherit(&self.paragraphs, id.or(self.normal.as_deref()), &mut out)?;
        out.paragraph.apply(direct);
        Ok(out)
    }
    pub fn run(&self, base: Font, id: Option<&str>, direct: Font) -> io::Result<Font> {
        let mut out = Formatting {
            font: base,
            ..Default::default()
        };
        Self::inherit(&self.characters, id, &mut out)?;
        out.font.apply(direct, false);
        Ok(out.font)
    }
}

//! Running text and computed page fields in section headers and footers.
use crate::{
    office::invalid,
    word::word,
    word_style::{Font, ParagraphFormat, Styles, attribute},
};
use quick_xml::{
    NsReader,
    escape::unescape,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::{collections::BTreeMap, io, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Area {
    Header,
    Footer,
}
impl Area {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Header => "header",
            Self::Footer => "footer",
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Variant {
    Default,
    First,
    Even,
}
#[derive(Default)]
pub(crate) struct SectionStories {
    pub refs: BTreeMap<(Area, Variant), String>,
    pub first: bool,
    pub start: Option<usize>,
}
impl SectionStories {
    pub fn property(
        &mut self,
        tag: &[u8],
        reader: &NsReader<&[u8]>,
        el: &BytesStart<'_>,
    ) -> io::Result<()> {
        let val = |key: &[u8]| attribute(reader, el, key);
        match tag {
            b"titlePg" => {
                self.first = !matches!(val(b"val")?.as_deref(), Some("false" | "0" | "off"))
            }
            b"pgNumType" => {
                if val(b"fmt")?.is_some_and(|s| s != "decimal") || val(b"chapStyle")?.is_some() {
                    return Err(invalid(crate::i18n::tr("暂不支持该分节页码格式")));
                }
                self.start = val(b"start")?
                    .map(|s| s.parse::<u32>().map(|n| n as usize).map_err(invalid))
                    .transpose()?;
            }
            b"headerReference" | b"footerReference" => {
                let area = if tag == b"headerReference" {
                    Area::Header
                } else {
                    Area::Footer
                };
                let variant = match val(b"type")?.as_deref() {
                    Some("default") => Variant::Default,
                    Some("first") => Variant::First,
                    Some("even") => Variant::Even,
                    _ => return Err(invalid(crate::i18n::tr("页眉页脚类型无效"))),
                };
                for a in el.attributes() {
                    let a = a.map_err(invalid)?;
                    let (ns, key) = reader.resolver().resolve_attribute(a.key);
                    if key.as_ref() == b"id"
                        && matches!(ns,ResolveResult::Bound(n) if matches!(n.as_ref(),b"http://schemas.openxmlformats.org/officeDocument/2006/relationships"|b"http://purl.oclc.org/ooxml/officeDocument/relationships"))
                    {
                        if self
                            .refs
                            .insert(
                                (area, variant),
                                a.unescape_value().map_err(invalid)?.into_owned(),
                            )
                            .is_some()
                        {
                            return Err(invalid(crate::i18n::tr("页眉页脚重复引用")));
                        }
                        return Ok(());
                    }
                }
                return Err(invalid(crate::i18n::tr("页眉页脚缺少关系标识")));
            }
            _ => {}
        }
        Ok(())
    }
}
/// Page headers and explicit line breaks both depend on the settings part.
#[derive(Default)]
pub(crate) struct LayoutSettings {
    pub even_odd: bool,
    pub keep_soft_break_short: bool,
}
pub(crate) fn layout_settings(xml: &str) -> io::Result<LayoutSettings> {
    let mut r = NsReader::from_str(xml);
    let mut settings = LayoutSettings::default();
    let mut depth = 0;
    let mut compatibility = false;
    loop {
        let (ns, event) = r.read_resolved_event().map_err(invalid)?;
        let start = matches!(event, Event::Start(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if word(&ns) {
                    let enabled = || -> io::Result<bool> {
                        Ok(!matches!(
                            attribute(&r, &e, b"val")?.as_deref(),
                            Some("false" | "off" | "0")
                        ))
                    };
                    match (depth, e.local_name().as_ref()) {
                        (1, b"evenAndOddHeaders") => settings.even_odd = enabled()?,
                        (1, b"compat") => compatibility = start,
                        (2, b"doNotExpandShiftReturn") if compatibility => {
                            settings.keep_soft_break_short = enabled()?
                        }
                        _ => {}
                    }
                }
                if start {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 1 {
                    compatibility = false;
                }
            }
            Event::Eof => return Ok(settings),
            _ => {}
        }
    }
}
enum Value {
    Text(String),
    Page,
    Total,
    SectionTotal,
}
impl Value {
    fn field(code: &str) -> io::Result<Self> {
        let words: Vec<_> = code
            .split_whitespace()
            .map(str::to_ascii_uppercase)
            .collect();
        let Some((name, rest)) = words.split_first() else {
            return Err(invalid(crate::i18n::tr("空页码域")));
        };
        if rest.chunks(2).any(|s| {
            s.len() != 2
                || s[0] != "\\*"
                || !matches!(s[1].as_str(), "MERGEFORMAT" | "ARABIC" | "CHARFORMAT")
        }) {
            return Err(invalid(crate::ui_format!(
                "暂不支持页眉页脚域指令：{code}",
                "Unsupported header or footer field instruction: {code}"
            )));
        }
        match name.as_str() {
            "PAGE" => Ok(Self::Page),
            "NUMPAGES" => Ok(Self::Total),
            "SECTIONPAGES" => Ok(Self::SectionTotal),
            _ => Err(invalid(crate::ui_format!(
                "暂不支持页眉页脚中的 {name} 域",
                "Unsupported {name} field in header or footer"
            ))),
        }
    }
}
#[derive(Clone, Default)]
struct Run {
    font: Font,
    style: Option<String>,
}
#[derive(Default)]
pub(crate) struct StoryParagraph {
    parts: Vec<(Value, Run)>,
    format: ParagraphFormat,
    style: Option<String>,
}
pub(crate) struct Resolved {
    pub text: String,
    pub runs: Vec<(Range<usize>, Font)>,
    pub font: Font,
    pub format: ParagraphFormat,
}
impl StoryParagraph {
    pub fn needs_totals(&self) -> bool {
        self.parts
            .iter()
            .any(|(v, _)| matches!(v, Value::Total | Value::SectionTotal))
    }

    pub fn resolve(
        &self,
        styles: &Styles,
        page: usize,
        total: usize,
        section: usize,
    ) -> io::Result<Resolved> {
        let base = styles.paragraph(self.style.as_deref(), self.format)?;
        let mut text = String::new();
        let mut runs = vec![];
        for (value, run) in &self.parts {
            let start = text.len();
            match value {
                Value::Text(s) => text.push_str(s),
                Value::Page => text.push_str(&page.to_string()),
                Value::Total => text.push_str(&total.to_string()),
                Value::SectionTotal => text.push_str(&section.to_string()),
            }
            runs.push((
                start..text.len(),
                styles.run(base.font, run.style.as_deref(), run.font)?,
            ));
        }
        Ok(Resolved {
            text,
            runs,
            font: base.font,
            format: base.paragraph,
        })
    }
}
struct Field {
    code: String,
    result: bool,
    style: Run,
    cache_style: Option<Run>,
    simple: bool,
}
pub(crate) fn parse(kind: &str, bytes: &[u8]) -> io::Result<Vec<StoryParagraph>> {
    let xml = std::str::from_utf8(bytes).map_err(invalid)?;
    let mut r = NsReader::from_str(xml);
    let mut out = vec![];
    let mut p = None;
    let mut run = Run::default();
    let mut field: Option<Field> = None;
    let mut stack: Vec<Vec<u8>> = vec![];
    let mut root = false;
    loop {
        let (ns, event) = r.read_resolved_event().map_err(invalid)?;
        let w = word(&ns);
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let tag = if w { local.as_ref() } else { b"?" };
                let parent = stack.last().map(Vec::as_slice);
                let attr = |k: &[u8]| attribute(&r, &e, k);
                if stack.is_empty() {
                    if root || tag != if kind == "header" { b"hdr" } else { b"ftr" } {
                        return Err(invalid(crate::i18n::tr("页眉页脚部件类型无效")));
                    }
                    root = true;
                } else if stack.iter().any(|s| s == b"sdtPr") {
                } else if tag == b"p" {
                    if p.is_some() {
                        return Err(invalid(crate::i18n::tr("嵌套的页眉段落")));
                    }
                    p = Some(StoryParagraph::default());
                } else if matches!(
                    tag,
                    b"drawing"
                        | b"tbl"
                        | b"pict"
                        | b"ins"
                        | b"del"
                        | b"object"
                        | b"altChunk"
                        | b"numPr"
                        | b"pBdr"
                        | b"?"
                        | b"ptab"
                        | b"vanish"
                ) {
                    return Err(invalid(crate::i18n::tr(
                        "页眉页脚含暂不支持的表格、图形或格式",
                    )));
                } else if let Some(para) = &mut p {
                    if parent == Some(b"rPr") {
                        run.font.property(tag, &attr)?;
                        if tag == b"rStyle" {
                            run.style = attr(b"val")?;
                        }
                    } else if parent == Some(b"pPr") {
                        para.format.property(tag, &attr)?;
                        if tag == b"pStyle" {
                            para.style = attr(b"val")?;
                        }
                    } else {
                        match tag {
                            b"r" => run = Run::default(),
                            b"fldSimple" | b"fldChar" => {
                                let op = if tag == b"fldSimple" {
                                    Some("simple".to_string())
                                } else {
                                    attr(b"fldCharType")?
                                };
                                match op.as_deref() {
                                    Some("simple" | "begin") if field.is_none() => {
                                        field = Some(Field {
                                            code: attr(b"instr")?.unwrap_or_default(),
                                            result: tag == b"fldSimple",
                                            style: run.clone(),
                                            cache_style: None,
                                            simple: tag == b"fldSimple",
                                        });
                                    }
                                    Some("separate")
                                        if field
                                            .as_ref()
                                            .is_some_and(|f| !f.simple && !f.result) =>
                                    {
                                        field.as_mut().unwrap().result = true
                                    }
                                    Some("end") if field.as_ref().is_some_and(|f| !f.simple) => {
                                        let f = field.take().unwrap();
                                        para.parts.push((
                                            Value::field(&f.code)?,
                                            f.cache_style.unwrap_or(f.style),
                                        ));
                                    }
                                    _ => {
                                        return Err(invalid(crate::i18n::tr(
                                            "页眉页脚域嵌套或不完整",
                                        )));
                                    }
                                }
                            }
                            b"t" | b"instrText" | b"tab" | b"br" | b"cr" => {
                                let text = match tag {
                                    b"tab" => "\t".into(),
                                    b"br" | b"cr" => "\n".into(),
                                    _ if empty => String::new(),
                                    _ => unescape(&r.read_text(e.name()).map_err(invalid)?)
                                        .map_err(invalid)?
                                        .into_owned(),
                                };
                                if let Some(f) = &mut field {
                                    if tag == b"instrText" && !f.result {
                                        f.code.push_str(&text);
                                    } else if f.result {
                                        f.cache_style.get_or_insert_with(|| run.clone());
                                    }
                                } else if tag == b"instrText" {
                                    return Err(invalid(crate::i18n::tr("孤立的页码域指令")));
                                } else {
                                    para.parts.push((Value::Text(text), run.clone()));
                                }
                                if !empty && matches!(tag, b"t" | b"instrText") {
                                    continue;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if !empty {
                    stack.push(tag.to_vec());
                    continue;
                }
                close(tag, &mut p, &mut field, &mut out)?;
            }
            Event::End(_) => {
                let tag = stack
                    .pop()
                    .ok_or_else(|| invalid(crate::i18n::tr("页眉页脚 XML 不完整")))?;
                close(&tag, &mut p, &mut field, &mut out)?;
            }
            Event::DocType(_) => return Err(invalid(crate::i18n::tr("页眉页脚包含 DTD"))),
            Event::Eof => break,
            _ => {}
        }
    }
    if !root || !stack.is_empty() {
        return Err(invalid(crate::i18n::tr("页眉页脚 XML 不完整")));
    }
    Ok(out)
}
fn close(
    tag: &[u8],
    p: &mut Option<StoryParagraph>,
    field: &mut Option<Field>,
    out: &mut Vec<StoryParagraph>,
) -> io::Result<()> {
    if tag == b"fldSimple" {
        let f = field
            .take()
            .filter(|f| f.simple)
            .ok_or_else(|| invalid(crate::i18n::tr("页码域不完整")))?;
        p.as_mut()
            .ok_or_else(|| invalid(crate::i18n::tr("缺少页眉页脚段落")))?
            .parts
            .push((Value::field(&f.code)?, f.cache_style.unwrap_or(f.style)));
    }
    if tag == b"p" {
        if field.is_some() {
            return Err(invalid(crate::i18n::tr("跨段页码域暂不支持")));
        }
        out.push(
            p.take()
                .ok_or_else(|| invalid(crate::i18n::tr("页眉页脚段落不完整")))?,
        );
    }
    Ok(())
}

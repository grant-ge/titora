//! Rich string runs are edited in place for inline cells and copied on write for shared cells.
use super::{Edit, invalid, sparse, spreadsheet, xml_text};
use quick_xml::{NsReader, escape::partial_escape, events::Event};
use std::{collections::BTreeMap, io, ops::Range};

#[derive(Default)]
pub(super) struct Layout {
    rich: Option<Box<(String, Vec<Run>)>>,
    locked: bool,
}
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use crate::word_style::Font;
struct Run {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    font: Font,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    color: Option<super::palette::Color>,
    element: Range<usize>,
    opening: String,
    name: String,
    text: String,
}
pub(super) struct Item {
    pub text: String,
    pub layout: Layout,
}
impl Layout {
    pub(super) fn is_plain(&self) -> bool {
        self.rich.is_none() && !self.locked
    }
    pub fn editable(&self) -> bool {
        !self.locked
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub fn print_runs(
        &self,
        original: &str,
        value: &str,
        base: Font,
        palette: &super::palette::Palette,
    ) -> Option<Vec<(String, Font)>> {
        let (_, runs) = self.rich.as_deref()?;
        let values = if original == value {
            runs.iter().map(|r| r.text.clone()).collect()
        } else {
            crate::text_runs::edit_runs(runs.iter().map(|r| r.text.as_str()), original, value)
        };
        Some(
            runs.iter()
                .zip(values)
                .filter(|(_, s)| !s.is_empty())
                .map(|(r, s)| {
                    let mut font = base;
                    let mut local = r.font;
                    local.color = r.color.and_then(|v| v.resolve(palette));
                    font.apply(local, false);
                    (s, font)
                })
                .collect(),
        )
    }
    pub fn render(&self, original: &str, value: &str, p: &str, local: &str) -> String {
        let Some((xml, runs)) = self.rich.as_deref() else {
            return plain(value, p, local);
        };
        let values =
            crate::text_runs::edit_runs(runs.iter().map(|r| r.text.as_str()), original, value);
        let mut out = String::with_capacity(xml.len());
        let mut start = 0;
        for (run, new) in runs.iter().zip(values) {
            if new == run.text {
                continue;
            }
            out.push_str(&xml[start..run.element.start]);
            out.push_str(&run.opening);
            out.push_str(&xml_value(&new));
            out.push_str("</");
            out.push_str(&run.name);
            out.push('>');
            start = run.element.end;
        }
        out.push_str(&xml[start..]);
        out
    }
}
pub(super) fn xml_value(value: &str) -> String {
    partial_escape(encode(value)).replace('\r', "&#13;")
}
fn text_node(name: &str, value: &str) -> String {
    format!(
        r#"<{name} xml:space="preserve">{}</{name}>"#,
        xml_value(value)
    )
}
pub(super) fn plain(value: &str, p: &str, local: &str) -> String {
    format!(
        "<{p}{local}>{}</{p}{local}>",
        text_node(&format!("{p}t"), value)
    )
}
pub(super) fn validate(value: &str) -> io::Result<()> {
    if value.encode_utf16().count() > 32767
        || value.chars().any(|c| {
            matches!(c, '\u{fffe}' | '\u{ffff}') || (c < ' ' && !matches!(c, '\r' | '\n' | '\t'))
        })
    {
        return Err(invalid(crate::i18n::tr(
            "单元格文本含不支持的字符或超过 32767 个 UTF-16 单元",
        )));
    }
    Ok(())
}
// ST_Xstring reserves literal _xHHHH_ patterns. Escape their leading underscore.
fn escape_unit(bytes: &[u8]) -> Option<u16> {
    if bytes.len() < 7
        || &bytes[..2] != b"_x"
        || bytes[6] != b'_'
        || !bytes[2..6].iter().all(u8::is_ascii_hexdigit)
    {
        return None;
    }
    u16::from_str_radix(std::str::from_utf8(&bytes[2..6]).ok()?, 16).ok()
}
pub(super) fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for (i, c) in value.char_indices() {
        if c == '_' && escape_unit(&value.as_bytes()[i..]).is_some() {
            out.push_str("_x005F_")
        } else {
            out.push(c)
        }
    }
    out
}
pub(super) fn decode(value: &str) -> String {
    if !value.contains("_x") {
        return value.to_owned();
    }
    let mut units = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        if let Some(unit) = escape_unit(rest.as_bytes()) {
            units.push(unit);
            rest = &rest[7..];
        } else {
            let c = rest.chars().next().unwrap();
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            rest = &rest[c.len_utf8()..];
        }
    }
    String::from_utf16_lossy(&units)
}

pub(super) fn read_item(
    xml: &str,
    start: usize,
    r: &mut NsReader<&[u8]>,
    empty: bool,
) -> io::Result<Item> {
    let mut item = Item {
        text: String::new(),
        layout: Layout::default(),
    };
    if empty {
        return Ok(item);
    }
    let mut path = Vec::<Vec<u8>>::new();
    let mut runs = Vec::new();
    let mut rich = false;
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    let (mut font, mut color) = (Font::default(), None);
    loop {
        let pos = r.buffer_position() as usize;
        let (ns, ev) = r.read_resolved_event().map_err(invalid)?;
        let valid = spreadsheet(&ns);
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let tag = if valid { local.as_ref() } else { b"?" };
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                if path.is_empty() && tag == b"r" {
                    font = Font::default();
                    color = None;
                } else if path.len() == 2 && path[0] == b"r" && path[1] == b"rPr" {
                    // The original XML retains every property. Print recognized attributes.
                    if tag == b"color" {
                        color = super::palette::Color::read(&e).ok().flatten();
                    } else {
                        let _ = super::cell_style::font_property(&mut font, tag, &e);
                    }
                }
                if tag == b"t" && (path.is_empty() || (path.len() == 1 && path[0] == b"r")) {
                    let text = decode(&xml_text(r, &e, empty)?);
                    if path.is_empty() {
                        item.text.push_str(&text);
                        continue;
                    }
                    let name = std::str::from_utf8(e.name().as_ref())
                        .map_err(invalid)?
                        .to_owned();
                    runs.push(Run {
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        font,
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        color,
                        opening: sparse::tag_with_attribute(
                            &e,
                            "xml:space",
                            Some("preserve"),
                            false,
                        )?,
                        element: pos - start..r.buffer_position() as usize - start,
                        name,
                        text: text.clone(),
                    });
                    item.text.push_str(&text);
                    continue;
                }
                if path.is_empty() {
                    if tag == b"r" {
                        rich = true;
                    } else {
                        item.layout.locked = true;
                    }
                }
                if !empty {
                    path.push(tag.to_vec());
                }
            }
            Event::End(_) => {
                if path.pop().is_some() {
                    continue;
                }
                if rich && !runs.is_empty() {
                    item.layout.rich = Some(Box::new((
                        xml[start..r.buffer_position() as usize].to_owned(),
                        runs,
                    )));
                } else if rich {
                    item.layout.locked = true;
                }
                return Ok(item);
            }
            Event::Eof | Event::DocType(_) => {
                return Err(invalid(crate::i18n::tr("字符串 XML 不完整")));
            }
            _ => {}
        }
    }
}
pub(super) fn shared_strings(
    xml: &str,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Vec<Item>> {
    let mut r = NsReader::from_str(xml);
    let mut strings = Vec::new();
    loop {
        let start = r.buffer_position() as usize;
        let (ns, ev) = r.read_resolved_event().map_err(invalid)?;
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Start(e) | Event::Empty(e)
                if spreadsheet(&ns) && e.local_name().as_ref() == b"si" =>
            {
                check()?;
                strings.push(read_item(xml, start, &mut r, empty)?);
            }
            Event::Eof => return Ok(strings),
            Event::DocType(_) => return Err(invalid(crate::i18n::tr("不支持 DTD"))),
            _ => {}
        }
    }
}

// All sheet parts and the SST must agree on indices regardless of ZIP member order.
pub(super) struct SharedEdits<'a> {
    pub ids: BTreeMap<(usize, &'a str), usize>,
    added: Vec<(usize, &'a str)>,
    removed_reference: bool,
}
impl<'a> SharedEdits<'a> {
    pub fn new(
        strings: &[Item],
        edits: impl Iterator<Item = &'a Edit>,
        removed_reference: bool,
    ) -> Self {
        let mut result = Self {
            ids: BTreeMap::new(),
            added: Vec::new(),
            removed_reference,
        };
        let mut plain = BTreeMap::new();
        for edit in edits {
            result.removed_reference |= matches!(
                edit,
                Edit::Blank {
                    cleared_shared: true
                }
            );
            if let Edit::Text {
                text,
                shared: Some(id),
            } = edit
            {
                result.ids.insert((*id, text.as_str()), 0);
                if strings[*id].layout.rich.is_none() {
                    plain.insert(text.as_str(), None);
                }
            }
        }
        if !plain.is_empty() {
            for (id, item) in strings.iter().enumerate() {
                if item.layout.editable()
                    && item.layout.rich.is_none()
                    && let Some(existing) = plain.get_mut(item.text.as_str())
                {
                    *existing = Some(id);
                }
            }
        }
        for (&(id, value), index) in &mut result.ids {
            let slot = if strings[id].layout.rich.is_none() {
                plain.get_mut(value)
            } else {
                None
            };
            if let Some(Some(existing)) = slot.as_deref() {
                *index = *existing;
                continue;
            }
            *index = strings.len() + result.added.len();
            result.added.push((id, value));
            if let Some(slot) = slot {
                *slot = Some(*index);
            }
        }
        result
    }
    pub fn needs_append(&self) -> bool {
        !self.added.is_empty() || self.removed_reference
    }
    pub fn append(&self, xml: &str, strings: &[Item]) -> io::Result<String> {
        let mut r = NsReader::from_str(xml);
        let mut out = String::with_capacity(xml.len());
        let mut copied = 0;
        let mut depth = 0;
        let mut prefix = String::new();
        loop {
            let pos = r.buffer_position() as usize;
            let (ns, ev) = r.read_resolved_event().map_err(invalid)?;
            let valid = spreadsheet(&ns);
            let insert = match &ev {
                Event::Start(e) if depth == 0 && valid && e.local_name().as_ref() == b"sst" => {
                    prefix = sparse::prefix(e)?;
                    // Keep the original indices (including now unreferenced strings). The optional
                    // counters can no longer describe the set of strings actually in use.
                    out.push_str(&xml[..pos]);
                    out.push_str(&sparse::rewrite_tag(
                        e,
                        &["count", "uniqueCount"],
                        None,
                        false,
                    )?);
                    copied = r.buffer_position() as usize;
                    false
                }
                Event::Start(e) | Event::Empty(e)
                    if depth == 1 && valid && e.local_name().as_ref() == b"extLst" =>
                {
                    true
                }
                Event::End(_) if depth == 1 => true,
                Event::Eof => return Err(invalid(crate::i18n::tr("共享字符串表不完整"))),
                _ => false,
            };
            if insert {
                out.push_str(&xml[copied..pos]);
                for &(id, value) in &self.added {
                    let item = &strings[id];
                    out.push_str(&item.layout.render(&item.text, value, &prefix, "si"));
                }
                out.push_str(&xml[pos..]);
                return Ok(out);
            }
            match ev {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                _ => {}
            }
        }
    }
}

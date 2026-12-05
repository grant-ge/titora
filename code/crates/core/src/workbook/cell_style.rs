//! Worksheet colors, fonts and alignment shared by the editing grid and print layout.
use super::palette::{Color, Palette};
use super::{attr, invalid, spreadsheet};
use crate::word_style::{Alignment, Font};
use quick_xml::{NsReader, events::Event};
use std::io;

#[derive(Clone, Copy, Default)]
struct Xf {
    font: usize,
    fill: usize,
    alignment: CellAlignment,
    apply_alignment: bool,
}

#[derive(Clone, Copy, Default)]
struct CellAlignment {
    horizontal: Option<Alignment>,
    wrap: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Paint {
    pub font: Font,
    pub automatic_ink: bool,
    pub fill: Option<u32>,
    pub align: Option<Alignment>,
    pub wrap: bool,
}

#[derive(Default)]
pub(super) struct Styles {
    pub palette: Palette,
    default_text: bool,
    fonts: Vec<Font>,
    fills: Vec<Option<u32>>,
    cells: Vec<Xf>,
}
pub(in crate::workbook) fn font_property(
    font: &mut Font,
    key: &[u8],
    e: &quick_xml::events::BytesStart<'_>,
) -> io::Result<()> {
    let on =
        || -> io::Result<bool> { Ok(!matches!(attr(e, b"val")?.as_deref(), Some("0" | "false"))) };
    match key {
        b"sz" => {
            font.size = attr(e, b"val")?
                .map(|s| s.parse::<f64>().map_err(invalid))
                .transpose()?
        }
        b"b" => font.bold = Some(on()?),
        b"i" => font.italic = Some(on()?),
        b"strike" => font.strike = Some(on()?),
        _ => {}
    }
    Ok(())
}
impl Styles {
    pub(super) fn read(xml: &str, palette: Palette) -> io::Result<Self> {
        let mut font_colors = Vec::new();
        let mut fills = Vec::new();
        let mut r = NsReader::from_str(xml);
        let mut style = Self {
            palette,
            ..Self::default()
        };
        let mut base_alignments = Vec::new();
        let mut solid = false;
        let mut parents = Vec::<Vec<u8>>::new();
        loop {
            let (ns, event) = r.read_resolved_event().map_err(invalid)?;
            let open = matches!(event, Event::Start(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let local = e.local_name();
                    let tag = if spreadsheet(&ns) {
                        local.as_ref()
                    } else {
                        b"?"
                    };
                    let id = |key: &[u8]| -> io::Result<usize> {
                        attr(&e, key)?
                            .as_deref()
                            .unwrap_or("0")
                            .parse()
                            .map_err(invalid)
                    };
                    match (parents.last().map(Vec::as_slice), tag) {
                        (Some(b"cellStyleXfs"), b"xf") => {
                            base_alignments.push(CellAlignment::default())
                        }
                        (Some(b"cellXfs"), b"xf") => style.cells.push(Xf {
                            font: id(b"fontId")?,
                            fill: id(b"fillId")?,
                            alignment: base_alignments
                                .get(id(b"xfId")?)
                                .copied()
                                .unwrap_or_default(),
                            apply_alignment: !matches!(
                                attr(&e, b"applyAlignment")?.as_deref(),
                                Some("0" | "false")
                            ),
                        }),
                        (Some(b"fills"), b"fill") => {
                            fills.push(None);
                            solid = false;
                        }
                        (Some(b"fill"), b"patternFill") => {
                            solid = attr(&e, b"patternType")?.as_deref() == Some("solid")
                        }
                        (Some(b"patternFill"), b"fgColor") if solid => {
                            if let Some(f) = fills.last_mut() {
                                *f = Color::read(&e)?;
                            }
                        }
                        (Some(b"xf"), b"alignment") => {
                            let alignment = match parents.iter().rev().nth(1).map(Vec::as_slice) {
                                Some(b"cellStyleXfs") => base_alignments.last_mut(),
                                Some(b"cellXfs") => style
                                    .cells
                                    .last_mut()
                                    .filter(|xf| xf.apply_alignment)
                                    .map(|xf| &mut xf.alignment),
                                _ => None,
                            };
                            if let Some(value) = alignment {
                                value.horizontal = match attr(&e, b"horizontal")?.as_deref() {
                                    Some("left") => Some(Alignment::Left),
                                    Some("center") => Some(Alignment::Center),
                                    Some("right") => Some(Alignment::Right),
                                    _ => None,
                                };
                                value.wrap =
                                    matches!(attr(&e, b"wrapText")?.as_deref(), Some("1" | "true"));
                            }
                        }
                        (Some(b"colors"), b"indexedColors") if parents.len() == 2 => {
                            style.palette.begin_indexed()
                        }
                        (Some(b"indexedColors"), b"rgbColor")
                            if parents.len() == 3 && parents[1] == b"colors" =>
                        {
                            style.palette.push_indexed(&e)?
                        }
                        (Some(b"fonts"), b"font") => {
                            style.fonts.push(Font::default());
                            font_colors.push(None);
                        }
                        (Some(b"font"), b"color") if let Some(color) = font_colors.last_mut() => {
                            *color = Color::read(&e)?
                        }
                        (Some(b"font"), key) if let Some(font) = style.fonts.last_mut() => {
                            font_property(font, key, &e)?;
                        }
                        _ => {}
                    }
                    if open {
                        parents.push(tag.to_vec());
                    }
                }
                Event::End(_) => {
                    parents.pop();
                }
                Event::Eof => break,
                _ => {}
            }
        }
        // indexedColors follows fonts and fills in the stylesheet.
        let resolve = |color: Option<Color>| color.and_then(|v| v.resolve(&style.palette));
        style.default_text = font_colors
            .first()
            .copied()
            .flatten()
            .is_some_and(|c| c.default_text() && c.resolve(&style.palette) == Some(0));
        for (font, color) in style.fonts.iter_mut().zip(font_colors) {
            font.color = resolve(color);
        }
        style.fills = fills.into_iter().map(resolve).collect();
        Ok(style)
    }
    fn ids(&self, style: usize) -> io::Result<Xf> {
        if self.cells.is_empty() && style == 0 {
            return Ok(Xf::default());
        }
        self.cells
            .get(style)
            .copied()
            .ok_or_else(|| invalid(crate::i18n::tr("单元格样式索引无效")))
    }
    pub(super) fn paint(&self, style: usize) -> io::Result<Paint> {
        let xf = self.ids(style)?;
        let font = self.fonts.get(xf.font).copied().unwrap_or_default();
        if font.size.is_some_and(|v| !v.is_finite() || v <= 0.) {
            return Err(invalid(crate::i18n::tr("字号无效")));
        }
        Ok(Paint {
            automatic_ink: xf.font == 0 && self.default_text,
            font,
            fill: self.fills.get(xf.fill).copied().flatten(),
            align: xf.alignment.horizontal,
            wrap: xf.alignment.wrap,
        })
    }
}

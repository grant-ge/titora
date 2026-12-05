//! Resolve SpreadsheetML colors against the workbook's own DrawingML theme and palette.
use super::{attr, invalid, ns_is};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
};
use std::io;

#[derive(Clone, Copy, PartialEq)]
enum Base {
    Rgb(u32),
    Theme(usize),
    Indexed(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Color {
    base: Base,
    tint: f64,
}

fn hex(value: &str) -> io::Result<u32> {
    if !value.is_ascii() || !matches!(value.len(), 6 | 8) {
        return Err(invalid(crate::i18n::tr("颜色值无效")));
    }
    u32::from_str_radix(value, 16)
        .map(|n| n & 0xffffff)
        .map_err(invalid)
}

impl Color {
    pub fn read(e: &BytesStart<'_>) -> io::Result<Option<Self>> {
        let base = if let Some(s) = attr(e, b"rgb")? {
            Base::Rgb(hex(&s)?)
        } else if let Some(s) = attr(e, b"theme")? {
            Base::Theme(s.parse().map_err(invalid)?)
        } else if let Some(s) = attr(e, b"indexed")? {
            Base::Indexed(s.parse().map_err(invalid)?)
        } else {
            return Ok(None);
        };
        let tint = attr(e, b"tint")?
            .map(|v| v.parse::<f64>().map_err(invalid))
            .transpose()?
            .unwrap_or(0.);
        if !(-1. ..=1.).contains(&tint) {
            return Err(invalid(crate::i18n::tr("工作簿色调超出有效范围")));
        }
        Ok(Some(Self { base, tint }))
    }
    pub fn default_text(self) -> bool {
        self.base == Base::Theme(1) && self.tint == 0.
    }
    pub fn resolve(self, palette: &Palette) -> Option<u32> {
        let rgb = match self.base {
            Base::Rgb(rgb) => rgb,
            Base::Theme(i) => (*palette.theme.get(i)?)?,
            Base::Indexed(i) if i < 64 => *palette.indexed.get(i)?,
            Base::Indexed(_) => return None,
        };
        Some(tinted(rgb, self.tint))
    }
}

// Changing HLS lightness preserves hue and saturation. Each channel's offset
// from lightness scales in proportion to the available chroma at that lightness.
fn tinted(rgb: u32, tint: f64) -> u32 {
    if tint == 0. {
        return rgb;
    }
    let channels = [rgb >> 16, (rgb >> 8) & 255, rgb & 255].map(f64::from);
    let [r, g, b] = channels;
    let light = (r.max(g).max(b) + r.min(g).min(b)) / 2.;
    let next = if tint < 0. {
        light * (1. + tint)
    } else {
        light + (255. - light) * tint
    };
    let span = light.min(255. - light);
    let ratio = if span == 0. {
        0.
    } else {
        next.min(255. - next) / span
    };
    let [r, g, b] = channels.map(|c| (next + (c - light) * ratio).round().clamp(0., 255.) as u32);
    r << 16 | g << 8 | b
}

// SpreadsheetML indexes its first four colors in light/dark order, independent
// of the order in which these named elements occur in the theme part.
const SLOTS: [&[u8]; 12] = [
    b"lt1",
    b"dk1",
    b"lt2",
    b"dk2",
    b"accent1",
    b"accent2",
    b"accent3",
    b"accent4",
    b"accent5",
    b"accent6",
    b"hlink",
    b"folHlink",
];

pub(super) struct Palette {
    theme: [Option<u32>; 12],
    indexed: Vec<u32>,
}
impl Default for Palette {
    fn default() -> Self {
        Self {
            theme: [None; 12],
            indexed: STANDARD_INDEXED.to_vec(),
        }
    }
}
impl Palette {
    pub fn read_theme(xml: &str) -> io::Result<Self> {
        let mut palette = Self::default();
        let mut reader = NsReader::from_str(xml);
        let mut path = Vec::<Vec<u8>>::new();
        loop {
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            let opened = matches!(event, Event::Start(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let local = e.local_name();
                    let tag = if ns_is(
                        &ns,
                        b"http://schemas.openxmlformats.org/drawingml/2006/main",
                    ) || ns_is(&ns, b"http://purl.oclc.org/ooxml/drawingml/main")
                    {
                        local.as_ref()
                    } else {
                        b"?"
                    };
                    if path.len() == 4
                        && path[0] == b"theme"
                        && path[1] == b"themeElements"
                        && path[2] == b"clrScheme"
                        && let Some(i) = SLOTS.iter().position(|s| *s == path[3])
                    {
                        let value = match tag {
                            b"srgbClr" => attr(&e, b"val")?,
                            b"sysClr" => attr(&e, b"lastClr")?,
                            _ => None,
                        };
                        if let Some(value) = value {
                            palette.theme[i] = Some(hex(&value)?);
                        }
                    }
                    if opened {
                        path.push(tag.to_vec());
                    }
                }
                Event::End(_) => {
                    path.pop();
                }
                Event::DocType(_) => return Err(invalid(crate::i18n::tr("不支持 DTD"))),
                Event::Eof => return Ok(palette),
                _ => {}
            }
        }
    }
    pub fn begin_indexed(&mut self) {
        self.indexed.clear();
    }
    pub fn push_indexed(&mut self, e: &BytesStart<'_>) -> io::Result<()> {
        if self.indexed.len() < 64 {
            let value =
                attr(e, b"rgb")?.ok_or_else(|| invalid(crate::i18n::tr("索引颜色缺少 RGB 值")))?;
            self.indexed.push(hex(&value)?);
        }
        Ok(())
    }
}
// Default SpreadsheetML indexedColors entries 0–63.
const STANDARD_INDEXED: [u32; 64] = [
    0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x000000,
    0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0x9999ff, 0x993366, 0xffffcc,
    0xccffff, 0x660066, 0xff8080, 0x0066cc, 0xccccff, 0x000080, 0xff00ff, 0xffff00, 0x00ffff,
    0x800080, 0x800000, 0x008080, 0x0000ff, 0x00ccff, 0xccffff, 0xccffcc, 0xffff99, 0x99ccff,
    0xff99cc, 0xcc99ff, 0xffcc99, 0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900, 0xff6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_preserves_hue_and_handles_gray_and_endpoints() {
        for (color, tint, expected) in [
            (0x4f81bd, 0.4, 0x95b3d7),
            (0x4f81bd, -0.25, 0x376092),
            (0xabcdef, 1., 0xffffff),
            (0xabcdef, -1., 0),
            (0x123456, 0., 0x123456),
            (0, 0.4, 0x666666),
            (0xffffff, -0.2, 0xcccccc),
            (0x999999, -1. / 3., 0x666666),
        ] {
            assert_eq!(tinted(color, tint), expected);
        }
    }

    #[test]
    fn system_slots_and_indexed_overrides_are_scoped_to_the_workbook() {
        let xml = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:dk1><a:sysClr val="windowText" lastClr="123456"/></a:dk1><a:lt1><a:srgbClr val="ABCDEF"/></a:lt1><a:accent6><a:srgbClr val="654321"/></a:accent6></a:clrScheme></a:themeElements><a:extraClrSchemeLst><a:extraClrScheme><a:clrScheme><a:lt1><a:srgbClr val="FF0000"/></a:lt1></a:clrScheme></a:extraClrScheme></a:extraClrSchemeLst></a:theme>"#;
        let mut palette = Palette::read_theme(xml).unwrap();
        let value = |base| Color { base, tint: 0. };
        for (i, color) in [
            (0, Some(0xabcdef)),
            (1, Some(0x123456)),
            (9, Some(0x654321)),
            (13, None),
        ] {
            assert_eq!(value(Base::Theme(i)).resolve(&palette), color);
        }
        assert_eq!(value(Base::Indexed(10)).resolve(&palette), Some(0xff0000));
        assert_eq!(value(Base::Indexed(64)).resolve(&palette), None);
        palette.begin_indexed();
        let mut tag = BytesStart::new("rgbColor");
        tag.push_attribute(("rgb", "FFABCDEF"));
        palette.push_indexed(&tag).unwrap();
        assert_eq!(value(Base::Indexed(0)).resolve(&palette), Some(0xabcdef));
        assert_eq!(value(Base::Indexed(10)).resolve(&palette), None);
    }
}

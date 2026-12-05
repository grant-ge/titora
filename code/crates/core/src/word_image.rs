//! Read DrawingML inline pictures in the inherited namespace context of the main part.
use crate::office::{attr, invalid};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::io;

pub(crate) struct InlineImage {
    pub id: String,
    pub width: f64,
    pub height: f64,
}
pub(crate) struct EmbeddedPicture {
    pub ordinal: usize,
    pub image: InlineImage,
    pub embed: std::ops::Range<usize>,
    pub label: String,
}

fn namespace(ns: &ResolveResult<'_>, prefix: &[u8], strict: &[u8], group: &[u8]) -> bool {
    matches!(ns,ResolveResult::Bound(uri) if uri.as_ref().strip_prefix(prefix)==Some(group) || uri.as_ref().strip_prefix(strict)==Some(group))
}
enum DrawingNamespace {
    WordDrawing,
    Main,
    Picture,
    Other,
}
use DrawingNamespace::{Main, Other, Picture, WordDrawing};

fn drawing(ns: &ResolveResult<'_>, domain: &[u8]) -> bool {
    namespace(
        ns,
        b"http://schemas.openxmlformats.org/drawingml/2006/",
        b"http://purl.oclc.org/ooxml/drawingml/",
        domain,
    )
}
fn has_transform(e: &BytesStart<'_>, keys: &[&[u8]]) -> io::Result<bool> {
    for key in keys {
        if attr(e, key)?.is_some_and(|v| !matches!(v.as_str(), "0" | "0%" | "false" | "off")) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Always consume up to the closing drawing tag, even for unsupported picture layouts.
/// Unsupported drawings can still round-trip intact in the original DOCX.
pub(crate) fn read_inline(
    reader: &mut NsReader<&[u8]>,
    ordinal: usize,
) -> io::Result<Result<EmbeddedPicture, &'static str>> {
    let mut stack = Vec::new();
    let mut inline = false;
    let mut id = None;
    let mut label = String::new();
    let mut size = None;
    let mut issue = None;
    let mut visible_outline = false;
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let name = local.as_ref();
                let kind = if drawing(&ns, b"wordprocessingDrawing") {
                    WordDrawing
                } else if drawing(&ns, b"main") {
                    Main
                } else if drawing(&ns, b"picture") {
                    Picture
                } else {
                    Other
                };
                // Keep qualified ancestor names so a different drawing object cannot impersonate a picture.
                let path = stack.as_slice();
                let tag = match (kind, name, path) {
                    (WordDrawing, b"inline", []) if !inline => {
                        inline = true;
                        "inline"
                    }
                    (WordDrawing, b"extent", ["inline"]) => {
                        let emus = |key| -> io::Result<Option<f64>> {
                            Ok(attr(&e, key)?
                                .and_then(|s| s.parse::<u32>().ok())
                                .filter(|v| *v > 0)
                                .map(|n| f64::from(n) / 12700.))
                        };
                        if size.is_some() {
                            issue = Some(crate::i18n::tr("图片尺寸重复"));
                        }
                        size = emus(b"cx")?.zip(emus(b"cy")?);
                        "extent"
                    }
                    (WordDrawing, b"docPr", ["inline"]) => {
                        label = attr(&e, b"descr")?
                            .filter(|s| !s.is_empty())
                            .or(attr(&e, b"name")?)
                            .unwrap_or_default();
                        "description"
                    }
                    (WordDrawing, b"effectExtent", ["inline"]) => {
                        if has_transform(&e, &[b"l", b"r", b"t", b"b"])? {
                            issue = Some(crate::i18n::tr("暂不支持图片效果边距"));
                        }
                        "effect-extent"
                    }
                    (Main, b"graphic", ["inline"]) => "graphic",
                    (Main, b"graphicData", ["inline", "graphic"]) => "data",
                    (Picture, b"pic", ["inline", "graphic", "data"]) => "picture",
                    (Picture, b"blipFill", [.., "picture"]) => "fill",
                    (Main, b"blip", [.., "fill"]) => {
                        for a in e.attributes() {
                            let a = a.map_err(invalid)?;
                            let (ns, key) = reader.resolver().resolve_attribute(a.key);
                            if namespace(
                                &ns,
                                b"http://schemas.openxmlformats.org/officeDocument/2006/",
                                b"http://purl.oclc.org/ooxml/officeDocument/",
                                b"relationships",
                            ) {
                                match key.as_ref() {
                                    b"embed" if id.is_none() => {
                                        // quick-xml borrows the raw attribute value from this start tag.
                                        let raw = a.value.as_ref();
                                        let at = (raw.as_ptr() as usize)
                                            .checked_sub(e.as_ref().as_ptr() as usize)
                                            .filter(|&i| {
                                                e.as_ref().get(i..i.saturating_add(raw.len()))
                                                    == Some(raw)
                                            })
                                            .ok_or_else(|| {
                                                invalid(crate::i18n::tr("无法定位图片关系属性"))
                                            })?;
                                        let pos = start + 1 + at;
                                        id = Some((
                                            a.unescape_value().map_err(invalid)?.into_owned(),
                                            pos..pos + raw.len(),
                                        ))
                                    }
                                    b"link" | b"embed" => {
                                        issue = Some(crate::i18n::tr("暂不支持链接或多重图像来源"))
                                    }
                                    _ => {}
                                }
                            }
                        }
                        "blip"
                    }
                    (Main, b"srcRect", [.., "fill"]) => {
                        if has_transform(&e, &[b"l", b"r", b"t", b"b"])? {
                            issue = Some(crate::i18n::tr("暂不支持裁剪图片"));
                        }
                        "crop"
                    }
                    (Main, b"stretch", [.., "fill"]) => "stretch",
                    (Main, b"fillRect", [.., "stretch"]) => {
                        if has_transform(&e, &[b"l", b"r", b"t", b"b"])? {
                            issue = Some(crate::i18n::tr("暂不支持图片填充偏移"));
                        }
                        "rectangle"
                    }
                    (Picture, b"spPr", [.., "picture"]) => "shape",
                    (Main, b"noFill", [.., "shape"]) => "no-fill",
                    (Main, b"ln", [.., "shape"]) => {
                        visible_outline = attr(&e, b"w")?.as_deref() != Some("0");
                        if empty && visible_outline {
                            issue = Some(crate::i18n::tr("暂不支持图片描边"));
                        }
                        "outline"
                    }
                    (Main, b"noFill", [.., "outline"]) => {
                        visible_outline = false;
                        "no-fill"
                    }
                    (Main, b"xfrm", [.., "shape"]) => {
                        if has_transform(&e, &[b"rot", b"flipH", b"flipV"])? {
                            issue = Some(crate::i18n::tr("暂不支持旋转或翻转的图片"));
                        }
                        "xfrm"
                    }
                    (Main, b"prstGeom", [.., "shape"]) => {
                        if attr(&e, b"prst")?.as_deref() != Some("rect") {
                            issue = Some(crate::i18n::tr("暂不支持异形图片"));
                        }
                        "geometry"
                    }
                    (Main, b"extLst", [.., "blip"]) => "extensions",
                    (Main, b"ext", [.., "extensions"]) => "extension",
                    (_, b"svgBlip", _) | (_, _, []) | (_, _, [.., "blip" | "fill" | "shape"]) => {
                        issue = Some(crate::i18n::tr("暂不支持此图片的定位、特效或形状"));
                        "other"
                    }
                    _ => "other",
                };
                if !empty {
                    stack.push(tag);
                }
            }
            Event::End(_) => match stack.pop() {
                None => break,
                Some("outline") if visible_outline => {
                    issue = Some(crate::i18n::tr("暂不支持图片描边"));
                }
                _ => {}
            },
            Event::Eof | Event::DocType(_) => {
                return Err(invalid(crate::i18n::tr("图片 XML 不完整")));
            }
            _ => {}
        }
    }
    Ok(match (issue, id, size) {
        (Some(reason), _, _) => Err(reason),
        (None, Some((id, embed)), Some((width, height))) if inline && !id.is_empty() => {
            Ok(EmbeddedPicture {
                ordinal,
                image: InlineImage { id, width, height },
                embed,
                label,
            })
        }
        _ => Err(crate::i18n::tr("图片缺少行内尺寸或嵌入关系")),
    })
}

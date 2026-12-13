//! Draw embedded Word media only while its drawing frame intersects the viewport.
use super::*;
use std::ops::Range;
use std::{cell::RefCell, io::Cursor, rc::Rc};
use titora_core::{WordAlignment, WordDocument, WordPictureKey, WordPictureSource};
use unicode_linebreak::linebreaks;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PictureView {
    Preview,
    Editor,
    Input,
}

struct Drawing {
    source: WordPictureSource,
    #[cfg(feature = "native-checks")]
    paragraph: usize,
    occurrence: usize,
    label: SharedString,
    size: Size<Pixels>,
}

pub(super) fn drawing_size(width: f64, height: f64) -> Size<Pixels> {
    size(px((width * 4. / 3.) as f32), px((height * 4. / 3.) as f32))
}

impl Drawing {
    fn new(doc: &WordDocument, paragraph: usize, occurrence: usize) -> Option<Self> {
        let (label, width, height) = doc.paragraphs()[paragraph].inline_picture(occurrence)?;
        Some(Self {
            source: doc.inline_picture_source(paragraph, occurrence).ok()?,
            #[cfg(feature = "native-checks")]
            paragraph,
            occurrence,
            label: if label.is_empty() {
                crate::tr("图片").into()
            } else {
                label.replace(['\n', '\r'], " ").into()
            },
            size: drawing_size(width, height),
        })
    }
}

type MediaMap = HashMap<(WordPictureKey, u32), WeakEntity<Bitmap>>;

#[derive(Clone, Default)]
pub(super) struct Pictures(Rc<RefCell<MediaMap>>);

struct Decoders {
    send: async_channel::Sender<()>,
    receive: async_channel::Receiver<()>,
}
impl Global for Decoders {}
impl Default for Decoders {
    fn default() -> Self {
        let (send, receive) = async_channel::bounded(2);
        Self { send, receive }
    }
}

enum Bitmap {
    Loading(Task<()>),
    Ready(Arc<RenderImage>),
    Failed,
}

fn decode(source: WordPictureSource, edge: u32) -> io::Result<Arc<RenderImage>> {
    let bytes = source.read(64 << 20)?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Err(io::Error::other(crate::tr("无法预览此图片格式")));
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let image = reader.decode().map_err(io::Error::other)?;
    let image = if image.width().max(image.height()) > edge {
        image.thumbnail(edge, edge)
    } else {
        image
    };
    let mut buffer = image.into_rgba8();
    for pixel in buffer.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

impl Pictures {
    #[cfg(any(windows, target_os = "macos"))]
    #[cfg(feature = "native-checks")]
    pub(super) fn live_bitmaps(&self) -> usize {
        self.0
            .borrow()
            .values()
            .filter(|weak| weak.upgrade().is_some())
            .count()
    }

    fn bitmap(
        &self,
        source: WordPictureSource,
        edge: u32,
        w: &Window,
        c: &mut App,
    ) -> Entity<Bitmap> {
        let key = (source.key(), edge);
        let mut entries = self.0.borrow_mut();
        if let Some(entity) = entries.get(&key).and_then(|weak| weak.upgrade()) {
            return entity;
        }
        entries.retain(|_, weak| weak.upgrade().is_some());
        let entity = c.new(|cx: &mut Context<Bitmap>| {
            cx.on_release_in(w, |state, w, c| {
                if let Bitmap::Ready(image) = state {
                    c.drop_image(image.clone(), Some(w));
                }
            })
            .detach();
            let pool = cx.default_global::<Decoders>();
            let (queue, release) = (pool.send.clone(), pool.receive.clone());
            let decode = cx.background_executor().spawn(async move {
                queue.send(()).await.map_err(io::Error::other)?;
                let result = decode(source, edge);
                let _ = release.try_recv();
                result
            });
            let task = cx.spawn_in(w, async move |view, cx| {
                let result = decode.await;
                let _ = view.update_in(cx, |state, w, _| {
                    *state = result.map_or(Bitmap::Failed, Bitmap::Ready);
                    w.refresh();
                });
            });
            Bitmap::Loading(task)
        });
        entries.insert(key, entity.downgrade());
        entity
    }

    fn paint(
        &self,
        drawing: &Drawing,
        _view: PictureView,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        c: &mut App,
    ) {
        if bounds.size.width <= px(0.)
            || bounds.size.height <= px(0.)
            || !w.content_mask().bounds.intersects(&bounds)
        {
            return;
        }
        let edge = (f32::from(bounds.size.width.max(bounds.size.height) * w.scale_factor()).ceil()
            as u32)
            .clamp(64, 2048)
            .next_power_of_two();
        let bitmap = self.bitmap(drawing.source.clone(), edge, w, c);
        let _lease = w.use_keyed_state(("visible-word-media", bitmap.entity_id()), c, |_, _| {
            bitmap.clone()
        });
        match bitmap.read(c) {
            Bitmap::Ready(image) => {
                if let Err(err) = w.paint_image(bounds, Default::default(), image.clone(), 0, false)
                {
                    eprintln!("Word 图片绘制失败：{err}");
                } else {
                    #[cfg(any(windows, target_os = "macos"))]
                    #[cfg(feature = "native-checks")]
                    super::word_preview_check::painted(
                        c,
                        _view,
                        drawing.paragraph,
                        drawing.occurrence,
                        bounds,
                        image,
                    );
                }
            }
            Bitmap::Failed => {
                let style = w.text_style();
                let line = w.text_system().shape_line(
                    drawing.label.clone(),
                    px(12.),
                    &[style.to_run(drawing.label.len())],
                    None,
                );
                w.with_content_mask(Some(ContentMask { bounds }), |w| {
                    let _ = line.paint(bounds.origin, px(16.), w, c);
                });
            }
            Bitmap::Loading(_task) => {}
        }
    }

    pub(super) fn input(
        &self,
        doc: &WordDocument,
        i: usize,
        editor: &Entity<InputState>,
        c: &mut App,
    ) {
        let drawings: Vec<_> = (0..doc.paragraphs()[i].inline_picture_count())
            .map(|n| Drawing::new(doc, i, n))
            .collect();
        let cache = self.clone();
        editor.update(c, |field, _| {
            field.set_object_painter(move |n, slot, w, c| {
                let Some(Some(d)) = drawings.get(n) else {
                    return;
                };
                let scale = (slot.size.width / d.size.width)
                    .min(slot.size.height / d.size.height)
                    .min(1.);
                let drawn = size(d.size.width * scale, d.size.height * scale);
                let bounds = Bounds::new(
                    slot.center() - point(drawn.width / 2., drawn.height / 2.),
                    drawn,
                );
                cache.paint(d, PictureView::Input, bounds, w, c);
            })
        });
    }

    fn frame(&self, drawing: Drawing, view: PictureView) -> AnyElement {
        let cache = self.clone();
        let mut frame = div()
            .id(("word-inline-picture", drawing.occurrence))
            .relative()
            .flex_shrink_0()
            .w(drawing.size.width)
            .max_w_full()
            .overflow_hidden();
        frame.style().aspect_ratio = Some(drawing.size.width / drawing.size.height);
        frame
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), w, c| cache.paint(&drawing, view, bounds, w, c),
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }

    pub(super) fn paragraph(
        &self,
        doc: &WordDocument,
        i: usize,
        text: &str,
        alignment: WordAlignment,
        size: Pixels,
        view: PictureView,
        highlight: Option<(Range<usize>, HighlightStyle)>,
    ) -> Option<Div> {
        let offsets = doc.paragraphs()[i].inline_picture_offsets(text);
        if offsets.is_empty() {
            return None;
        }
        let line = || {
            let row = div()
                .flex()
                .flex_wrap()
                .items_end()
                .min_h(size * 1.5)
                .w_full();
            match alignment {
                WordAlignment::Center => row.justify_center(),
                WordAlignment::Right => row.justify_end(),
                WordAlignment::Justify => row.justify_between(),
                WordAlignment::Left => row,
            }
        };
        let mut block = div().w_full();
        let mut row = line();
        let mut last = 0;
        for (n, end) in offsets.iter().copied().chain([text.len()]).enumerate() {
            let mut position = last;
            for (j, part) in text[last..end].split('\n').enumerate() {
                if j != 0 {
                    let expand = doc.justify_soft_breaks()
                        && doc.paragraphs()[i]
                            .page_breaks()
                            .binary_search(&position)
                            .is_err();
                    if alignment == WordAlignment::Justify && !expand {
                        row = row.child(div().flex_1());
                    }
                    block = block.child(row);
                    position += 1;
                    row = line();
                }
                let mut start = 0;
                for (stop, _) in linebreaks(part) {
                    if stop > start {
                        row = row.child(div().max_w_full().flex_shrink_0().child(display_text(
                            &part[start..stop],
                            position + start,
                            highlight.as_ref(),
                        )));
                    }
                    start = stop;
                }
                position += part.len();
            }
            if n < offsets.len() {
                row = row.child(self.frame(Drawing::new(doc, i, n)?, view));
                last = end + '\u{fffc}'.len_utf8();
            }
        }
        // A flexible final child takes the spare space on the last visual line only.
        if alignment == WordAlignment::Justify {
            row = row.child(div().flex_1());
        }
        Some(block.child(row))
    }
}

pub(super) fn display_text(
    text: &str,
    offset: usize,
    highlight: Option<&(Range<usize>, HighlightStyle)>,
) -> StyledText {
    let display = text.replace('\u{fffc}', crate::tr("〔图片〕"));
    StyledText::new(display).with_highlights(display_highlight(text, offset, highlight))
}

pub(super) fn display_highlight(
    text: &str,
    offset: usize,
    highlight: Option<&(Range<usize>, HighlightStyle)>,
) -> Option<(Range<usize>, HighlightStyle)> {
    let (range, style) = highlight?;
    let start = range.start.saturating_sub(offset);
    let end = range.end.saturating_sub(offset).min(text.len());
    let matched = text.get(start..end).filter(|s| !s.is_empty())?;
    let start = text[..start]
        .replace('\u{fffc}', crate::tr("〔图片〕"))
        .len();
    Some((
        start..start + matched.replace('\u{fffc}', crate::tr("〔图片〕")).len(),
        *style,
    ))
}

#[cfg(test)]
mod tests {
    use super::{HighlightStyle, display_highlight};

    #[test]
    fn search_after_an_image_clips_to_each_visible_text_fragment() {
        let full = "📦\u{fffc}核验完毕";
        let start = full.find('核').unwrap();
        let end = full.find('毕').unwrap();
        let hit = (start..end, HighlightStyle::default());
        let range = |text, offset| display_highlight(text, offset, Some(&hit)).map(|(r, _)| r);
        assert_eq!(range("核验", start), Some(0..6));
        assert_eq!(range("完毕", start + 6), Some(0..3));
        assert_eq!(range("📦", 0), None);
        assert_eq!(
            range(full, 0),
            Some("📦〔图片〕".len().."📦〔图片〕核验完".len())
        );
    }
}

//! Geometry for embedded objects in a single logical paragraph, including soft wraps.
use gpui::{LineFragment, Pixels, ShapedLine, SharedString, Size};
use smallvec::SmallVec;
use std::{rc::Rc, sync::Arc};

const OBJECT: char = '\u{fffc}';

#[derive(Clone, Default)]
pub(in crate::input) struct InlineObjects(Rc<[Size<Pixels>]>);

impl InlineObjects {
    pub(in crate::input) fn set_sizes(&mut self, sizes: Vec<Size<Pixels>>) {
        self.0 = sizes.into();
    }

    pub(in crate::input) fn accepts(&self, text: &str) -> bool {
        !self.enabled() || text.matches(OBJECT).count() == self.0.len()
    }

    pub(in crate::input) fn enabled(&self) -> bool {
        !self.0.is_empty()
    }

    // A full-width space has the same UTF-8 and UTF-16 lengths as the object.
    pub(in crate::input) fn display(&self, text: String) -> SharedString {
        if self.enabled() && text.contains(OBJECT) {
            text.replace(OBJECT, "\u{3000}").into()
        } else {
            text.into()
        }
    }

    fn width(&self, n: usize, em: Pixels) -> Pixels {
        self.0.get(n).map_or(em, |drawing| {
            let scale = (em * 1.2 / drawing.height)
                .min(em * 6. / drawing.width)
                .min(1.);
            drawing.width * scale
        })
    }

    pub(super) fn fragments<'a>(
        &self,
        text: &'a str,
        em: Pixels,
    ) -> SmallVec<[LineFragment<'a>; 1]> {
        let mut result = SmallVec::new();
        let mut start = 0;
        if self.enabled() {
            for (n, (offset, _)) in text.match_indices(OBJECT).enumerate() {
                if offset > start {
                    result.push(LineFragment::text(&text[start..offset]));
                }
                result.push(LineFragment::element(self.width(n, em), OBJECT.len_utf8()));
                start = offset + OBJECT.len_utf8();
            }
        }
        if start < text.len() || result.is_empty() {
            result.push(LineFragment::text(&text[start..]));
        }
        result
    }

    // Keep source offsets, shaped text clusters, decorations and native cursor geometry together.
    pub(in crate::input) fn fit(&self, line: &mut ShapedLine, source: &str, ordinal: &mut usize) {
        if !self.enabled() || !source.contains(OBJECT) {
            return;
        }
        let mut markers = source.match_indices(OBJECT).peekable();
        if !line
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .map(|g| g.index)
            .is_sorted()
        {
            *ordinal += markers.count();
            return;
        }
        let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs).peekable();
        let mut runs = line.runs.clone();
        let mut shift = gpui::px(0.);
        for glyph in runs.iter_mut().flat_map(|r| &mut r.glyphs) {
            let original_x = glyph.position.x;
            glyph.position.x += shift;
            glyphs.next();
            if markers
                .next_if(|(offset, _)| *offset == glyph.index)
                .is_some()
            {
                let next_x = glyphs.peek().map_or(line.width, |g| g.position.x);
                shift += self.width(*ordinal, line.font_size) - (next_x - original_x);
                *ordinal += 1;
            }
        }
        *ordinal += markers.count();
        **line = Arc::new(gpui::LineLayout {
            font_size: line.font_size,
            width: line.width + shift,
            ascent: line.ascent,
            descent: line.descent,
            len: line.len(),
            runs,
        });
    }
}

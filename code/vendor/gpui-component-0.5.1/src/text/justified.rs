//! Paragraph justification for the document reader and editable wrapped lines.
use gpui::*;
use std::{ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

fn ideograph(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff |
        0x20000..=0x323af | 0x3041..=0x3096 | 0x30a1..=0x30fa | 0xac00..=0xd7a3)
}

/// Keep the original shaped clusters and decorations. The input handler uses the
/// updated glyph positions for selection, mouse hit testing and IME ranges.
pub(crate) fn justify_line(line: &mut ShapedLine, width: Pixels) {
    let text = line.text.trim_end_matches(' ');
    let extra = width - line.x_for_index(text.len());
    if text.is_empty() || extra <= px(0.) {
        return;
    }
    let mut spaces = Vec::new();
    let mut between = Vec::new();
    let mut prev = None;
    let mut has_text = false;
    for (i, cluster) in text.grapheme_indices(true) {
        let c = cluster.chars().next().unwrap();
        if prev == Some(' ') && c != ' ' && has_text {
            spaces.push(i);
        }
        if prev.is_some_and(ideograph) && ideograph(c) {
            between.push(i);
        }
        has_text |= c != ' ';
        prev = Some(c);
    }
    let gaps = if spaces.is_empty() { &between } else { &spaces };
    if gaps.is_empty() {
        return;
    }
    // Keep visual-order runs intact for bidi scripts outside this LTR renderer.
    if !line
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| g.index))
        .is_sorted()
    {
        return;
    }
    let mut runs = line.runs.clone();
    let mut n = 0;
    for glyph in runs.iter_mut().flat_map(|r| &mut r.glyphs) {
        while n < gaps.len() && gaps[n] <= glyph.index {
            n += 1;
        }
        glyph.position.x += extra * (n as f32 / gaps.len() as f32);
    }
    **line = Arc::new(LineLayout {
        font_size: line.font_size,
        width: line.width + extra,
        ascent: line.ascent,
        descent: line.descent,
        len: line.len(),
        runs,
    });
}

/// Uses GPUI's measured wrap boundaries and retains the document search highlight.
pub struct JustifiedText {
    text: SharedString,
    inner: StyledText,
    highlight: Option<(Range<usize>, HighlightStyle)>,
    expand_breaks: Vec<usize>,
}

impl JustifiedText {
    pub fn new(
        text: SharedString,
        highlight: Option<(Range<usize>, HighlightStyle)>,
        expand_breaks: Vec<usize>,
    ) -> Self {
        Self {
            inner: StyledText::new(text.clone()).with_highlights(highlight.clone()),
            text,
            highlight,
            expand_breaks,
        }
    }

    fn runs(&self, range: Range<usize>, style: &TextStyle) -> Vec<TextRun> {
        if let Some((r, h)) = &self.highlight {
            let start = r.start.max(range.start);
            let end = r.end.min(range.end);
            if start < end {
                let mut runs = Vec::new();
                if start > range.start {
                    runs.push(style.to_run(start - range.start));
                }
                runs.push(style.clone().highlight(*h).to_run(end - start));
                if end < range.end {
                    runs.push(style.to_run(range.end - end));
                }
                return runs;
            }
        }
        vec![style.to_run(range.len())]
    }
}

impl IntoElement for JustifiedText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for JustifiedText {
    type RequestLayoutState = ();
    type PrepaintState = Vec<ShapedLine>;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        w: &mut Window,
        c: &mut App,
    ) -> (LayoutId, ()) {
        self.inner.request_layout(id, inspector, w, c)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        w: &mut Window,
        c: &mut App,
    ) -> Vec<ShapedLine> {
        self.inner.prepaint(id, inspector, bounds, state, w, c);
        let layout = self.inner.layout();
        let mut start = 0;
        let mut lines = Vec::new();
        let style = w.text_style();
        let font_size = style.font_size.to_pixels(w.rem_size());
        for (index, part) in self.text.split('\n').enumerate() {
            let Some(whole) = layout.line_layout_for_index(start) else {
                return Vec::new();
            };
            if whole.wrap_boundaries.is_empty() && part.len() == self.text.len() {
                return Vec::new();
            }
            let mut from = 0;
            let breaks = whole
                .wrap_boundaries
                .iter()
                .map(|b| whole.runs()[b.run_ix].glyphs[b.glyph_ix].index);
            for to in breaks.chain(std::iter::once(part.len())) {
                let Some(segment) = part.get(from..to) else {
                    return Vec::new();
                };
                let runs = self.runs(start + from..start + to, &style);
                let mut line =
                    w.text_system()
                        .shape_line(segment.to_owned().into(), font_size, &runs, None);
                if to < part.len() || self.expand_breaks.binary_search(&index).is_ok() {
                    justify_line(&mut line, bounds.size.width);
                }
                lines.push(line);
                from = to;
            }
            start += part.len() + 1;
        }
        lines
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        lines: &mut Vec<ShapedLine>,
        w: &mut Window,
        c: &mut App,
    ) {
        if lines.is_empty() {
            self.inner
                .paint(id, inspector, bounds, state, &mut (), w, c);
            return;
        }
        let height = self.inner.layout().line_height();
        let mut origin = bounds.origin;
        for line in lines {
            let _ = line.paint_background(origin, height, w, c);
            let _ = line.paint(origin, height, w, c);
            origin.y += height;
        }
    }
}

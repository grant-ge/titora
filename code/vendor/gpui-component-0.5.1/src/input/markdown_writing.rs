//! Shape the displayed Markdown while keeping every input-handler index in source bytes.
use super::{InputState, RopeExt};
use crate::ActiveTheme;
use docone_markdown_layout::{Face, InlineLayout};
use gpui::{
    App, AsyncApp, Context, FontStyle, FontWeight, LineLayout, Pixels, ShapedLine,
    StrikethroughStyle, Task, TextRun, Window, px,
};
use ropey::{Rope, extra::esoterica::ropes_are_instances};
use std::{ops::Range, sync::Arc, time::Duration};

pub(super) struct WritingState {
    snapshot: Rope,
    parsed: Option<InlineLayout>,
    _task: Option<Task<()>>,
}

impl InputState {
    pub(super) fn prepare_writing(&mut self, cx: &mut Context<Self>) {
        if !self.markdown_writing
            || self.is_composing()
            || self
                .writing_state
                .as_ref()
                .is_some_and(|s| ropes_are_instances(&s.snapshot, &self.text))
        {
            return;
        }
        let snapshot = self.text.clone();
        // Update small documents before painting the keystroke. Coalesce larger parses off the UI thread.
        if snapshot.len() <= 4096 {
            let parsed = InlineLayout::parse(&snapshot.to_string()).ok();
            self.writing_state = Some(WritingState {
                snapshot,
                parsed,
                _task: None,
            });
            return;
        }
        let source = snapshot.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(45));
        let executor = cx.background_executor().clone();
        let task = cx.spawn(async move |input, c: &mut AsyncApp| {
            timer.await;
            let (source, parsed) = executor
                .spawn(async move {
                    let parsed = InlineLayout::parse(&source.to_string()).ok();
                    (source, parsed)
                })
                .await;
            let _ = input.update(c, |input, c| {
                if let Some(state) = &mut input.writing_state
                    && ropes_are_instances(&source, &state.snapshot)
                {
                    state.parsed = parsed;
                    c.notify();
                }
            });
        });
        self.writing_state = Some(WritingState {
            snapshot,
            parsed: None,
            _task: Some(task),
        });
    }

    fn inline_layout(&self) -> Option<&InlineLayout> {
        let state = self.writing_state.as_ref()?;
        (self.markdown_writing
            && !self.is_composing()
            && ropes_are_instances(&state.snapshot, &self.text))
        .then_some(())?;
        state.parsed.as_ref()
    }

    pub(super) fn projected_line(
        &self,
        raw: &str,
        start: usize,
        base: &TextRun,
        window: &Window,
        cx: &App,
    ) -> Option<ProjectedLine> {
        let layout = self.inline_layout()?;
        let selected = self
            .focus_handle
            .is_focused(window)
            .then(|| self.source_selection());
        let mut spans = layout.pieces(start..start + raw.len(), selected).peekable();
        spans.peek()?;
        let mut result = ProjectedLine::default();
        let mut cursor = 0;
        for piece in spans {
            let from = piece.bytes.start - start;
            let to = piece.bytes.end - start;
            result.push(raw, cursor..from, base.clone(), false);
            let mut run = base.clone();
            let Face {
                bold,
                italic,
                code,
                strike,
                link,
            } = piece.face;
            if piece.delimiter {
                run.color = cx.theme().muted_foreground;
            } else {
                if link {
                    run.color = cx.theme().link;
                    run.underline = Some(gpui::UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    });
                }
                if bold {
                    run.font.weight = FontWeight::BOLD;
                }
                if italic {
                    run.font.style = FontStyle::Italic;
                }
                if code {
                    run.font.family = if cfg!(target_os = "macos") {
                        "Menlo"
                    } else {
                        "Consolas"
                    }
                    .into();
                    run.background_color = Some(cx.theme().secondary);
                }
                if strike {
                    run.strikethrough = Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(base.color),
                    });
                }
            }
            result.push(raw, from..to, run, piece.hidden);
            cursor = to;
        }
        result.push(raw, cursor..raw.len(), base.clone(), false);
        Some(result)
    }

    pub(super) fn wrap_writing_rows(
        &mut self,
        rows: Range<usize>,
        width: Pixels,
        font_size: Pixels,
        base: &TextRun,
        w: &Window,
        cx: &App,
    ) {
        if !self.soft_wrap || width <= px(0.) {
            return;
        }
        for row in rows {
            let start = self.text.line_start_offset(row);
            let end = self.text.line_end_offset(row);
            if self
                .inline_layout()
                .is_none_or(|layout| layout.pieces(start..end, None).next().is_none())
            {
                self.text_wrapper.restore_wraps(row);
                continue;
            }
            let raw = self.text.slice_line(row).to_string();
            let Some(line) = self.projected_line(&raw, start, base, w, cx) else {
                continue;
            };
            if let Some(wraps) = line.wraps(raw.len(), font_size, width, w) {
                self.text_wrapper.replace_wraps(row, wraps);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ProjectedLine {
    visible: String,
    raw_runs: Vec<TextRun>,
    visible_runs: Vec<TextRun>,
    // (display start, source start) for each uninterrupted visible piece.
    mapping: Vec<(usize, usize)>,
    folded: bool,
}

impl ProjectedLine {
    fn push(&mut self, raw: &str, bytes: Range<usize>, mut run: TextRun, hidden: bool) {
        if bytes.is_empty() {
            return;
        }
        run.len = bytes.len();
        self.raw_runs.push(run.clone());
        if hidden {
            self.folded = true;
            return;
        }
        self.mapping.push((self.visible.len(), bytes.start));
        self.visible.push_str(&raw[bytes]);
        self.visible_runs.push(run);
    }

    fn source_byte(&self, offset: usize) -> usize {
        let index = self
            .mapping
            .partition_point(|(start, _)| *start <= offset)
            .saturating_sub(1);
        let (display, source) = self.mapping[index];
        source + offset - display
    }

    fn wraps(
        &self,
        raw_len: usize,
        size: Pixels,
        width: Pixels,
        w: &Window,
    ) -> Option<Vec<Range<usize>>> {
        let shaped = w
            .text_system()
            .shape_text(
                self.visible.clone().into(),
                size,
                &self.visible_runs,
                Some(width),
                None,
            )
            .ok()?;
        let line = shaped.first()?;
        let mut ranges = Vec::new();
        let mut start = 0;
        for boundary in &line.wrap_boundaries {
            let offset = line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index;
            let end = self.source_byte(offset);
            if start < end && end < raw_len {
                ranges.push(start..end);
                start = end;
            }
        }
        ranges.push(start..raw_len);
        Some(ranges)
    }

    pub(super) fn shape(self, raw: &str, size: Pixels, w: &Window) -> ShapedLine {
        let mut original =
            w.text_system()
                .shape_line(raw.to_owned().into(), size, &self.raw_runs, None);
        if !self.folded {
            return original;
        }
        let visible =
            w.text_system()
                .shape_line(self.visible.clone().into(), size, &self.visible_runs, None);
        let mut runs = visible.runs.clone();
        for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
            glyph.index = self.source_byte(glyph.index);
        }
        // Source decorations, mouse hit tests, copy, selection and IME all use original offsets.
        *original = Arc::new(LineLayout {
            font_size: size,
            width: visible.width,
            ascent: visible.ascent,
            descent: visible.descent,
            runs,
            len: raw.len(),
        });
        original
    }
}

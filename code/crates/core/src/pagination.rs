//! Physical coordinates in PDF points, measured from the top left of each sheet.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) mod markdown;
mod table_notes;
use crate::word_image::InlineImage;
use crate::word_story::{self, Area, Variant};
use crate::word_style::{Alignment, Font, LineRule, ParagraphFormat};
use crate::{WordDocument, office::invalid};
use std::collections::BTreeMap;
use std::{collections::VecDeque, io, ops::Range};

pub(crate) const FONT: f64 = 11.;
const PAD: f64 = 4.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct PageSetup {
    pub width: f64,
    pub height: f64,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    header: f64,
    footer: f64,
}
impl Default for PageSetup {
    fn default() -> Self {
        Self {
            width: 612.,
            height: 792.,
            top: 72.,
            bottom: 72.,
            header: 36.,
            footer: 36.,
            left: 72.,
            right: 72.,
        }
    }
}
impl PageSetup {
    pub(crate) fn property(
        &mut self,
        tag: &[u8],
        value: &impl Fn(&[u8]) -> io::Result<Option<String>>,
    ) -> io::Result<()> {
        let points = |key: &[u8], dest: &mut f64| -> io::Result<()> {
            if let Some(v) = value(key)? {
                let twips: u32 = v
                    .parse()
                    .map_err(|_| invalid(crate::i18n::tr("无法排印此页边距或纸张单位")))?;
                *dest = f64::from(twips) / 20.;
            }
            Ok(())
        };
        match tag {
            b"pgSz" => {
                points(b"w", &mut self.width)?;
                points(b"h", &mut self.height)?;
            }
            b"pgMar" => {
                points(b"header", &mut self.header)?;
                points(b"footer", &mut self.footer)?;
                points(b"top", &mut self.top)?;
                points(b"bottom", &mut self.bottom)?;
                points(b"left", &mut self.left)?;
                points(b"right", &mut self.right)?;
                if value(b"gutter")?.is_some_and(|v| v != "0") {
                    return Err(invalid(crate::i18n::tr("暂不支持装订边")));
                }
            }
            b"type" if value(b"val")?.is_some_and(|v| v != "nextPage") => {
                return Err(invalid(crate::i18n::tr("暂不支持这种分节方式")));
            }
            b"cols" if value(b"num")?.is_some_and(|v| v != "1") => {
                return Err(invalid(crate::i18n::tr("暂不支持多栏排印")));
            }
            _ => {}
        }
        Ok(())
    }
    fn usable(self) -> f64 {
        self.width - self.left - self.right
    }
}

#[derive(Default)]
pub(crate) struct PrintSection {
    pub stories: crate::word_story::SectionStories,
    pub end: usize,
    pub setup: PageSetup,
}
#[derive(Clone, Copy)]
pub(crate) struct Span<'a> {
    pub text: &'a str,
    pub link: Option<&'a str>,
    pub image: Option<&'a InlineImage>,
    pub font: Font,
}
#[derive(Clone)]
pub(crate) struct Shaped<T> {
    pub source_bytes: usize,
    pub paint: T,
    pub width: f64,
    pub height: f64,
    pub ascent: f64,
}
#[derive(Clone, Copy)]
pub(crate) struct TextClip {
    pub top: f64,
    pub height: f64,
    pub horizontal: Option<(f64, f64)>,
}
pub(crate) enum Mark<T> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    Fill {
        x: f64,
        top: f64,
        width: f64,
        height: f64,
        rgb: u32,
    },
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    Destination { name: String, x: f64, top: f64 },
    Text {
        x: f64,
        baseline: f64,
        clip: Option<TextClip>,
        paint: T,
    },
    Cell {
        x: f64,
        top: f64,
        width: f64,
        height: f64,
    },
}
pub(crate) struct Page<T> {
    pub setup: PageSetup,
    pub marks: Vec<Mark<T>>,
}

#[derive(Clone)]
struct Line<T> {
    source_end: usize,
    notes: Vec<Shaped<T>>,
    shaped: Shaped<T>,
    dx: f64,
    clip: bool,
    above: f64,
    below: f64,
    keep_height: f64,
}
impl<T> Line<T> {
    fn height(&self) -> f64 {
        self.above + self.shaped.height + self.below
    }
    fn place(self, x: f64, y: f64) -> Mark<T> {
        Mark::Text {
            x: x + self.dx,
            baseline: y + self.above + self.shaped.ascent,
            paint: self.shaped.paint,
            clip: self.clip.then_some(TextClip {
                top: y + self.above,
                height: self.shaped.height,
                horizontal: None,
            }),
        }
    }
}

struct BodyPart<T> {
    lines: Vec<Line<T>>,
    gap: f64,
    height: f64,
    keep_lines: bool,
}

impl<T> BodyPart<T> {
    fn new(lines: Vec<Line<T>>, gap: f64, keep_lines: bool) -> Self {
        let mut height: f64 = lines.iter().map(Line::height).sum();
        if lines.iter().any(|line| !line.notes.is_empty()) {
            height += NOTE_GAP
                + lines
                    .iter()
                    .flat_map(|line| &line.notes)
                    .map(|n| n.height)
                    .sum::<f64>();
        }
        Self {
            lines,
            gap,
            height,
            keep_lines,
        }
    }

    fn place(self, flow: &mut Flow<T>) -> io::Result<()> {
        let mut gap = self.gap;
        if self.keep_lines && gap + self.height > flow.room() && flow.y > flow.setup.top {
            flow.next()?;
            gap = 0.;
        }
        for mut line in self.lines {
            let note_height = line.notes.iter().map(|n| n.height).sum::<f64>();
            let separator = if note_height > 0. && flow.notes.is_empty() {
                NOTE_GAP
            } else {
                0.
            };
            // A note longer than a page must start beside its reference on
            // the current page whenever at least its first line fits.
            let reserve =
                if note_height > 0. && line.height() + note_height + NOTE_GAP > flow.capacity() {
                    line.notes[0].height
                } else {
                    note_height
                };
            if gap + line.height() + reserve + separator > flow.room() {
                if flow.y > flow.setup.top || !flow.notes.is_empty() {
                    flow.next()?;
                }
                gap = 0.;
            }
            let first = line.notes.first().map_or(0., |n| {
                n.height + if flow.notes.is_empty() { NOTE_GAP } else { 0. }
            });
            if gap + line.height() + first > flow.room() {
                return Err(invalid(if first > 0. {
                    crate::i18n::tr("脚注首行与其引用行超过可排印区域")
                } else {
                    crate::i18n::tr("正文行超过可排印区域")
                }));
            }
            let top = flow.y + gap;
            flow.y = top + line.height();
            let notes = std::mem::take(&mut line.notes);
            flow.mark(line.place(flow.setup.left, top));
            flow.append_notes(notes)?;
            gap = 0.;
        }
        Ok(())
    }
}

// Delay painting a keepNext chain only while it can still fit on this page.
// Once it starts on a fresh page, the remaining paragraphs can flow immediately.
struct BodyChain<T> {
    pending: Vec<BodyPart<T>>,
    height: f64,
    started: bool,
}
impl<T> BodyChain<T> {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
            height: 0.,
            started: false,
        }
    }

    fn place_pending(&mut self, flow: &mut Flow<T>, next_height: f64) -> io::Result<()> {
        if !self.pending.is_empty()
            && self.height + next_height > flow.room()
            && flow.y > flow.setup.top
        {
            flow.next()?;
            self.pending[0].gap = 0.;
        }
        for part in self.pending.drain(..) {
            part.place(flow)?;
        }
        self.height = 0.;
        Ok(())
    }

    fn push(&mut self, flow: &mut Flow<T>, part: BodyPart<T>, link: bool) -> io::Result<()> {
        if self.pending.is_empty() && (self.started || !link || flow.y == flow.setup.top) {
            part.place(flow)?;
            self.started = link;
            return Ok(());
        }
        self.height += part.height + part.gap;
        self.pending.push(part);
        if !link || self.height > flow.room() {
            self.place_pending(flow, 0.)?;
            self.started = link;
        }
        Ok(())
    }

    fn finish(&mut self, flow: &mut Flow<T>, next_height: f64) -> io::Result<bool> {
        let linked = self.started || !self.pending.is_empty();
        self.place_pending(flow, next_height)?;
        self.started = false;
        Ok(linked)
    }
}

struct CellParagraph {
    lines: Range<usize>,
    keep_lines: bool,
    keep_next: bool,
}

fn mark_cell_groups<T>(column: &mut VecDeque<Line<T>>, paragraphs: &[CellParagraph]) {
    // Heights include the collapsed gap between adjacent paragraphs. Inside an
    // oversized chain keepLines still applies to each individual paragraph.
    let mut following = 0.;
    for (i, para) in paragraphs.iter().enumerate().rev() {
        let height: f64 = column.range(para.lines.clone()).map(Line::height).sum();
        let linked = para.keep_next && i + 1 < paragraphs.len();
        following = height + if linked { following } else { 0. };
        if !para.lines.is_empty() {
            let starts_chain = linked && (i == 0 || !paragraphs[i - 1].keep_next);
            column[para.lines.start].keep_height = if starts_chain {
                following
            } else if para.keep_lines {
                height
            } else {
                0.
            };
        }
    }
}

type Columns<T> = Vec<VecDeque<Line<T>>>;
fn row_height<T>(columns: &Columns<T>) -> f64 {
    columns
        .iter()
        .map(|col| col.iter().map(Line::height).sum::<f64>())
        .fold(0., f64::max)
        + 2. * PAD
}
fn first_row_line<T>(columns: &Columns<T>) -> f64 {
    columns
        .iter()
        .filter_map(|c| c.front())
        .map(Line::height)
        .fold(0., f64::max)
        + 2. * PAD
}
const NOTE_GAP: f64 = 9.;
struct Flow<'a, T> {
    notes: Vec<Shaped<T>>,
    note_height: f64,
    create: &'a mut dyn FnMut(usize, usize, usize) -> io::Result<Page<T>>,
    section: usize,
    in_section: usize,
    logical: usize,
    pages: Vec<Page<T>>,
    emit: Option<&'a mut dyn FnMut(Page<T>) -> io::Result<()>>,
    setup: PageSetup,
    y: f64,
}
impl<T> Flow<'_, T> {
    fn append_notes(&mut self, notes: Vec<Shaped<T>>) -> io::Result<()> {
        for note in notes {
            if note.height > self.room() - if self.notes.is_empty() { NOTE_GAP } else { 0. } {
                self.next()?;
            }
            if self.notes.is_empty() {
                self.note_height = NOTE_GAP;
            }
            if note.height > self.room() {
                return Err(invalid(crate::i18n::tr("脚注行超过续页的可排印区域")));
            }
            self.note_height += note.height;
            self.notes.push(note);
        }
        Ok(())
    }
    fn finish_notes(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        let page = self
            .pages
            .last_mut()
            .expect("footnotes belong to an existing page");
        let mut top = page.setup.height - page.setup.bottom - self.note_height;
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        page.marks.push(Mark::Fill {
            x: page.setup.left,
            top: top + 3.,
            width: page.setup.usable().min(108.),
            height: 0.5,
            rgb: 0x555555,
        });
        top += NOTE_GAP;
        for n in self.notes.drain(..) {
            page.marks.push(Mark::Text {
                x: page.setup.left,
                baseline: top + n.ascent,
                clip: None,
                paint: n.paint,
            });
            top += n.height;
        }
        self.note_height = 0.;
    }
    fn next(&mut self) -> io::Result<()> {
        self.finish_notes();
        if let Some(emit) = self.emit.as_mut()
            && let Some(page) = self.pages.pop()
        {
            emit(page)?;
        }
        let page = (self.create)(self.section, self.in_section, self.logical)?;
        self.setup = page.setup;
        self.y = self.setup.top;
        self.pages.push(page);
        self.in_section += 1;
        self.logical += 1;
        Ok(())
    }
    fn capacity(&self) -> f64 {
        self.setup.height - self.setup.bottom - self.setup.top
    }
    fn room(&self) -> f64 {
        self.setup.height - self.setup.bottom - self.y - self.note_height
    }
    fn mark(&mut self, mark: Mark<T>) {
        self.pages.last_mut().unwrap().marks.push(mark);
    }
    fn row(
        &mut self,
        mut columns: Vec<VecDeque<Line<T>>>,
        widths: &[f64],
        inset: f64,
        header_height: f64,
        repeat_header: &dyn Fn(&mut Self) -> io::Result<()>,
        linked_caption: bool,
    ) -> io::Result<()> {
        let tallest = row_height(&columns);
        if !linked_caption && tallest > self.room() && tallest + header_height <= self.capacity() {
            self.next()?;
            repeat_header(self)?;
        }
        while columns.iter().any(|c| !c.is_empty()) {
            let required = first_row_line(&columns);
            if required > self.capacity() {
                return Err(invalid(crate::i18n::tr("表格文字或间距超过单页高度")));
            }
            if required > self.room() {
                self.next()?;
                if required + header_height <= self.room() {
                    repeat_header(self)?;
                }
            }
            let first = required - 2. * PAD;
            let available = self.room() - 2. * PAD;
            if first > available + 1e-7 {
                return Err(invalid(crate::i18n::tr(
                    "页眉页脚压缩后的空间不足以排印表格行",
                )));
            }
            let mut max_height: f64 = 0.;
            let mut x = self.setup.left + inset;
            for (col, &width) in columns.iter_mut().zip(widths) {
                let mut used = 0.;
                while let Some(line) = col.front() {
                    if used + line.height() > available + 1e-7
                        || (used + line.keep_height > available + 1e-7
                            && (used > 0. || self.y > self.setup.top))
                    {
                        break;
                    }
                    let line = col.pop_front().unwrap();
                    let top = self.y + PAD + used;
                    used += line.height();
                    self.mark(line.place(x + PAD, top));
                }
                max_height = max_height.max(used);
                x += width;
            }
            if max_height == 0. {
                self.next()?;
                continue;
            }
            let height = max_height + 2. * PAD;
            x = self.setup.left + inset;
            for &width in widths {
                self.mark(Mark::Cell {
                    x,
                    top: self.y,
                    width,
                    height,
                });
                x += width;
            }
            self.y += height;
            if columns.iter().any(|c| !c.is_empty()) {
                self.next()?;
                if first_row_line(&columns) + header_height <= self.room() {
                    repeat_header(self)?;
                }
            }
        }
        Ok(())
    }
}

/// Passed to both native text shapers. A manual break can justify the final line
/// of this segment even though it does not terminate the Word paragraph.
#[derive(Clone, Copy)]
#[repr(i32)]
pub(crate) enum Justification {
    None,
    WrappedLines,
    AllLines,
}

pub(crate) struct Paragraph<'a> {
    pub(crate) list_label: Option<&'a str>,
    pub(crate) justify_soft_breaks: bool,
    pub(crate) text: &'a str,
    pub(crate) images: std::collections::BTreeMap<usize, &'a InlineImage>,
    pub(crate) runs: Vec<(Range<usize>, Font)>,
    pub(crate) base: Font,
    pub(crate) format: ParagraphFormat,
}
/// Fit drawings to a fresh page or cell before asking the native shaper to wrap.
fn shape_word_line<T>(
    spans: &[Span],
    width: f64,
    height: f64,
    format: ParagraphFormat,
    justify: Justification,
    shape: &impl Fn(&[Span], f64, Justification) -> io::Result<Vec<Shaped<T>>>,
) -> io::Result<Vec<Shaped<T>>> {
    if !spans.iter().any(|s| s.image.is_some()) {
        return shape(spans, width, justify);
    }
    let spacing = match (format.rule.unwrap_or_default(), format.line) {
        (LineRule::Auto, Some(raw)) if raw > 0 => f64::from(raw) / 240.,
        _ => 1.,
    };
    let limit = (height / spacing).floor();
    if limit < 1. {
        return Err(invalid(crate::i18n::tr("行内图片没有可排印空间")));
    }
    let fit = |limit: f64| {
        let pictures: Vec<_> = spans
            .iter()
            .map(|s| {
                s.image.and_then(|image| {
                    let scale = (width / image.width).min(limit / image.height).min(1.);
                    (scale < 1.).then(|| InlineImage {
                        id: image.id.clone(),
                        width: image.width * scale,
                        height: image.height * scale,
                    })
                })
            })
            .collect();
        let adjusted: Vec<_> = spans
            .iter()
            .zip(&pictures)
            .map(|(span, image)| Span {
                image: image.as_ref().or(span.image),
                ..*span
            })
            .collect();
        shape(&adjusted, width, justify)
    };
    let lines = fit(limit)?;
    let tallest = lines.iter().map(|l| l.height).fold(0., f64::max);
    if tallest <= limit || matches!(format.rule, Some(LineRule::Exact)) {
        return Ok(lines);
    }
    // Native lines also reserve descent and leading for adjacent text.
    let drawing_height = spans
        .iter()
        .filter_map(|s| s.image)
        .map(|i| i.height * (width / i.width).min(limit / i.height).min(1.))
        .fold(0., f64::max);
    let adjusted = (drawing_height - (tallest - limit)).floor();
    if adjusted < 1. {
        return Ok(lines);
    }
    fit(adjusted)
}

impl<'a> Paragraph<'a> {
    fn attach_notes<T>(
        &self,
        lines: &mut [Line<T>],
        range: Range<usize>,
        refs: &[crate::word::footnotes::Reference],
        notes: &crate::word::footnotes::Notes,
        page_width: f64,
        shape: &impl Fn(&[Span], f64, Justification) -> io::Result<Vec<Shaped<T>>>,
    ) -> io::Result<()> {
        for reference in refs.iter().filter(|r| range.contains(&r.offset)) {
            let line = lines.partition_point(|l| l.source_end <= reference.offset);
            let line = lines
                .get_mut(line)
                .ok_or_else(|| invalid(crate::i18n::tr("无法定位脚注所在行")))?;
            for paragraph in &notes[&reference.id] {
                let mut spans: Vec<_> = paragraph
                    .iter()
                    .map(|r| Span {
                        text: &r.text,
                        font: r.font,
                        image: None,
                        link: None,
                    })
                    .collect();
                if spans.iter().all(|s| s.text.is_empty()) {
                    spans = vec![Span {
                        text: " ",
                        font: self.base,
                        image: None,
                        link: None,
                    }];
                }
                line.notes
                    .extend(shape(&spans, page_width, Justification::None)?);
            }
        }
        Ok(())
    }
    fn lines<T>(
        &self,
        range: Range<usize>,
        width: f64,
        height: f64,
        shape: &impl Fn(&[Span], f64, Justification) -> io::Result<Vec<Shaped<T>>>,
    ) -> io::Result<Vec<Line<T>>> {
        let mut result = vec![];
        let mut start = range.start;
        let range_end = range.end;
        for piece in self.text[range].split('\n') {
            let end = start + piece.len();
            let mut spans = Vec::new();
            let first = self.runs.partition_point(|(r, _)| r.end <= start);
            for (r, font) in self.runs[first..].iter().take_while(|(r, _)| r.start < end) {
                let mut at = r.start.max(start);
                let stop = r.end.min(end);
                for (&pos, image) in self.images.range(at..stop) {
                    if at < pos {
                        spans.push(Span {
                            link: None,
                            text: &self.text[at..pos],
                            font: *font,
                            image: None,
                        });
                    }
                    spans.push(Span {
                        link: None,
                        text: "\u{fffc}",
                        font: *font,
                        image: Some(image),
                    });
                    at = pos + '\u{fffc}'.len_utf8();
                }
                if at < stop {
                    spans.push(Span {
                        link: None,
                        text: &self.text[at..stop],
                        font: *font,
                        image: None,
                    });
                }
            }
            if piece.is_empty() {
                spans = vec![Span {
                    link: None,
                    text: " ",
                    image: None,
                    font: self.base,
                }];
            }
            if start == 0
                && let Some(label) = self.list_label.filter(|s| !s.is_empty())
            {
                spans.splice(
                    0..0,
                    [
                        Span {
                            link: None,
                            text: label,
                            image: None,
                            font: self.base,
                        },
                        Span {
                            link: None,
                            text: " ",
                            image: None,
                            font: self.base,
                        },
                    ],
                );
            }
            let justify =
                if self.format.alignment != Some(Alignment::Justify) || piece.trim().is_empty() {
                    Justification::None
                } else if self.justify_soft_breaks && end < range_end {
                    Justification::AllLines
                } else {
                    Justification::WrappedLines
                };
            let prefix = if start == 0 {
                self.list_label
                    .filter(|label| !label.is_empty())
                    .map_or(0, |label| label.len() + 1)
            } else {
                0
            };
            let mut shaped_bytes = 0;
            for mut shaped in shape_word_line(&spans, width, height, self.format, justify, shape)? {
                let mut clip = false;
                if let Some(raw) = self.format.line {
                    if raw == 0 {
                        return Err(invalid(crate::i18n::tr("暂不支持零行距排印")));
                    }
                    let height = match self.format.rule.unwrap_or_default() {
                        LineRule::Auto => shaped.height * f64::from(raw) / 240.,
                        LineRule::AtLeast => shaped.height.max(f64::from(raw) / 20.),
                        LineRule::Exact => {
                            clip = true;
                            f64::from(raw) / 20.
                        }
                    };
                    shaped.ascent += (height - shaped.height) / 2.;
                    shaped.height = height;
                }
                let free = (width - shaped.width).max(0.);
                let dx = match self.format.alignment.unwrap_or_default() {
                    Alignment::Left | Alignment::Justify => 0.,
                    Alignment::Center => free / 2.,
                    Alignment::Right => free,
                };
                shaped_bytes += shaped.source_bytes;
                result.push(Line {
                    source_end: (start + shaped_bytes.saturating_sub(prefix)).min(end),
                    notes: Vec::new(),
                    shaped,
                    dx,
                    clip,
                    above: 0.,
                    below: 0.,
                    keep_height: 0.,
                });
            }
            start = end + 1;
        }
        Ok(result)
    }
}
impl WordDocument {
    pub(crate) fn paginate<T>(
        &self,
        check: &dyn Fn() -> io::Result<()>,
        measure: impl Fn(&[Span], f64, Justification) -> io::Result<Vec<Shaped<T>>>,
        shape: impl Fn(&[Span], f64, Justification) -> io::Result<Vec<Shaped<T>>>,
        mut emit: impl FnMut(Page<T>) -> io::Result<()>,
    ) -> io::Result<()> {
        if let Some(issue) = &self.print_issue {
            return Err(invalid(issue));
        }
        let notes = crate::word::footnotes::load(self, check)?;
        let mut refs = BTreeMap::new();
        let mut ids = BTreeMap::new();
        let mut sections = vec![];
        for section in &self.sections {
            for (&key, id) in &section.stories.refs {
                refs.insert(key, id.as_str());
            }
            sections.push(refs.clone());
        }
        for (section, refs) in self.sections.iter().zip(&sections) {
            for (&(area, variant), &id) in refs {
                if variant == Variant::First && !section.stories.first
                    || variant == Variant::Even && !self.even_odd
                {
                    continue;
                }
                if ids
                    .insert(id, area.kind())
                    .is_some_and(|old| old != area.kind())
                {
                    return Err(invalid(crate::i18n::tr("页眉和页脚引用同一关系")));
                }
            }
        }
        let stories = self.package.load_parts(&ids, check, |kind, bytes| {
            word_story::parse(kind, bytes).map_err(|err| {
                let area = if kind == "header" {
                    crate::i18n::tr("页眉")
                } else {
                    crate::i18n::tr("页脚")
                };
                invalid(format!("{area}：{err}"))
            })
        })?;
        let needs_totals = stories.values().any(|s| s.iter().any(|p| p.needs_totals()));
        let create =
            |index: usize, offset: usize, logical: usize, total: usize, section_total: usize| {
                let section = &self.sections[index];
                let variant = if offset == 0 && section.stories.first {
                    Variant::First
                } else if self.even_odd && logical.is_multiple_of(2) {
                    Variant::Even
                } else {
                    Variant::Default
                };
                let mut page = Page {
                    setup: section.setup,
                    marks: vec![],
                };
                for area in [Area::Header, Area::Footer] {
                    if let Some(id) = sections[index].get(&(area, variant)) {
                        let mut lines = vec![];
                        for para in stories[*id].iter() {
                            let p = para.resolve(&self.styles, logical, total, section_total)?;
                            let fmt = p.format;
                            let layout = Paragraph {
                                list_label: None,
                                text: &p.text,
                                images: Default::default(),
                                runs: p.runs,
                                base: p.font,
                                format: fmt,
                                justify_soft_breaks: self.justify_soft_breaks(),
                            };
                            let mut group = layout.lines(
                                0..p.text.len(),
                                page.setup.usable(),
                                page.setup.height,
                                &shape,
                            )?;
                            let before = fmt.before.unwrap_or_default();
                            if let Some(prev) = lines.last_mut() {
                                let prev: &mut Line<T> = prev;
                                prev.below = prev.below.max(before);
                            } else if let Some(first) = group.first_mut() {
                                first.above = before;
                            }
                            if let Some(last) = group.last_mut() {
                                last.below = fmt.after.unwrap_or_default();
                            }
                            lines.extend(group);
                        }
                        let h = lines.iter().map(Line::height).sum::<f64>();
                        let mut y = match area {
                            Area::Header => {
                                page.setup.top = page.setup.top.max(page.setup.header + h);
                                page.setup.header
                            }
                            Area::Footer => {
                                page.setup.bottom = page.setup.bottom.max(page.setup.footer + h);
                                page.setup.height - page.setup.footer - h
                            }
                        };
                        for line in lines {
                            let at = y;
                            y += line.height();
                            page.marks.push(line.place(page.setup.left, at));
                        }
                    }
                }
                if page.setup.height - page.setup.top - page.setup.bottom < FONT {
                    return Err(invalid(crate::i18n::tr("页眉页脚占满整页")));
                }
                Ok(page)
            };
        let mut counts = vec![1; sections.len()];
        if needs_totals {
            let mut seen = std::collections::BTreeSet::new();
            loop {
                // Only the top and bottom body limits can change when a story
                // field changes. Discard native lines and pictures after each page.
                let total = counts.iter().sum();
                let mut limits = Vec::new();
                let actual = self.paginate_body(
                    &notes,
                    &measure,
                    &mut |section, offset, logical| {
                        let page = create(section, offset, logical, total, counts[section])?;
                        limits.push((
                            (section, offset, logical),
                            (page.setup.top, page.setup.bottom),
                        ));
                        Ok(page)
                    },
                    &mut |_| check(),
                )?;
                if counts == actual {
                    break;
                }
                if !seen.insert(actual.clone()) || seen.len() > 16 {
                    return Err(invalid(crate::i18n::tr(
                        "总页数域反复改变分页，无法确定版式",
                    )));
                }
                counts = actual;
                let total = counts.iter().sum();
                let mut same_limits = true;
                for ((section, offset, logical), limits) in limits {
                    check()?;
                    let page = create(section, offset, logical, total, counts[section])?;
                    if (page.setup.top, page.setup.bottom) != limits {
                        same_limits = false;
                        break;
                    }
                }
                if same_limits {
                    break;
                }
            }
        }
        let total = counts.iter().sum();
        let actual = self.paginate_body(
            &notes,
            &shape,
            &mut |section, offset, logical| {
                create(section, offset, logical, total, counts[section])
            },
            &mut emit,
        )?;
        if needs_totals && actual != counts {
            return Err(invalid(crate::i18n::tr("最终排印与已核定的各节页数不符")));
        }
        Ok(())
    }
    fn paginate_body<T>(
        &self,
        notes: &crate::word::footnotes::Notes,
        shape: &impl Fn(&[Span], f64, Justification) -> io::Result<Vec<Shaped<T>>>,
        create: &mut dyn FnMut(usize, usize, usize) -> io::Result<Page<T>>,
        emit: &mut dyn FnMut(Page<T>) -> io::Result<()>,
    ) -> io::Result<Vec<usize>> {
        let mut flow = Flow {
            notes: Vec::new(),
            note_height: 0.,
            create,
            emit: Some(emit),
            section: 0,
            in_section: 0,
            logical: 1,
            pages: vec![],
            setup: PageSetup::default(),
            y: 0.,
        };
        let mut i = 0;
        let mut section_counts = Vec::new();
        for (index, section) in self.sections.iter().enumerate() {
            flow.section = index;
            flow.in_section = 0;
            if let Some(start) = section.stories.start {
                flow.logical = start;
            }
            let setup = section.setup;
            flow.setup = setup;
            if setup.usable() < FONT
                || flow.capacity() < FONT + 2. * PAD
                || setup.width > 14400.
                || setup.height > 14400.
            {
                return Err(invalid(crate::i18n::tr("纸张的可排印区域无效")));
            }
            flow.next()?;
            let mut trailing: f64 = 0.;
            let mut chain = BodyChain::new();
            while i < section.end {
                let p = &self.paragraphs()[i];
                if let Some(cell) = p.cell {
                    let end = i + self.paragraphs()[i..section.end]
                        .iter()
                        .take_while(|p| {
                            p.cell
                                .is_some_and(|c| c.table == cell.table && c.row == cell.row)
                        })
                        .count();
                    let ncols = self.paragraphs()[end - 1].cell.unwrap().column;
                    let widths = match self.grids.get(&cell.table) {
                        Some(grid) if grid.len() != ncols => {
                            return Err(invalid(crate::i18n::tr("表格列数与网格不符")));
                        }
                        Some(grid) if grid.iter().all(|w| *w > 0.) => {
                            let scale = (setup.usable() / grid.iter().sum::<f64>()).min(1.);
                            grid.iter().map(|w| scale * w).collect()
                        }
                        _ => vec![setup.usable() / ncols as f64; ncols],
                    };
                    if widths.iter().any(|w| *w < 2. * PAD + FONT) {
                        return Err(invalid(crate::i18n::tr("单元格宽度不足以容纳正文")));
                    }
                    let mut columns: Vec<VecDeque<Line<T>>> =
                        (0..ncols).map(|_| VecDeque::new()).collect();
                    let mut cell_groups: Vec<Vec<CellParagraph>> =
                        (0..ncols).map(|_| Vec::new()).collect();
                    for (j, p) in self.paragraphs()[i..end].iter().enumerate() {
                        let para = self.print_paragraph(i + j)?;
                        if !p.page_breaks.is_empty() || para.format.break_before == Some(true) {
                            return Err(invalid(crate::i18n::tr("暂不支持表格内的手动分页")));
                        }
                        let col = p.cell.unwrap().column - 1;
                        let mut lines = para.lines(
                            0..para.text.len(),
                            widths[col] - 2. * PAD,
                            flow.capacity()
                                - 2. * PAD
                                - para.format.before.unwrap_or_default()
                                - para.format.after.unwrap_or_default(),
                            &shape,
                        )?;
                        para.attach_notes(
                            &mut lines,
                            0..para.text.len(),
                            &p.footnotes,
                            notes,
                            setup.usable(),
                            shape,
                        )?;
                        let before = para.format.before.unwrap_or_default();
                        if let Some(prev) = columns[col].back_mut() {
                            prev.below = prev.below.max(before);
                        } else if let Some(first) = lines.first_mut() {
                            first.above = before;
                        }
                        if let Some(last) = lines.last_mut() {
                            last.below = para.format.after.unwrap_or_default();
                        }
                        let from = columns[col].len();
                        let to = from + lines.len();
                        cell_groups[col].push(CellParagraph {
                            lines: from..to,
                            keep_next: para.format.keep_next == Some(true),
                            keep_lines: para.format.keep_lines == Some(true),
                        });
                        columns[col].extend(lines);
                    }
                    for (col, paragraphs) in columns.iter_mut().zip(&cell_groups) {
                        mark_cell_groups(col, paragraphs);
                    }
                    let notes_height: f64 = columns
                        .iter()
                        .flatten()
                        .flat_map(|line| &line.notes)
                        .map(|n| n.height)
                        .sum();
                    let total = row_height(&columns)
                        + notes_height
                        + if notes_height > 0. { NOTE_GAP } else { 0. };
                    let linked = chain.finish(&mut flow, trailing + total)?;
                    flow.y += trailing;
                    trailing = 0.;
                    if notes_height > 0. {
                        flow.footnoted_row(columns, &widths, total, linked)?;
                    } else {
                        flow.row(columns, &widths, 0., 0., &|_| Ok(()), linked)?;
                    }
                    i = end;
                } else {
                    let para = self.print_paragraph(i)?;
                    if para.format.break_before == Some(true) {
                        chain.finish(&mut flow, 0.)?;
                        if flow.y > flow.setup.top {
                            flow.next()?;
                        }
                        trailing = 0.;
                    }
                    let mut gap = trailing.max(para.format.before.unwrap_or_default());
                    let mut start = 0;
                    for &end in p
                        .page_breaks
                        .iter()
                        .chain(std::iter::once(&para.text.len()))
                    {
                        let last = end == para.text.len();
                        let mut lines =
                            para.lines(start..end, setup.usable(), flow.capacity(), &shape)?;
                        para.attach_notes(
                            &mut lines,
                            start..end,
                            &p.footnotes,
                            notes,
                            setup.usable(),
                            shape,
                        )?;
                        let part = BodyPart::new(lines, gap, para.format.keep_lines == Some(true));
                        let link = last
                            && para.format.keep_next == Some(true)
                            && i + 1 < section.end
                            && self.effective_format(i + 1)?.paragraph.break_before != Some(true);
                        chain.push(&mut flow, part, link)?;
                        if !last {
                            flow.next()?;
                            start = end + 1;
                            gap = 0.;
                        }
                    }
                    trailing = para.format.after.unwrap_or(PAD);
                    i += 1;
                }
            }
            chain.finish(&mut flow, 0.)?;
            section_counts.push(flow.in_section);
        }
        flow.finish_notes();
        for page in flow.pages {
            emit(page)?;
        }
        Ok(section_counts)
    }
}

//! Pages contain complete shaped lines. Positions refer to the source paragraph so
//! changing the window width or font does not change the meaning of a bookmark.
use super::*;
use std::ops::Range;

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Layout {
    #[default]
    Auto,
    Single,
    Double,
    Scroll,
}

impl Layout {
    pub(super) fn columns(self, width: f32, size: u8) -> usize {
        let minimum = match self {
            Self::Auto => f32::from(size) * 17. + 64.,
            Self::Double => 120.,
            _ => return 1,
        };
        if width >= 2. * minimum + 60. { 2 } else { 1 }
    }
}

pub(super) fn spread_start(index: usize, columns: usize, cover: bool) -> usize {
    if columns == 1 || index == 0 {
        return index;
    }
    let offset = usize::from(cover);
    offset + (index - offset) / 2 * 2
}

// Repair soft wraps only. Keep explicit paragraph breaks, shaping clusters and
// source byte positions intact, including when a line moves to the next page.
fn forbidden_break(text: &str, at: usize) -> bool {
    text[at..].starts_with(|ch| "、。，．！？：；）》」』】〕］｝〉”’…％".contains(ch))
        || text[..at].ends_with(|ch| "（《「『【〔［｛〈“‘".contains(ch))
}

// Positions are shaped glyph starts plus one sentinel at the full line width.
// Reflow following lines too, since backing up a break consumes space on the next.
fn corrected_wraps(text: &str, positions: &[(usize, f32)], width: f32) -> Vec<usize> {
    let allowed: Vec<_> = unicode_linebreak::linebreaks(text)
        .map(|(at, _)| at)
        .filter(|&at| !forbidden_break(text, at))
        .collect();
    let mut ends = Vec::new();
    let mut start = 0;
    while start + 1 < positions.len() {
        let limit = positions[start].1 + width;
        let last = positions
            .partition_point(|&(_, x)| x <= limit)
            .saturating_sub(1)
            .max(start + 1);
        if last + 1 == positions.len() {
            break;
        }
        let end = (start + 1..=last)
            .rev()
            .find(|&k| allowed.binary_search(&positions[k].0).is_ok())
            .or_else(|| {
                (start + 1..=last)
                    .rev()
                    .find(|&k| !forbidden_break(text, positions[k].0))
            })
            .unwrap_or(last);
        ends.push(positions[end].0);
        start = end;
    }
    ends
}

#[derive(Clone)]
pub(super) enum Content {
    Text(Range<usize>),
    Picture,
    Link(usize),
    Empty,
}

#[derive(Clone)]
pub(super) struct Line {
    pub row: usize,
    pub offset: usize,
    pub content: Content,
    pub height: f32,
    pub before: f32,
}

#[derive(PartialEq)]
pub(super) struct Metrics {
    pub width: u32,
    pub height: u32,
    pub size: u8,
    pub leading: u8,
    pub font: gpui::Font,
}

// Resume only at completed shaping chunks. Starting mid-line changes line
// breaks for CJK, ligatures and mixed-direction text.
struct Checkpoint {
    page: usize,
    row: usize,
    byte: usize,
    partial: Vec<Line>,
    used: f32,
}

pub(super) struct Pagination {
    pub busy: bool,
    trimmed: usize,
    checkpoints: Vec<Checkpoint>,
    pub metrics: Metrics,
    pub section: Range<usize>,
    pub pages: Vec<Vec<Line>>,
    next_row: usize,
    next_byte: usize,
    used: f32,
}

impl Pagination {
    pub(super) fn new(metrics: Metrics, section: Range<usize>) -> Self {
        Self {
            busy: false,
            trimmed: 0,
            checkpoints: Vec::new(),
            metrics,
            next_row: section.start,
            next_byte: 0,
            section,
            pages: vec![vec![]],
            used: 0.,
        }
    }

    pub(super) fn page_at(&self, row: usize, offset: usize) -> usize {
        self.pages
            .partition_point(|page| {
                page.first()
                    .is_some_and(|l| (l.row, l.offset) <= (row, offset))
            })
            .saturating_sub(1)
    }

    fn remember(&mut self) {
        let page = self.pages.len() - 1;
        if page >= self.checkpoints.last().map_or(0, |p| p.page) + 32 {
            self.checkpoints.push(Checkpoint {
                page,
                row: self.next_row,
                byte: self.next_byte,
                used: self.used,
                partial: self.pages[page].clone(),
            });
        }
    }

    fn trim_before(&mut self, first: usize) {
        // Retain the first line as a navigation anchor and discard old line runs.
        let until = first.saturating_sub(32);
        while self.trimmed < until {
            let page = &mut self.pages[self.trimmed];
            page.truncate(1);
            page.shrink_to_fit();
            self.trimmed += 1;
        }
    }

    fn rewind_if_needed(&mut self, first: usize) {
        if first >= self.trimmed {
            return;
        }
        self.checkpoints.retain(|p| p.page <= first);
        if let Some(p) = self.checkpoints.last() {
            self.pages.truncate(p.page);
            self.pages.push(p.partial.clone());
            self.trimmed = p.page;
            self.next_row = p.row;
            self.next_byte = p.byte;
            self.used = p.used;
        } else {
            self.pages = vec![vec![]];
            self.trimmed = 0;
            self.next_row = self.section.start;
            self.next_byte = 0;
            self.used = 0.;
        }
    }

    // Shape only enough of this chapter to finish the visible spread and find
    // the next page. Already visited pages can be turned back to immediately.
    pub(super) fn prepare(
        &mut self,
        book: &Book,
        row: usize,
        offset: usize,
        columns: usize,
        w: &Window,
    ) {
        let first = spread_start(self.page_at(row, offset), columns, false);
        self.rewind_if_needed(first);
        self.busy = false;
        let started = std::time::Instant::now();
        let mut chunks = 0;
        while self.next_row < self.section.end {
            self.remember();
            if self.next_row > row || (self.next_row == row && self.next_byte > offset) {
                let first = spread_start(self.page_at(row, offset), columns, false);
                if self.pages.len() > first + columns {
                    break;
                }
            }
            if chunks > 0
                && (chunks >= 128 || started.elapsed() >= std::time::Duration::from_millis(4))
            {
                self.busy = true;
                break;
            }
            chunks += 1;
            let i = self.next_row;
            let from = self.next_byte;
            let p = &book.rows[i];
            let size = f32::from(self.metrics.size);
            let height = size * f32::from(self.metrics.leading) / 100.;
            let max_height = self.metrics.height as f32;
            let mut before = if from == 0 { size * 0.45 } else { 0. };
            if from == 0
                && p.heading
                && !self.pages.last().unwrap().is_empty()
                && self.used + before + height * 2. > max_height
            {
                self.new_page();
            }
            if from == 0 && p.image.is_some() {
                self.add(
                    i,
                    0,
                    Content::Picture,
                    (height * 7.).min(max_height),
                    before,
                );
                before = 0.;
            }
            let base = usize::from(p.image.is_some());
            if !p.text.is_empty() {
                // Keep a pathological paragraph from monopolizing a frame. Prefer a
                // word boundary and retain original UTF-8 offsets across chunks.
                let mut end = p.text.floor_char_boundary((from + 8192).min(p.text.len()));
                if end < p.text.len() {
                    let tail = p.text.ceil_char_boundary(end.saturating_sub(512).max(from));
                    if let Some((at, ch)) = p.text[tail..end]
                        .char_indices()
                        .rev()
                        .find(|(_, ch)| ch.is_whitespace())
                    {
                        end = tail + at + ch.len_utf8();
                    }
                    if forbidden_break(&p.text, end)
                        && let Some(at) = p.text[tail..end]
                            .char_indices()
                            .rev()
                            .map(|(at, _)| tail + at)
                            .find(|&at| at > from && !forbidden_break(&p.text, at))
                    {
                        end = at;
                    }
                }
                let chunk = &p.text[from..end];
                let mut run = w.text_style().to_run(chunk.len());
                run.font = self.metrics.font.clone();
                if p.heading {
                    run.font.weight = FontWeight::SEMIBOLD;
                }
                let font_size = if p.heading { size + 5. } else { size };
                let wrapped = w.text_system().shape_text(
                    chunk.to_owned().into(),
                    px(font_size),
                    &[run],
                    Some(px(self.metrics.width as f32)),
                    None,
                );
                let mut ends = Vec::new();
                if let Ok(lines) = wrapped {
                    let mut start = 0;
                    for line in lines {
                        let wraps = line
                            .wrap_boundaries()
                            .iter()
                            .map(|b| line.runs()[b.run_ix].glyphs[b.glyph_ix].index);
                        let text = line.text.as_ref();
                        if wraps.clone().any(|at| forbidden_break(text, at)) {
                            let mut positions: Vec<_> = line
                                .runs()
                                .iter()
                                .flat_map(|r| &r.glyphs)
                                .map(|g| (g.index, f32::from(g.position.x)))
                                .collect();
                            positions.dedup_by_key(|g| g.0);
                            positions.push((line.len(), line.unwrapped_layout.width.into()));
                            // Visual-order RTL runs cannot be measured by subtracting x.
                            if positions
                                .windows(2)
                                .all(|p| p[0].0 < p[1].0 && p[0].1 <= p[1].1)
                            {
                                let repaired =
                                    corrected_wraps(text, &positions, self.metrics.width as f32);
                                ends.extend(repaired.into_iter().map(|at| start + at));
                            } else {
                                ends.extend(wraps.map(|at| start + at));
                            }
                        } else {
                            ends.extend(wraps.map(|at| start + at));
                        }
                        start += line.len();
                        ends.push(start);
                        start += 1;
                    }
                }
                // Source paragraphs normally contain no hard newlines. Preserve
                // every source byte even if a backend cannot shape a paragraph.
                ends.push(chunk.len());
                let mut start = 0;
                for end in ends {
                    if end > start && end <= chunk.len() && chunk.is_char_boundary(end) {
                        self.add(
                            i,
                            base + from + start,
                            Content::Text(from + start..from + end),
                            height,
                            before,
                        );
                        before = 0.;
                        start = end;
                    }
                }
                if end < p.text.len() {
                    self.next_byte = end;
                    continue;
                }
            }
            self.next_byte = 0;
            self.next_row += 1;
            for (j, (_, target)) in p.links.iter().enumerate() {
                if book.anchors.contains_key(target) {
                    self.add(
                        i,
                        base + p.text.len() + j + 1,
                        Content::Link(j),
                        height,
                        before,
                    );
                    before = 0.;
                }
            }
            if p.image.is_none() && p.text.is_empty() && p.links.is_empty() {
                self.add(i, 0, Content::Empty, height, before);
            }
        }
        self.trim_before(spread_start(self.page_at(row, offset), columns, false));
    }

    fn new_page(&mut self) {
        self.pages.push(vec![]);
        self.used = 0.;
    }

    fn add(&mut self, row: usize, offset: usize, content: Content, height: f32, mut before: f32) {
        if self.used > 0. && self.used + before + height > self.metrics.height as f32 {
            self.new_page();
        }
        if self.used == 0. {
            before = 0.;
        }
        self.pages.last_mut().unwrap().push(Line {
            row,
            offset,
            content,
            height,
            before,
        });
        self.used += before + height;
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, Layout, Metrics, Pagination, spread_start};

    #[test]
    fn punctuation_reflows_without_overflow_or_byte_loss() {
        let text = "记录水位、风向和迁徙鸟群。（清晨）“观测”记录。";
        let positions: Vec<_> = text
            .char_indices()
            .map(|(at, _)| at)
            .chain([text.len()])
            .enumerate()
            .map(|(i, at)| (at, i as f32))
            .collect();
        for width in 1..=12 {
            let mut start = 0;
            let mut restored = String::new();
            for end in super::corrected_wraps(text, &positions, width as f32)
                .into_iter()
                .chain([text.len()])
            {
                assert!(start < end && text[start..end].chars().count() <= width);
                if width >= 4 {
                    assert!(!super::forbidden_break(text, end));
                }
                restored.push_str(&text[start..end]);
                start = end;
            }
            assert_eq!(restored, text);
        }
    }

    #[test]
    fn page_offsets_cover_a_long_multibyte_paragraph_in_both_directions() {
        let mut pages = Pagination::new(
            Metrics {
                width: 500,
                height: 75,
                size: 18,
                leading: 150,
                font: gpui::font("serif"),
            },
            0..1,
        );
        let text = "河岸上。".repeat(10);
        for (i, _) in text.match_indices("河岸上。") {
            pages.add(0, i, Content::Text(i..i + "河岸上。".len()), 25., 0.);
        }
        assert_eq!(
            pages.pages.iter().map(Vec::len).collect::<Vec<_>>(),
            [3, 3, 3, 1]
        );
        let mut restored = String::new();
        for (i, lines) in pages.pages.iter().enumerate() {
            for line in lines {
                let Content::Text(range) = &line.content else {
                    unreachable!()
                };
                assert_eq!(pages.page_at(0, line.offset), i);
                restored.push_str(&text[range.clone()]);
            }
        }
        assert_eq!(restored, text);
        assert_eq!(
            spread_start(pages.page_at(0, 6 * "河岸上。".len()), 2, false),
            2
        );
        assert_eq!(
            spread_start(pages.page_at(0, 2 * "河岸上。".len()), 2, false),
            0
        );
    }

    #[test]
    fn revisiting_a_pruned_page_resumes_at_prior_chunk() {
        let mut p = Pagination::new(
            Metrics {
                width: 600,
                height: 60,
                size: 18,
                leading: 150,
                font: gpui::font("serif"),
            },
            0..300,
        );
        for row in 0..260 {
            p.add(row, 0, Content::Text(0..8), 30., 0.);
            p.next_row = row + 1;
            p.remember();
        }
        p.trim_before(125);
        assert_eq!(p.pages[48].len(), 1);
        assert_eq!(p.page_at(97, 0), 48);
        p.rewind_if_needed(48);
        assert_eq!((p.next_row, p.pages.len(), p.used), (65, 33, 30.));
        for row in p.next_row..100 {
            p.add(row, 0, Content::Text(0..8), 30., 0.);
        }
        assert_eq!(p.pages[48][1].row, 97);
        p.rewind_if_needed(0);
        assert_eq!(p.next_row, 0);
        assert!(p.checkpoints.is_empty());
    }

    #[test]
    fn cover_pairing_and_auto_width_use_the_content_pane() {
        assert_eq!(
            (0..6).map(|i| spread_start(i, 2, true)).collect::<Vec<_>>(),
            [0, 1, 1, 3, 3, 5]
        );
        assert_eq!(
            (0..6)
                .map(|i| spread_start(i, 2, false))
                .collect::<Vec<_>>(),
            [0, 0, 2, 2, 4, 4]
        );
        assert_eq!(Layout::Auto.columns(900., 19), 2);
        assert_eq!(Layout::Auto.columns(650., 19), 1);
        assert_eq!(Layout::Auto.columns(900., 28), 1);
    }
}

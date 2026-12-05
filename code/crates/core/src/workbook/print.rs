//! Cell-table printing from the selected sheet and its local print names.
mod settings;

use super::cell_style::Paint;
use super::{CellRange, CellValue, Workbook, formula, invalid};
use crate::{
    pagination::{Mark, Page, PageSetup, Shaped, Span, TextClip},
    word_style::Alignment,
};
use settings::{Area, Regions, Setup};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    ops::{Range, RangeInclusive},
};

/// Temporary output settings. Workbook defaults remain the default for all export callers.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetPrintOptions {
    pub area: SheetPrintArea,
    pub orientation: SheetOrientation,
    pub scaling: SheetScaling,
    /// Wrap text to its own column for this output only.
    pub wrap_text: bool,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPrintArea {
    #[default]
    Workbook,
    UsedCells,
    Selection(CellRange),
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetOrientation {
    #[default]
    Workbook,
    Portrait,
    Landscape,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetScaling {
    #[default]
    Workbook,
    ActualSize,
    FitWidth,
}

/// The source scope of a rendered worksheet, before any PDF page-range selection.
#[derive(Debug)]
pub struct SheetPrintScope {
    pub description: String,
    pub needs_review: bool,
    /// All affected addresses, with contiguous cells in a column grouped into ranges.
    pub clipped_ranges: Vec<String>,
}

/// All option changes print the same saved package and unsaved cell values.
pub struct SheetPrintRevision {
    workbook: Workbook,
    sheet: usize,
}
impl Workbook {
    pub fn sheet_print_revision(&self, sheet: usize) -> std::sync::Arc<SheetPrintRevision> {
        std::sync::Arc::new(SheetPrintRevision {
            workbook: self.export_snapshot(),
            sheet,
        })
    }
}

impl SheetPrintRevision {
    pub fn job(self: &std::sync::Arc<Self>, options: SheetPrintOptions) -> crate::PrintJob {
        let revision = self.clone();
        std::sync::Arc::new(move |path, pages, cancelled| {
            revision
                .write(options, path, pages, cancelled)
                .map(|(pages, _)| pages)
        })
    }
    pub fn write(
        &self,
        options: SheetPrintOptions,
        path: &std::path::Path,
        pages: Option<RangeInclusive<usize>>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<(usize, SheetPrintScope)> {
        self.workbook
            .export_snapshot()
            .export_sheet_pages(self.sheet, path, options, pages, cancelled)
    }
}

struct PrintCell {
    runs: Vec<(String, crate::word_style::Font)>,
    paint: Paint,
    numeric: bool,
}
pub(crate) struct PrintSheet {
    visibility: super::SheetVisibility,
    pub(crate) scope: SheetPrintScope,
    setup: Setup,
    regions: Regions,
    cells: BTreeMap<(usize, usize), PrintCell>,
}

impl Workbook {
    pub(crate) fn print_sheet(
        &mut self,
        index: usize,
        options: SheetPrintOptions,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<PrintSheet> {
        let info = self
            .sheets
            .get(index)
            .ok_or_else(|| invalid(crate::i18n::tr("工作表不存在")))?;
        let name = info.name.clone();
        let mut regions = match options.area {
            SheetPrintArea::Selection(range) => {
                let (top, left) = range.top_left();
                let (bottom, right) = range.bottom_right();
                Regions {
                    areas: vec![Area {
                        rows: top..=bottom,
                        cols: left..=right,
                    }],
                    ..Default::default()
                }
            }
            scope => Regions::read(
                &self.main_xml,
                &name,
                index,
                scope == SheetPrintArea::Workbook,
            )?,
        };
        let source = self.package.read_xml_checked(&info.part, check)?;
        let setup = Setup::read(&self.apply_view(index, source)?, options, check)?;
        let palette = self.cell_styles.clone();
        let styles = palette.as_ref().as_ref().map_err(invalid)?;
        self.load_checked(index, Some(check))?;
        let sheet = &self.current.as_ref().unwrap().1;
        let edits = self.edits.get(&index);
        let visibility = sheet.visibility.clone();
        let visible_at =
            |r, c| setup.row_height(r, &visibility) > 0. && setup.column_width(c, &visibility) > 0.;
        let auto_extent = regions.areas.is_empty();
        if auto_extent {
            let mut min = (usize::MAX, usize::MAX);
            let mut max = (0, 0);
            for (addr, cell) in &sheet.cells {
                check()?;
                let occupied = edits
                    .and_then(|e| e.get(addr))
                    .map_or(!matches!(cell.value, CellValue::Blank), |edit| {
                        !matches!(edit, super::Edit::Blank { .. })
                    });
                if occupied {
                    let (c, r) = formula::coordinates(addr);
                    if !visible_at(r, c) {
                        continue;
                    }
                    min = (min.0.min(r), min.1.min(c));
                    max = (max.0.max(r), max.1.max(c));
                }
            }
            if max.0 == 0 {
                return Err(invalid(crate::i18n::tr("工作表没有可排印的单元格")));
            }
            regions.areas.push(Area {
                rows: min.0..=max.0,
                cols: min.1..=max.1,
            });
        }
        let mut hidden = 0usize;
        let mut outside = 0usize;
        let mut keys = Vec::new();
        for (address, cell) in &sheet.cells {
            check()?;
            let (col, row) = formula::coordinates(address);
            let in_scope = regions.includes(row, col);
            let visible = visible_at(row, col);
            if in_scope && visible {
                keys.push((address.clone(), row, col));
            } else if super::csv::populated(&cell.value, edits.and_then(|e| e.get(address))) {
                if !visible && (auto_extent || in_scope) {
                    hidden += 1;
                } else {
                    outside += 1;
                }
            }
        }
        let scope_label = match options.area {
            SheetPrintArea::Selection(_) => crate::i18n::tr("选区"),
            _ if auto_extent => crate::i18n::tr("可见数据区域"),
            _ => crate::i18n::tr("文件打印区域"),
        };
        let ranges = regions
            .areas
            .iter()
            .map(|area| {
                let first = super::sparse::ref_at(*area.cols.start(), *area.rows.start());
                let last = super::sparse::ref_at(*area.cols.end(), *area.rows.end());
                if first == last {
                    first
                } else {
                    format!("{first}:{last}")
                }
            })
            .collect::<Vec<_>>()
            .join("、");
        let mut description = crate::ui_format!(
            "工作表「{name}」 · {scope_label} {ranges}。",
            "Sheet “{name}” · {scope_label} {ranges}."
        );
        if let Some(rows) = &regions.titles_r {
            description.push_str(&crate::ui_format!(
                "文件设置重复标题行 {}–{}。",
                " Repeated header rows: {}–{}.",
                rows.start(),
                rows.end()
            ));
        }
        if let Some(cols) = &regions.titles_c {
            description.push_str(&crate::ui_format!(
                "文件设置重复标题列 {}–{}。",
                " Repeated header columns: {}–{}.",
                super::sparse::column_letters(*cols.start()),
                super::sparse::column_letters(*cols.end())
            ));
        }
        if hidden > 0 {
            description.push_str(&crate::ui_format!(
                "隐藏行列中有 {hidden} 个有值单元格未排印。",
                " {hidden} nonempty cells in hidden rows or columns are excluded."
            ));
        }
        if outside > 0 {
            description.push_str(&crate::ui_format!(
                "范围外另有 {outside} 个有值单元格未排印。",
                " {outside} nonempty cells outside the range are excluded."
            ));
        }
        if sheet.visibility.filter_criteria {
            description.push_str(crate::i18n::tr("按当前筛选结果排印。"));
        }
        let others = self.sheets.len() - 1;
        if others > 0 {
            description.push_str(&crate::ui_format!(
                "其余 {others} 张工作表未导出。",
                " {others} other sheets are excluded."
            ));
        }
        let scope = SheetPrintScope {
            description,
            clipped_ranges: Vec::new(),
            needs_review: hidden > 0 || outside > 0 || others > 0,
        };
        let mut cells = BTreeMap::new();
        for (addr, row, col) in keys {
            check()?;
            let style = self.current.as_ref().unwrap().1.styles.at(&addr);
            let displayed = self.display_cell_checked(index, &addr, check)?;
            if let Some(reason) = displayed.notice {
                return Err(invalid(crate::ui_format!(
                    "{name}!{addr}：{reason}，无法排印",
                    "Cannot print {name}!{addr}: {reason}"
                )));
            }
            let text = displayed.text;
            let numeric = displayed.numeric;
            let mut paint = styles.paint(style)?;
            paint.wrap |= options.wrap_text;
            let source = &self.current.as_ref().unwrap().1.cells[&addr];
            let occupied = super::csv::populated(
                &source.value,
                self.edits.get(&index).and_then(|edits| edits.get(&addr)),
            );
            if occupied || !text.is_empty() || paint.fill.is_some() {
                let layout = source
                    .shared
                    .map(|id| &self.strings[id].layout)
                    .unwrap_or(&source.inline);
                let rich = match &source.value {
                    CellValue::Text(original) => {
                        layout.print_runs(original, &text, paint.font, &styles.palette)
                    }
                    _ => None,
                };
                let runs = rich.unwrap_or_else(|| {
                    if text.is_empty() {
                        vec![]
                    } else {
                        vec![(text, paint.font)]
                    }
                });
                cells.insert(
                    (row, col),
                    PrintCell {
                        runs,
                        numeric,
                        paint,
                    },
                );
            }
        }
        Ok(PrintSheet {
            scope,
            visibility,
            setup,
            regions,
            cells,
        })
    }
}

#[derive(Clone, Copy)]
struct Track {
    id: usize,
    size: f64,
}
struct Axis {
    title: Vec<Track>,
    data: Vec<Track>,
}
impl Axis {
    fn new(
        range: &RangeInclusive<usize>,
        title: Option<&RangeInclusive<usize>>,
        mut size: impl FnMut(usize) -> f64,
    ) -> Self {
        let tracks = |r: RangeInclusive<usize>, size: &mut dyn FnMut(usize) -> f64| {
            r.filter_map(|id| {
                let size = size(id);
                (size > 0.).then_some(Track { id, size })
            })
            .collect::<Vec<_>>()
        };
        let headings = title
            .filter(|r| r.start() <= range.end())
            .map(|r| tracks(r.clone(), &mut size))
            .unwrap_or_default();
        let mut data = tracks(range.clone(), &mut size);
        data.retain(|track| !title.is_some_and(|t| t.contains(&track.id)));
        Self {
            title: headings,
            data,
        }
    }
    fn bands(&self, capacity: f64, breaks: Option<&BTreeSet<usize>>) -> Option<Vec<Range<usize>>> {
        let room = capacity - self.title.iter().map(|t| t.size).sum::<f64>() + 1e-6;
        if room < 0. {
            return None;
        }
        let mut result = vec![];
        let mut start = 0;
        let mut sum = 0.;
        for (i, t) in self.data.iter().enumerate() {
            if t.size > room {
                return None;
            }
            if i > start
                && (sum + t.size > room
                    || breaks.is_some_and(|b| b.range(self.data[i - 1].id..t.id).next().is_some()))
            {
                result.push(start..i);
                start = i;
                sum = 0.;
            }
            sum += t.size;
        }
        result.push(start..self.data.len());
        Some(result)
    }
    fn tracks(&self, band: Range<usize>) -> Vec<Track> {
        let mut tracks: Vec<_> = self.title.iter().chain(&self.data[band]).copied().collect();
        tracks.sort_unstable_by_key(|t| t.id);
        tracks
    }
}

// Stop at the first occupied track, or once the glyphs fit.
fn spill_width(
    indices: impl Iterator<Item = usize>,
    columns: &[Track],
    needed: f64,
    blank: impl Fn(usize) -> bool,
) -> f64 {
    let mut width = 0.;
    for i in indices {
        if width >= needed || !blank(columns[i].id) {
            break;
        }
        width += columns[i].size;
    }
    width
}

impl PrintCell {
    fn shape<T>(
        &self,
        width: f64,
        shape: &mut impl FnMut(&[Span], f64) -> io::Result<Vec<Shaped<T>>>,
    ) -> io::Result<Vec<Shaped<T>>> {
        if self.runs.is_empty() {
            return Ok(vec![]);
        }
        let spans: Vec<_> = self
            .runs
            .iter()
            .map(|(text, font)| Span {
                text,
                font: *font,
                link: None,
                image: None,
            })
            .collect();
        shape(
            &spans,
            if self.paint.wrap || self.numeric {
                width - 4.
            } else {
                f64::INFINITY
            },
        )
    }
}
impl PrintSheet {
    pub(crate) fn paginate<T>(
        &mut self,
        range: Option<&RangeInclusive<usize>>,
        check: &dyn Fn() -> io::Result<()>,
        mut shape: impl FnMut(&[Span], f64) -> io::Result<Vec<Shaped<T>>>,
        emit: &mut dyn FnMut(&Page<T>, f64),
    ) -> io::Result<()> {
        let mut page_number = 0;
        let mut clipped = BTreeSet::new();
        let s = &self.setup;
        let [left, right, top, bottom] = s.margins;
        let (pw, ph) = s.paper;
        for area in &self.regions.areas {
            let cols = Axis::new(&area.cols, self.regions.titles_c.as_ref(), |i| {
                s.column_width(i, &self.visibility)
            });
            let widths: BTreeMap<_, _> = cols
                .title
                .iter()
                .chain(&cols.data)
                .map(|t| (t.id, t.size))
                .collect();
            let mut heights = BTreeMap::<usize, f64>::new();
            // Paginate from scalar measurements. Native glyph runs are owned only
            // by the current cell during measurement and the current page during drawing.
            let mut overflow_widths = BTreeMap::new();
            let mut merged = BTreeMap::new();
            let includes_row = |r: &usize| {
                area.rows.contains(r)
                    || self
                        .regions
                        .titles_r
                        .as_ref()
                        .is_some_and(|t| t.contains(r))
            };
            for m in &s.merges {
                if (area.rows.end() < m.rows.start() || area.rows.start() > m.rows.end())
                    && !self
                        .regions
                        .titles_r
                        .as_ref()
                        .is_some_and(|r| r.start() <= m.rows.end() && r.end() >= m.rows.start())
                {
                    continue;
                }
                if widths.range(m.cols.clone()).next().is_none() {
                    continue;
                }
                if m.rows.start() != m.rows.end()
                    || !widths.contains_key(m.cols.start())
                    || !widths.contains_key(m.cols.end())
                {
                    return Err(invalid(crate::i18n::tr(
                        "暂不支持跨行或被打印范围截断的合并单元格",
                    )));
                }
                merged.insert((*m.rows.start(), *m.cols.start()), *m.cols.end());
            }
            for (&(row, col), cell) in &self.cells {
                if !includes_row(&row) || !widths.contains_key(&col) {
                    continue;
                }
                let end = merged.get(&(row, col)).copied().unwrap_or(col);
                let width = widths.range(col..=end).map(|(_, v)| *v).sum::<f64>();
                if width <= 4. {
                    return Err(invalid(crate::i18n::tr("单元格列宽不足")));
                }
                let lines = cell.shape(width, &mut shape)?;
                if cell.numeric && lines.len() != 1 {
                    return Err(invalid(crate::ui_format!(
                        "第 {row} 行第 {col} 列金额过宽，请增加列宽",
                        "Amount in row {row}, column {col} does not fit. Increase the column width."
                    )));
                }
                let h = lines.iter().map(|l| l.height).sum::<f64>() + 2.;
                let height = heights.entry(row).or_default();
                *height = h.max(*height);
                if range.is_some() && !cell.numeric && !cell.paint.wrap {
                    let widest = lines.iter().map(|line| line.width).fold(0., f64::max);
                    if widest > width - 4. {
                        overflow_widths.insert((row, col), widest);
                    }
                }
            }
            let rows = Axis::new(&area.rows, self.regions.titles_r.as_ref(), |i| {
                let h = s.row_height(i, &self.visibility);
                if h > 0. {
                    h.max(heights.get(&i).copied().unwrap_or_default())
                } else {
                    0.
                }
            });
            if (rows.title.is_empty() && rows.data.is_empty())
                || (cols.title.is_empty() && cols.data.is_empty())
            {
                return Err(invalid(crate::i18n::tr("打印区域没有可见行或列")));
            }
            let (cw, ch) = (pw - left - right, ph - top - bottom);
            let mut scale = s.scale;
            if let Some((wide, high)) = s.fit {
                let fits = |z: f64| {
                    cols.bands(cw / z, None)
                        .is_some_and(|b| wide == 0 || b.len() <= wide)
                        && rows
                            .bands(ch / z, None)
                            .is_some_and(|b| high == 0 || b.len() <= high)
                };
                scale = 1.;
                if !fits(scale) {
                    let (mut lo, mut hi) = (0.1, 1.);
                    if !fits(lo) {
                        return Err(invalid(crate::i18n::tr("10% 缩放仍无法容纳指定打印区域")));
                    }
                    for _ in 0..24 {
                        let mid = (lo + hi) / 2.;
                        if fits(mid) { lo = mid } else { hi = mid }
                    }
                    scale = lo;
                }
            }
            let xb = cols
                .bands(cw / scale, s.fit.is_none().then_some(&s.col_breaks))
                .ok_or_else(|| invalid(crate::i18n::tr("单列或重复标题超过可打印宽度")))?;
            let yb = rows
                .bands(ch / scale, s.fit.is_none().then_some(&s.row_breaks))
                .ok_or_else(|| invalid(crate::i18n::tr("单行或重复标题超过可打印高度")))?;
            for page in 0..xb.len() * yb.len() {
                check()?;
                let (x, y) = if s.across {
                    (page % xb.len(), page / xb.len())
                } else {
                    (page / yb.len(), page % yb.len())
                };
                page_number += 1;
                let draw = range.is_none_or(|range| range.contains(&page_number));
                let mut setup = PageSetup::default();
                setup.width = pw;
                setup.height = ph;
                let mut page = Page {
                    setup,
                    marks: vec![],
                };
                if !draw && merged.is_empty() && overflow_widths.is_empty() {
                    // The PDF writer still counts this page for range validation.
                    emit(&page, scale);
                    continue;
                }
                let columns = cols.tracks(xb[x].clone());
                // Hidden columns take no paper width. Visible columns skipped by a
                // page break or a disjoint repeat range must still interrupt spill.
                let joined: Vec<_> = columns
                    .windows(2)
                    .map(|p| {
                        (p[0].id + 1..p[1].id).all(|id| s.column_width(id, &self.visibility) == 0.)
                    })
                    .collect();
                let rows = rows.tracks(yb[y].clone());
                let mut x0 = left / scale;
                let mut y = top / scale;
                if s.center_x {
                    x0 += (cw / scale - columns.iter().map(|t| t.size).sum::<f64>()) / 2.;
                }
                if s.center_y {
                    y += (ch / scale - rows.iter().map(|t| t.size).sum::<f64>()) / 2.;
                }
                for r in rows {
                    check()?;
                    let blank = |id| {
                        !self.cells.contains_key(&(r.id, id))
                            && merged
                                .range((r.id, 0)..=(r.id, id))
                                .next_back()
                                .is_none_or(|(_, last)| *last < id)
                    };
                    let mut text_marks = Vec::new();
                    let mut x = x0;
                    let mut i = 0;
                    while i < columns.len() {
                        let c = columns[i];
                        let end = merged.get(&(r.id, c.id)).copied().unwrap_or(c.id);
                        let mut width = c.size;
                        while columns[i].id < end {
                            i += 1;
                            if i == columns.len() || columns[i].id > end || !joined[i - 1] {
                                return Err(invalid(crate::i18n::tr("合并单元格跨越分页边界")));
                            }
                            width += columns[i].size;
                        }
                        let cell = self.cells.get(&(r.id, c.id));
                        let paint = cell.map(|cell| cell.paint).unwrap_or_default();
                        if draw && let Some(rgb) = paint.fill {
                            page.marks.push(Mark::Fill {
                                x,
                                top: y,
                                width,
                                height: r.size,
                                rgb,
                            });
                        }
                        if draw && s.lines {
                            page.marks.push(Mark::Cell {
                                x,
                                top: y,
                                width,
                                height: r.size,
                            });
                        }
                        if let Some(cell) = cell {
                            let align = paint.align.unwrap_or(if cell.numeric {
                                Alignment::Right
                            } else {
                                Alignment::Left
                            });
                            let mut place = |line_width: f64| {
                                let origin = match align {
                                    Alignment::Right => x + width - 2. - line_width,
                                    Alignment::Center => x + (width - line_width) / 2.,
                                    Alignment::Left | Alignment::Justify => x + 2.,
                                };
                                let clip = if cell.numeric || paint.wrap {
                                    None
                                } else {
                                    let mut left = x;
                                    let mut right = x + width;
                                    if c.id == end {
                                        left -= spill_width(
                                            (0..i).rev().take_while(|&n| joined[n]),
                                            &columns,
                                            x - origin,
                                            blank,
                                        );
                                        right += spill_width(
                                            (i + 1..columns.len()).take_while(|&n| joined[n - 1]),
                                            &columns,
                                            origin + line_width - right,
                                            blank,
                                        );
                                    }
                                    if origin < left - 0.01 || origin + line_width > right + 0.01 {
                                        clipped.insert((c.id, r.id));
                                    }
                                    Some(TextClip {
                                        top: y,
                                        height: r.size,
                                        horizontal: Some((left, right - left)),
                                    })
                                };
                                (origin, clip)
                            };
                            if draw {
                                let lines = cell.shape(width, &mut shape)?;
                                let mut line_y =
                                    y + r.size - 1. - lines.iter().map(|l| l.height).sum::<f64>();
                                for line in lines {
                                    let (origin, clip) = place(line.width);
                                    text_marks.push(Mark::Text {
                                        x: origin,
                                        baseline: line_y + line.ascent,
                                        clip,
                                        paint: line.paint,
                                    });
                                    line_y += line.height;
                                }
                            } else if let Some(widest) = overflow_widths.get(&(r.id, c.id)) {
                                // Scope is for the whole worksheet, including unselected pages.
                                place(*widest);
                            }
                        }
                        x += width;
                        i += 1;
                    }
                    page.marks.append(&mut text_marks);
                    y += r.size;
                }
                emit(&page, scale);
            }
        }
        if !clipped.is_empty() {
            let count = clipped.len();
            let mut cells = clipped.into_iter().peekable();
            let ranges = &mut self.scope.clipped_ranges;
            while let Some((col, first)) = cells.next() {
                let mut last = first;
                while cells.next_if_eq(&(col, last + 1)).is_some() {
                    last += 1;
                }
                let mut address = super::sparse::ref_at(col, first);
                if last != first {
                    address.push(':');
                    address.push_str(&super::sparse::ref_at(col, last));
                }
                ranges.push(address);
            }
            let shown = ranges.len().min(4);
            let examples = ranges[..shown].join("、");
            let more = if shown < ranges.len() {
                crate::i18n::tr("等")
            } else {
                ""
            };
            self.scope.description.push_str(&crate::ui_format!(
                "工作表有 {count} 个单元格的文字被裁切（{examples}{more}）。",
                "Text is clipped in {count} cells ({examples}{more})."
            ));
            self.scope.needs_review = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn quotation_text_spills_only_into_empty_columns() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("quote.xlsx");
        fs::write(
            &path,
            include_bytes!("../../tests/fixtures/quote-wrap.xlsx"),
        )?;
        let mut book = Workbook::open(&path)?;
        let measure = |book: &mut Workbook| -> io::Result<(Vec<f64>, Vec<String>)> {
            let mut sheet = book.print_sheet(0, Default::default(), &|| Ok(()))?;
            let mut widths = vec![];
            sheet.paginate::<String>(
                None,
                &|| Ok(()),
                |spans, width| {
                    let text = spans[0].text;
                    if text.starts_with("ASSEMBLY") {
                        assert!(width.is_infinite());
                    }
                    Ok(vec![Shaped {
                        paint: text.to_owned(),
                        width: if text.starts_with("ASSEMBLY") {
                            120.
                        } else {
                            8.
                        },
                        height: 12.,
                        ascent: 9.,
                        source_bytes: text.len(),
                    }])
                },
                &mut |page, _| {
                    for mark in &page.marks {
                        if let Mark::Text {
                            paint,
                            clip: Some(clip),
                            ..
                        } = mark
                            && paint.starts_with("ASSEMBLY")
                        {
                            widths.push(clip.horizontal.unwrap().1);
                        }
                    }
                },
            )?;
            Ok((widths, sheet.scope.clipped_ranges))
        };
        let (free, clipped) = measure(&mut book)?;
        assert!(clipped.is_empty());
        assert_eq!(free.len(), 60);
        book.set_text(0, "B1", "Reserved")?;
        let (blocked, clipped) = measure(&mut book)?;
        assert_eq!(clipped, ["A1"]);
        assert!(blocked[0] > 0. && blocked[0] < free[0]);
        assert_eq!(blocked[1..], free[1..]);
        book.undo()?;
        assert_eq!(measure(&mut book)?, (free, vec![]));
        Ok(())
    }
    #[test]
    fn selected_pages_own_only_their_drawn_lines_and_report_all_clipped_cells() -> io::Result<()> {
        use std::cell::Cell;

        struct LiveLine<'a>(&'a Cell<usize>);
        impl Drop for LiveLine<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }

        let temp = tempfile::tempdir()?;
        let path = temp.path().join("quote.xlsx");
        fs::write(
            &path,
            include_bytes!("../../tests/fixtures/quote-wrap.xlsx"),
        )?;
        let mut book = Workbook::open(&path)?;
        let mut sheet = book.print_sheet(0, Default::default(), &|| Ok(()))?;
        let live = Cell::new(0);
        let mut peak = 0;
        let mut shaped = 0;
        let mut painted = 0;
        let mut largest_page = 0;
        let mut pages = 0;
        let range = 2..=3;
        sheet.paginate(
            Some(&range),
            &|| Ok(()),
            |spans, _| {
                let text = spans[0].text;
                live.set(live.get() + 1);
                peak = peak.max(live.get());
                shaped += 1;
                Ok(vec![Shaped {
                    paint: LiveLine(&live),
                    width: if text.starts_with("ASSEMBLY") {
                        200.
                    } else {
                        10.
                    },
                    height: 80.,
                    ascent: 10.,
                    source_bytes: text.len(),
                }])
            },
            &mut |page, _| {
                pages += 1;
                let lines = page
                    .marks
                    .iter()
                    .filter(|m| matches!(m, Mark::Text { .. }))
                    .count();
                assert_eq!(range.contains(&pages), lines > 0);
                assert_eq!(live.get(), lines);
                largest_page = largest_page.max(lines);
                painted += lines;
            },
        )?;
        assert!(pages > 3 && painted > 0);
        assert_eq!(peak, largest_page);
        assert_eq!(live.get(), 0);
        assert_eq!(shaped, 120 + painted);
        assert_eq!(sheet.scope.clipped_ranges, ["A1:A60"]);
        Ok(())
    }
}

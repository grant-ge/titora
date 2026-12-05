//! Map physical worksheet addresses to visible positions without expanding large hidden bands.
use super::filter::number::{Comparison, Numeric};
use super::{CellRange, Workbook, attr, enabled, input_style::index, invalid};
use quick_xml::events::BytesStart;
use std::{io, sync::Arc};

#[derive(Clone, Debug)]
struct Run {
    start: usize,
    end: usize,
    preceding: usize,
}

#[derive(Clone, Debug)]
pub struct VisibleAxis(Arc<[Run]>);

impl VisibleAxis {
    fn all(limit: usize) -> Self {
        Self(
            vec![Run {
                start: 1,
                end: limit,
                preceding: 0,
            }]
            .into(),
        )
    }

    fn from_exceptions(limit: usize, default_hidden: bool, mut spans: Vec<(usize, usize)>) -> Self {
        if spans.is_empty() && !default_hidden {
            return Self::all(limit);
        }
        spans.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in spans {
            if let Some(last) = merged.last_mut()
                && start <= last.1 + 1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        let mut runs = Vec::new();
        let mut count = 0;
        let mut add = |start, end| {
            if start <= end {
                runs.push(Run {
                    start,
                    end,
                    preceding: count,
                });
                count += end - start + 1;
            }
        };
        let mut next = 1;
        for (start, end) in merged {
            if default_hidden {
                add(start, end);
            } else {
                add(next, start - 1);
            }
            next = end + 1;
        }
        if !default_hidden {
            add(next, limit);
        }
        Self(runs.into())
    }

    /// Number of visible coordinates up to and including this physical address.
    pub fn count_through(&self, at: usize) -> usize {
        let i = self.0.partition_point(|run| run.start <= at);
        if i == 0 {
            return 0;
        }
        let r = &self.0[i - 1];
        r.preceding + at.min(r.end) - r.start + 1
    }
    /// Physical address of the one-based visible position.
    pub fn coordinate(&self, position: usize) -> Option<usize> {
        let i = self.0.partition_point(|run| run.preceding < position);
        let r = self.0.get(i.checked_sub(1)?)?;
        let value = r.start.checked_add(position - r.preceding - 1)?;
        (value <= r.end).then_some(value)
    }
    pub fn contains(&self, at: usize) -> bool {
        self.coordinate(self.count_through(at)) == Some(at)
    }
    pub fn next_at(&self, at: usize) -> Option<usize> {
        self.coordinate(self.count_through(at.saturating_sub(1)) + 1)
    }
    /// Prefer the next visible address, falling back to the last one at the far edge.
    pub fn nearest(&self, at: usize) -> Option<usize> {
        self.next_at(at)
            .or_else(|| self.coordinate(self.count_through(at)))
    }
    pub(super) fn positions(&self, first: usize, last: usize) -> std::ops::RangeInclusive<usize> {
        self.count_through(first.saturating_sub(1)) + 1..=self.count_through(last)
    }
}

#[derive(Clone)]
pub struct SheetVisibility {
    pub rows: VisibleAxis,
    pub columns: VisibleAxis,
    pub filter: Option<CellRange>,
    pub filter_criteria: bool,
    /// Saved criteria in file order, paired with their one-based worksheet column.
    pub filter_columns: Arc<[(Option<usize>, String)]>,
}
impl Default for SheetVisibility {
    fn default() -> Self {
        Self {
            rows: VisibleAxis::all(Workbook::MAX_ROWS),
            columns: VisibleAxis::all(Workbook::MAX_COLUMNS),
            filter: None,
            filter_criteria: false,
            filter_columns: Default::default(),
        }
    }
}
impl SheetVisibility {
    pub fn contains(&self, row: usize, col: usize) -> bool {
        self.rows.contains(row) && self.columns.contains(col)
    }
    pub fn has_hidden(&self) -> bool {
        self.rows.count_through(Workbook::MAX_ROWS) < Workbook::MAX_ROWS
            || self.columns.count_through(Workbook::MAX_COLUMNS) < Workbook::MAX_COLUMNS
    }
}

#[derive(Default)]
pub(super) struct Builder {
    default_hidden: bool,
    default_col_hidden: bool,
    rows: Vec<(usize, usize)>,
    columns: Option<Vec<bool>>,
    pub filter: Option<CellRange>,
    current_column: Option<usize>,
    filter_columns: Vec<(Option<usize>, String)>,
    values: Option<ValuePreview>,
    custom: Option<Numeric>,
}

#[derive(Default)]
struct ValuePreview {
    first: Vec<String>,
    count: usize,
    blanks: bool,
    dates: bool,
    other: bool,
}

impl ValuePreview {
    fn describe(self) -> String {
        let mut parts = self.first;
        if self.count > parts.len() {
            parts.push(crate::ui_format!(
                "等 {} 个值",
                " and {} values",
                self.count
            ));
        }
        if self.blanks {
            parts.push(crate::i18n::tr("空白").into());
        }
        if self.dates {
            parts.push(crate::i18n::tr("日期组").into());
        }
        if self.other || parts.is_empty() {
            parts.push(crate::i18n::tr("值筛选").into());
        }
        parts.join("、")
    }
}

impl Builder {
    pub fn filter_element(
        &mut self,
        path: &[impl AsRef<[u8]>],
        tag: &[u8],
        e: &BytesStart<'_>,
    ) -> io::Result<()> {
        match path.len() {
            1 if tag == b"autoFilter" => {
                self.filter = attr(e, b"ref")?.and_then(|s| s.replace('$', "").parse().ok());
            }
            2 if path[1].as_ref() == b"autoFilter" && tag == b"filterColumn" => {
                self.current_column = attr(e, b"colId")?
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|offset| {
                        let range = self.filter?;
                        let col = range.top_left().1.checked_add(offset)?;
                        (col <= range.bottom_right().1).then_some(col)
                    });
            }
            3 if path[1].as_ref() == b"autoFilter" && path[2].as_ref() == b"filterColumn" => {
                let label = match tag {
                    b"filters" => {
                        self.values = Some(ValuePreview {
                            blanks: enabled(e, b"blank")?,
                            ..Default::default()
                        });
                        return Ok(());
                    }
                    b"customFilters" => {
                        self.custom = Some(Numeric {
                            and: enabled(e, b"and")?,
                            comparisons: Vec::new(),
                        });
                        crate::i18n::tr("自定义筛选")
                    }
                    b"dynamicFilter" => crate::i18n::tr("动态筛选"),
                    b"colorFilter" => crate::i18n::tr("颜色筛选"),
                    b"iconFilter" => crate::i18n::tr("图标筛选"),
                    b"top10" => crate::i18n::tr("排名筛选"),
                    b"extLst" | b"?" => crate::i18n::tr("扩展条件"),
                    _ => return Ok(()),
                };
                self.filter_columns
                    .push((self.current_column, label.into()));
            }
            4 if path[1].as_ref() == b"autoFilter"
                && path[2].as_ref() == b"filterColumn"
                && path[3].as_ref() == b"customFilters" =>
            {
                if let Some(rule) = &mut self.custom {
                    if tag == b"customFilter"
                        && rule.comparisons.len() < 2
                        && let Ok(c) = Comparison::read(e)
                    {
                        rule.comparisons.push(c);
                    } else {
                        self.custom = None;
                    }
                }
            }
            4 if path[1].as_ref() == b"autoFilter"
                && path[2].as_ref() == b"filterColumn"
                && path[3].as_ref() == b"filters" =>
            {
                if let Some(values) = &mut self.values {
                    match tag {
                        b"filter" => {
                            if let Some(value) = attr(e, b"val")? {
                                values.count += 1;
                                if values.first.len() < 3 {
                                    let value = super::text::decode(&value);
                                    let mut chars = value.chars();
                                    let mut preview: String = chars.by_ref().take(40).collect();
                                    if chars.next().is_some() {
                                        preview.push('…');
                                    }
                                    values.first.push(format!("「{preview}」"));
                                }
                            } else {
                                values.other = true;
                            }
                        }
                        b"dateGroupItem" => values.dates = true,
                        _ => values.other = true,
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub fn end_values(&mut self) {
        if let Some(rule) = self.custom.take()
            && rule.valid()
            && let Some((_, label)) = self.filter_columns.last_mut()
        {
            *label = rule.to_string();
        }
        if let Some(values) = self.values.take() {
            self.filter_columns
                .push((self.current_column, values.describe()));
        }
    }
}
fn zero(e: &BytesStart<'_>, key: &[u8]) -> io::Result<bool> {
    Ok(attr(e, key)?.is_some_and(|s| s.parse::<f64>() == Ok(0.)))
}
impl Builder {
    pub fn format(&mut self, e: &BytesStart<'_>) -> io::Result<()> {
        self.default_hidden = enabled(e, b"zeroHeight")? || zero(e, b"defaultRowHeight")?;
        self.default_col_hidden = zero(e, b"defaultColWidth")?;
        if self.default_col_hidden {
            self.columns = Some(vec![true; Workbook::MAX_COLUMNS]);
        }
        Ok(())
    }
    pub fn row(&mut self, e: &BytesStart<'_>, n: usize) -> io::Result<()> {
        if n == 0 || n > Workbook::MAX_ROWS {
            return Err(invalid(crate::i18n::tr("行号超出工作表范围")));
        }
        let hidden = enabled(e, b"hidden")? || zero(e, b"ht")?;
        if hidden != self.default_hidden {
            if let Some(last) = self.rows.last_mut()
                && last.1 + 1 == n
            {
                last.1 = n;
            } else {
                self.rows.push((n, n));
            }
        }
        Ok(())
    }
    pub fn column(&mut self, e: &BytesStart<'_>) -> io::Result<()> {
        let hidden = enabled(e, b"hidden")?
            || zero(e, b"width")?
            || (self.default_col_hidden && attr(e, b"width")?.is_none());
        if hidden || self.columns.is_some() {
            let first = index(e, b"min")?.unwrap_or(0);
            let last = index(e, b"max")?.unwrap_or(0);
            if first == 0 || last < first || last > Workbook::MAX_COLUMNS {
                return Err(invalid(crate::i18n::tr("列范围无效")));
            }
            let columns = self
                .columns
                .get_or_insert_with(|| vec![false; Workbook::MAX_COLUMNS]);
            columns[first - 1..last].fill(hidden);
        }
        Ok(())
    }
    pub fn finish(self) -> SheetVisibility {
        let hidden_columns = self
            .columns
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, hidden)| hidden.then_some((i + 1, i + 1)))
            .collect();
        SheetVisibility {
            rows: VisibleAxis::from_exceptions(Workbook::MAX_ROWS, self.default_hidden, self.rows),
            columns: VisibleAxis::from_exceptions(Workbook::MAX_COLUMNS, false, hidden_columns),
            filter: self.filter,
            filter_criteria: !self.filter_columns.is_empty(),
            filter_columns: self.filter_columns.into(),
        }
    }
}

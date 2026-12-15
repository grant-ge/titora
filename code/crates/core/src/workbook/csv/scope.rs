//! Project physical worksheet addresses only at the output boundary. Formula
//! inputs always use the original workbook, including hidden cells.
use super::{CsvExport, invalid, write_field};
use crate::workbook::{CellRange, CellValue, SheetVisibility, formula, sparse};
use std::io::{self, Write};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum CsvScope {
    #[default]
    All,
    Visible,
    VisibleRange(CellRange),
}

#[derive(Debug)]
pub struct CsvPreview {
    pub rows: usize,
    pub columns: usize,
    pub hidden_rows: usize,
    pub hidden_columns: usize,
    pub sample: Vec<Vec<String>>,
}

pub(super) struct Layout {
    visible: SheetVisibility,
    offset: (usize, usize),
    size: (usize, usize),
    hidden: (usize, usize),
    cells: Vec<(u32, u16)>,
}

impl Layout {
    fn position(&self, row: u32, col: u16) -> (usize, usize) {
        (
            self.visible.rows.count_through(row as usize) - self.offset.0,
            self.visible.columns.count_through(col as usize) - self.offset.1,
        )
    }
}

impl CsvExport {
    pub fn with_scope(mut self, scope: CsvScope) -> Self {
        self.prepared = None;
        self.scope = scope;
        self
    }

    fn layout(&mut self, check: &dyn Fn() -> io::Result<()>) -> io::Result<Layout> {
        check()?;
        if let Some(prepared) = self.prepared.take() {
            return Ok(prepared);
        }
        self.book.load_checked(self.index, Some(check))?;
        let sheet = &self.book.current.as_ref().unwrap().1;
        let visible = if self.scope == CsvScope::All {
            SheetVisibility::default()
        } else {
            sheet.visibility.clone()
        };
        let range = match self.scope {
            CsvScope::VisibleRange(range) => Some(range),
            _ => None,
        };
        let edits = self.book.edits.get(&self.index);
        let mut cells = Vec::new();
        let mut last = (0, 0);
        const LIMIT: usize = (16 << 20) / std::mem::size_of::<(u32, u16)>();
        for (idx, (addr, cell)) in sheet.cells.iter().enumerate() {
            if idx.is_multiple_of(256) {
                check()?;
            }
            let (col, row) = formula::coordinates(addr);
            if range.is_some_and(|r| !r.contains(row, col)) || !visible.contains(row, col) {
                continue;
            }
            let blank = match edits.and_then(|e| e.get(addr)) {
                Some(edit) => matches!(edit, super::Edit::Blank { .. }),
                None => matches!(cell.value, CellValue::Blank),
            };
            if blank {
                continue;
            }
            if cells.len() == LIMIT {
                return Err(invalid(crate::i18n::tr("CSV 范围过大，请缩小选区")));
            }
            cells.push((row as u32, col as u16));
            last = (last.0.max(row), last.1.max(col));
        }
        if cells.is_empty() && self.scope != CsvScope::All {
            return Err(invalid(crate::i18n::tr("没有可导出的可见数据")));
        }
        let first = range.map_or((1, 1), CellRange::top_left);
        let last = range.map_or(last, CellRange::bottom_right);
        let offset = (
            visible.rows.count_through(first.0 - 1),
            visible.columns.count_through(first.1 - 1),
        );
        let size = (
            visible.rows.count_through(last.0) - offset.0,
            visible.columns.count_through(last.1) - offset.1,
        );
        let hidden = (last.0 + 1 - first.0 - size.0, last.1 + 1 - first.1 - size.1);
        if self.scope != CsvScope::All && size.0.saturating_mul(size.1 + 1) > 512 << 20 {
            return Err(invalid(crate::i18n::tr("CSV 范围过大，请缩小选区")));
        }
        check()?;
        cells.sort_unstable();
        check()?;
        Ok(Layout {
            visible,
            offset,
            size,
            hidden,
            cells,
        })
    }

    fn field(
        &mut self,
        row: u32,
        col: u16,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<String> {
        let addr = sparse::ref_at(col as usize, row as usize);
        Ok(match self.book.cell_checked(self.index, &addr, check)?.0 {
            CellValue::Blank => String::new(),
            CellValue::Number(n) => n.to_string(),
            CellValue::Boolean(b) => if b { "TRUE" } else { "FALSE" }.into(),
            CellValue::Text(s) | CellValue::Date(s) | CellValue::Error(s) => s,
            CellValue::Formula { cached, .. } => cached.ok_or_else(|| {
                invalid(crate::ui_format!(
                    "{}!{addr} 的公式待重算，无法导出此表的值",
                    "Formula at {}!{addr} needs recalculation. Cannot export this sheet's values.",
                    self.book.sheets[self.index].name
                ))
            })?,
        })
    }

    pub fn preview(&mut self, cancelled: impl Fn() -> bool) -> io::Result<CsvPreview> {
        let check = || {
            if cancelled() {
                Err(io::ErrorKind::Interrupted.into())
            } else {
                Ok(())
            }
        };
        let layout = self.layout(&check)?;
        let (rows, columns) = layout.size;
        let mut sample = vec![vec![String::new(); columns.min(12)]; rows.min(20)];
        for &(r, c) in &layout.cells {
            check()?;
            let (row, col) = layout.position(r, c);
            if row > sample.len() {
                break;
            }
            if col <= 12 {
                let text = self.field(r, c, &check)?;
                let mut chars = text.chars();
                let mut value: String = chars.by_ref().take(60).collect();
                if chars.next().is_some() {
                    value.push('…');
                }
                sample[row - 1][col - 1] = value;
            }
        }
        let hidden = layout.hidden;
        self.prepared = Some(layout);
        Ok(CsvPreview {
            rows,
            columns,
            hidden_rows: hidden.0,
            hidden_columns: hidden.1,
            sample,
        })
    }

    pub(super) fn write_visible(
        mut self,
        out: &mut impl Write,
        sep: u8,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        let layout = self.layout(check)?;
        let separators = vec![sep; layout.size.1];
        let mut items = layout.cells.iter().copied().peekable();
        for row in 1..=layout.size.0 {
            check()?;
            let mut column = 1;
            while let Some(&(r, c)) = items.peek() {
                let (next, col) = layout.position(r, c);
                if next != row {
                    break;
                }
                check()?;
                out.write_all(&separators[..col - column])?;
                write_field(out, &self.field(r, c, check)?, sep)?;
                column = col;
                items.next();
            }
            out.write_all(&separators[..layout.size.1 - column])?;
            out.write_all(b"\r\n")?;
        }
        Ok(())
    }
}

//! Export one worksheet from the revision at the time the user starts the job.
mod scope;
use super::{CellValue, Edit, SheetVisibility, Workbook, formula};
use crate::office::invalid;
pub use scope::{CsvPreview, CsvScope};
use std::{
    io::{self, BufWriter, Write},
    path::Path,
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CsvDelimiter {
    Comma,
    Semicolon,
    Tab,
}

/// Counts populated cells in disjoint visibility groups of the selected sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CsvVisibility {
    row_only: usize,
    column_only: usize,
    both: usize,
    filtered: bool,
    pub(crate) hidden_axes: bool,
}

impl CsvVisibility {
    pub fn hidden_values(&self) -> usize {
        self.row_only + self.column_only + self.both
    }

    pub fn describe(&self, sheet: &str) -> String {
        let count = self.hidden_values();
        let mut note = crate::ui_format!(
            "导出「{sheet}」全表的值。",
            "Export all values from “{sheet}”."
        );
        if count > 0 {
            let mut groups = Vec::new();
            for (label, n) in [
                (crate::i18n::tr("仅行隐藏"), self.row_only),
                (crate::i18n::tr("仅列隐藏"), self.column_only),
                (crate::i18n::tr("行列均隐藏"), self.both),
            ] {
                if n > 0 {
                    groups.push(crate::ui_format!("{label} {n} 格", "{label}: {n} cells"));
                }
            }
            note.push_str(&crate::ui_format!(
                "CSV 将包含 {count} 个隐藏单元格的数据（{}）。",
                " CSV includes data from {count} hidden cells ({}).",
                groups.join("、")
            ));
        } else {
            note.push_str(crate::i18n::tr("当前没有隐藏单元格的数据需要导出。"));
        }
        if self.filtered {
            note.push_str(crate::i18n::tr("导出时不按工作表的筛选条件省略行。"));
        }
        note.push_str(crate::i18n::tr("公式取结果，样式和其他工作表将省略。"));
        note
    }

    fn group(&mut self, visibility: &SheetVisibility, address: &str) -> Option<&mut usize> {
        let (column, row) = formula::coordinates(address);
        match (
            visibility.rows.contains(row),
            visibility.columns.contains(column),
        ) {
            (false, true) => Some(&mut self.row_only),
            (true, false) => Some(&mut self.column_only),
            (false, false) => Some(&mut self.both),
            (true, true) => None,
        }
    }

    pub(super) fn update(
        &mut self,
        visibility: &SheetVisibility,
        address: &str,
        before: bool,
        after: bool,
    ) {
        if before != after
            && let Some(count) = self.group(visibility, address)
        {
            if after {
                *count += 1;
            } else {
                *count -= 1;
            }
        }
    }
}

pub(super) fn populated(original: &CellValue, edit: Option<&Edit>) -> bool {
    match edit {
        Some(Edit::Blank { .. }) => false,
        Some(Edit::Text { text, .. }) => !text.is_empty(),
        Some(_) => true,
        None => match original {
            CellValue::Blank => false,
            CellValue::Text(text) => !text.is_empty(),
            _ => true,
        },
    }
}

pub struct CsvExport {
    scope: CsvScope,
    prepared: Option<scope::Layout>,
    book: Workbook,
    index: usize,
}

impl Workbook {
    pub fn csv_visibility(
        &mut self,
        index: usize,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<CsvVisibility> {
        let check = || {
            if cancelled() {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("CSV 检查已取消"),
                ))
            } else {
                Ok(())
            }
        };
        check()?;
        self.load_checked(index, Some(&check))?;
        let sheet = &mut self.current.as_mut().unwrap().1;
        if let Some(summary) = sheet.csv_visibility {
            return Ok(summary);
        }
        let mut summary = CsvVisibility {
            filtered: sheet.visibility.filter_criteria,
            hidden_axes: sheet.visibility.has_hidden(),
            ..Default::default()
        };
        if sheet.visibility.has_hidden() {
            let edits = self.edits.get(&index);
            for (address, cell) in &sheet.cells {
                check()?;
                if populated(&cell.value, edits.and_then(|m| m.get(address)))
                    && let Some(count) = summary.group(&sheet.visibility, address)
                {
                    *count += 1;
                }
            }
        }
        sheet.csv_visibility = Some(summary);
        Ok(summary)
    }

    pub fn csv_export(&self, index: usize) -> io::Result<CsvExport> {
        if index >= self.sheets.len() {
            return Err(invalid(crate::i18n::tr("工作表不存在")));
        }
        Ok(CsvExport {
            scope: CsvScope::All,
            prepared: None,
            book: self.export_snapshot(),
            index,
        })
    }
}

impl CsvExport {
    pub fn hidden_summary(&mut self, cancel: impl Fn() -> bool) -> io::Result<CsvVisibility> {
        self.book.csv_visibility(self.index, cancel)
    }

    /// Create a new file only after every field has been written successfully.
    pub fn write(self, path: &Path, delimiter: CsvDelimiter, bom: bool) -> io::Result<()> {
        self.write_cancellable(path, delimiter, bom, || false)
    }

    pub fn write_cancellable(
        self,
        path: &Path,
        delimiter: CsvDelimiter,
        bom: bool,
        cancelled: impl FnMut() -> bool,
    ) -> io::Result<()> {
        let cancelled = std::cell::RefCell::new(cancelled);
        let check = || {
            if cancelled.borrow_mut()() {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("CSV 导出已取消"),
                ))
            } else {
                Ok(())
            }
        };
        check()?;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .csv 扩展名")));
        }
        let path = std::path::absolute(path)?;
        if path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                crate::i18n::tr("目标已存在，请为导出文件选择新名称"),
            ));
        }
        let separator = match delimiter {
            CsvDelimiter::Comma => b',',
            CsvDelimiter::Semicolon => b';',
            CsvDelimiter::Tab => b'\t',
        };
        let mut file = NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| invalid(crate::i18n::tr("缺少输出目录")))?,
        )?;
        {
            let mut out = BufWriter::new(file.as_file_mut());
            if bom {
                out.write_all(b"\xef\xbb\xbf")?;
            }
            if self.scope == CsvScope::All {
                self.write_all_rows(&mut out, separator, check)?;
            } else {
                self.write_visible(&mut out, separator, &check)?;
            }
            out.flush()?;
        }
        file.as_file().sync_all()?;
        check()?;
        file.persist_noclobber(path)?;
        Ok(())
    }
    fn write_all_rows(
        self,
        out: &mut impl Write,
        separator: u8,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        let mut book = self.book;
        let index = self.index;
        book.load_checked(index, Some(&check))?;
        let (_, mut sheet) = book.current.take().unwrap();
        if let Some(edits) = book.edits.get(&index) {
            for (offset, (addr, value)) in edits.iter().enumerate() {
                if offset.is_multiple_of(256) {
                    check()?;
                }
                sheet.cells.get_mut(addr).unwrap().value = value.value();
            }
        }
        check()?;
        let revision = book.calculation_revision();
        let dirty = book.needs_calculation();
        if dirty && sheet.grouped {
            return Err(invalid(crate::i18n::tr(
                "工作表含组合公式，无法可靠更新公式缓存",
            )));
        }
        let mut calculation = None;
        if !sheet.grouped {
            for (i, cell) in sheet.cells.values().enumerate() {
                if i.is_multiple_of(256) {
                    check()?;
                }
                if let CellValue::Formula { cached, .. } = &cell.value
                    && (dirty || (cached.is_none() && !cell.value_tag.is_empty()))
                {
                    calculation = Some(formula::EvaluationCache::new(
                        revision, index, &sheet, !dirty, &check,
                    )?);
                    break;
                }
            }
        }
        let mut fields = Vec::new();
        let mut width = 0;
        for (addr, cell) in sheet.cells {
            check()?;
            let value = match cell.value {
                CellValue::Blank => continue,
                CellValue::Number(n) => n.to_string(),
                CellValue::Boolean(b) => if b { "TRUE" } else { "FALSE" }.into(),
                CellValue::Text(s) | CellValue::Date(s) | CellValue::Error(s) => s,
                CellValue::Formula { cached, .. } => {
                    let result = if let Some(cache) = &mut calculation
                        && (dirty || (cached.is_none() && !cell.value_tag.is_empty()))
                    {
                        cache
                            .evaluate(revision, index, &addr, &check)?
                            .map(|v| v.to_string())
                    } else {
                        cached
                    };
                    result.ok_or_else(|| {
                        invalid(crate::ui_format!("{}!{addr} 的公式待重算，无法导出此表的值", "Formula at {}!{addr} needs recalculation. Cannot export this sheet's values.",
                            book.sheets[index].name
                        ))
                    })?
                }
            };
            let (col, row) = formula::coordinates(&addr);
            width = width.max(col);
            fields.push((row, col, value));
        }
        fields.sort_unstable_by_key(|(r, c, _)| (*r, *c));
        let separators = vec![separator; width];
        let mut fields = fields.into_iter().peekable();
        let mut row = 1;
        while fields.peek().is_some() {
            check()?;
            let mut column = 1;
            while let Some((_, col, value)) = fields.next_if(|(r, _, _)| *r == row) {
                out.write_all(&separators[..col - column])?;
                write_field(out, &value, separator)?;
                column = col;
            }
            out.write_all(&separators[..width - column])?;
            out.write_all(b"\r\n")?;
            row += 1;
        }
        Ok(())
    }
}

fn write_field(out: &mut impl Write, text: &str, delimiter: u8) -> io::Result<()> {
    if !text
        .bytes()
        .any(|b| b == delimiter || matches!(b, b'"' | b'\r' | b'\n'))
    {
        return out.write_all(text.as_bytes());
    }
    out.write_all(b"\"")?;
    let mut pieces = text.split('"');
    out.write_all(pieces.next().unwrap_or_default().as_bytes())?;
    for piece in pieces {
        out.write_all(b"\"\"")?;
        out.write_all(piece.as_bytes())?;
    }
    out.write_all(b"\"")
}

//! Prepare a fill off-thread on a captured revision. Only apply the completed
//! delta if the workbook's history still identifies that exact revision.
use super::{CellRange, CellValue, Edit, Workbook, formula, invalid, sparse::ref_at, text};
use std::{io, sync::Arc};

pub struct FillRequest {
    version: Arc<()>,
    book: Workbook,
    sheet: usize,
    range: CellRange,
}

pub struct FormulaFill {
    version: Arc<()>,
    sheet: usize,
    range: CellRange,
    changes: Vec<(String, Option<Edit>)>,
    overwritten: usize,
    skipped: usize,
}

impl FormulaFill {
    pub fn changes(&self) -> usize {
        self.changes.len()
    }
    pub fn overwritten(&self) -> usize {
        self.overwritten
    }
    pub fn hidden(&self) -> usize {
        self.skipped
    }
    pub fn apply(self, book: &mut Workbook) -> io::Result<usize> {
        if !Arc::ptr_eq(&book.history.version, &self.version) {
            return Err(invalid(crate::i18n::tr("工作表已变化，请重新填充")));
        }
        let count = self.changes.len();
        if count != 0 {
            book.load(self.sheet)?;
            book.commit_inputs(self.sheet, self.range, self.changes);
        }
        Ok(count)
    }
}

impl Workbook {
    pub fn fill_request(&self, sheet: usize, range: CellRange) -> io::Result<FillRequest> {
        if self.protected || self.sheets.get(sheet).is_none_or(|s| s.hidden) {
            return Err(invalid(crate::i18n::tr("请选择可编辑的工作表")));
        }
        if range.top_left().0 == range.bottom_right().0 {
            return Err(invalid(crate::i18n::tr("请选择至少两行，首行为公式")));
        }
        Ok(FillRequest {
            version: self.history.version.clone(),
            book: self.export_snapshot(),
            sheet,
            range,
        })
    }
}

impl FillRequest {
    pub fn prepare(self, cancel: impl Fn() -> bool) -> io::Result<FormulaFill> {
        let Self {
            version,
            mut book,
            sheet,
            range,
        } = self;
        let check = || {
            if cancel() {
                Err(io::ErrorKind::Interrupted.into())
            } else {
                Ok(())
            }
        };
        check()?;
        let source = book.load_checked(sheet, Some(&check))?;
        let visible = source.visibility.clone();
        let (top, left) = range.top_left();
        let (bottom, right) = range.bottom_right();
        if !visible.rows.contains(top)
            || source.grouped
            || source.protected
            || source
                .merged
                .iter()
                .any(|&(a, b)| a.0 <= bottom && b.0 >= top && a.1 <= right && b.1 >= left)
        {
            return Err(invalid(crate::i18n::tr(
                "不能填充隐藏的首行、合并区域、受保护或组合公式工作表",
            )));
        }
        let rows = visible.rows.positions(top + 1, bottom);
        let cols = visible.columns.positions(left, right);
        let targets = rows.clone().count().saturating_mul(cols.clone().count());
        let too_large = || invalid(crate::i18n::tr("填充范围过大，请分区操作"));
        if targets == 0 {
            return Err(invalid(crate::i18n::tr("没有可填充的可见单元格")));
        }
        if targets > 10_000 {
            return Err(too_large());
        }
        let mut changes = Vec::with_capacity(targets);
        let mut bytes = 0;
        let mut overwritten = 0;
        for c in cols {
            check()?;
            let col = visible.columns.coordinate(c).unwrap();
            let anchor = ref_at(col, top);
            let current = |addr: &str| {
                book.edits
                    .get(&sheet)
                    .and_then(|e| e.get(addr))
                    .map(Edit::value)
                    .or_else(|| {
                        book.current
                            .as_ref()?
                            .1
                            .cells
                            .get(addr)
                            .map(|c| c.value.clone())
                    })
                    .unwrap_or(CellValue::Blank)
            };
            let CellValue::Formula { expression, .. } = current(&anchor) else {
                return Err(invalid(crate::ui_format!(
                    "{anchor} 不是公式",
                    "{anchor} does not contain a formula"
                )));
            };
            for r in rows.clone() {
                check()?;
                let row = visible.rows.coordinate(r).unwrap();
                let addr = ref_at(col, row);
                if !book.formula_editable(sheet, &addr)? {
                    return Err(invalid(crate::ui_format!(
                        "{addr} 不可填充公式",
                        "Cannot fill a formula into {addr}"
                    )));
                }
                let shifted =
                    formula::move_rows(&expression, sheet, &book.sheets, (row - top) as isize)?;
                text::validate(&shifted)?;
                let original = book
                    .current
                    .as_ref()
                    .unwrap()
                    .1
                    .cells
                    .get(&addr)
                    .map(|c| &c.value);
                let restore = matches!(original, Some(CellValue::Formula{expression,..}) if expression==&shifted);
                let next = (!restore).then_some(Edit::Formula {
                    expression: shifted,
                });
                let old = book.edits.get(&sheet).and_then(|m| m.get(&addr));
                if old == next.as_ref() {
                    continue;
                }
                let cost = |e: Option<&Edit>| match e {
                    Some(Edit::Formula { expression }) => expression.capacity(),
                    Some(Edit::Text { text, .. }) => text.capacity(),
                    _ => 0,
                };
                bytes += 128 + cost(old) + cost(next.as_ref());
                if bytes > 8 << 20 {
                    return Err(too_large());
                }
                if !matches!(
                    old.map(Edit::value).as_ref().or(original),
                    None | Some(CellValue::Blank)
                ) {
                    overwritten += 1;
                }
                changes.push((addr, next));
            }
        }
        // Recalculate the proposed changes as one revision, so cycles and
        // unsupported dependencies cannot partially overwrite the selection.
        let addresses: Vec<_> = changes.iter().map(|(addr, _)| addr.clone()).collect();
        book.swap_inputs(sheet, &mut changes);
        for addr in &addresses {
            check()?;
            if !matches!(
                book.cell_checked(sheet, addr, &check)?.0,
                CellValue::Formula {
                    cached: Some(_),
                    ..
                }
            ) {
                return Err(invalid(crate::ui_format!(
                    "{addr} 填充后无法重算，请检查循环引用和公式",
                    "Cannot recalculate {addr} after fill. Check for cycles or unsupported formulas."
                )));
            }
        }
        book.swap_inputs(sheet, &mut changes);
        Ok(FormulaFill {
            version,
            sheet,
            range,
            changes,
            overwritten,
            skipped: (bottom - top) * (right - left + 1) - targets,
        })
    }
}

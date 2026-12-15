//! Vertical lookup in worksheet row order, including filtered and hidden rows.
use super::{
    Calculated, Evaluator, FormulaError, Input, Parser, ReferenceArea, conditional, coordinates,
};
use crate::workbook::sparse::ref_at;
use std::{cmp::Ordering, collections::HashMap, sync::Arc};

pub(super) fn result(input: Input) -> Option<Calculated> {
    match input {
        Input::Number(n) => Some(Calculated::Number(n)),
        Input::Blank => Some(Calculated::Number(0.)),
        Input::Text(t) => Some(Calculated::Text(t)),
        Input::Boolean(b) => Some(Calculated::Boolean(b)),
        _ => None,
    }
}

impl Parser<'_, '_> {
    pub(super) fn lookup_args(&mut self, depth: usize) -> Option<Calculated> {
        let key = self.criterion_operand(depth)?;
        self.take(',').then_some(())?;
        let area = self.area()?;
        self.take(',').then_some(())?;
        let column = self.criterion_operand(depth)?;
        let mode = if self.take(',') {
            self.criterion_operand(depth)?
        } else {
            Input::Boolean(true)
        };
        self.eval.lookup(key, &area, column, mode, depth)
    }
}

enum Key {
    Number(f64),
    Text(String),
    Boolean(bool),
}

impl Key {
    fn compare(&self, input: &Input) -> Option<Ordering> {
        match (self, input) {
            (Self::Number(key), Input::Number(n)) => n.partial_cmp(key),
            (Self::Text(key), Input::Text(text)) => Some(text.to_lowercase().cmp(key)),
            (Self::Boolean(key), Input::Boolean(b)) => Some(b.cmp(key)),
            _ => None,
        }
    }
}

#[derive(Hash, PartialEq, Eq)]
enum ExactKey {
    Number(u64),
    Text(String),
    Boolean(bool),
}

impl Key {
    fn exact(&self) -> ExactKey {
        match self {
            Self::Number(n) => ExactKey::Number(if *n == 0. { 0 } else { n.to_bits() }),
            Self::Text(text) => ExactKey::Text(text.clone()),
            Self::Boolean(b) => ExactKey::Boolean(*b),
        }
    }
}

pub(super) struct LookupColumn {
    rows: Vec<usize>,
    // A literal product catalog can serve repeated exact lookups without rescanning
    // its rows. Formula and error keys must be examined in worksheet order.
    exact: Option<HashMap<ExactKey, Vec<usize>>>,
}

impl Evaluator<'_> {
    fn lookup_error(&mut self, error: FormulaError) -> Option<Calculated> {
        self.error = Some(error);
        None
    }

    fn lookup_column(&mut self, sheet: usize, column: usize) -> Option<Arc<LookupColumn>> {
        if let Some(index) = self.cache.lookup_columns.get(&(sheet, column)) {
            return Some(index.clone());
        }
        let mut rows = Vec::new();
        let mut exact = Some(HashMap::<ExactKey, Vec<usize>>::new());
        let cells = self.load(sheet)?.clone();
        for (i, (addr, input)) in cells.iter().enumerate() {
            self.check_work(i)?;
            let (col, row) = coordinates(addr);
            if col != column {
                continue;
            }
            rows.push(row);
            if let Some(by_key) = &mut exact {
                let key = match input.resolved() {
                    Input::Boolean(b) => ExactKey::Boolean(*b),
                    Input::Text(t) => ExactKey::Text(t.to_lowercase()),
                    Input::Number(n) => Key::Number(*n).exact(),
                    Input::Blank => continue,
                    _ => {
                        exact = None;
                        continue;
                    }
                };
                by_key.entry(key).or_default().push(row);
            }
        }
        rows.sort_unstable();
        if let Some(by_key) = &mut exact {
            for (i, matches) in by_key.values_mut().enumerate() {
                self.check_work(i)?;
                matches.sort_unstable();
            }
        }
        let index = Arc::new(LookupColumn { rows, exact });
        self.cache
            .lookup_columns
            .insert((sheet, column), index.clone());
        Some(index)
    }

    // Outer None is evaluation failure. Inner None is a genuine miss, the
    // only case in which XLOOKUP should evaluate its optional fallback.
    pub(super) fn xlookup(
        &mut self,
        key: Input,
        keys: &ReferenceArea,
        values: &ReferenceArea,
        depth: usize,
    ) -> Option<Option<Calculated>> {
        let (Some(a), Some(b)) = (keys.bounds, values.bounds) else {
            return self.deleted_reference();
        };
        let width = a.right - a.left;
        let height = a.bottom - a.top;
        if width != b.right - b.left || height != b.bottom - b.top || (width > 0 && height > 0) {
            self.error = Some(FormulaError::Value);
            return None;
        }
        let key = match key {
            Input::Text(s) => Key::Text(s.to_lowercase()),
            Input::Number(n) => Key::Number(n),
            Input::Boolean(b) => Key::Boolean(b),
            Input::Blank => Key::Number(0.),
            _ => return None,
        };
        let fetch = |this: &mut Self, x: usize, y: usize| {
            this.lookup_result(values.sheet, b.left + x, Some(b.top + y), depth)
                .map(Some)
        };
        if width == 0 {
            let index = self.lookup_column(keys.sheet, a.left)?;
            if let Some(exact) = &index.exact {
                let matched = exact
                    .get(&key.exact())
                    .and_then(|rows| rows.get(rows.partition_point(|r| *r < a.top)))
                    .filter(|r| **r <= a.bottom);
                return match matched {
                    Some(row) => fetch(self, 0, *row - a.top),
                    None => Some(None),
                };
            }
            let start = index.rows.partition_point(|r| *r < a.top);
            for (i, &row) in index.rows[start..]
                .iter()
                .take_while(|r| **r <= a.bottom)
                .enumerate()
            {
                self.check_work(i)?;
                let input =
                    super::Operands::criterion_cell(self, keys.sheet, &ref_at(a.left, row), depth)?;
                if key.compare(&input) == Some(Ordering::Equal) {
                    return fetch(self, 0, row - a.top);
                }
            }
        } else {
            for x in 0..=width {
                self.check_work(x)?;
                let input = super::Operands::criterion_cell(
                    self,
                    keys.sheet,
                    &ref_at(a.left + x, a.top),
                    depth,
                )?;
                if key.compare(&input) == Some(Ordering::Equal) {
                    return fetch(self, x, 0);
                }
            }
        }
        Some(None)
    }

    pub(super) fn vertical_lookup(
        &mut self,
        key: Input,
        area: &ReferenceArea,
        column: Input,
        mode: Input,
        depth: usize,
    ) -> Option<Calculated> {
        let Some(bounds) = area.bounds else {
            return self.deleted_reference();
        };
        let column = match column {
            Input::Number(n) => n.trunc(),
            Input::Text(t) => conditional::numeric(&t).unwrap_or(0.).trunc(),
            Input::Boolean(true) => 1.,
            _ => 0.,
        };
        if column < 1. {
            return self.lookup_error(FormulaError::Value);
        }
        if column > (bounds.right - bounds.left + 1) as f64 {
            return self.deleted_reference();
        }
        let approximate = match mode {
            Input::Boolean(b) => b,
            Input::Number(n) => n != 0.,
            Input::Blank => false,
            _ => return self.lookup_error(FormulaError::Value),
        };
        let key = match key {
            Input::Text(t) if t.encode_utf16().count() > 255 => {
                return self.lookup_error(FormulaError::Value);
            }
            Input::Text(t) => Key::Text(t.to_lowercase()),
            Input::Boolean(b) => Key::Boolean(b),
            Input::Number(n) => Key::Number(n),
            Input::Blank => Key::Number(0.),
            _ => return None,
        };
        let wildcard = match &key {
            Key::Text(s) if !approximate && s.contains(['*', '?', '~']) => {
                Some(conditional::pattern(s))
            }
            _ => None,
        };
        let index = self.lookup_column(area.sheet, bounds.left)?;
        if !approximate
            && wildcard.is_none()
            && let Some(by_key) = &index.exact
        {
            let row = by_key
                .get(&key.exact())
                .and_then(|rows| rows.get(rows.partition_point(|r| *r < bounds.top)))
                .filter(|r| **r <= bounds.bottom);
            return self.lookup_result(
                area.sheet,
                bounds.left + column as usize - 1,
                row.copied(),
                depth,
            );
        }
        let rows = &index.rows;
        let first = rows.partition_point(|row| *row < bounds.top);
        let mut matched = None;
        for (i, &row) in rows[first..]
            .iter()
            .take_while(|row| **row <= bounds.bottom)
            .enumerate()
        {
            self.check_work(i)?;
            let addr = ref_at(bounds.left, row);
            let input = self.current_input(area.sheet, &addr, depth)?;
            if let Input::Error(e) = &input {
                self.error = FormulaError::from_text(e);
                return None;
            }
            if let (Some(pattern), Input::Text(t)) = (&wildcard, &input) {
                if conditional::matches_pattern(pattern, t) {
                    matched = Some(row);
                    break;
                }
                continue;
            }
            match key.compare(&input) {
                Some(Ordering::Equal) if !approximate => {
                    matched = Some(row);
                    break;
                }
                Some(Ordering::Less | Ordering::Equal) if approximate => matched = Some(row),
                Some(Ordering::Greater) if approximate => break,
                _ => {}
            }
        }
        self.lookup_result(
            area.sheet,
            bounds.left + column as usize - 1,
            matched,
            depth,
        )
    }

    fn lookup_result(
        &mut self,
        sheet: usize,
        column: usize,
        matched: Option<usize>,
        depth: usize,
    ) -> Option<Calculated> {
        let Some(row) = matched else {
            return self.lookup_error(FormulaError::NotAvailable);
        };
        let addr = ref_at(column, row);
        let value = super::Operands::criterion_cell(self, sheet, &addr, depth)?;
        result(value)
    }
}

#[cfg(test)]
mod tests {
    use super::super::EvaluationCache;
    use crate::Workbook;
    use std::{cell::Cell, fs, io};

    #[test]
    fn interrupted_lookup_does_not_cache_a_partial_index_or_a_miss() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("报价.xlsx");
        fs::write(
            &src,
            include_bytes!("../../../tests/fixtures/lookup-quote.xlsx"),
        )?;
        let mut book = Workbook::open(&src)?;
        let catalog = (0..1024)
            .map(|n| format!("K{n}\t{n}"))
            .collect::<Vec<_>>()
            .join("\n");
        book.paste_values(1, "A7".parse()?, &catalog)?;
        book.set_formula(0, "G2", r#"VLOOKUP("K1023",'产品价目'!A7:B1030,2,FALSE)"#)?;
        book.set_formula(
            0,
            "H2",
            r#"IFNA(VLOOKUP("unknown*",'产品价目'!A7:B1030,2,FALSE),"待询价")"#,
        )?;
        let rev = book.calculation_revision();
        let sheet = &book.current.as_ref().unwrap().1;
        let mut cache = EvaluationCache::new(rev, 0, sheet, false, &|| Ok(()))?;
        // Warm the cross-sheet inputs, leaving the column lookup index cold.
        cache.evaluate(rev, 1, "B7", &|| Ok(()))?;
        for (addr, expected) in [("G2", "1023"), ("H2", "待询价")] {
            let polls = Cell::new(0);
            let stop = || {
                polls.set(polls.get() + 1);
                if polls.get() == 2 {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "取消"))
                } else {
                    Ok(())
                }
            };
            assert_eq!(
                cache.evaluate(rev, 0, addr, &stop).unwrap_err().kind(),
                io::ErrorKind::Interrupted
            );
            assert_eq!(
                cache
                    .evaluate(rev, 0, addr, &|| Ok(()))?
                    .map(|v| v.to_string())
                    .as_deref(),
                Some(expected)
            );
        }
        Ok(())
    }
}

//! Evaluate only the selected conditional branch. Both branches still contribute
//! references to structural edits and must parse as supported formulas.
use super::{Calculated, Input, Parser, Syntax, lookup};

impl<'a> Parser<'a, '_> {
    pub(super) fn if_error_args(&mut self, depth: usize, any: bool) -> Option<Calculated> {
        let start = self.rest;
        let primary = self.criterion_operand(depth);
        if primary.is_none() && self.eval.catch_error(any) {
            // Evaluation may stop before the comma, e.g. at VLOOKUP(...) * B2.
            self.skip_operand(start, depth)?;
            self.take(',').then_some(())?;
            return branch_value(self.criterion_operand(depth)?);
        }
        let value = branch_value(primary?)?;
        self.take(',').then_some(())?;
        self.skip_operand(self.rest, depth)?;
        Some(value)
    }

    pub(super) fn if_args(&mut self, depth: usize) -> Option<Calculated> {
        let left = self.criterion_operand(depth)?;
        self.rest = self.rest.trim_start();
        let op = ["<>", ">=", "<=", "=", ">", "<"]
            .into_iter()
            .find(|op| self.rest.starts_with(op));
        let selected = if let Some(op) = op {
            self.rest = &self.rest[op.len()..];
            let right = self.criterion_operand(depth)?;
            let ordering = compare(left, right)?;
            match op {
                "=" => ordering.is_eq(),
                "<>" => !ordering.is_eq(),
                ">" => ordering.is_gt(),
                "<" => ordering.is_lt(),
                ">=" => !ordering.is_lt(),
                _ => !ordering.is_gt(),
            }
        } else {
            match left {
                Input::Boolean(b) => b,
                Input::Number(n) => n != 0.,
                Input::Blank => false,
                _ => {
                    return self
                        .eval
                        .formula_error(super::FormulaError::Value)
                        .map(Calculated::Number);
                }
            }
        };
        self.take(',').then_some(())?;
        if selected {
            let value = lookup::result(self.criterion_operand(depth)?)?;
            if self.take(',') {
                self.skip_operand(self.rest, depth)?;
            }
            Some(value)
        } else {
            self.skip_operand(self.rest, depth)?;
            if self.take(',') {
                lookup::result(self.criterion_operand(depth)?)
            } else {
                Some(Calculated::Boolean(false))
            }
        }
    }

    pub(super) fn xlookup_args(&mut self, depth: usize) -> Option<Calculated> {
        let key = self.criterion_operand(depth)?;
        self.take(',').then_some(())?;
        let keys = self.area()?;
        self.take(',').then_some(())?;
        let values = self.area()?;
        let matched = self.eval.exact_lookup(key, &keys, &values, depth)?;
        let result = if self.take(',') {
            let fallback = if self.rest.trim_start().starts_with(',') {
                None
            } else if matched.is_some() {
                self.skip_operand(self.rest, depth)?;
                None
            } else {
                Some(lookup::result(self.criterion_operand(depth)?)?)
            };
            if self.take(',') {
                self.take('0').then_some(())?;
                if self.take(',') {
                    self.take('1').then_some(())?;
                }
            }
            matched.or(fallback)
        } else {
            matched
        };
        result.or_else(|| {
            self.eval
                .formula_error(super::FormulaError::NotAvailable)
                .map(Calculated::Number)
        })
    }

    fn skip_operand(&mut self, start: &'a str, depth: usize) -> Option<()> {
        let mut syntax = Syntax(self.eval.sheets());
        let mut parser = Parser {
            rest: start,
            sheet: self.sheet,
            eval: &mut syntax,
            references: self.references.as_deref_mut(),
        };
        parser.criterion_operand(depth)?;
        self.rest = parser.rest;
        Some(())
    }
}

fn branch_value(input: Input) -> Option<Calculated> {
    match input {
        Input::Blank => Some(Calculated::Text("".into())),
        other => lookup::result(other),
    }
}

// Excel's persisted spelling differs from the formula bar. Keep quoted text,
// sheet names and bracketed identifiers intact, including escaped quote pairs.
pub(in crate::workbook) fn spelling(expression: &str, stored: bool) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if !expression
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"IFNA") || w.eq_ignore_ascii_case(b"XLOO"))
    {
        return Cow::Borrowed(expression);
    }
    let mut output = String::new();
    let mut copied = 0;
    let mut chars = expression.char_indices().peekable();
    let mut quote = None;
    let mut brackets = 0usize;
    while let Some((offset, ch)) = chars.next() {
        if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            }
        } else if ch == '[' {
            brackets += 1;
        } else if ch == ']' {
            brackets = brackets.saturating_sub(1);
        } else if brackets != 0 {
            continue;
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if identifier(ch) {
            while chars.next_if(|(_, c)| identifier(*c)).is_some() {}
            let end = chars.peek().map_or(expression.len(), |(i, _)| *i);
            let word = &expression[offset..end];
            let (short, long) = if word.eq_ignore_ascii_case("XLOOKUP")
                || word.eq_ignore_ascii_case("_xlfn.XLOOKUP")
            {
                ("XLOOKUP", "_xlfn.XLOOKUP")
            } else {
                ("IFNA", "_xlfn.IFNA")
            };
            let (from, to) = if stored { (short, long) } else { (long, short) };
            if word.eq_ignore_ascii_case(from) && expression[end..].trim_start().starts_with('(') {
                output.push_str(&expression[copied..offset]);
                output.push_str(to);
                copied = end;
            }
        }
    }
    if copied == 0 {
        Cow::Borrowed(expression)
    } else {
        output.push_str(&expression[copied..]);
        Cow::Owned(output)
    }
}

fn identifier(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '.' | '_' | '\\')
}

fn compare(left: Input, right: Input) -> Option<std::cmp::Ordering> {
    use Input::*;
    match (left, right) {
        (Blank, Blank) => Some(std::cmp::Ordering::Equal),
        (Number(a), Number(b)) => a.partial_cmp(&b),
        (Blank, Number(b)) => 0_f64.partial_cmp(&b),
        (Number(a), Blank) => a.partial_cmp(&0.),
        (Text(a), Text(b)) => Some(a.to_lowercase().cmp(&b.to_lowercase())),
        (Text(a), Blank) => Some(a.as_ref().cmp("")),
        (Blank, Text(b)) => Some("".cmp(b.as_ref())),
        (Boolean(a), Boolean(b)) => Some(a.cmp(&b)),
        (Boolean(a), Blank) => Some(a.cmp(&false)),
        (Blank, Boolean(b)) => Some(false.cmp(&b)),
        (Number(_), Text(_) | Boolean(_)) | (Text(_), Boolean(_)) => Some(std::cmp::Ordering::Less),
        (Text(_) | Boolean(_), Number(_)) | (Boolean(_), Text(_)) => {
            Some(std::cmp::Ordering::Greater)
        }
        _ => None,
    }
}

//! Evaluate only the selected IFNA branch. Both branches still contribute
//! references to structural edits and must parse as supported formulas.
use super::{Calculated, Input, Parser, Syntax, lookup};

impl<'a> Parser<'a, '_> {
    pub(super) fn ifna_args(&mut self, depth: usize) -> Option<Calculated> {
        let start = self.rest;
        let primary = self.criterion_operand(depth);
        if primary.is_none() && self.eval.catch_not_available() {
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
        .any(|w| w.eq_ignore_ascii_case(b"IFNA"))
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
            let (from, to) = if stored {
                ("IFNA", "_xlfn.IFNA")
            } else {
                ("_xlfn.IFNA", "IFNA")
            };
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

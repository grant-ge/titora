//! Excel conditional aggregation over sparse, positionally aligned ranges.
use super::{Aggregate, Evaluator, Input, Parser, coordinates};
use crate::workbook::{Workbook, sparse::ref_at};
use std::{cmp::Ordering, collections::BTreeSet};

pub(super) fn function(name: &str) -> Option<(Option<Aggregate>, bool)> {
    let upper = name.to_ascii_uppercase();
    let (base, multiple) = upper
        .strip_suffix('S')
        .map_or((upper.as_str(), false), |s| (s, true));
    let kind = base.strip_suffix("IF")?;
    let aggregate = match kind {
        "COUNT" => None,
        "SUM" | "AVERAGE" => Some(Aggregate::named(kind)?),
        _ => return None,
    };
    Some((aggregate, multiple))
}

pub(super) struct ReferenceArea {
    pub(super) sheet: usize,
    pub(super) bounds: Option<Bounds>,
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) left: usize,
    pub(super) top: usize,
    pub(super) right: usize,
    pub(super) bottom: usize,
}

impl Bounds {
    fn size(self) -> (usize, usize) {
        (self.right - self.left + 1, self.bottom - self.top + 1)
    }
}

pub(super) struct Condition {
    range: ReferenceArea,
    criterion: Criterion,
}

impl Parser<'_, '_> {
    // Register both endpoints for structural edits, including reversed rectangles.
    pub(super) fn range_end(
        &mut self,
        sheet: usize,
        first: &str,
        after_first: usize,
    ) -> Option<String> {
        let (other_sheet, last) = self.reference(sheet)?;
        if sheet != other_sheet {
            return None;
        }
        if first != "#REF!"
            && last != "#REF!"
            && let Some(refs) = &mut self.references
        {
            let row = coordinates(first).1;
            let other = coordinates(&last).1;
            let a = after_first + row.to_string().len();
            let b = self.rest.len() + other.to_string().len();
            refs.get_mut(&a)?.paired = Some((b, other));
            refs.get_mut(&b)?.paired = Some((a, row));
        }
        Some(last)
    }
    pub(super) fn area(&mut self) -> Option<ReferenceArea> {
        let (sheet, first) = self.reference(self.sheet)?;
        let end = self.rest.len();
        let last = if self.take(':') {
            self.range_end(sheet, &first, end)?
        } else {
            first.clone()
        };
        let bounds = (first != "#REF!" && last != "#REF!").then(|| {
            let (x, y) = coordinates(&first);
            let (xx, yy) = coordinates(&last);
            Bounds {
                left: x.min(xx),
                top: y.min(yy),
                right: x.max(xx),
                bottom: y.max(yy),
            }
        });
        Some(ReferenceArea { sheet, bounds })
    }

    pub(super) fn criterion_operand(&mut self, depth: usize) -> Option<Input> {
        if self.rest.trim_start().starts_with('"') {
            let (text, rest) = super::quoted_text(self.rest)?;
            self.rest = rest;
            return Some(Input::Text(text.into()));
        }
        let text = self.rest.trim_start();
        for (name, value) in [("TRUE", true), ("FALSE", false)] {
            if text
                .get(..name.len())
                .is_some_and(|v| v.eq_ignore_ascii_case(name))
                && text[name.len()..]
                    .trim_start()
                    .starts_with(['&', ',', ')', '=', '<', '>'])
            {
                self.rest = &text[name.len()..];
                return Some(Input::Boolean(value));
            }
        }
        let start = self.rest;
        if let Some((sheet, addr)) = self.reference(self.sheet)
            && self
                .rest
                .trim_start()
                .starts_with(['&', ',', ')', '=', '<', '>'])
        {
            return self.eval.criterion_cell(sheet, &addr, depth);
        }
        self.rest = start;
        self.scalar_expression(depth)
            .map(super::Calculated::into_input)
    }

    fn condition(&mut self, depth: usize) -> Option<Condition> {
        let range = self.area()?;
        if !self.take(',') {
            return None;
        }
        let mut operand = self.criterion_operand(depth)?;
        if self.take('&') {
            let mut text = criterion_text(operand)?;
            loop {
                text.push_str(&criterion_text(self.criterion_operand(depth)?)?);
                if !self.take('&') {
                    break;
                }
            }
            operand = Input::Text(text.into());
        }
        Some(Condition {
            range,
            criterion: Criterion::new(operand)?,
        })
    }

    pub(super) fn conditional_args(
        &mut self,
        aggregate: Option<Aggregate>,
        depth: usize,
    ) -> Option<f64> {
        let condition = self.condition(depth)?;
        let explicit_sum = if aggregate.is_some() && self.take(',') {
            Some(self.area()?)
        } else {
            None
        };
        let values = aggregate.map(|a| (a, explicit_sum.as_ref().unwrap_or(&condition.range)));
        self.eval
            .conditional_result(std::slice::from_ref(&condition), values, false, depth)
    }

    pub(super) fn multi_conditional_args(
        &mut self,
        aggregate: Option<Aggregate>,
        depth: usize,
    ) -> Option<f64> {
        let sum = if aggregate.is_some() {
            let area = self.area()?;
            self.take(',').then_some(())?;
            Some(area)
        } else {
            None
        };
        let mut conditions = vec![self.condition(depth)?];
        while self.take(',') {
            if conditions.len() == 127 {
                return None;
            }
            conditions.push(self.condition(depth)?);
        }
        // Collect references even for an imported formula whose shape was broken by a row edit.
        if self.references.is_none() {
            let mut sizes = sum
                .iter()
                .chain(conditions.iter().map(|c| &c.range))
                .filter_map(|area| area.bounds.map(Bounds::size));
            if let Some(first) = sizes.next()
                && sizes.any(|other| other != first)
            {
                return None;
            }
        }
        self.eval
            .conditional_result(&conditions, aggregate.zip(sum.as_ref()), true, depth)
    }
}

fn criterion_text(input: Input) -> Option<String> {
    match input {
        Input::Number(n) => Some(n.to_string()),
        Input::Text(t) => Some(t.to_string()),
        Input::Boolean(b) => Some(if b { "TRUE" } else { "FALSE" }.into()),
        Input::Blank => Some(String::new()),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Compare {
    Equal,
    Different,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Compare {
    fn accepts(self, order: Ordering) -> bool {
        match self {
            Self::Equal => order.is_eq(),
            Self::Different => !order.is_eq(),
            Self::Less => order.is_lt(),
            Self::LessEqual => order.is_le(),
            Self::Greater => order.is_gt(),
            Self::GreaterEqual => order.is_ge(),
        }
    }
}

pub(super) enum PatternChar {
    Many,
    One,
    Literal(char),
}

pub(super) fn pattern(text: &str) -> Vec<PatternChar> {
    let lower = text.to_lowercase();
    let mut chars = lower.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(c) = chars.next() {
        let token = match c {
            '*' => PatternChar::Many,
            '?' => PatternChar::One,
            '~' if matches!(chars.peek(), Some('~' | '*' | '?')) => {
                PatternChar::Literal(chars.next().unwrap())
            }
            other => PatternChar::Literal(other),
        };
        tokens.push(token);
    }
    tokens
}

// Retry only from the most recent star; no recursion or exponential branching.
pub(super) fn matches_pattern(tokens: &[PatternChar], value: &str) -> bool {
    let chars: Vec<_> = value.chars().flat_map(char::to_lowercase).collect();
    let (mut i, mut j) = (0, 0);
    let mut star = None;
    while j < chars.len() {
        match tokens.get(i) {
            Some(PatternChar::Many) => {
                i += 1;
                star = Some((i, j));
            }
            Some(PatternChar::One) => {
                i += 1;
                j += 1;
            }
            Some(PatternChar::Literal(c)) if *c == chars[j] => {
                i += 1;
                j += 1;
            }
            _ => match star {
                Some((resume, previous)) => {
                    i = resume;
                    j = previous + 1;
                    star = Some((resume, j));
                }
                None => return false,
            },
        }
    }
    tokens[i..].iter().all(|t| matches!(t, PatternChar::Many))
}

enum Target {
    Number(f64),
    Text(Vec<PatternChar>),
    Blank,
    Boolean(bool),
    Error(String),
}
pub(super) struct Criterion {
    cmp: Compare,
    target: Target,
}

pub(super) fn numeric(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    let (digits, scale) = trimmed
        .strip_suffix('%')
        .map_or((trimmed, 1.), |s| (s, 100.));
    digits
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v / scale)
}

impl Criterion {
    fn new(input: Input) -> Option<Self> {
        let mut cmp = Compare::Equal;
        let target = match input {
            Input::Number(n) => Target::Number(n),
            Input::Blank => Target::Number(0.),
            Input::Boolean(b) => Target::Boolean(b),
            Input::Text(text) => {
                if text.encode_utf16().count() > 255 {
                    return None;
                }
                let mut operand = text.as_ref();
                for (prefix, op) in [
                    ("<>", Compare::Different),
                    ("<=", Compare::LessEqual),
                    (">=", Compare::GreaterEqual),
                    ("<", Compare::Less),
                    (">", Compare::Greater),
                    ("=", Compare::Equal),
                ] {
                    if let Some(rest) = operand.strip_prefix(prefix) {
                        cmp = op;
                        operand = rest;
                        break;
                    }
                }
                if let Some(n) = numeric(operand) {
                    Target::Number(n)
                } else if operand.eq_ignore_ascii_case("TRUE")
                    || operand.eq_ignore_ascii_case("FALSE")
                {
                    Target::Boolean(operand.eq_ignore_ascii_case("TRUE"))
                } else if !matches!(cmp, Compare::Equal | Compare::Different) {
                    return None;
                } else if operand.is_empty() {
                    Target::Blank
                } else if matches!(
                    operand,
                    "#REF!" | "#N/A" | "#VALUE!" | "#DIV/0!" | "#NUM!" | "#NAME?" | "#NULL!"
                ) {
                    Target::Error(operand.into())
                } else {
                    Target::Text(pattern(operand))
                }
            }
            _ => return None,
        };
        Some(Self { cmp, target })
    }
    fn matches(&self, cell: &Input) -> bool {
        let different = self.cmp == Compare::Different;
        match (&self.target, cell) {
            (Target::Number(n), Input::Number(v)) => self
                .cmp
                .accepts(v.partial_cmp(n).expect("finite workbook numbers")),
            (Target::Number(n), Input::Text(t)) if self.cmp == Compare::Equal => {
                numeric(t) == Some(*n)
            }
            (Target::Boolean(b), Input::Boolean(v)) => self.cmp.accepts(v.cmp(b)),
            (Target::Blank, Input::Blank) => !different,
            (Target::Blank, Input::Text(s)) => s.is_empty() != different,
            (Target::Text(tokens), Input::Text(t)) => matches_pattern(tokens, t) != different,
            (Target::Error(needle), Input::Error(e)) => (e.as_ref() == needle) != different,
            _ => different,
        }
    }
}

#[derive(Clone, Copy)]
enum MatchMode {
    Standard,
    AverageIf,
    AverageIfs,
}

impl MatchMode {
    fn accepts(self, criterion: &Criterion, cell: &Input) -> bool {
        match (self, cell, &criterion.target) {
            (Self::AverageIf, Input::Boolean(_), _) => false,
            (Self::AverageIfs, Input::Blank, Target::Number(_)) => {
                criterion.matches(&Input::Number(0.))
            }
            (Self::AverageIfs, Input::Boolean(b), Target::Number(_)) => {
                criterion.matches(&Input::Number(f64::from(*b)))
            }
            _ => criterion.matches(cell),
        }
    }
}

impl Evaluator<'_> {
    pub(super) fn current_input(
        &mut self,
        sheet: usize,
        addr: &str,
        depth: usize,
    ) -> Option<Input> {
        match self.load(sheet)?.get(addr).map(Input::resolved) {
            Some(Input::Formula(..)) => {
                let previous = self.error.take();
                let value = self.scalar_value(sheet, addr, depth);
                let error = std::mem::replace(&mut self.error, previous);
                if let Some(error) = error {
                    Some(Input::Error(error.text().into()))
                } else {
                    value.map(super::Calculated::into_input)
                }
            }
            Some(Input::Unavailable | Input::Date) => None,
            stored => Some(stored.cloned().unwrap_or(Input::Blank)),
        }
    }

    fn matches_offset(
        &mut self,
        conditions: &[Condition],
        mode: MatchMode,
        col: usize,
        row: usize,
        depth: usize,
    ) -> Option<bool> {
        let mut known = true;
        for condition in conditions {
            let area = &condition.range;
            let bounds = area.bounds?;
            let addr = ref_at(bounds.left + col, bounds.top + row);
            match self.current_input(area.sheet, &addr, depth) {
                Some(value) if !mode.accepts(&condition.criterion, &value) => return Some(false),
                None => known = false,
                _ => {}
            }
        }
        known.then_some(true)
    }

    pub(super) fn conditional_total(
        &mut self,
        conditions: &[Condition],
        values: Option<(Aggregate, &ReferenceArea)>,
        multiple: bool,
        depth: usize,
    ) -> Option<f64> {
        if conditions.iter().any(|c| c.range.bounds.is_none()) {
            return self.deleted_reference();
        }
        let (width, height) = conditions.first()?.range.bounds?.size();
        if let Some((mut aggregate, sum)) = values {
            let Some(bounds) = sum.bounds else {
                return self.deleted_reference();
            };
            // SUMIF allows a single anchor. SUMIFS requires identical rectangle sizes.
            let right = bounds.left + width - 1;
            let bottom = bounds.top + height - 1;
            if right > Workbook::MAX_COLUMNS || bottom > Workbook::MAX_ROWS {
                return self.deleted_reference();
            }
            let mode = match (&aggregate, multiple) {
                (Aggregate::Average { .. }, true) => MatchMode::AverageIfs,
                (Aggregate::Average { .. }, false) => MatchMode::AverageIf,
                _ => MatchMode::Standard,
            };
            let cells = self.load(sum.sheet)?.clone();

            self.visit_inputs(
                &cells,
                bounds.left,
                bounds.top,
                right,
                bottom,
                |eval, addr, input, col, row| {
                    let input = input.resolved();
                    if matches!(input, Input::Blank | Input::Text(_))
                        || (!multiple && matches!(input, Input::Boolean(_)))
                    {
                        return Some(());
                    }
                    if eval.matches_offset(
                        conditions,
                        mode,
                        col - bounds.left,
                        row - bounds.top,
                        depth,
                    )? {
                        eval.add_cell_number(&mut aggregate, sum.sheet, addr, depth, multiple)?;
                    }
                    Some(())
                },
            )?;
            return aggregate.finish(self);
        }

        // A condition that rejects blanks can only match stored positions in its range.
        // If every condition accepts blanks, all unoccupied offsets already contribute one.
        let anchor = conditions
            .iter()
            .position(|c| !c.criterion.matches(&Input::Blank));
        let mut count = if anchor.is_none() {
            width as u64 * height as u64
        } else {
            0
        };
        let mut visited = BTreeSet::new();
        for (index, condition) in conditions.iter().enumerate() {
            if anchor.is_some_and(|anchor| index != anchor) {
                continue;
            }
            let area = &condition.range;
            let bounds = area.bounds?;
            let cells = self.load(area.sheet)?.clone();
            self.visit_inputs(
                &cells,
                bounds.left,
                bounds.top,
                bounds.right,
                bounds.bottom,
                |eval, _, _, col, row| {
                    let offset = (col - bounds.left, row - bounds.top);
                    if anchor.is_none() {
                        if conditions.len() > 1 && !visited.insert(offset) {
                            return Some(());
                        }
                        count -= 1;
                    }
                    count += u64::from(eval.matches_offset(
                        conditions,
                        MatchMode::Standard,
                        offset.0,
                        offset.1,
                        depth,
                    )?);
                    Some(())
                },
            )?;
        }
        Some(count as f64)
    }
}

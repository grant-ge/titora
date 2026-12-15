//! Numeric formulas evaluated against a single revision of the local workbook.
use super::{
    Cell, CellValue, Edit, FormulaType, Item, Package, Sheet, SheetInfo, Workbook, address,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

#[derive(Clone, Debug)]
pub(super) enum Calculated {
    Number(f64),
    Text(Arc<str>),
    Boolean(bool),
    Error(FormulaError),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FormulaError {
    Reference,
    DivisionByZero,
    NotAvailable,
    Value,
    Name,
    Number,
    Null,
}

impl FormulaError {
    fn from_text(text: &str) -> Option<Self> {
        match text {
            "#N/A" => Some(Self::NotAvailable),
            "#VALUE!" => Some(Self::Value),
            "#NAME?" => Some(Self::Name),
            "#NUM!" => Some(Self::Number),
            "#NULL!" => Some(Self::Null),
            "#REF!" => Some(Self::Reference),
            "#DIV/0!" => Some(Self::DivisionByZero),
            _ => None,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Self::NotAvailable => "#N/A",
            Self::Value => "#VALUE!",
            Self::Name => "#NAME?",
            Self::Number => "#NUM!",
            Self::Null => "#NULL!",
            Self::Reference => "#REF!",
            Self::DivisionByZero => "#DIV/0!",
        }
    }
}

impl std::fmt::Display for Calculated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(value) => write!(f, "{value}"),
            Self::Text(t) => f.write_str(t),
            Self::Boolean(b) => f.write_str(if *b { "TRUE" } else { "FALSE" }),
            Self::Error(error) => f.write_str(error.text()),
        }
    }
}

impl Calculated {
    pub(super) fn kind(&self) -> FormulaType {
        match self {
            Self::Number(_) => FormulaType::Numeric,
            Self::Text(_) => FormulaType::Text,
            Self::Boolean(_) => FormulaType::Boolean,
            Self::Error(_) => FormulaType::Error,
        }
    }

    pub(super) fn xml_value(&self) -> String {
        match self {
            Self::Text(t) => super::text::xml_value(t),
            Self::Boolean(b) => u8::from(*b).to_string(),
            other => other.to_string(),
        }
    }

    fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Boolean(b) => Some(f64::from(*b)),
            _ => None,
        }
    }

    fn into_input(self) -> Input {
        match self {
            Self::Number(n) => Input::Number(n),
            Self::Boolean(b) => Input::Boolean(b),
            Self::Text(t) => Input::Text(t),
            Self::Error(e) => Input::Error(e.text().into()),
        }
    }
}

mod conditional;
mod ifna;
mod lookup;
use conditional::{Condition, ReferenceArea};
pub(super) use ifna::spelling;

#[derive(Clone)]
enum Input {
    Error(Arc<str>),
    Number(f64),
    Blank,
    Date,
    Boolean(bool),
    Text(Arc<str>),
    Formula(Arc<str>, Option<Box<Input>>),
    Unavailable,
}
impl Input {
    fn resolved(&self) -> &Self {
        match self {
            Self::Formula(_, Some(cached)) => cached,
            other => other,
        }
    }

    fn from_cell(cell: &Cell, use_saved: bool) -> Self {
        match &cell.value {
            CellValue::Number(n) if n.is_finite() => Self::Number(*n),
            CellValue::Error(e) => Self::Error(Arc::from(e.as_str())),
            CellValue::Boolean(b) => Self::Boolean(*b),
            CellValue::Blank => Self::Blank,
            CellValue::Date(_) => Self::Date,
            CellValue::Text(text) => Self::Text(Arc::from(text.as_str())),
            CellValue::Formula { expression, cached } => {
                if use_saved && let Some(value) = cached {
                    let input = match cell.formula_type {
                        FormulaType::Numeric => value
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .map_or(Self::Unavailable, Self::Number),
                        FormulaType::Text => Self::Text(value.as_str().into()),
                        FormulaType::Boolean => Self::Boolean(value == "TRUE"),
                        FormulaType::Error => Self::Error(value.as_str().into()),
                        FormulaType::Date => Self::Date,
                        FormulaType::Other => Self::Unavailable,
                    };
                    Self::Formula(expression.as_str().into(), Some(Box::new(input)))
                } else if let Some((text, rest)) = quoted_text(expression)
                    && rest.trim().is_empty()
                {
                    Self::Formula(
                        expression.as_str().into(),
                        Some(Box::new(Self::Text(text.into()))),
                    )
                } else if !cell.value_tag.is_empty() {
                    Self::Formula(expression.as_str().into(), None)
                } else {
                    Self::Unavailable
                }
            }
            _ => Self::Unavailable,
        }
    }
}
fn quoted_text(input: &str) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut rest = input.trim_start().strip_prefix('"')?;
    loop {
        let (part, after) = rest.split_once('"')?;
        value.push_str(part);
        if let Some(next) = after.strip_prefix('"') {
            value.push('"');
            rest = next;
        } else {
            return Some((value, after));
        }
    }
}

type Inputs = BTreeMap<String, Input>;
use super::sort::SheetChanges;
type Edits = BTreeMap<usize, BTreeMap<String, Edit>>;

#[derive(Clone, Copy)]
pub(super) struct Revision<'a> {
    pub(super) package: &'a Package,
    pub(super) sheets: &'a [SheetInfo],
    pub(super) strings: &'a [Item],
    pub(super) edits: &'a Edits,
    pub(super) changes: SheetChanges<'a>,
}

impl Workbook {
    pub(super) fn calculation_revision(&self) -> Revision<'_> {
        Revision {
            package: &self.package,
            sheets: &self.sheets,
            strings: &self.strings,
            edits: &self.edits,
            changes: SheetChanges {
                filters: &self.filters,
                sorts: &self.sorts,
            },
        }
    }
}

struct Evaluator<'a> {
    check: &'a dyn Fn() -> io::Result<()>,
    revision: Revision<'a>,
    cache: &'a mut EvaluationCache,
    error: Option<FormulaError>,
    active: BTreeSet<(usize, String)>,
    load_error: Option<io::Error>,
    depth_limits: usize,
}

fn inputs(
    sheet: &Sheet,
    edits: Option<&BTreeMap<String, Edit>>,
    use_saved: bool,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Inputs> {
    let mut values = Inputs::new();
    for (i, (addr, cell)) in sheet.cells.iter().enumerate() {
        if i.is_multiple_of(256) {
            check()?;
        }
        values.insert(addr.clone(), Input::from_cell(cell, use_saved));
    }
    for (i, (addr, edit)) in edits.into_iter().flatten().enumerate() {
        if i.is_multiple_of(256) {
            check()?;
        }
        let value = match edit {
            Edit::Blank { .. } => Input::Blank,
            Edit::Number(n) => Input::Number(*n),
            Edit::Text { text, .. } => Input::Text(Arc::from(text.as_str())),
            Edit::Formula { expression } => Input::Formula(Arc::from(expression.as_str()), None),
        };
        values.insert(addr.clone(), value);
    }
    Ok(values)
}
pub(super) struct EvaluationCache {
    use_saved: bool,
    grouped: BTreeSet<usize>,
    visible: BTreeMap<usize, super::VisibleAxis>,
    names: BTreeMap<String, usize>,
    loaded: BTreeMap<usize, Arc<Inputs>>,
    lookup_columns: BTreeMap<(usize, usize), Arc<lookup::LookupColumn>>,
    known: BTreeMap<(usize, String), Option<Calculated>>,
}

impl EvaluationCache {
    pub(super) fn new(
        revision: Revision<'_>,
        index: usize,
        sheet: &Sheet,
        use_saved: bool,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Self> {
        Ok(Self {
            use_saved,
            grouped: BTreeSet::new(),
            visible: BTreeMap::from([(index, sheet.visibility.rows.clone())]),
            names: revision
                .sheets
                .iter()
                .enumerate()
                .map(|(i, s)| (s.name.to_lowercase(), i))
                .collect(),
            loaded: BTreeMap::from([(
                index,
                Arc::new(inputs(sheet, revision.edits.get(&index), use_saved, check)?),
            )]),
            lookup_columns: BTreeMap::new(),
            known: BTreeMap::new(),
        })
    }

    fn evaluator<'a>(
        &'a mut self,
        revision: Revision<'a>,
        check: &'a dyn Fn() -> io::Result<()>,
    ) -> Evaluator<'a> {
        Evaluator {
            check,
            revision,
            cache: self,
            error: None,
            active: BTreeSet::new(),
            load_error: None,
            depth_limits: 0,
        }
    }

    pub(super) fn evaluate(
        &mut self,
        revision: Revision<'_>,
        index: usize,
        addr: &str,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Option<Calculated>> {
        self.evaluator(revision, check).calculate(index, addr)
    }
}

impl Sheet {
    pub(super) fn recalculate(
        &self,
        index: usize,
        revision: Revision<'_>,
    ) -> io::Result<BTreeMap<String, Option<Calculated>>> {
        if self.grouped {
            return Err(super::invalid(crate::i18n::tr(
                "工作表含组合公式，无法可靠更新公式缓存",
            )));
        }
        let mut results = BTreeMap::new();
        let mut formulas: BTreeSet<_> = self
            .cells
            .iter()
            .filter(|(_, cell)| matches!(cell.value, CellValue::Formula { .. }))
            .map(|(addr, _)| addr)
            .collect();
        formulas.extend(
            revision
                .edits
                .get(&index)
                .into_iter()
                .flatten()
                .filter(|(_, v)| matches!(v, Edit::Formula { .. }))
                .map(|(addr, _)| addr),
        );
        if formulas.is_empty() {
            return Ok(results);
        }
        let mut cache = EvaluationCache::new(revision, index, self, false, &|| Ok(()))?;
        let mut eval = cache.evaluator(revision, &|| Ok(()));
        for addr in formulas {
            results.insert(addr.clone(), eval.calculate(index, addr)?);
        }
        Ok(results)
    }
}
pub(super) fn coordinates(addr: &str) -> (usize, usize) {
    let split = addr.bytes().take_while(u8::is_ascii_uppercase).count();
    let col = addr[..split]
        .bytes()
        .fold(0, |n, b| n * 26 + usize::from(b - b'A' + 1));
    (col, addr[split..].parse().expect("validated cell address"))
}
impl Evaluator<'_> {
    fn check_work(&mut self, offset: usize) -> Option<()> {
        if offset.is_multiple_of(256)
            && let Err(error) = (self.check)()
        {
            self.load_error = Some(error);
            return None;
        }
        Some(())
    }
    // For a small rectangle, probe addresses directly. For a large sparse range,
    // visit only stored cells, keeping work bounded by the smaller representation.
    fn visit_inputs(
        &mut self,
        cells: &Inputs,
        left: usize,
        top: usize,
        right: usize,
        bottom: usize,
        mut visit: impl FnMut(&mut Self, &str, &Input, usize, usize) -> Option<()>,
    ) -> Option<()> {
        if (right - left + 1).saturating_mul(bottom - top + 1) <= cells.len() {
            for row in top..=bottom {
                for col in left..=right {
                    self.check_work((row - top) * (right - left + 1) + col - left)?;
                    let addr = super::sparse::ref_at(col, row);
                    if let Some(input) = cells.get(&addr) {
                        visit(self, &addr, input, col, row)?;
                    }
                }
            }
        } else {
            for (i, (addr, input)) in cells.iter().enumerate() {
                self.check_work(i)?;
                let (col, row) = coordinates(addr);
                if (left..=right).contains(&col) && (top..=bottom).contains(&row) {
                    visit(self, addr, input, col, row)?;
                }
            }
        }
        Some(())
    }
    fn calculate(&mut self, index: usize, addr: &str) -> io::Result<Option<Calculated>> {
        self.error = None;
        let value = self.scalar_value(index, addr, 0);
        if let Some(error) = self.load_error.take() {
            return Err(error);
        }
        Ok(self.error.map(Calculated::Error).or(value))
    }

    fn deleted_reference<T>(&mut self) -> Option<T> {
        self.error = Some(FormulaError::Reference);
        None
    }
    fn load(&mut self, index: usize) -> Option<&Arc<Inputs>> {
        if self.load_error.is_some() || self.cache.grouped.contains(&index) {
            return None;
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = self.cache.loaded.entry(index) {
            let parsed = self
                .revision
                .package
                .read_xml_checked(&self.revision.sheets[index].part, self.check)
                .and_then(|xml| {
                    self.revision
                        .changes
                        .apply(index, xml, self.revision.strings)
                })
                .and_then(|xml| Sheet::parse_checked(&xml, self.revision.strings, self.check));
            match parsed {
                Ok(sheet) if sheet.grouped && self.cache.use_saved => {
                    self.cache.grouped.insert(index);
                    return None;
                }
                Ok(sheet) if sheet.grouped => {
                    self.load_error = Some(super::invalid(crate::ui_format!(
                        "引用的工作表「{}」含组合公式",
                        "Referenced worksheet “{}” contains grouped formulas",
                        self.revision.sheets[index].name
                    )));
                    return None;
                }
                Ok(sheet) => {
                    self.cache
                        .visible
                        .insert(index, sheet.visibility.rows.clone());
                    let values = inputs(
                        &sheet,
                        self.revision.edits.get(&index),
                        self.cache.use_saved,
                        self.check,
                    );
                    match values {
                        Ok(values) => {
                            entry.insert(Arc::new(values));
                        }
                        Err(error) => {
                            self.load_error = Some(error);
                            return None;
                        }
                    }
                }
                Err(error) => {
                    self.load_error = Some(error);
                    return None;
                }
            }
        }
        self.cache.loaded.get(&index)
    }
}

enum Aggregate {
    Sum(f64),
    Min(Option<f64>),
    Max(Option<f64>),
    Average { sum: f64, count: usize },
    Count { nonempty: bool, count: usize },
}

impl Aggregate {
    fn named(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "COUNT" | "COUNTA" => Some(Self::Count {
                nonempty: name.eq_ignore_ascii_case("COUNTA"),
                count: 0,
            }),
            "SUM" => Some(Self::Sum(0.)),
            "MIN" => Some(Self::Min(None)),
            "MAX" => Some(Self::Max(None)),
            "AVERAGE" => Some(Self::Average { sum: 0., count: 0 }),
            _ => None,
        }
    }
    fn add(&mut self, value: f64) {
        match self {
            Self::Count { count, .. } => *count += 1,
            Self::Sum(sum) => *sum += value,
            Self::Min(v) => *v = Some(v.map_or(value, |n| n.min(value))),
            Self::Max(v) => *v = Some(v.map_or(value, |n| n.max(value))),
            Self::Average { sum, count } => {
                *sum += value;
                *count += 1;
            }
        }
    }
    fn finish(self, eval: &mut dyn Operands) -> Option<f64> {
        let value = match self {
            Self::Count { count, .. } => count as f64,
            Self::Sum(sum) => sum,
            Self::Min(v) | Self::Max(v) => v.unwrap_or(0.),
            Self::Average { count: 0, .. } => {
                return eval.formula_error(FormulaError::DivisionByZero);
            }
            Self::Average { sum, count } => sum / count as f64,
        };
        eval.result(value)
    }
}

trait Operands {
    fn sheets(&self) -> &[SheetInfo];
    fn catch_error(&mut self, _any: bool) -> bool {
        false
    }
    fn formula_error(&mut self, error: FormulaError) -> Option<f64>;
    fn sheet_index(&self, name: &str) -> Option<usize>;
    fn exact_lookup(
        &mut self,
        _key: Input,
        _keys: &ReferenceArea,
        _values: &ReferenceArea,
        _depth: usize,
    ) -> Option<Option<Calculated>> {
        Some(Some(Calculated::Number(1.)))
    }
    fn lookup(
        &mut self,
        key: Input,
        area: &ReferenceArea,
        column: Input,
        mode: Input,
        depth: usize,
    ) -> Option<Calculated>;
    fn add_range(
        &mut self,
        aggregate: &mut Aggregate,
        sheet: usize,
        first: &str,
        last: &str,
        depth: usize,
        visible_only: bool,
    ) -> Option<()>;
    fn criterion_cell(&mut self, sheet: usize, addr: &str, depth: usize) -> Option<Input>;
    fn conditional_result(
        &mut self,
        conditions: &[Condition],
        values: Option<(Aggregate, &ReferenceArea)>,
        multiple: bool,
        depth: usize,
    ) -> Option<f64>;

    fn counted_error_tail<'a>(&mut self, _: &'a str, _: usize, _: usize) -> Option<&'a str> {
        None
    }
    fn too_deep(&mut self) {}
    fn result(&self, value: f64) -> Option<f64> {
        value.is_finite().then_some(value)
    }
}

struct Syntax<'a>(&'a [SheetInfo]);
impl Operands for Syntax<'_> {
    fn sheets(&self) -> &[SheetInfo] {
        self.0
    }
    fn sheet_index(&self, name: &str) -> Option<usize> {
        self.0
            .iter()
            .position(|s| s.name.to_lowercase() == name.to_lowercase())
    }
    fn lookup(
        &mut self,
        _: Input,
        _: &ReferenceArea,
        _: Input,
        _: Input,
        _: usize,
    ) -> Option<Calculated> {
        Some(Calculated::Number(1.))
    }
    fn add_range(
        &mut self,
        total: &mut Aggregate,
        _: usize,
        _: &str,
        _: &str,
        _: usize,
        _: bool,
    ) -> Option<()> {
        total.add(1.);
        Some(())
    }
    fn criterion_cell(&mut self, _: usize, _: &str, _: usize) -> Option<Input> {
        Some(Input::Number(1.))
    }
    fn conditional_result(
        &mut self,
        _: &[Condition],
        _: Option<(Aggregate, &ReferenceArea)>,
        _: bool,
        _: usize,
    ) -> Option<f64> {
        Some(1.)
    }
    fn formula_error(&mut self, _: FormulaError) -> Option<f64> {
        Some(1.)
    }
    // Syntax does not depend on whether the current inputs yield a finite result.
    fn result(&self, _: f64) -> Option<f64> {
        Some(1.)
    }
}

pub(super) fn validate(expression: &str, sheet: usize, sheets: &[SheetInfo]) -> io::Result<()> {
    let mut parser = Parser {
        rest: expression,
        sheet,
        eval: &mut Syntax(sheets),
        references: None,
    };
    if parser.scalar_expression(0).is_some() && parser.rest.trim().is_empty() {
        Ok(())
    } else {
        Err(super::invalid(crate::i18n::tr(
            "请检查公式、工作表名称和引用；当前支持算术、百分比、SUM、COUNT、COUNTA、COUNTIF、SUMIF、COUNTIFS、SUMIFS、AVERAGEIF、AVERAGEIFS、MIN、MAX、AVERAGE、ROUND、ROUNDUP、ROUNDDOWN、VLOOKUP、XLOOKUP、IF、IFERROR、IFNA、NA 和可见行 SUBTOTAL(101/102/103/104/105/109)",
        )))
    }
}

/// Shift relative A1 row references by the physical row displacement. The parser
/// reports only reference tokens, leaving names, sheet qualifiers and numeric literals intact.
pub(super) fn move_rows(
    expression: &str,
    sheet: usize,
    sheets: &[SheetInfo],
    displacement: isize,
) -> io::Result<String> {
    rewrite_rows(expression, sheet, sheets, |_, fixed, _| {
        if fixed { 0 } else { displacement }
    })
}

/// Row insertion moves the referenced cell even when the formula uses an absolute address.
pub(super) fn insert_row(
    expression: &str,
    sheet: usize,
    sheets: &[SheetInfo],
    target: usize,
    at: usize,
) -> io::Result<String> {
    rewrite_rows(expression, sheet, sheets, |index, _, row| {
        isize::from(index == target && row >= at)
    })
}

/// Shift the column token of each parsed reference, including absolute columns.
/// Sheet names, row numbers and occurrences of the same letters in functions stay intact.
pub(super) fn insert_column(
    expression: &str,
    sheet: usize,
    sheets: &[SheetInfo],
    target: usize,
    at: usize,
) -> io::Result<String> {
    let mut out = expression.to_owned();
    for (suffix, reference) in cell_references(expression, sheet, sheets)? {
        if reference.sheet != target {
            continue;
        }
        let index = reference.column;
        if index >= at {
            if index == super::Workbook::MAX_COLUMNS {
                return Err(super::invalid(crate::i18n::tr("插列后公式引用超出 XFD 列")));
            }
            reference.write_column(expression, suffix, index + 1, &mut out);
        }
    }
    Ok(out)
}

struct CellReference {
    column: usize,
    begin: usize,
    paired: Option<(usize, usize)>, // other endpoint: suffix length and physical row
    digits: usize,
    sheet: usize,
    fixed: bool,
}

impl CellReference {
    fn write_column(&self, expression: &str, suffix: usize, index: usize, out: &mut String) {
        let cell = expression.len() - self.begin;
        let start = cell + usize::from(expression.as_bytes()[cell] == b'$');
        let span = start..expression.len() - suffix - usize::from(self.fixed);
        let mut letters = super::sparse::column_letters(index);
        if expression[span.clone()]
            .bytes()
            .all(|c| c.is_ascii_lowercase())
        {
            letters.make_ascii_lowercase();
        }
        out.replace_range(span, &letters);
    }
}

fn rewrite_rows(
    expression: &str,
    sheet: usize,
    sheets: &[SheetInfo],
    displacement: impl Fn(usize, bool, usize) -> isize,
) -> io::Result<String> {
    let rows = cell_references(expression, sheet, sheets)?;
    let mut out = expression.to_owned();
    for (suffix, reference) in rows {
        let start = expression.len() - suffix;
        let span = start..start + reference.digits;
        let row: usize = expression[span.clone()].parse().map_err(super::invalid)?;
        let displacement = displacement(reference.sheet, reference.fixed, row);
        if displacement == 0 {
            continue;
        }
        let moved = row
            .checked_add_signed(displacement)
            .filter(|n| (1..=super::Workbook::MAX_ROWS).contains(n))
            .ok_or_else(|| super::invalid(crate::i18n::tr("移动后公式引用将超出工作表行范围")))?;
        out.replace_range(span, &moved.to_string());
    }
    Ok(out)
}

fn cell_references(
    expression: &str,
    sheet: usize,
    sheets: &[SheetInfo],
) -> io::Result<BTreeMap<usize, CellReference>> {
    let mut rows = BTreeMap::new();
    let mut parser = Parser {
        rest: expression,
        sheet,
        eval: &mut Syntax(sheets),
        references: Some(&mut rows),
    };
    if parser.scalar_expression(0).is_none() || !parser.rest.trim().is_empty() {
        return Err(super::invalid(crate::i18n::tr(
            "此公式含暂不支持的表达式，无法调整其引用",
        )));
    }
    Ok(rows)
}

/// Patch parsed A1 references from right to left. A range survives if any of
/// its coordinates on the edited axis survive, in either endpoint order.
pub(super) fn delete_references(
    expression: &str,
    sheet: usize,
    sheets: &[SheetInfo],
    target: usize,
    change: super::structure::AxisEdit,
) -> io::Result<String> {
    let refs = cell_references(expression, sheet, sheets)?;
    let mut out = expression.to_owned();
    for (&suffix, item) in &refs {
        if item.sheet != target {
            continue;
        }
        let digits = expression.len() - suffix..expression.len() - suffix + item.digits;
        let row = expression[digits.clone()]
            .parse::<usize>()
            .map_err(super::invalid)?;
        let coordinate = if change.column() { item.column } else { row };
        let next = if let Some((other, other_row)) = item.paired {
            let end = if change.column() {
                refs[&other].column
            } else {
                other_row
            };
            match change.interval(coordinate, end)? {
                Some((next, _)) => next,
                None => {
                    if other > suffix {
                        out.replace_range(
                            expression.len() - refs[&other].begin..digits.end,
                            "#REF!",
                        );
                    }
                    continue;
                }
            }
        } else if let Some(next) = change.map(coordinate)? {
            next
        } else {
            out.replace_range(expression.len() - item.begin..digits.end, "#REF!");
            continue;
        };
        if next != coordinate {
            if change.column() {
                item.write_column(expression, suffix, next, &mut out);
            } else {
                out.replace_range(digits, &next.to_string());
            }
        }
    }
    Ok(out)
}

impl Evaluator<'_> {
    fn scalar_value(&mut self, sheet: usize, addr: &str, depth: usize) -> Option<Calculated> {
        if addr == "#REF!" {
            return self.deleted_reference();
        }
        let expression = match self.load(sheet)?.get(addr).map(Input::resolved) {
            Some(Input::Number(n)) => return Some(Calculated::Number(*n)),
            Some(Input::Boolean(b)) => return Some(Calculated::Boolean(*b)),
            Some(Input::Error(e)) => {
                self.error = FormulaError::from_text(e);
                return None;
            }
            Some(Input::Text(t)) => return Some(Calculated::Text(t.clone())),
            Some(Input::Date | Input::Unavailable) => return None,
            None | Some(Input::Blank) => return Some(Calculated::Number(0.)),
            Some(Input::Formula(expr, _)) => expr,
        };
        let expression = expression.clone();
        let key = (sheet, addr.to_owned());
        if let Some(value) = self.cache.known.get(&key) {
            return match value.clone() {
                Some(Calculated::Error(error)) => {
                    self.error = Some(error);
                    None
                }
                other => other,
            };
        }
        if !self.active.insert(key.clone()) {
            return None;
        }
        let limits = self.depth_limits;
        let previous_error = self.error.take();
        let mut parser = Parser {
            rest: expression.trim(),
            sheet,
            eval: self,
            references: None,
        };
        let result = parser
            .scalar_expression(depth + 1)
            .filter(|_| parser.rest.trim().is_empty());
        // Evaluation stops at the first error. An unparsed, unsupported tail still needs
        // Excel to recalculate it, so do not publish a partial result as a known error.
        if self.error.is_some() && validate(&expression, sheet, self.revision.sheets).is_err() {
            self.error = None;
        }
        self.active.remove(&key);
        if self.depth_limits == limits && self.load_error.is_none() {
            self.cache.known.insert(
                key,
                self.error.map(Calculated::Error).or_else(|| result.clone()),
            );
        }
        self.error = previous_error.or(self.error);
        result
    }
    fn add_cell_number(
        &mut self,
        aggregate: &mut Aggregate,
        sheet: usize,
        addr: &str,
        depth: usize,
        include_boolean: bool,
    ) -> Option<()> {
        match self.scalar_value(sheet, addr, depth)? {
            Calculated::Number(n) => aggregate.add(n),
            Calculated::Boolean(b) if include_boolean => aggregate.add(f64::from(b)),
            _ => {}
        }
        Some(())
    }
}

impl Operands for Evaluator<'_> {
    fn sheets(&self) -> &[SheetInfo] {
        self.revision.sheets
    }
    fn catch_error(&mut self, any: bool) -> bool {
        if self.load_error.is_none()
            && (matches!(self.error, Some(FormulaError::NotAvailable))
                || (any && self.error.is_some()))
        {
            self.error = None;
            true
        } else {
            false
        }
    }
    fn exact_lookup(
        &mut self,
        key: Input,
        keys: &ReferenceArea,
        values: &ReferenceArea,
        depth: usize,
    ) -> Option<Option<Calculated>> {
        self.xlookup(key, keys, values, depth)
    }
    fn lookup(
        &mut self,
        key: Input,
        area: &ReferenceArea,
        column: Input,
        mode: Input,
        depth: usize,
    ) -> Option<Calculated> {
        self.vertical_lookup(key, area, column, mode, depth)
    }
    fn sheet_index(&self, name: &str) -> Option<usize> {
        self.cache.names.get(&name.to_lowercase()).copied()
    }
    fn criterion_cell(&mut self, sheet: usize, addr: &str, depth: usize) -> Option<Input> {
        if addr == "#REF!" {
            return self.deleted_reference();
        }
        match self.current_input(sheet, addr, depth)? {
            Input::Error(e) => {
                self.error = FormulaError::from_text(&e);
                None
            }
            value => Some(value),
        }
    }
    fn conditional_result(
        &mut self,
        conditions: &[Condition],
        values: Option<(Aggregate, &ReferenceArea)>,
        multiple: bool,
        depth: usize,
    ) -> Option<f64> {
        self.conditional_total(conditions, values, multiple, depth)
    }
    fn formula_error(&mut self, error: FormulaError) -> Option<f64> {
        self.error = Some(error);
        None
    }
    fn counted_error_tail<'a>(
        &mut self,
        start: &'a str,
        sheet: usize,
        depth: usize,
    ) -> Option<&'a str> {
        // An error may have stopped evaluation midway through an argument.
        // Only count it if the rest of that argument is supported syntax.
        self.error.take()?;
        let mut syntax = Syntax(self.revision.sheets);
        let mut parser = Parser {
            rest: start,
            sheet,
            eval: &mut syntax,
            references: None,
        };
        parser.expression(depth)?;
        Some(parser.rest)
    }
    fn too_deep(&mut self) {
        self.depth_limits += 1;
    }
    fn add_range(
        &mut self,
        aggregate: &mut Aggregate,
        sheet: usize,
        first: &str,
        last: &str,
        depth: usize,
        visible_only: bool,
    ) -> Option<()> {
        if first == "#REF!" || last == "#REF!" {
            return self.deleted_reference();
        }
        let (x1, y1) = coordinates(first);
        let (x2, y2) = coordinates(last);
        let cells = self.load(sheet)?.clone();
        let visible = self.cache.visible.get(&sheet)?.clone();
        self.visit_inputs(
            &cells,
            x1.min(x2),
            y1.min(y2),
            x1.max(x2),
            y1.max(y2),
            |eval, addr, input, _, row| {
                if visible_only {
                    if !visible.contains(row) {
                        return Some(());
                    }
                    if let Input::Formula(expr, _) = input
                        && nested_subtotal(expr)?
                    {
                        return Some(());
                    }
                }
                if let Aggregate::Count { nonempty, count } = aggregate {
                    let value = match input.resolved() {
                        Input::Formula(..) => eval.current_input(sheet, addr, depth)?,
                        stored => stored.clone(),
                    };
                    *count += usize::from(match value {
                        Input::Number(_) | Input::Date => true,
                        Input::Boolean(_) | Input::Text(_) | Input::Error(_) => *nonempty,
                        Input::Blank => false,
                        _ => return None,
                    });
                    return Some(());
                }
                match input.resolved() {
                    Input::Blank | Input::Text(_) | Input::Boolean(_) => {}
                    Input::Number(value) => aggregate.add(*value),
                    _ => eval.add_cell_number(aggregate, sheet, addr, depth, false)?,
                }
                Some(())
            },
        )
    }
}
// Skip a direct subtotal within a subtotal range. If it occurs inside an
// unsupported composite expression, withhold the cache rather than double-count.
fn nested_subtotal(expr: &str) -> Option<bool> {
    let expr = expr.trim();
    let mut quote = None;
    let mut direct = false;
    let mut depth = 0usize;
    for (i, ch) in expr.char_indices() {
        if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            's' | 'S'
                if expr[i..]
                    .get(..8)
                    .is_some_and(|s| s.eq_ignore_ascii_case("SUBTOTAL"))
                    && expr[i + 8..].trim_start().starts_with('(') =>
            {
                if i != 0 && !direct {
                    return None;
                }
                direct = true;
            }
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if direct && depth == 0 {
                    return expr[i + 1..].trim().is_empty().then_some(true);
                }
            }
            _ => {}
        }
    }
    if !direct {
        return Some(false);
    }
    None
}

struct Parser<'a, 'b> {
    rest: &'a str,
    sheet: usize,
    eval: &'b mut dyn Operands,
    references: Option<&'b mut BTreeMap<usize, CellReference>>,
}
impl Parser<'_, '_> {
    fn take(&mut self, token: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn reference(&mut self, default_sheet: usize) -> Option<(usize, String)> {
        let mut start = self.rest.trim_start();
        let mut sheet = default_sheet;
        let qualified = if let Some(mut tail) = start.strip_prefix('\'') {
            let mut name = String::new();
            loop {
                let (segment, after) = tail.split_once('\'')?;
                name.push_str(segment);
                if let Some(next) = after.strip_prefix('\'') {
                    name.push('\'');
                    tail = next;
                } else {
                    break Some((name, after.strip_prefix('!')?));
                }
            }
        } else {
            let end = start
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(start.len());
            start[end..]
                .strip_prefix('!')
                .map(|after| (start[..end].to_owned(), after))
        };
        if let Some((name, after)) = qualified {
            if name.is_empty() || name.contains(['[', ']', ':']) {
                return None;
            }
            sheet = self.eval.sheet_index(&name)?;
            start = after;
        }
        if let Some(rest) = start.strip_prefix("#REF!") {
            self.rest = rest;
            return Some((sheet, "#REF!".into()));
        }
        let begin = start.len();
        let col = start.strip_prefix('$').unwrap_or(start);
        let n = col.bytes().take_while(u8::is_ascii_alphabetic).count();
        if !(1..=3).contains(&n) {
            return None;
        }
        let row = col[n..].strip_prefix('$').unwrap_or(&col[n..]);
        let digits = row.bytes().take_while(u8::is_ascii_digit).count();
        let addr = address(&format!("{}{}", &col[..n], &row[..digits])).ok()?;
        if let Some(rows) = &mut self.references {
            rows.insert(
                row.len(),
                CellReference {
                    column: coordinates(&addr).0,
                    begin,
                    paired: None,
                    digits,
                    sheet,
                    fixed: col[n..].starts_with('$'),
                },
            );
        }
        self.rest = &row[digits..];
        Some((sheet, addr))
    }
    fn expression(&mut self, depth: usize) -> Option<f64> {
        self.scalar_expression(depth)?.as_number()
    }
    fn scalar_expression(&mut self, depth: usize) -> Option<Calculated> {
        if depth >= 128 {
            self.eval.too_deep();
            return None;
        }
        let mut lhs = self.product(depth)?;
        loop {
            let subtract = if self.take('+') {
                false
            } else if self.take('-') {
                true
            } else {
                return Some(lhs);
            };
            let right = self.product(depth)?.as_number()?;
            let left = lhs.as_number()?;
            lhs = Calculated::Number(self.eval.result(if subtract {
                left - right
            } else {
                left + right
            })?);
        }
    }
    fn product(&mut self, depth: usize) -> Option<Calculated> {
        let mut lhs = self.factor(depth)?;
        loop {
            let divide = if self.take('*') {
                false
            } else if self.take('/') {
                true
            } else {
                return Some(lhs);
            };
            let right = self.factor(depth)?.as_number()?;
            let left = lhs.as_number()?;
            let value = if !divide {
                left * right
            } else if right == 0. {
                self.eval.formula_error(FormulaError::DivisionByZero)?
            } else {
                left / right
            };
            lhs = Calculated::Number(self.eval.result(value)?);
        }
    }
    fn factor(&mut self, depth: usize) -> Option<Calculated> {
        let mut negative = false;
        let mut signed = false;
        loop {
            if self.take('-') {
                negative = !negative;
            } else if !self.take('+') {
                break;
            }
            signed = true;
        }
        let mut value = if self.take('(') {
            let v = self.scalar_expression(depth + 1)?;
            self.take(')').then_some(v)?
        } else if self.rest.starts_with('#') && !self.rest.starts_with("#REF!") {
            let literal = ["#N/A", "#VALUE!", "#NUM!", "#DIV/0!", "#NULL!", "#NAME?"]
                .into_iter()
                .find(|token| self.rest.starts_with(token))?;
            self.rest = &self.rest[literal.len()..];
            Calculated::Number(self.eval.formula_error(FormulaError::from_text(literal)?)?)
        } else if let Some((sheet, addr)) = self.reference(self.sheet) {
            let input = self.eval.criterion_cell(sheet, &addr, depth)?;
            lookup::result(input)?
        } else {
            let name_len = self
                .rest
                .bytes()
                .take_while(|b| b.is_ascii_alphabetic() || matches!(b, b'.' | b'_'))
                .count();
            if name_len == 0 {
                Calculated::Number(self.number()?)
            } else {
                let (name, rest) = self.rest.split_at(name_len);
                self.rest = rest;
                if !self.take('(') {
                    return None;
                }
                if depth + 1 >= 128 {
                    self.eval.too_deep();
                    return None;
                }
                if name.eq_ignore_ascii_case("IFNA") || name.eq_ignore_ascii_case("_xlfn.IFNA") {
                    let result = self.if_error_args(depth + 1, false)?;
                    self.take(')').then_some(result)?
                } else if name.eq_ignore_ascii_case("IFERROR") {
                    let result = self.if_error_args(depth + 1, true)?;
                    self.take(')').then_some(result)?
                } else if name.eq_ignore_ascii_case("IF") {
                    let result = self.if_args(depth + 1)?;
                    self.take(')').then_some(result)?
                } else if name.eq_ignore_ascii_case("XLOOKUP")
                    || name.eq_ignore_ascii_case("_xlfn.XLOOKUP")
                {
                    let result = self.xlookup_args(depth + 1)?;
                    self.take(')').then_some(result)?
                } else if name.eq_ignore_ascii_case("NA") {
                    self.take(')').then_some(())?;
                    Calculated::Number(self.eval.formula_error(FormulaError::NotAvailable)?)
                } else if name.eq_ignore_ascii_case("VLOOKUP") {
                    let result = self.lookup_args(depth + 1)?;
                    self.take(')').then_some(result)?
                } else {
                    let result = if let Some(total) = Aggregate::named(name) {
                        self.aggregate(total, depth + 1, false)?
                    } else if let Some((aggregate, multiple)) = conditional::function(name) {
                        if multiple {
                            self.multi_conditional_args(aggregate, depth + 1)?
                        } else {
                            self.conditional_args(aggregate, depth + 1)?
                        }
                    } else if name.eq_ignore_ascii_case("SUBTOTAL") {
                        let (code, rest) = self.rest.split_once(',')?;
                        let total = match code.trim() {
                            "101" => Aggregate::Average { sum: 0., count: 0 },
                            "102" | "103" => Aggregate::Count {
                                nonempty: code.trim() == "103",
                                count: 0,
                            },
                            "104" => Aggregate::Max(None),
                            "105" => Aggregate::Min(None),
                            "109" => Aggregate::Sum(0.),
                            _ => return None,
                        };
                        self.rest = rest;
                        self.aggregate(total, depth + 1, true)?
                    } else if let Some(mode) = Rounding::named(name) {
                        let value = self.expression(depth + 1)?;
                        if !self.take(',') {
                            return None;
                        }
                        mode.apply(value, self.expression(depth + 1)?)?
                    } else {
                        return None;
                    };
                    self.take(')').then_some(Calculated::Number(result))?
                }
            }
        };
        if signed {
            let n = value.as_number()?;
            value = Calculated::Number(if negative { -n } else { n });
        }
        while self.take('%') {
            value = Calculated::Number(value.as_number()? / 100.);
        }
        Some(value)
    }
    fn aggregate(&mut self, mut total: Aggregate, depth: usize, visible_only: bool) -> Option<f64> {
        let counting = matches!(total, Aggregate::Count { .. });
        if counting && !visible_only && self.rest.trim_start().starts_with(')') {
            return Some(0.);
        }
        let mut arguments = 0;
        loop {
            arguments += 1;
            if counting && arguments > 255 {
                return None;
            }
            let start = self.rest;
            if let Some((sheet, first)) = self.reference(self.sheet) {
                let after_first = self.rest.len();
                if self.take(':') {
                    let last = self.range_end(sheet, &first, after_first)?;
                    self.eval
                        .add_range(&mut total, sheet, &first, &last, depth, visible_only)?;
                } else if self.rest.trim_start().starts_with([',', ')']) {
                    if first == "#REF!" && counting && !visible_only {
                        if let Aggregate::Count {
                            nonempty: true,
                            ref mut count,
                        } = total
                        {
                            *count += 1;
                        }
                    } else {
                        self.eval.add_range(
                            &mut total,
                            sheet,
                            &first,
                            &first,
                            depth,
                            visible_only,
                        )?;
                    }
                } else {
                    if visible_only {
                        return None;
                    }
                    self.rest = start;
                    self.aggregate_scalar(&mut total, depth)?;
                }
            } else {
                if visible_only {
                    return None;
                }
                self.aggregate_scalar(&mut total, depth)?;
            }
            if !self.take(',') {
                return total.finish(self.eval);
            }
        }
    }
    fn aggregate_scalar(&mut self, total: &mut Aggregate, depth: usize) -> Option<()> {
        let Aggregate::Count { nonempty, count } = total else {
            total.add(self.expression(depth)?);
            return Some(());
        };
        let start = self.rest.trim_start();
        for literal in ["#DIV/0!", "#VALUE!", "#N/A", "#NAME?", "#NUM!", "#NULL!"] {
            if let Some(tail) = start.strip_prefix(literal)
                && tail.trim_start().starts_with([',', ')'])
            {
                self.rest = tail;
                *count += usize::from(*nonempty);
                return Some(());
            }
        }
        let include = match self.criterion_operand(depth) {
            Some(Input::Text(t)) => *nonempty || conditional::numeric(&t).is_some(),
            Some(Input::Number(_) | Input::Boolean(_)) => true,
            None => {
                self.rest = self.eval.counted_error_tail(start, self.sheet, depth)?;
                *nonempty
            }
            _ => return None,
        };
        *count += usize::from(include);
        Some(())
    }
    fn number(&mut self) -> Option<f64> {
        let start = self.rest;
        let mut n = start
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        if start[n..].starts_with(['e', 'E']) {
            n += 1;
            if start[n..].starts_with(['+', '-']) {
                n += 1;
            }
            n += start[n..].bytes().take_while(u8::is_ascii_digit).count();
        }
        let v: f64 = start[..n].parse().ok()?;
        self.rest = &start[n..];
        v.is_finite().then_some(v)
    }
}

enum Rounding {
    Nearest,
    AwayFromZero,
    TowardZero,
}

impl Rounding {
    fn named(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("ROUND") {
            Some(Self::Nearest)
        } else if name.eq_ignore_ascii_case("ROUNDUP") {
            Some(Self::AwayFromZero)
        } else if name.eq_ignore_ascii_case("ROUNDDOWN") {
            Some(Self::TowardZero)
        } else {
            None
        }
    }

    fn apply(self, value: f64, digits: f64) -> Option<f64> {
        if value == 0. {
            return Some(0.);
        }
        // Move the decimal point in decimal notation so 1.005 stays on the
        // half-cent boundary. Directed rounding also needs to disregard binary
        // arithmetic residue at Excel's 15 significant decimal digits.
        let text = match self {
            Self::Nearest => format!("{value:e}"),
            _ => format!("{value:.14e}"),
        };
        let (mantissa, exponent) = text.split_once('e')?;
        let exponent: i32 = exponent.parse().ok()?;
        let digits = digits.trunc();
        if digits >= f64::from(16 - exponent) {
            return Some(value);
        }
        if digits < f64::from(-1 - exponent) {
            return match self {
                Self::AwayFromZero if digits >= -308. => {
                    let unit: f64 = format!("1e{}", -(digits as i32)).parse().ok()?;
                    Some(unit.copysign(value))
                }
                Self::AwayFromZero => None,
                _ => Some(0.),
            };
        }
        let shift = digits as i32;
        let scaled: f64 = format!("{mantissa}e{}", exponent + shift).parse().ok()?;
        let rounded = match self {
            Self::Nearest => scaled.round(),
            Self::AwayFromZero => scaled.abs().ceil().copysign(scaled),
            Self::TowardZero => scaled.trunc(),
        };
        if rounded == 0. {
            return Some(0.);
        }
        let text = format!("{rounded:e}");
        let (mantissa, exponent) = text.split_once('e')?;
        let exponent: i32 = exponent.parse().ok()?;
        let result: f64 = format!("{mantissa}e{}", exponent - shift).parse().ok()?;
        result.is_finite().then_some(result)
    }
}

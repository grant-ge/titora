//! Edit value and numeric comparison filters while keeping unrelated worksheet XML intact.
use super::{CellRange, CellValue, Workbook, attr, enabled, invalid, ns_is, sparse, spreadsheet};
use quick_xml::{NsReader, Reader, events::Event};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    ops::Range,
};

mod area;
pub(super) mod number;
mod rows;
mod table;
pub(super) use area::filter_name_patch;
use number::{Comparison, Numeric};
pub use table::TableFilter;

pub(super) type Edits = BTreeMap<usize, std::sync::Arc<Edit>>;

pub(super) const EXT: &str = "{BA503323-3978-49C9-81EF-E90988A88932}";
pub(super) const TABLE_MANUAL_EXT: &str = "{ACAA2843-55FF-4CE2-B3E2-64235CCF73BC}";
pub(super) const ROW_NS: &str = "urn:docone:worksheet:filter-rows:v1";

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Values {
    items: BTreeSet<String>,
    blank: bool,
}

impl Values {
    fn folded(&self) -> Self {
        Self {
            items: self.items.iter().map(|v| v.to_lowercase()).collect(),
            blank: self.blank,
        }
    }
    fn matches(&self, value: &CellValue) -> io::Result<bool> {
        match value {
            CellValue::Blank => Ok(self.blank),
            CellValue::Text(s) if s.is_empty() => Ok(self.blank),
            CellValue::Text(s) => Ok(self.items.contains(&s.to_lowercase())),
            _ => Err(invalid(crate::i18n::tr(
                "此列含数字、日期或公式；当前仅支持文本和空白的值筛选",
            ))),
        }
    }
}

// Absolute worksheet columns. Multiple values within a column are alternatives;
// a row must satisfy every active column.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Criterion {
    Text(Values),
    Number(Numeric),
}

type Conditions = Vec<(usize, Criterion)>;

fn folded(columns: &Conditions) -> Conditions {
    columns
        .iter()
        .map(|(col, v)| {
            (
                *col,
                match v {
                    Criterion::Text(v) => Criterion::Text(v.folded()),
                    other => other.clone(),
                },
            )
        })
        .collect()
}

fn matches_row(
    columns: &Conditions,
    row: usize,
    sheet: &super::Sheet,
    edits: Option<&BTreeMap<String, super::Edit>>,
    calculated: Option<&BTreeMap<String, Option<super::formula::Calculated>>>,
) -> io::Result<bool> {
    let mut passes = true;
    for (column, values) in columns {
        let addr = sparse::ref_at(*column, row);
        let changed = edits.and_then(|m| m.get(&addr)).map(super::Edit::value);
        let cell = changed
            .as_ref()
            .or_else(|| sheet.cells.get(&addr).map(|c| &c.value));
        // Validate even a column whose preceding test already excluded this row.
        let value = cell.unwrap_or(&CellValue::Blank);
        passes &= match values {
            Criterion::Text(v) => v.matches(value)?,
            Criterion::Number(rule) => match value {
                CellValue::Number(n) if n.is_finite() => rule.matches(*n),
                CellValue::Formula { cached, .. } => {
                    let unavailable = || {
                        invalid(crate::ui_format!(
                            "{addr} 的公式缺少可靠数值，未更改筛选",
                            "Formula at {addr} has no reliable numeric result. Filter unchanged."
                        ))
                    };
                    if changed.is_none()
                        && sheet
                            .cells
                            .get(&addr)
                            .is_some_and(|c| c.value_tag.is_empty())
                    {
                        false
                    } else if let Some(results) = calculated {
                        match results.get(&addr).cloned().flatten() {
                            Some(super::formula::Calculated::Number(n)) => rule.matches(n),
                            Some(_) => false,
                            None if changed.is_none()
                                && sheet.cells.get(&addr).is_some_and(|c| {
                                    matches!(
                                        c.formula_type,
                                        super::FormulaType::Text | super::FormulaType::Boolean
                                    )
                                }) =>
                            {
                                false
                            }
                            None => return Err(unavailable()),
                        }
                    } else if sheet
                        .cells
                        .get(&addr)
                        .is_some_and(|c| c.formula_type != super::FormulaType::Numeric)
                    {
                        false
                    } else {
                        let n = cached
                            .as_ref()
                            .and_then(|v| v.parse::<f64>().ok())
                            .filter(|v| v.is_finite())
                            .ok_or_else(unavailable)?;
                        rule.matches(n)
                    }
                }
                _ => false,
            },
        };
    }
    Ok(passes)
}

#[derive(Clone, Debug)]
pub enum TextFilter {
    Number(String),
    Equals(String),
    Selected {
        values: BTreeSet<String>,
        blank: bool,
    },
    Blank,
    Reapply,
    Clear,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct CriteriaEdit {
    range: CellRange,
    column: usize,
    #[serde(default)]
    columns: Conditions,
    hidden: BTreeSet<usize>,
    manual: BTreeSet<usize>,
    uncertain: BTreeSet<usize>,
    // Filter exclusions coinciding with manual or ambiguous hides at the last application.
    // Older drafts and markers did not distinguish these overlapping causes.
    #[serde(default)]
    both: Option<BTreeSet<usize>>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(from = "StoredEdit")]
pub(super) struct Edit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) created_range: Option<CellRange>,
    filter: Option<CriteriaEdit>,
    rows: rows::Bands,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    table_manual: Option<rows::Bands>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum StoredEdit {
    Legacy(StoredCriteriaEdit),
    Current {
        #[serde(default)]
        created_range: Option<CellRange>,
        filter: Option<StoredCriteriaEdit>,
        rows: rows::Bands,
        #[serde(default)]
        table_manual: Option<rows::Bands>,
    },
}
// Earlier drafts stored one condition alongside the selected column.
#[derive(serde::Deserialize)]
struct StoredCriteriaEdit {
    #[serde(flatten)]
    edit: CriteriaEdit,
    criteria: Option<Values>,
}

impl From<StoredCriteriaEdit> for CriteriaEdit {
    fn from(stored: StoredCriteriaEdit) -> Self {
        let mut edit = stored.edit;
        if let Some(values) = stored.criteria {
            edit.columns.push((edit.column, Criterion::Text(values)));
        }
        edit
    }
}

impl From<StoredEdit> for Edit {
    fn from(edit: StoredEdit) -> Self {
        match edit {
            StoredEdit::Legacy(filter) => Self {
                created_range: None,
                filter: Some(filter.into()),
                rows: Default::default(),
                table_manual: None,
            },
            StoredEdit::Current {
                created_range,
                filter,
                rows,
                table_manual,
            } => Self {
                created_range,
                filter: filter.map(Into::into),
                rows,
                table_manual,
            },
        }
    }
}
impl Edit {
    pub fn memory(&self) -> usize {
        self.rows.memory()
            + self.table_manual.as_ref().map_or(0, |b| b.memory())
            + self.filter.as_ref().map_or(0, CriteriaEdit::memory)
    }
    pub fn validate(&self) -> io::Result<()> {
        if let Some(bands) = &self.table_manual {
            bands.validate(None)?;
        }
        // With a new area, older manual bands are the baseline under the filter.
        // New manual changes inside it are tracked in CriteriaEdit.
        let range = self.filter.as_ref().map(|f| f.range);
        if let Some(created) = self.created_range {
            area::validate_range(created)?;
            if range.is_some_and(|r| r != created) {
                return Err(invalid(crate::i18n::tr("筛选草稿的区域不一致")));
            }
            self.rows.validate(None)?;
        } else {
            self.rows.validate(range)?;
        }
        if let Some(filter) = &self.filter {
            filter.validate()?;
        }
        Ok(())
    }
}

impl CriteriaEdit {
    pub fn selection(&self) -> io::Result<CellRange> {
        sparse::ref_at(self.column, self.range.top_left().0).parse()
    }
    pub fn memory(&self) -> usize {
        (self.hidden.len()
            + self.manual.len()
            + self.uncertain.len()
            + self.both.as_ref().map_or(0, BTreeSet::len))
            * 2
            * std::mem::size_of::<usize>()
            + self
                .columns
                .iter()
                .map(|(_, v)| match v {
                    Criterion::Text(v) => v.items.iter().map(String::len).sum(),
                    Criterion::Number(v) => v.comparisons.len() * std::mem::size_of::<Comparison>(),
                })
                .sum::<usize>()
    }
    pub fn validate(&self) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        for (column, values) in &self.columns {
            if !(self.range.top_left().1..=self.range.bottom_right().1).contains(column)
                || !seen.insert(column)
            {
                return Err(invalid(crate::i18n::tr("筛选草稿的列重复或超出范围")));
            }
            match values {
                Criterion::Text(v) => {
                    for value in &v.items {
                        super::text::validate(value)?;
                    }
                }
                Criterion::Number(v) if !v.valid() => {
                    return Err(invalid(crate::i18n::tr("筛选草稿的数值条件无效")));
                }
                _ => {}
            }
        }
        let (header, first) = self.range.top_left();
        let (last, end) = self.range.bottom_right();
        if !(first..=end).contains(&self.column)
            || self.both.as_ref().is_some_and(|set| {
                set.iter()
                    .any(|n| !self.manual.contains(n) && !self.uncertain.contains(n))
            })
            || !self.manual.is_subset(&self.hidden)
            || !self.uncertain.is_subset(&self.hidden)
            || !self.uncertain.is_disjoint(&self.manual)
            || self.hidden.iter().any(|n| *n <= header || *n > last)
        {
            return Err(invalid(crate::i18n::tr("筛选草稿超出工作表区域")));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Node {
    tag: Vec<u8>,
    start: usize,
    open_end: usize,
    close: usize,
    end: usize,
    prefix: String,
}
impl AsRef<[u8]> for Node {
    fn as_ref(&self) -> &[u8] {
        &self.tag
    }
}
impl Node {
    fn span(&self) -> Range<usize> {
        self.start..self.end
    }
    fn child(&self, xml: &str, content: String) -> (Range<usize>, String) {
        if self.open_end == self.end {
            let start = &xml[self.start..self.open_end - 2];
            let name = std::str::from_utf8(&self.tag).expect("known worksheet element");
            (
                self.span(),
                format!("{start}>{content}</{}{name}>", self.prefix),
            )
        } else {
            (self.close..self.close, content)
        }
    }
}

struct Row {
    tag: Range<usize>,
    hidden: bool,
    keep: bool,
    zero_height: bool,
}
struct ColumnNode {
    element: Node,
    values: Option<Node>,
    button_settings: bool,
}

#[derive(Default)]
struct Layout {
    default_hidden: bool,
    area_insert: usize,
    tables: bool,
    table_ids: BTreeSet<String>,
    table_range: Option<CellRange>,
    table_manual: rows::Bands,
    manual_marker: Option<Node>,
    table_name: String,
    table_conditions: std::sync::Arc<[(Option<usize>, String)]>,
    both: Option<BTreeSet<usize>>,
    root: Option<Node>,
    props: Option<Node>,
    sheet_data: Option<Node>,
    rows: BTreeMap<usize, Row>,
    filter: Option<Node>,
    range: Option<CellRange>,
    conditions: BTreeMap<usize, ColumnNode>,
    sort_start: Option<usize>,
    table_sort: Option<Node>,
    filter_sort: Option<Node>,
    columns: Conditions,
    extensions: Option<Node>,
    marker: Option<Node>,
    owned: BTreeSet<usize>,
    manual: BTreeSet<usize>,
    uncertain: BTreeSet<usize>,
}

fn ordinary_only() -> io::Error {
    invalid(crate::i18n::tr(
        "此筛选包含暂不支持的设置，已保留原条件。当前支持文本、空白和数值比较筛选",
    ))
}

impl Layout {
    fn ownership(
        &self,
        row: usize,
        source: &Row,
        old: &Conditions,
        sheet: &super::Sheet,
    ) -> io::Result<(bool, bool)> {
        if self.manual.contains(&row) {
            return Ok((true, false));
        }
        if self.uncertain.contains(&row) {
            return Ok((false, true));
        }
        if self.owned.contains(&row) {
            return Ok((false, false));
        }
        if source.keep {
            return Ok((true, false));
        }
        let passes = matches_row(old, row, sheet, None, None)?;
        Ok((passes, !passes))
    }
    fn read(xml: &str) -> io::Result<Self> {
        let out = Self::scan(xml, true)?;
        if out.tables {
            return Err(invalid(crate::i18n::tr(
                "含结构化表的工作表暂时保留文件中的筛选视图",
            )));
        }
        if out.range.is_none() || out.filter.is_none() {
            return Err(invalid(crate::i18n::tr("请先打开带工作表筛选区域的报价单")));
        }
        Ok(out)
    }
    fn scan(xml: &str, read_filter: bool) -> io::Result<Self> {
        Self::scan_part(xml, read_filter, b"worksheet")
    }
    fn scan_part(xml: &str, read_filter: bool, root: &[u8]) -> io::Result<Self> {
        let mut out = Self::default();
        let mut reader = NsReader::from_str(xml);
        let mut stack: Vec<Node> = Vec::new();
        let mut summary =
            (root == b"table" && !read_filter).then(super::visibility::Builder::default);
        let mut previous = 0;
        let mut in_marker = false;
        let mut in_table_manual = false;
        let mut current_column = None;
        let mut value_node = None;
        let mut button_settings = false;
        loop {
            let start = reader.buffer_position() as usize;
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            let sheet = spreadsheet(&ns);
            let own = ns_is(&ns, ROW_NS.as_bytes());
            let end = reader.buffer_position() as usize;
            let empty = matches!(event, Event::Empty(_));
            let depth = stack.len();
            let parent = stack.last().map(|n| n.tag.as_slice()).unwrap_or_default();
            let node = match event {
                Event::Start(e) | Event::Empty(e) => {
                    let local = e.local_name();
                    let tag: &[u8] = if sheet { local.as_ref() } else { b"?" };
                    let in_filter = stack.get(1).is_some_and(|n| n.tag == b"autoFilter");
                    if (in_filter || (depth == 1 && tag == b"autoFilter"))
                        && let Some(summary) = &mut summary
                    {
                        summary.filter_element(&stack, tag, &e)?;
                    }
                    let in_sort = stack.get(2).is_some_and(|n| n.tag == b"sortState");
                    if in_filter && read_filter && !in_sort {
                        match (depth, parent, tag) {
                            (2, b"autoFilter", b"sortState") if out.sort_start.is_none() => {
                                out.sort_start = Some(start);
                            }
                            (2, b"autoFilter", b"filterColumn")
                                if e.attributes().all(|a| {
                                    a.is_ok_and(|a| {
                                        matches!(
                                            a.key.as_ref(),
                                            b"colId" | b"hiddenButton" | b"showButton"
                                        )
                                    })
                                }) =>
                            {
                                button_settings = attr(&e, b"hiddenButton")?.is_some()
                                    || attr(&e, b"showButton")?.is_some();
                                let offset = attr(&e, b"colId")?
                                    .and_then(|v| v.parse::<usize>().ok())
                                    .ok_or_else(ordinary_only)?;
                                let range = out.range.ok_or_else(ordinary_only)?;
                                current_column = Some(
                                    range
                                        .top_left()
                                        .1
                                        .checked_add(offset)
                                        .filter(|c| *c <= range.bottom_right().1)
                                        .ok_or_else(ordinary_only)?,
                                );
                            }
                            (3, b"filterColumn", b"filters")
                                if value_node.is_none()
                                    && e.attributes()
                                        .all(|a| a.is_ok_and(|a| a.key.as_ref() == b"blank")) =>
                            {
                                let col = current_column.ok_or_else(ordinary_only)?;
                                if out.conditions.contains_key(&col) {
                                    return Err(ordinary_only());
                                }
                                out.columns.push((
                                    col,
                                    Criterion::Text(Values {
                                        blank: enabled(&e, b"blank")?,
                                        ..Values::default()
                                    }),
                                ));
                            }
                            (4, b"filters", b"filter") if e.attributes().count() == 1 => {
                                let Some((_, Criterion::Text(v))) = out.columns.last_mut() else {
                                    return Err(ordinary_only());
                                };
                                v.items.insert(super::text::decode(
                                    &attr(&e, b"val")?.ok_or_else(ordinary_only)?,
                                ));
                            }
                            (3, b"filterColumn", b"customFilters")
                                if value_node.is_none()
                                    && e.attributes()
                                        .all(|a| a.is_ok_and(|a| a.key.as_ref() == b"and")) =>
                            {
                                let and = match attr(&e, b"and")?.as_deref() {
                                    None | Some("0" | "false") => false,
                                    Some("1" | "true") => true,
                                    _ => return Err(ordinary_only()),
                                };
                                out.columns.push((
                                    current_column.ok_or_else(ordinary_only)?,
                                    Criterion::Number(Numeric {
                                        and,
                                        comparisons: vec![],
                                    }),
                                ));
                            }
                            (4, b"customFilters", b"customFilter") => {
                                let Some((_, Criterion::Number(v))) = out.columns.last_mut() else {
                                    return Err(ordinary_only());
                                };
                                if v.comparisons.len() == 2 {
                                    return Err(ordinary_only());
                                }
                                v.comparisons.push(Comparison::read(&e)?);
                            }
                            _ => return Err(ordinary_only()),
                        }
                    }
                    if depth == 1 && tag == b"autoFilter" {
                        if out.filter.is_some() {
                            return Err(ordinary_only());
                        }
                        out.range = attr(&e, b"ref")?.and_then(|r| r.replace('$', "").parse().ok());
                    }
                    if depth == 1
                        && tag == b"sheetFormatPr"
                        && (enabled(&e, b"zeroHeight")?
                            || attr(&e, b"defaultRowHeight")?
                                .is_some_and(|v| v.parse::<f64>() == Ok(0.)))
                    {
                        out.default_hidden = true;
                        if read_filter {
                            return Err(invalid(crate::i18n::tr(
                                "工作表默认隐藏全部行，保留文件中的筛选视图",
                            )));
                        }
                    }
                    if depth == 0 && tag == b"table" {
                        out.table_name = attr(&e, b"displayName")?.unwrap_or_default();
                        out.table_range =
                            attr(&e, b"ref")?.and_then(|v| v.replace('$', "").parse().ok());
                    }
                    if depth == 2
                        && parent == b"tableParts"
                        && tag == b"tablePart"
                        && !out.table_ids.insert(super::relationship(&reader, &e)?)
                    {
                        return Err(invalid(crate::i18n::tr("工作表中的结构化表标识重复")));
                    }
                    if depth == 1 && tag == b"tableParts" {
                        out.tables = true;
                    }
                    if depth == 2 && parent == b"sheetData" && tag == b"row" {
                        let n = attr(&e, b"r")?
                            .map(|s| s.parse::<usize>().map_err(invalid))
                            .transpose()?
                            .unwrap_or(previous + 1);
                        if n <= previous || n > Workbook::MAX_ROWS {
                            return Err(invalid(crate::i18n::tr("工作表行序无效")));
                        }
                        previous = n;
                        let zero = attr(&e, b"ht")?.is_some_and(|v| v.parse::<f64>() == Ok(0.));
                        let hidden = enabled(&e, b"hidden")? || zero;
                        let grouped = attr(&e, b"outlineLevel")?.is_some_and(|v| v != "0");
                        out.rows.insert(
                            n,
                            Row {
                                tag: start..end,
                                hidden,
                                zero_height: zero,
                                keep: zero || (hidden && grouped),
                            },
                        );
                    }
                    if depth == 2 && parent == b"extLst" && tag == b"ext" {
                        let uri = attr(&e, b"uri")?;
                        in_marker = uri.as_deref() == Some(EXT);
                        in_table_manual =
                            root == b"worksheet" && uri.as_deref() == Some(TABLE_MANUAL_EXT);
                    }
                    if in_table_manual && depth == 3 && own && local.as_ref() == b"bands" {
                        out.table_manual =
                            rows::Bands::decode(&attr(&e, b"ranges")?.unwrap_or_default())?;
                    }
                    if in_marker
                        && depth == 3
                        && own
                        && local.as_ref() == b"rows"
                        && attr(&e, b"ref")?.as_deref().and_then(|s| s.parse().ok()) == out.range
                    {
                        if let Some(both) = attr(&e, b"both")? {
                            out.both = Some(
                                both.split_ascii_whitespace()
                                    .map(|v| v.parse().map_err(invalid))
                                    .collect::<io::Result<_>>()?,
                            );
                        }
                        for (key, rows) in [
                            (b"owned".as_slice(), &mut out.owned),
                            (b"manual".as_slice(), &mut out.manual),
                            (b"uncertain".as_slice(), &mut out.uncertain),
                        ] {
                            for number in
                                attr(&e, key)?.unwrap_or_default().split_ascii_whitespace()
                            {
                                rows.insert(number.parse().map_err(invalid)?);
                            }
                        }
                    }
                    let node = Node {
                        tag: tag.to_vec(),
                        start,
                        open_end: end,
                        close: end,
                        end,
                        prefix: sparse::prefix(&e)?,
                    };
                    if !empty {
                        stack.push(node);
                        continue;
                    }
                    node
                }
                Event::End(_) => {
                    let mut n = stack.pop().ok_or_else(ordinary_only)?;
                    n.close = start;
                    n.end = end;
                    n
                }
                Event::Eof => break,
                _ => continue,
            };
            if stack.len() == 3
                && stack[1].tag == b"autoFilter"
                && stack[2].tag == b"filterColumn"
                && matches!(node.tag.as_slice(), b"filters" | b"customFilters")
                && let Some(summary) = &mut summary
            {
                summary.end_values();
            }
            if stack.len() == 1
                && matches!(
                    node.tag.as_slice(),
                    b"sheetData"
                        | b"sheetCalcPr"
                        | b"sheetProtection"
                        | b"protectedRanges"
                        | b"scenarios"
                )
            {
                out.area_insert = node.end;
            }
            match (stack.len(), node.tag.as_slice()) {
                (0, tag) if tag == root => out.root = Some(node),
                (depth @ (1 | 2), b"sortState")
                    if root == b"table" && (depth == 1 || stack[1].tag == b"autoFilter") =>
                {
                    let slot = if depth == 1 {
                        &mut out.table_sort
                    } else {
                        &mut out.filter_sort
                    };
                    if slot.replace(node).is_some() {
                        return Err(invalid(crate::i18n::tr("结构化表排序记录重复")));
                    }
                }
                (1, b"sheetData") => out.sheet_data = Some(node),
                (1, b"sheetPr") => out.props = Some(node),
                (1, b"autoFilter") => out.filter = Some(node),
                (1, b"extLst") => out.extensions = Some(node),
                (3, b"filters" | b"customFilters")
                    if read_filter
                        && stack[1].tag == b"autoFilter"
                        && stack[2].tag == b"filterColumn" =>
                {
                    if node.tag == b"customFilters"
                        && !matches!(out.columns.last(), Some((_, Criterion::Number(v))) if v.valid())
                    {
                        return Err(ordinary_only());
                    }
                    value_node = Some(node);
                }
                (2, b"filterColumn") if read_filter && stack[1].tag == b"autoFilter" => {
                    let col = current_column.take().ok_or_else(ordinary_only)?;
                    if out
                        .conditions
                        .insert(
                            col,
                            ColumnNode {
                                element: node,
                                values: value_node.take(),
                                button_settings,
                            },
                        )
                        .is_some()
                    {
                        return Err(ordinary_only());
                    }
                }
                (2, b"ext") if in_table_manual => {
                    if out.manual_marker.replace(node).is_some() {
                        return Err(invalid(crate::i18n::tr("手动行显隐记录重复")));
                    }
                    in_table_manual = false;
                }
                (2, b"ext") if in_marker => {
                    out.marker = Some(node);
                    in_marker = false;
                }
                _ => {}
            }
        }
        if root == b"table" && (out.root.is_none() || out.table_range.is_none()) {
            return Err(invalid(crate::i18n::tr("结构化表缺少有效的单元格范围")));
        }
        if root == b"worksheet" && (out.root.is_none() || out.sheet_data.is_none()) {
            return Err(invalid(crate::i18n::tr("工作表缺少行数据")));
        }
        if let Some(summary) = summary {
            out.table_conditions = summary.finish().filter_columns;
        }
        out.columns.sort_by_key(|(col, _)| *col);
        Ok(out)
    }
}

pub struct TextFilterOptions {
    pub numeric: bool,
    pub comparison: Option<String>,
    pub choices: Vec<String>,
    pub selected: BTreeSet<String>,
    pub blank: bool,
    pub has_blank: bool,
}
impl Workbook {
    pub fn text_filter_options(
        &mut self,
        index: usize,
        column: usize,
    ) -> io::Result<TextFilterOptions> {
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let layout = Layout::read(&self.filter_source(index)?)?;
        let columns = self
            .filters
            .get(&index)
            .and_then(|e| e.filter.as_ref())
            .map_or(&layout.columns, |e| &e.columns);
        self.column_options(index, column, layout.range.unwrap(), columns)
    }

    fn column_options(
        &self,
        index: usize,
        column: usize,
        range: CellRange,
        columns: &Conditions,
    ) -> io::Result<TextFilterOptions> {
        let (header, first) = range.top_left();
        let (last, end) = range.bottom_right();
        if !(first..=end).contains(&column) {
            return Err(invalid(crate::i18n::tr("请选择筛选区域内的列")));
        }
        let criteria = columns
            .iter()
            .find(|(col, _)| *col == column)
            .map(|(_, v)| v);
        let mut choices = BTreeMap::new();
        let comparison = match criteria {
            Some(Criterion::Number(v)) => Some(v.to_string()),
            _ => None,
        };
        let mut numeric = comparison.is_some();
        let mut nonblank = 0;
        let sheet = &self.current.as_ref().unwrap().1;
        // The loaded cell index includes sparse edits. A million-row range can
        // contain just a few stored values and one implicit blank choice.
        for (addr, cell) in &sheet.cells {
            let (col, row) = super::formula::coordinates(addr);
            if col != column || row <= header || row > last {
                continue;
            }
            let edited = self
                .edits
                .get(&index)
                .and_then(|m| m.get(addr))
                .map(super::Edit::value);
            match edited.as_ref().unwrap_or(&cell.value) {
                CellValue::Text(s) if !s.is_empty() => {
                    choices.entry(s.to_lowercase()).or_insert_with(|| s.clone());
                    nonblank += 1;
                }
                CellValue::Blank | CellValue::Text(_) => {}
                CellValue::Number(_) | CellValue::Formula { .. } => {
                    numeric = true;
                    nonblank += 1;
                }
                _ => {
                    nonblank += 1;
                }
            }
        }
        let has_blank = nonblank < last - header;
        let mut selected = BTreeSet::new();
        if let Some(Criterion::Text(criteria)) = criteria {
            for v in &criteria.items {
                selected.insert(
                    choices
                        .entry(v.to_lowercase())
                        .or_insert_with(|| v.clone())
                        .clone(),
                );
            }
        }
        Ok(TextFilterOptions {
            numeric,
            comparison,
            choices: choices.into_values().collect(),
            selected,
            blank: matches!(criteria, Some(Criterion::Text(v)) if v.blank),
            has_blank,
        })
    }
    /// An explicit opt-in can reveal imported rows that failed the saved filter.
    /// A row known to be manually hidden is retained even with that option.
    pub fn set_text_filter(
        &mut self,
        index: usize,
        column: usize,
        change: TextFilter,
        restore_unknown: bool,
    ) -> io::Result<bool> {
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let xml = self.filter_source(index)?;
        let layout = Layout::read(&xml)?;
        let previous = self.filters.get(&index);
        let prev = previous.and_then(|e| e.filter.as_ref());
        let Some(edit) =
            self.criteria_change(index, column, change, restore_unknown, &layout, prev)?
        else {
            return Ok(false);
        };
        let selection = edit.selection()?;
        let created_range = previous.and_then(|e| e.created_range);
        let rows = previous.map_or_else(Default::default, |e| e.rows.clone());
        self.commit_filter(
            index,
            selection,
            Edit {
                created_range,
                filter: Some(edit),
                table_manual: previous.and_then(|e| e.table_manual.clone()),
                rows,
            },
        );
        Ok(true)
    }

    fn criteria_change(
        &self,
        index: usize,
        column: usize,
        change: TextFilter,
        restore_unknown: bool,
        layout: &Layout,
        prev: Option<&CriteriaEdit>,
    ) -> io::Result<Option<CriteriaEdit>> {
        let range = layout.range.unwrap();
        let (header, first) = range.top_left();
        let (last, end) = range.bottom_right();
        if !(first..=end).contains(&column) {
            return Err(invalid(crate::i18n::tr("请选择筛选区域内的列")));
        }
        let old_columns = prev.map_or(&layout.columns, |e| &e.columns);
        let old = old_columns
            .iter()
            .find(|(col, _)| *col == column)
            .map(|(_, v)| v);
        let criteria = match change {
            TextFilter::Number(expression) => Some(Criterion::Number(expression.parse()?)),
            TextFilter::Clear => None,
            TextFilter::Reapply => Some(
                old.cloned()
                    .ok_or_else(|| invalid(crate::i18n::tr("此列没有可重新应用的条件")))?,
            ),
            TextFilter::Selected { values, blank } => {
                if values.is_empty() && !blank {
                    return Err(invalid(crate::i18n::tr("请勾选至少一个值或空白")));
                }
                Some(Criterion::Text(Values {
                    items: values,
                    blank,
                }))
            }
            TextFilter::Blank => Some(Criterion::Text(Values {
                blank: true,
                ..Values::default()
            })),
            TextFilter::Equals(s) => {
                if s.is_empty() || s.chars().any(|c| c.is_control()) {
                    return Err(invalid(crate::i18n::tr(
                        "请输入完整文本，筛选空白请勾选“空白”",
                    )));
                }
                Some(Criterion::Text(Values {
                    items: BTreeSet::from([s]),
                    blank: false,
                }))
            }
        };
        if old.is_none()
            && criteria.is_none()
            && !(restore_unknown
                && prev.map_or(!layout.uncertain.is_empty(), |p| !p.uncertain.is_empty()))
        {
            return Ok(None);
        }
        let original = &self.current.as_ref().unwrap().1;
        let mut columns = old_columns.clone();
        columns.retain(|(col, _)| *col != column);
        if let Some(values) = criteria {
            columns.push((column, values));
            columns.sort_by_key(|(col, _)| *col);
        }
        let old = folded(&layout.columns);
        let current = folded(&columns);
        let edits = self.edits.get(&index);
        let numeric_columns: BTreeSet<_> = current
            .iter()
            .filter_map(|(col, v)| matches!(v, Criterion::Number(_)).then_some(*col))
            .collect();
        let has_numeric_formula = !numeric_columns.is_empty()
            && original.cells.iter().any(|(addr, cell)| {
                let (col, row) = super::formula::coordinates(addr);
                numeric_columns.contains(&col)
                    && row > header
                    && row <= last
                    && edits
                        .and_then(|m| m.get(addr))
                        .map_or(matches!(cell.value, CellValue::Formula { .. }), |e| {
                            matches!(e, super::Edit::Formula { .. })
                        })
            });
        let calculated = if has_numeric_formula {
            Some(original.recalculate(index, self.calculation_revision())?)
        } else {
            None
        };
        let mut uncertain = BTreeSet::new();
        let mut hidden = BTreeSet::new();
        let mut manual = BTreeSet::new();
        let mut both = BTreeSet::new();
        let detail = header + 1..=last;
        let stored = original.cells.len()
            + layout.rows.len()
            + prev.map_or(0, |p| p.manual.len() + p.uncertain.len());
        // When all columns admit blank, an untouched, empty row is already visible.
        // Only stored cells and rows with visibility ownership can change the result.
        let candidates: Box<dyn Iterator<Item = usize>> = if stored < last - header
            && current
                .iter()
                .all(|(_, v)| matches!(v, Criterion::Text(t) if t.blank))
        {
            let mut rows: BTreeSet<_> =
                layout.rows.range(detail.clone()).map(|(&r, _)| r).collect();
            rows.extend(
                original
                    .cells
                    .keys()
                    .map(|addr| super::formula::coordinates(addr).1)
                    .filter(|row| detail.contains(row)),
            );
            if let Some(prev) = prev {
                rows.extend(prev.manual.union(&prev.uncertain).copied());
            }
            Box::new(rows.into_iter())
        } else {
            Box::new(detail)
        };
        for row in candidates {
            let source_row = layout.rows.get(&row);
            let (is_manual, unknown) = if let Some(prev) = prev {
                (prev.manual.contains(&row), prev.uncertain.contains(&row))
            } else if let Some(source) = source_row.filter(|r| r.hidden) {
                layout.ownership(row, source, &old, original)?
            } else {
                (false, false)
            };
            if unknown && !restore_unknown {
                uncertain.insert(row);
            }
            let passes = matches_row(&current, row, original, edits, calculated.as_ref())?;
            if is_manual {
                manual.insert(row);
            }
            if !passes && (is_manual || uncertain.contains(&row)) {
                both.insert(row);
            }
            if is_manual || (unknown && !restore_unknown) || !passes {
                hidden.insert(row);
            }
        }
        let edit = CriteriaEdit {
            range,
            both: Some(both),
            column,
            columns,
            uncertain,
            hidden,
            manual,
        };
        if prev == Some(&edit) {
            return Ok(None);
        }
        edit.validate()?;
        Ok(Some(edit))
    }
    pub(super) fn view_xml(&self, index: usize) -> io::Result<String> {
        self.apply_view(index, self.package.read_xml(&self.sheets[index].part)?)
    }
    pub(super) fn apply_view(&self, index: usize, xml: String) -> io::Result<String> {
        let xml = match self.column_edits.get(&index) {
            Some(edits) => super::columns::rewrite(&xml, edits)?,
            None => xml,
        };
        super::sort::SheetChanges {
            filters: &self.filters,
            sorts: &self.sorts,
        }
        .apply(index, xml, &self.strings)
    }
}

fn change_attr(
    xml: &str,
    span: Range<usize>,
    key: &str,
    value: Option<&str>,
) -> io::Result<(Range<usize>, String)> {
    let mut r = Reader::from_str(&xml[span.clone()]);
    let event = r.read_event().map_err(invalid)?;
    let empty = matches!(event, Event::Empty(_));
    let (Event::Start(e) | Event::Empty(e)) = event else {
        return Err(ordinary_only());
    };
    Ok((span, sparse::tag_with_attribute(&e, key, value, empty)?))
}

pub(super) fn rewrite(xml: &str, edit: &Edit) -> io::Result<String> {
    edit.validate()?;
    let xml = edit.base_xml(xml)?;
    match &edit.filter {
        Some(filter) => rewrite_filter(&xml, filter),
        None => Ok(xml.into_owned()),
    }
}

fn rewrite_filter(xml: &str, edit: &CriteriaEdit) -> io::Result<String> {
    rewrite_criteria(xml, edit, b"worksheet")
}

fn rewrite_criteria(xml: &str, edit: &CriteriaEdit, part: &[u8]) -> io::Result<String> {
    let layout = Layout::scan_part(xml, true, part)?;
    if layout.range != Some(edit.range) || layout.filter.is_none() {
        return Err(invalid(crate::i18n::tr("筛选区域与原工作表不一致")));
    }
    let root = layout.root.unwrap();
    let filter = layout.filter.unwrap();
    let p = &filter.prefix;
    let mut patches = Vec::new();
    let mut additions = String::new();
    for (col, values) in &edit.columns {
        let old = layout.columns.binary_search_by_key(col, |(id, _)| *id).ok();
        if old.is_some_and(|i| &layout.columns[i].1 == values) {
            continue;
        }
        let id = col - edit.range.top_left().1;
        let node = layout.conditions.get(col);
        let prefix = node.map_or(p.as_str(), |n| n.element.prefix.as_str());
        let text = match values {
            Criterion::Number(v) => v.xml(prefix),
            Criterion::Text(values) => {
                let blank = if values.blank { r#" blank="1""# } else { "" };
                let mut text = format!("<{prefix}filters{blank}>");
                for value in &values.items {
                    text.push_str(&format!(
                        r#"<{prefix}filter val="{}"/>"#,
                        quick_xml::escape::escape(super::text::encode(value))
                            .replace('\t', "&#9;")
                            .replace('\n', "&#10;")
                            .replace('\r', "&#13;")
                    ));
                }
                text.push_str(&format!("</{prefix}filters>"));
                text
            }
        };
        match node {
            Some(n) => patches.push(match &n.values {
                Some(values) => (values.span(), text),
                None => n.element.child(xml, text),
            }),
            None => additions.push_str(&format!(
                r#"<{p}filterColumn colId="{id}">{text}</{p}filterColumn>"#
            )),
        }
    }
    for (col, node) in &layout.conditions {
        if !edit.columns.iter().any(|(id, _)| id == col)
            && let Some(values) = &node.values
        {
            let removed = if node.button_settings {
                values
            } else {
                &node.element
            };
            patches.push((removed.span(), String::new()));
        }
    }
    if !additions.is_empty() {
        let insert = match layout.sort_start {
            Some(start) => (start..start, additions),
            None => filter.child(xml, additions),
        };
        patches.push(insert);
    }
    let active = !edit.columns.is_empty();
    if part == b"worksheet" {
        if let Some(props) = layout.props {
            patches.push(change_attr(
                xml,
                props.start..props.open_end,
                "filterMode",
                active.then_some("1"),
            )?);
        } else if active {
            let p = &root.prefix;
            patches.push((
                root.open_end..root.open_end,
                format!(r#"<{p}sheetPr filterMode="1"/>"#),
            ));
        }

        let (header, _) = edit.range.top_left();
        let (last, _) = edit.range.bottom_right();
        rows::patch_rows(
            xml,
            layout.sheet_data.as_ref().unwrap(),
            &layout.rows,
            |n| (n > header && n <= last).then(|| edit.hidden.contains(&n)),
            edit.hidden.iter().copied().map(|n| (n, true)),
            &mut patches,
        )?;
    }
    // Office readers use the standard filter and hidden attributes. Optional ownership
    // information lets DocOne distinguish manual hides after reopening this revision.
    let list = |rows: Vec<usize>| {
        rows.into_iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let extension = if (active && !edit.hidden.is_empty())
        || !edit.uncertain.is_empty()
        || (part == b"table" && !edit.manual.is_empty())
    {
        let p = layout
            .extensions
            .as_ref()
            .map_or(&root.prefix, |n| &n.prefix);
        let owned = list(
            edit.hidden
                .difference(&edit.manual)
                .filter(|n| !edit.uncertain.contains(n))
                .copied()
                .collect(),
        );
        let uncertain = list(edit.uncertain.iter().copied().collect());
        let manual = list(edit.manual.iter().copied().collect());
        let overlap = edit
            .both
            .as_ref()
            .map(|set| format!(r#" both="{}""#, list(set.iter().copied().collect())))
            .unwrap_or_default();
        format!(
            r#"<{p}ext uri="{EXT}"><rows xmlns="{ROW_NS}" ref="{}" owned="{owned}" manual="{manual}" uncertain="{uncertain}"{overlap}/></{p}ext>"#,
            edit.range
        )
    } else {
        String::new()
    };
    if let Some(marker) = layout.marker {
        patches.push((marker.span(), extension));
    } else if !extension.is_empty() {
        if let Some(node) = layout.extensions {
            patches.push(node.child(xml, extension));
        } else {
            let p = &root.prefix;
            patches.push(root.child(xml, format!("<{p}extLst>{extension}</{p}extLst>")));
        }
    }
    apply_patches(xml, patches)
}

type Patches = Vec<(Range<usize>, String)>;

fn apply_patches(xml: &str, mut patches: Patches) -> io::Result<String> {
    patches.sort_by_key(|(span, _)| (span.start, span.end));
    let mut out = String::with_capacity(xml.len());
    let mut previous = 0;
    for (span, value) in patches {
        if span.start < previous {
            return Err(invalid(crate::i18n::tr("筛选与工作表结构冲突")));
        }
        out.push_str(&xml[previous..span.start]);
        out.push_str(&value);
        previous = span.end;
    }
    out.push_str(&xml[previous..]);
    Ok(out)
}

//! Sparse, sheet-at-a-time access to existing XLSX workbooks.
mod calc_chain;
mod cell_style;
mod columns;
mod csv;
pub use csv::{CsvDelimiter, CsvExport, CsvPreview, CsvScope, CsvVisibility};
mod display;
mod filter;
pub use filter::{TableFilter, TextFilter, TextFilterOptions};
mod fill;
mod formula;
pub use fill::{FillRequest, FormulaFill};
mod input_style;
mod new;
mod number_format;
pub use display::CellDisplay;
mod palette;
mod pane;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) mod print;
mod range;
mod visibility;
pub use visibility::{SheetVisibility, VisibleAxis};
mod sort;
mod sparse;
mod structure;
pub use range::CellRange;
mod text;
use text::{Item, Layout};

use crate::office::{Package, attr, invalid, ns_is};
use quick_xml::{
    NsReader,
    escape::unescape,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    ops::Range,
    path::Path,
};

const CONTENT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
fn spreadsheet(ns: &ResolveResult<'_>) -> bool {
    ns_is(
        ns,
        b"http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    ) || ns_is(ns, b"http://purl.oclc.org/ooxml/spreadsheetml/main")
}

#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    Number(f64),
    Text(String),
    Boolean(bool),
    Error(String),
    Date(String),
    Blank,
    Formula {
        expression: String,
        cached: Option<String>,
    },
}
#[derive(Clone)]
pub struct SheetInfo {
    pub name: String,
    pub hidden: bool,
    part: String,
}

/// Frozen row/column counts and the one-based start of the scrollable pane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrozenPane {
    pub rows: usize,
    pub columns: usize,
    pub first_row: usize,
    pub first_column: usize,
}

impl FrozenPane {
    fn parse(e: &BytesStart<'_>) -> io::Result<Option<Self>> {
        if !matches!(
            attr(e, b"state")?.as_deref(),
            Some("frozen" | "frozenSplit")
        ) {
            return Ok(None);
        }
        let count = |key, limit| -> io::Result<Option<usize>> {
            Ok(match attr(e, key)? {
                None => Some(0),
                Some(raw) => raw
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.fract() == 0. && *n >= 0. && *n < limit as f64)
                    .map(|n| n as usize),
            })
        };
        let (Some(rows), Some(columns)) = (
            count(b"ySplit", Workbook::MAX_ROWS)?,
            count(b"xSplit", Workbook::MAX_COLUMNS)?,
        ) else {
            return Ok(None);
        };
        if rows == 0 && columns == 0 {
            return Ok(None);
        }
        let (row, col) = attr(e, b"topLeftCell")?
            .and_then(|s| Workbook::cell_position(&s).ok())
            .unwrap_or((1, 1));
        Ok(Some(Self {
            rows,
            columns,
            first_row: row.max(rows + 1),
            first_column: col.max(columns + 1),
        }))
    }
}
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Edit {
    Blank {
        cleared_shared: bool,
    },
    Formula {
        expression: String,
    },
    Number(f64), // Numeric entries retain their original on-disk draft representation.
    Text {
        text: String,
        #[serde(skip)]
        shared: Option<usize>,
    },
}
impl Edit {
    fn value(&self) -> CellValue {
        match self {
            Self::Blank { .. } => CellValue::Blank,
            Self::Number(n) => CellValue::Number(*n),
            Self::Formula { expression } => CellValue::Formula {
                expression: expression.clone(),
                cached: None,
            },
            Self::Text { text, .. } => CellValue::Text(text.clone()),
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum FormulaType {
    Numeric,
    Date,
    Text,
    Boolean,
    Error,
    Other,
}

struct Cell {
    opening: Range<usize>,
    formula_type: FormulaType,
    shared: Option<usize>,
    inline: Layout,
    locked_text: bool,
    value: CellValue,
    slot: Option<Range<usize>>,
    cache: Option<Range<usize>>,
    formula_end: usize,
    formula_body: Option<Range<usize>>,
    value_tag: std::borrow::Cow<'static, str>,
}
struct Sheet {
    has_tables: bool,
    tables: Option<Vec<TableFilter>>,
    csv_visibility: Option<CsvVisibility>,
    visibility: SheetVisibility,
    has_pane: bool,
    frozen: Option<FrozenPane>,
    styles: input_style::SheetStyles,
    merged: Vec<((usize, usize), (usize, usize))>,
    cells: BTreeMap<String, Cell>,
    protected: bool,
    grouped: bool,
    rows: usize,
    columns: usize,
    evaluation: Option<Box<formula::EvaluationCache>>,
}
pub struct Workbook {
    structural_base: bool,
    history: range::History,
    pub(crate) package: Package,
    sheets: Vec<SheetInfo>,
    formats: std::sync::Arc<number_format::NumberFormats>,
    cell_styles: std::sync::Arc<Result<cell_style::Styles, String>>,
    shared_part: Option<String>,
    strings: std::sync::Arc<[Item]>,
    current: Option<(usize, Sheet)>,
    previous: Option<(usize, Sheet)>,
    initial_sheet_errors: BTreeMap<usize, (io::ErrorKind, String)>,
    edits: BTreeMap<usize, BTreeMap<String, Edit>>,
    column_edits: BTreeMap<usize, columns::Columns>,
    panes: BTreeMap<usize, pane::PaneEdit>,
    filters: filter::Edits,
    sorts: sort::SortedSheets,
    main_xml: String,
    calc: Range<usize>,
    calc_tag: String,
    protected: bool,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct WorkbookDraft {
    #[serde(default)]
    structural_base: bool,
    path: std::path::PathBuf,
    baseline: [u8; 32],
    snapshot: [u8; 32],
    edits: BTreeMap<usize, BTreeMap<String, Edit>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    column_edits: BTreeMap<usize, columns::Columns>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    panes: BTreeMap<usize, pane::PaneEdit>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    filters: filter::Edits,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sorts: sort::SortedSheets,
}
impl WorkbookDraft {
    pub(crate) fn base_suffix(&self) -> String {
        if self.structural_base {
            format!(
                "sheetbase-{}",
                crate::file_snapshot::hex_digest(&self.snapshot)
            )
        } else {
            "sheetbase".into()
        }
    }
}
fn enabled(element: &BytesStart<'_>, key: &[u8]) -> io::Result<bool> {
    match attr(element, key)?.as_deref() {
        None | Some("0" | "false") => Ok(false),
        Some("1" | "true") => Ok(true),
        _ => Err(invalid(crate::i18n::tr("保护设置的开关无效"))),
    }
}
fn relationship(reader: &NsReader<&[u8]>, e: &BytesStart<'_>) -> io::Result<String> {
    for a in e.attributes() {
        let a = a.map_err(invalid)?;
        let (ns, key) = reader.resolver().resolve_attribute(a.key);
        if key.as_ref() == b"id"
            && (ns_is(
                &ns,
                b"http://schemas.openxmlformats.org/officeDocument/2006/relationships",
            ) || ns_is(
                &ns,
                b"http://purl.oclc.org/ooxml/officeDocument/relationships",
            ))
        {
            return Ok(a.unescape_value().map_err(invalid)?.into_owned());
        }
    }
    Err(invalid(crate::i18n::tr("工作表缺少关联标识")))
}
fn address(raw: &str) -> io::Result<String> {
    parse_address(raw.to_owned()).map(|(address, _, _)| address)
}

fn parse_address(mut raw: String) -> io::Result<(String, usize, usize)> {
    raw.make_ascii_uppercase();
    let split = raw.bytes().take_while(u8::is_ascii_uppercase).count();
    let (col, row) = raw.split_at(split);
    if col.is_empty()
        || col.len() > 3
        || row.starts_with('0')
        || !row.bytes().all(|c| c.is_ascii_digit())
    {
        return Err(invalid(crate::i18n::tr("无效单元格地址")));
    }
    let col = col
        .bytes()
        .fold(0u32, |n, c| n * 26 + u32::from(c - b'A' + 1));
    let row = row
        .parse::<usize>()
        .ok()
        .filter(|v| (1..=Workbook::MAX_ROWS).contains(v))
        .ok_or_else(|| invalid(crate::i18n::tr("单元格地址超出范围")))?;
    if col > Workbook::MAX_COLUMNS as u32 {
        return Err(invalid(crate::i18n::tr("单元格地址超出范围")));
    }
    Ok((raw, row, col as usize))
}
fn xml_text(r: &mut NsReader<&[u8]>, e: &BytesStart<'_>, empty: bool) -> io::Result<String> {
    if empty {
        return Ok(String::new());
    }
    let mut text = String::new();
    loop {
        match r.read_event().map_err(invalid)? {
            Event::Text(t) => text.push_str(&t.xml10_content().map_err(invalid)?),
            Event::CData(t) => text.push_str(&t.xml10_content().map_err(invalid)?),
            Event::GeneralRef(t) => {
                let raw = format!("&{};", t.decode().map_err(invalid)?);
                text.push_str(&unescape(&raw).map_err(invalid)?);
            }
            Event::End(end) if end.name() == e.name() => return Ok(text),
            Event::Comment(_) | Event::PI(_) => {}
            _ => return Err(invalid(crate::i18n::tr("单元格值 XML 无效"))),
        }
    }
}
struct RawCell {
    opening: Range<usize>,
    inline: Layout,
    addr: String,
    kind: String,
    formula: Option<String>,
    raw: Option<String>,
    slot: Option<Range<usize>>,
    cache: Option<Range<usize>>,
    formula_end: usize,
    formula_body: Option<Range<usize>>,
    value_tag: std::borrow::Cow<'static, str>,
}
impl RawCell {
    fn finish(self, strings: &[Item]) -> io::Result<(String, Cell)> {
        let mut shared = None;
        let mut locked_text = !self.inline.editable();
        let typed_formula =
            self.formula.is_some() && matches!(self.kind.as_str(), "str" | "b" | "e");
        let value = if let Some(expression) = self.formula {
            let cached = match (self.kind.as_str(), self.raw) {
                ("b", Some(raw)) if !raw.is_empty() => Some(match raw.as_str() {
                    "true" | "1" => "TRUE".to_owned(),
                    "false" | "0" => "FALSE".to_owned(),
                    _ => return Err(invalid(crate::i18n::tr("无效的布尔公式结果"))),
                }),
                ("str", raw) => raw.map(|s| text::decode(&s)),
                (_, raw) => raw.filter(|s| !s.is_empty()),
            };
            CellValue::Formula { expression, cached }
        } else if let Some(s) = self.raw {
            match self.kind.as_str() {
                "n" | "" if s.is_empty() => CellValue::Blank,
                "n" | "" => CellValue::Number(s.parse::<f64>().map_err(invalid)?),
                "s" => {
                    let id = s.parse::<usize>().map_err(invalid)?;
                    let item = strings
                        .get(id)
                        .ok_or_else(|| invalid(crate::i18n::tr("无效共享字符串索引")))?;
                    shared = Some(id);
                    locked_text = !item.layout.editable();
                    CellValue::Text(item.text.clone())
                }
                "inlineStr" => CellValue::Text(s),
                "str" => CellValue::Text(text::decode(&s)),
                "b" => CellValue::Boolean(match s.as_str() {
                    "1" | "true" => true,
                    "0" | "false" => false,
                    _ => return Err(invalid(crate::i18n::tr("无效布尔值"))),
                }),
                "e" => CellValue::Error(s),
                "d" => CellValue::Date(s),
                _ => return Err(invalid(crate::i18n::tr("不支持的单元格类型"))),
            }
        } else if matches!(self.kind.as_str(), "inlineStr" | "str") {
            CellValue::Text(String::new())
        } else {
            CellValue::Blank
        };
        Ok((
            self.addr,
            Cell {
                opening: self.opening,
                formula_type: match self.kind.as_str() {
                    "" | "n" => FormulaType::Numeric,
                    "e" => FormulaType::Error,
                    "b" => FormulaType::Boolean,
                    "str" => FormulaType::Text,
                    "d" => FormulaType::Date,
                    _ => FormulaType::Other,
                },
                shared,
                inline: self.inline,
                locked_text,
                value,
                slot: self.slot,
                cache: self.cache,
                formula_end: self.formula_end,
                formula_body: self.formula_body,
                value_tag: if typed_formula || matches!(self.kind.as_str(), "n" | "") {
                    self.value_tag
                } else {
                    "".into()
                },
            },
        ))
    }
}
impl Sheet {
    fn can_fill_cache(&self, addr: &str) -> bool {
        !self.grouped
            && self
                .cells
                .get(addr)
                .is_some_and(|c| !c.value_tag.is_empty())
    }

    fn writable_location(&self, addr: &str) -> bool {
        if self.protected || self.grouped {
            return false;
        }
        let (c, r) = formula::coordinates(addr);
        if self.merged.iter().any(|&(first, last)| {
            (r, c) != first && (first.0..=last.0).contains(&r) && (first.1..=last.1).contains(&c)
        }) {
            return false;
        }
        true
    }
    fn number_editable(&self, addr: &str) -> bool {
        self.writable_location(addr)
            && self.cells.get(addr).is_none_or(|cell| match cell.value {
                CellValue::Blank => !cell.value_tag.is_empty(),
                CellValue::Number(_) => cell.slot.is_some(),
                _ => false,
            })
    }
    fn text_editable(&self, addr: &str) -> bool {
        self.writable_location(addr)
            && self.cells.get(addr).is_none_or(|c| {
                !c.locked_text
                    && (matches!(c.value, CellValue::Text(_))
                        || (c.value == CellValue::Blank && !c.value_tag.is_empty()))
            })
    }
    /// Include sparse additions in the working extent and in iteration over cells.
    fn include_address(&mut self, addr: &str) {
        if self.cells.contains_key(addr) {
            return;
        }
        let (col, row) = formula::coordinates(addr);
        self.columns = self.columns.max(col);
        self.rows = self.rows.max(row);
        self.cells.insert(
            addr.to_owned(),
            Cell {
                opening: 0..0,
                formula_type: FormulaType::Numeric,
                shared: None,
                inline: Layout::default(),
                locked_text: false,
                value: CellValue::Blank,
                slot: None,
                cache: None,
                formula_end: 0,
                formula_body: None,
                value_tag: "v".into(),
            },
        );
    }
    fn parse(xml: &str, strings: &[Item]) -> io::Result<Self> {
        Self::parse_checked(xml, strings, || Ok(()))
    }
    fn parse_checked(
        xml: &str,
        strings: &[Item],
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<Self> {
        let mut r = NsReader::from_str(xml);
        let mut path = vec![];
        let mut current = None;
        let mut row_no = 0;
        let mut worksheet_seen = false;
        let mut primary_view = false;
        let mut visibility = visibility::Builder::default();
        let mut sheet = Self {
            has_tables: false,
            tables: None,
            csv_visibility: None,
            visibility: Default::default(),
            has_pane: false,
            frozen: None,
            styles: Default::default(),
            merged: Vec::new(),
            cells: BTreeMap::new(),
            protected: false,
            grouped: false,
            evaluation: None,
            rows: 0,
            columns: 0,
        };
        let mut next_check = 0;
        loop {
            let start = r.buffer_position() as usize;
            if start >= next_check {
                check()?;
                next_check = start.saturating_add(32 * 1024);
            }
            let (ns, event) = r.read_resolved_event().map_err(invalid)?;
            let valid = spreadsheet(&ns);
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let name = e.local_name();
                    let tag = if valid { name.as_ref() } else { b"?" };
                    let parent = path.last().map(Vec::as_slice);
                    if path.len() == 1 && tag == b"tableParts" {
                        sheet.has_tables = true;
                    }
                    if path.len() == 2 && parent == Some(b"sheetViews") && tag == b"sheetView" {
                        primary_view =
                            attr(&e, b"workbookViewId")?.is_none_or(|v| v.parse::<u32>() == Ok(0));
                        if primary_view {
                            sheet.has_pane = false;
                            sheet.frozen = None;
                        }
                    }
                    if primary_view
                        && path.len() == 3
                        && path[1] == b"sheetViews"
                        && parent == Some(b"sheetView")
                        && tag == b"pane"
                    {
                        sheet.has_pane = true;
                        sheet.frozen = FrozenPane::parse(&e)?;
                    }
                    if path.is_empty() {
                        if worksheet_seen || tag != b"worksheet" {
                            return Err(invalid(crate::i18n::tr("工作表根节点无效")));
                        }
                        worksheet_seen = true;
                    }
                    if path.len() == 2 && parent == Some(b"cols") && tag == b"col" {
                        visibility.column(&e)?;
                        sheet.styles.column(&e)?;
                    }
                    if path.len() == 2 && parent == Some(b"sheetData") && tag == b"row" {
                        row_no = attr(&e, b"r")?
                            .map(|s| s.parse::<usize>().map_err(invalid))
                            .transpose()?
                            .unwrap_or(row_no + 1);
                        if row_no > Workbook::MAX_ROWS {
                            return Err(invalid(crate::i18n::tr("行号超过工作表范围")));
                        }
                        visibility.row(&e, row_no)?;
                        sheet.styles.row(&e, row_no)?;
                    }
                    if tag == b"autoFilter" || path.get(1).is_some_and(|p| p == b"autoFilter") {
                        visibility.filter_element(&path, tag, &e)?;
                        if empty && matches!(tag, b"filters" | b"customFilters") && path.len() == 3
                        {
                            visibility.end_values();
                        }
                    }
                    if path.len() == 1 && tag == b"sheetFormatPr" {
                        visibility.format(&e)?;
                    }
                    if tag == b"sheetProtection" && parent == Some(b"worksheet") {
                        sheet.protected |= enabled(&e, b"sheet")?;
                    }
                    if tag == b"mergeCell" && parent == Some(b"mergeCells") && path.len() == 2 {
                        let reference = attr(&e, b"ref")?
                            .ok_or_else(|| invalid(crate::i18n::tr("缺少合并单元格范围")))?;
                        let (first, last) = reference
                            .split_once(':')
                            .unwrap_or((&reference, &reference));
                        sheet.merged.push((
                            Workbook::cell_position(first)?,
                            Workbook::cell_position(last)?,
                        ));
                    }
                    if tag == b"c"
                        && parent == Some(b"row")
                        && path.len() == 3
                        && path[1] == b"sheetData"
                    {
                        let (addr, row, column) =
                            parse_address(attr(&e, b"r")?.ok_or_else(|| {
                                invalid(crate::i18n::tr("当前需要显式单元格坐标"))
                            })?)?;
                        sheet.styles.cell(&e, &addr)?;
                        sheet.rows = sheet.rows.max(row);
                        sheet.columns = sheet.columns.max(column);
                        current = Some(RawCell {
                            opening: start..r.buffer_position() as usize,
                            inline: Layout::default(),
                            addr,
                            kind: attr(&e, b"t")?.unwrap_or_default(),
                            formula: None,
                            raw: None,
                            slot: None,
                            cache: None,
                            formula_end: 0,
                            formula_body: None,
                            value_tag: match e.name().prefix() {
                                Some(p) => format!(
                                    "{}:v",
                                    std::str::from_utf8(p.as_ref()).map_err(invalid)?
                                )
                                .into(),
                                None => "v".into(),
                            },
                        });
                    } else if let Some(cell) = &mut current
                        && parent == Some(b"c")
                    {
                        match tag {
                            b"f" => {
                                sheet.grouped |= attr(&e, b"t")?.is_some_and(|v| v != "normal")
                                    || attr(&e, b"ref")?.is_some();
                                let open_end = r.buffer_position() as usize;
                                let raw = xml_text(&mut r, &e, empty)?;
                                cell.formula = Some(match formula::spelling(&raw, false) {
                                    std::borrow::Cow::Borrowed(_) => raw,
                                    std::borrow::Cow::Owned(display) => display,
                                });
                                cell.formula_end = r.buffer_position() as usize;
                                if !empty {
                                    let len =
                                        xml[open_end..cell.formula_end].rfind("</").ok_or_else(
                                            || invalid(crate::i18n::tr("缺少公式结束标签")),
                                        )?;
                                    cell.formula_body = Some(open_end..open_end + len);
                                }
                                continue;
                            }
                            b"v" => {
                                let open_end = r.buffer_position() as usize;
                                cell.raw = Some(xml_text(&mut r, &e, empty)?);
                                let end = r.buffer_position() as usize;
                                cell.cache = Some(start..end);
                                if !empty {
                                    let close =
                                        xml[open_end..end].rfind("</").ok_or_else(|| {
                                            invalid(crate::i18n::tr("缺少单元格结束标签"))
                                        })?;
                                    cell.slot = Some(open_end..open_end + close);
                                }
                                continue;
                            }
                            b"is" => {
                                let item = text::read_item(xml, start, &mut r, empty)?;
                                cell.raw = Some(item.text);
                                cell.inline = item.layout;
                                cell.cache = Some(start..r.buffer_position() as usize);
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if !empty {
                        path.push(tag.to_vec());
                        continue;
                    }
                    if tag != b"c" {
                        continue;
                    }
                }
                Event::End(_) => {
                    if path.len() == 4
                        && path[1] == b"autoFilter"
                        && path[2] == b"filterColumn"
                        && matches!(path[3].as_slice(), b"filters" | b"customFilters")
                    {
                        visibility.end_values();
                    }
                    if path.pop().as_deref() != Some(b"c") {
                        continue;
                    }
                }
                Event::Eof => {
                    if !worksheet_seen || !path.is_empty() {
                        return Err(invalid(crate::i18n::tr("工作表不完整")));
                    }
                    sheet.visibility = visibility.finish();
                    return Ok(sheet);
                }
                Event::DocType(_) => return Err(invalid(crate::i18n::tr("不支持 DTD"))),
                _ => continue,
            }
            if let Some(cell) = current.take() {
                let (addr, c) = cell.finish(strings)?;
                if sheet.cells.insert(addr, c).is_some() {
                    return Err(invalid(crate::i18n::tr("工作表单元格坐标重复")));
                }
            }
        }
    }
}

impl Workbook {
    pub const MAX_ROWS: usize = 1_048_576;
    pub const MAX_COLUMNS: usize = 16_384;
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_checked(path, &|| Ok(()), None)
    }
    pub(crate) fn open_checked(
        path: &Path,
        check: &dyn Fn() -> io::Result<()>,
        snapshot_directory: Option<&Path>,
    ) -> io::Result<Self> {
        let (package, main_xml) = Package::open_checked(path, CONTENT, check, snapshot_directory)?;
        let mut r = NsReader::from_str(&main_xml);
        let mut path = Vec::<Vec<u8>>::new();
        let mut sheets = vec![];
        let mut links = vec![];
        let mut names = BTreeSet::new();
        let mut calc = None;
        let mut insert = None;
        let mut prefix = String::new();
        let mut protected = false;
        loop {
            let pos = r.buffer_position() as usize;
            let (ns, event) = r.read_resolved_event().map_err(invalid)?;
            let valid = spreadsheet(&ns);
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let name = e.local_name();
                    let tag = if valid { name.as_ref() } else { b"?" };
                    if path.is_empty() {
                        if tag != b"workbook" {
                            return Err(invalid(crate::i18n::tr("缺少工作簿根元素")));
                        }
                        if let Some(p) = e.name().prefix() {
                            prefix =
                                format!("{}:", std::str::from_utf8(p.as_ref()).map_err(invalid)?);
                        }
                    }
                    if path.len() == 2 && path[1] == b"sheets" && tag == b"sheet" {
                        let name = attr(&e, b"name")?
                            .ok_or_else(|| invalid(crate::i18n::tr("工作表没有名称")))?;
                        if !names.insert(name.to_lowercase()) {
                            return Err(invalid(crate::i18n::tr("工作表名称重复")));
                        }
                        links.push(relationship(&r, &e)?);
                        sheets.push(SheetInfo {
                            name,
                            hidden: attr(&e, b"state")?.is_some_and(|s| s != "visible"),
                            part: String::new(),
                        });
                    }
                    if path.len() == 1 {
                        match tag {
                            b"workbookProtection" => {
                                protected |= enabled(&e, b"lockStructure")?
                                    || enabled(&e, b"lockWindows")?
                                    || enabled(&e, b"lockRevision")?;
                            }
                            b"calcPr" => {
                                if calc.is_some() {
                                    return Err(invalid(crate::i18n::tr("计算配置重复")));
                                }
                                let mut element = e.to_owned();
                                element.clear_attributes();
                                for a in e.attributes() {
                                    let a = a.map_err(invalid)?;
                                    if !matches!(
                                        a.key.as_ref(),
                                        b"fullCalcOnLoad" | b"forceFullCalc"
                                    ) {
                                        element.push_attribute(a);
                                    }
                                }
                                element.push_attribute(("fullCalcOnLoad", "1"));
                                element.push_attribute(("forceFullCalc", "1"));
                                if !empty
                                    && !r.read_text(e.name()).map_err(invalid)?.trim().is_empty()
                                {
                                    return Err(invalid(crate::i18n::tr("不支持该计算配置")));
                                }
                                calc = Some((
                                    pos..r.buffer_position() as usize,
                                    format!(
                                        "<{}/>",
                                        std::str::from_utf8(&element).map_err(invalid)?
                                    ),
                                ));
                                continue;
                            }
                            b"oleSize"
                            | b"customWorkbookViews"
                            | b"pivotCaches"
                            | b"smartTagPr"
                            | b"smartTagTypes"
                            | b"webPublishing"
                            | b"fileRecoveryPr"
                            | b"webPublishObjects"
                            | b"extLst" => {
                                insert.get_or_insert(pos);
                            }
                            _ => {}
                        }
                    }
                    if !empty {
                        path.push(tag.to_vec());
                    }
                }
                Event::End(_) if path.pop().as_deref() == Some(b"workbook") => {
                    insert.get_or_insert(pos);
                }
                Event::Eof => break,
                Event::DocType(_) => return Err(invalid(crate::i18n::tr("不支持 DTD"))),
                _ => {}
            }
        }
        if sheets.is_empty() || !path.is_empty() {
            return Err(invalid(crate::i18n::tr("工作簿结构不完整")));
        }
        let ids = links.iter().map(|id| (id.as_str(), "worksheet")).collect();
        let targets = package.targets(&ids)?;
        let mut seen = BTreeSet::new();
        for (sheet, id) in sheets.iter_mut().zip(links) {
            sheet.part = targets[&id].clone();
            if !seen.insert(sheet.part.clone()) {
                return Err(invalid(crate::i18n::tr("工作表重复引用同一部件")));
            }
        }
        let style_xml = package.related_xml(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/styles",
        )?;
        let theme = package.named_related_xml_checked(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/theme",
            check,
        );
        // An unreadable optional style resource must not lock users out of their values.
        let theme = match theme {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            other => other,
        };
        let cell_styles = theme
            .and_then(|part| {
                let palette = part
                    .map(|(_, xml)| palette::Palette::read_theme(&xml))
                    .transpose()?
                    .unwrap_or_default();
                cell_style::Styles::read(style_xml.as_deref().unwrap_or_default(), palette)
            })
            .map_err(|e| e.to_string());
        let formats = style_xml
            .as_deref()
            .map(number_format::NumberFormats::read)
            .transpose()?
            .unwrap_or_default();
        let table = package.named_related_xml_checked(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/sharedStrings",
            check,
        )?;
        let (shared_part, strings) = match table {
            Some((part, xml)) => (Some(part), text::shared_strings(&xml, check)?),
            None => (None, vec![]),
        };
        let at = insert.ok_or_else(|| invalid(crate::i18n::tr("工作簿缺少结束标签")))?;
        let (calc, calc_tag) = calc.unwrap_or_else(|| {
            (
                at..at,
                format!(r#"<{prefix}calcPr fullCalcOnLoad="1" forceFullCalc="1"/>"#),
            )
        });
        Ok(Self {
            structural_base: false,
            package,
            main_xml,
            sheets,
            formats: formats.into(),
            cell_styles: cell_styles.into(),
            shared_part,
            strings: strings.into(),
            edits: BTreeMap::new(),
            column_edits: BTreeMap::new(),
            panes: BTreeMap::new(),
            filters: BTreeMap::new(),
            sorts: BTreeMap::new(),
            history: range::History::default(),
            current: None,
            previous: None,
            initial_sheet_errors: BTreeMap::new(),
            calc,
            calc_tag,
            protected,
        })
    }
    /// Capture the current edits and immutable package for a background print job.
    /// The worker loads its own worksheet and retains the source even after the tab closes.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub fn sheet_pdf_export(
        &self,
        index: usize,
    ) -> impl FnOnce(&Path) -> io::Result<usize> + Send + 'static {
        let mut snapshot = self.export_snapshot();
        move |path| snapshot.export_sheet_pdf(index, path)
    }
    /// A reusable print job for previews of different ranges of the captured revision.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub fn sheet_pdf_range_export(&self, index: usize) -> crate::PrintJob {
        self.sheet_print_revision(index).job(Default::default())
    }

    pub(crate) fn export_snapshot(&self) -> Self {
        Self {
            structural_base: self.structural_base,
            package: self.package.clone(),
            sheets: self.sheets.clone(),
            formats: self.formats.clone(),
            cell_styles: self.cell_styles.clone(),
            shared_part: self.shared_part.clone(),
            strings: self.strings.clone(),
            history: range::History::default(),
            current: None,
            previous: None,
            initial_sheet_errors: BTreeMap::new(),
            edits: self.edits.clone(),
            column_edits: self.column_edits.clone(),
            panes: self.panes.clone(),
            filters: self.filters.clone(),
            sorts: self.sorts.clone(),
            main_xml: self.main_xml.clone(),
            calc: self.calc.clone(),
            calc_tag: self.calc_tag.clone(),
            protected: self.protected,
        }
    }
    pub fn path(&self) -> &Path {
        self.package.path()
    }
    pub(crate) fn checkpoint(&self) -> WorkbookDraft {
        let (snapshot, baseline) = self.package.digests();
        WorkbookDraft {
            structural_base: self.structural_base,
            path: self.path().to_owned(),
            baseline,
            snapshot,
            edits: self.edits.clone(),
            column_edits: self.column_edits.clone(),
            panes: self.panes.clone(),
            filters: self.filters.clone(),
            sorts: self.sorts.clone(),
        }
    }
    pub(crate) fn copy_snapshot(&self, writer: &mut impl std::io::Write) -> io::Result<()> {
        self.package.copy_snapshot(writer)
    }
    pub(crate) fn from_checkpoint(base: &Path, draft: WorkbookDraft) -> io::Result<Self> {
        let mut book = Self::open(base)?;
        book.package
            .restore_identity(draft.path, draft.baseline, draft.snapshot)?;
        book.structural_base = draft.structural_base;
        for (index, cells) in draft.sorts {
            book.restore_sort(index, cells)?;
        }
        for (index, edits) in draft.edits {
            for (addr, value) in edits {
                match value {
                    Edit::Blank { .. } => {
                        book.paste_values(index, addr.parse()?, "")?;
                    }
                    Edit::Formula { expression } => book.set_formula(index, &addr, &expression)?,
                    Edit::Number(n) => book.set_number(index, &addr, n)?,
                    Edit::Text { text, .. } => book.set_text(index, &addr, &text)?,
                }
            }
        }
        for (index, columns) in draft.column_edits {
            if book.protected || book.load(index)?.protected {
                return Err(invalid(crate::i18n::tr("列显示草稿涉及受保护的工作表")));
            }
            book.column_edits.insert(index, columns);
            book.clear_sheet_cache();
            book.load(index)?;
        }
        for (index, pane) in draft.panes {
            book.set_frozen_pane(index, pane.rows, pane.columns, pane.selection)?;
        }
        for (index, filter) in draft.filters {
            filter.validate()?;
            if index >= book.sheets.len() {
                return Err(invalid(crate::i18n::tr("筛选草稿找不到工作表")));
            }
            book.filters.insert(index, filter);
            book.clear_sheet_cache();
            book.load(index)?;
        }
        book.history = range::History::default();
        Ok(book)
    }
    /// Convert an A1 address to one-based row and column coordinates.
    pub fn cell_position(raw: &str) -> io::Result<(usize, usize)> {
        parse_address(raw.trim().to_owned()).map(|(_, row, col)| (row, col))
    }
    /// Used rows and columns include explicitly stored blank or styled cells.
    pub fn sheet_size(&mut self, index: usize) -> io::Result<(usize, usize)> {
        let s = self.load(index)?;
        Ok((s.rows, s.columns))
    }

    pub fn visibility(&mut self, index: usize) -> io::Result<SheetVisibility> {
        Ok(self.load(index)?.visibility.clone())
    }

    pub fn frozen_pane(&mut self, index: usize) -> io::Result<Option<FrozenPane>> {
        if let Some(edit) = self.panes.get(&index) {
            return Ok(edit.frozen());
        }
        Ok(self.load(index)?.frozen)
    }
    pub fn number_editable(&mut self, index: usize, addr: &str) -> io::Result<bool> {
        let protected = self.protected;
        let addr = address(addr)?;
        let s = self.load(index)?;
        Ok(!protected
            && s.number_editable(&addr)
            && !matches!(
                self.edits.get(&index).and_then(|m| m.get(&addr)),
                Some(Edit::Formula { .. })
            ))
    }
    pub fn sheets(&self) -> &[SheetInfo] {
        &self.sheets
    }
    pub(crate) fn visit_search_cells(
        &mut self,
        index: usize,
        check: impl Fn() -> io::Result<()>,
        mut visit: impl FnMut(String, CellDisplay) -> bool,
    ) -> io::Result<()> {
        use std::ops::Bound::{Excluded, Unbounded};
        let visible = self.load_checked(index, Some(&check))?.visibility.clone();
        // Displaying a formula can borrow the book mutably. Take a small batch
        // of keys at a time, preserving the index's deterministic search order.
        let mut after = None;
        loop {
            check()?;
            let start = after.as_deref().map_or(Unbounded, Excluded);
            let batch: Vec<_> = self
                .load(index)?
                .cells
                .range::<str, _>((start, Unbounded))
                .take(256)
                .map(|(address, _)| address.clone())
                .collect();
            let Some(last) = batch.last() else { break };
            after = Some(last.clone());
            for address in batch {
                check()?;
                let (col, row) = formula::coordinates(&address);
                if visible.contains(row, col) {
                    let display = self.display_cell(index, &address)?;
                    if !visit(address, display) {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// Choose the visible saved sheet, falling back to the first visible sheet.
    pub fn initial_sheet(&self, saved: Option<&str>) -> usize {
        saved
            .and_then(|name| {
                self.sheets
                    .iter()
                    .position(|sheet| !sheet.hidden && sheet.name == name)
            })
            .or_else(|| self.sheets.iter().position(|sheet| !sheet.hidden))
            .unwrap_or(0)
    }

    pub(crate) fn prepare_sheet(
        &mut self,
        index: usize,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        check()?;
        if let Err(err) = self.load_checked(index, Some(check)) {
            check()?;
            if err.kind() == io::ErrorKind::Interrupted {
                return Err(err);
            }
            // A damaged first sheet must leave the other sheets accessible.
            self.initial_sheet_errors
                .insert(index, (err.kind(), err.to_string()));
        }
        Ok(())
    }

    fn clear_sheet_cache(&mut self) {
        self.initial_sheet_errors.clear();
        self.current = None;
        self.previous = None;
    }

    fn load(&mut self, index: usize) -> io::Result<&Sheet> {
        self.load_checked(index, None)
    }
    fn load_checked(
        &mut self,
        index: usize,
        check: Option<&dyn Fn() -> io::Result<()>>,
    ) -> io::Result<&Sheet> {
        if let Some((kind, message)) = self.initial_sheet_errors.get(&index) {
            return Err(io::Error::new(*kind, message.clone()));
        }
        if self.previous.as_ref().is_some_and(|(id, _)| *id == index) {
            std::mem::swap(&mut self.current, &mut self.previous);
        }
        if self.current.as_ref().is_none_or(|(i, _)| *i != index) {
            if index >= self.sheets.len() {
                return Err(invalid(crate::i18n::tr("工作表不存在")));
            }
            let mut parsed = if let Some(check) = check {
                let xml = self
                    .package
                    .read_xml_checked(&self.sheets[index].part, check)?;
                let xml = self.apply_view(index, xml)?;
                Sheet::parse_checked(&xml, &self.strings, check)?
            } else {
                Sheet::parse(&self.view_xml(index)?, &self.strings)?
            };
            if let Some(edits) = self.edits.get(&index) {
                for addr in edits.keys() {
                    parsed.include_address(addr);
                }
            }
            self.previous = self.current.replace((index, parsed));
        }
        Ok(&self.current.as_ref().unwrap().1)
    }
    fn needs_calculation(&self) -> bool {
        self.structural_base
            || !self.edits.is_empty()
            || self.filters.values().any(|e| e.changes_row_visibility())
            || !self.sorts.is_empty()
    }
    /// An absent formula cache means the result needs a calculation engine that supports the expression.
    pub fn cell(&mut self, index: usize, addr: &str) -> io::Result<CellValue> {
        Ok(self.cell_checked(index, &address(addr)?, &|| Ok(()))?.0)
    }

    fn cell_checked(
        &mut self,
        index: usize,
        addr: &str,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<(CellValue, Option<FormulaType>)> {
        self.load_checked(index, Some(check))?;
        let dirty = self.needs_calculation();
        let mut value = self
            .edits
            .get(&index)
            .and_then(|m| m.get(addr))
            .map(Edit::value)
            .or_else(|| {
                self.current
                    .as_ref()?
                    .1
                    .cells
                    .get(addr)
                    .map(|c| c.value.clone())
            })
            .unwrap_or(CellValue::Blank);
        let mut kind = None;
        if let CellValue::Formula { cached, .. } = &mut value {
            let revision = formula::Revision {
                package: &self.package,
                sheets: &self.sheets,
                strings: &self.strings,
                edits: &self.edits,
                changes: sort::SheetChanges {
                    filters: &self.filters,
                    sorts: &self.sorts,
                },
            };
            let sheet = &mut self.current.as_mut().unwrap().1;
            kind = sheet.cells.get(addr).map(|cell| cell.formula_type);
            if dirty || (cached.is_none() && sheet.can_fill_cache(addr)) {
                if sheet.grouped {
                    return Err(invalid(crate::i18n::tr(
                        "工作表含组合公式，无法可靠更新公式缓存",
                    )));
                }
                if sheet.evaluation.is_none() {
                    sheet.evaluation = Some(Box::new(formula::EvaluationCache::new(
                        revision, index, sheet, !dirty, check,
                    )?));
                }
                let result = sheet
                    .evaluation
                    .as_mut()
                    .unwrap()
                    .evaluate(revision, index, addr, check)?;
                kind = result.as_ref().map(formula::Calculated::kind);
                *cached = result.map(|v| v.to_string());
            }
        }
        Ok((value, kind))
    }
    pub fn set_number(&mut self, index: usize, addr: &str, value: f64) -> io::Result<()> {
        if self.protected || !value.is_finite() {
            return Err(invalid(crate::i18n::tr("工作簿受保护或数值无效")));
        }
        let addr = address(addr)?;
        if !self.number_editable(index, &addr)? {
            return Err(invalid(crate::i18n::tr("请选择可编辑的空白或数值单元格")));
        }
        self.record_edit(index, addr, Edit::Number(value))
    }
    pub fn set_text(&mut self, index: usize, addr: &str, value: &str) -> io::Result<()> {
        let addr = address(addr)?;
        text::validate(value)?;
        if !self.input_editable(index, &addr)? || !self.load(index)?.text_editable(&addr) {
            return Err(invalid(crate::i18n::tr("请选择可编辑的文本或空白单元格")));
        }
        let shared = self.load(index)?.cells.get(&addr).and_then(|c| c.shared);
        self.record_edit(
            index,
            addr,
            Edit::Text {
                text: value.to_owned(),
                shared,
            },
        )
    }
    /// Formula entry is explicit. Value pastes and ordinary text entry stay literal.
    pub fn formula_editable(&mut self, index: usize, addr: &str) -> io::Result<bool> {
        let addr = address(addr)?;
        if self.protected {
            return Ok(false);
        }
        let sheet = self.load(index)?;
        if !sheet.writable_location(&addr) {
            return Ok(false);
        }
        let style = sheet.styles.at(&addr);
        let allowed = sheet.cells.get(&addr).is_none_or(|cell| {
            !cell.value_tag.is_empty()
                && (matches!(cell.value, CellValue::Blank | CellValue::Number(_))
                    || cell.formula_body.is_some())
        });
        Ok(allowed
            && !self.formats.is_text(style)
            && !matches!(
                self.edits.get(&index).and_then(|e| e.get(&addr)),
                Some(Edit::Text { .. })
            ))
    }

    pub fn set_formula(&mut self, index: usize, addr: &str, expression: &str) -> io::Result<()> {
        let addr = address(addr)?;
        if !self.formula_editable(index, &addr)? {
            return Err(invalid(crate::i18n::tr(
                "请选择可编辑的数值、普通公式或空白单元格",
            )));
        }
        let original = self
            .current
            .as_ref()
            .unwrap()
            .1
            .cells
            .get(&addr)
            .map(|c| &c.value);
        let restore = matches!(original, Some(CellValue::Formula { expression: old, .. }) if old == expression);
        let change = if restore {
            None
        } else {
            text::validate(expression)?;
            formula::validate(expression, index, &self.sheets)?;
            Some(Edit::Formula {
                expression: expression.into(),
            })
        };
        if self.edits.get(&index).and_then(|m| m.get(&addr)) != change.as_ref() {
            self.commit_inputs(index, addr.parse()?, vec![(addr, change)]);
        }
        Ok(())
    }

    pub fn input_editable(&mut self, index: usize, addr: &str) -> io::Result<bool> {
        let addr = address(addr)?;
        if self.protected {
            return Ok(false);
        }
        let sheet = self.load(index)?;
        let allowed = sheet.text_editable(&addr) || sheet.number_editable(&addr);
        Ok(allowed
            && !matches!(
                self.edits.get(&index).and_then(|e| e.get(&addr)),
                Some(Edit::Formula { .. })
            ))
    }
    /// Existing types are sticky. For untyped cells preserve whitespace and zero-prefixed identifiers.
    pub fn set_input(&mut self, index: usize, addr: &str, raw: &str) -> io::Result<()> {
        self.update_input(index, addr, raw, None)
    }

    /// Checkpoint the current text while keeping one undo step for a cell editor session.
    pub fn set_editor_input(
        &mut self,
        index: usize,
        addr: &str,
        raw: &str,
        editor: u64,
    ) -> io::Result<()> {
        self.update_input(index, addr, raw, Some(editor))
    }

    fn update_input(
        &mut self,
        index: usize,
        addr: &str,
        raw: &str,
        editor: Option<u64>,
    ) -> io::Result<()> {
        let addr = address(addr)?;
        self.load(index)?;
        if let Some(edit) = self.input_change(index, &addr, raw, false)? {
            self.commit_cell_input(index, addr.parse()?, addr, edit, editor);
        }
        Ok(())
    }

    // The outer Option distinguishes a no-op from restoring a value in the source.
    fn input_change(
        &self,
        index: usize,
        addr: &str,
        raw: &str,
        clipboard: bool,
    ) -> io::Result<Option<Option<Edit>>> {
        let sheet = &self.current.as_ref().unwrap().1;
        let cell = sheet.cells.get(addr);
        let original = cell.map_or(&CellValue::Blank, |c| &c.value);
        let old = self.edits.get(&index).and_then(|m| m.get(addr));
        if self.protected
            || !sheet.writable_location(addr)
            || matches!(old, Some(Edit::Formula { .. }))
        {
            return Err(invalid(crate::i18n::tr("此单元格为只读")));
        }
        let effective = old.map(Edit::value);
        match effective.as_ref().unwrap_or(original) {
            CellValue::Text(text) if text == raw && (!clipboard || !raw.is_empty()) => {
                return Ok(None);
            }
            CellValue::Number(n) if n.to_string() == raw => return Ok(None),
            CellValue::Blank if raw.is_empty() => return Ok(None),
            _ => {}
        }
        let shared = cell.and_then(|c| c.shared);
        let text = |value: &str| -> io::Result<Edit> {
            if !sheet.text_editable(addr) {
                return Err(invalid(crate::i18n::tr("请选择可编辑的文本单元格")));
            }
            text::validate(value)?;
            Ok(Edit::Text {
                text: value.to_owned(),
                shared,
            })
        };
        let style = sheet.styles.at(addr);
        let edit = if raw.is_empty() && (clipboard || matches!(original, CellValue::Blank)) {
            if !sheet.number_editable(addr) && !sheet.text_editable(addr) {
                return Err(invalid(crate::i18n::tr("此单元格为只读")));
            }
            Edit::Blank {
                cleared_shared: shared.is_some(),
            }
        } else {
            match original {
                CellValue::Number(_) if sheet.number_editable(addr) => {
                    let n = self
                        .formats
                        .parse_input(style, raw.trim())
                        .ok_or_else(|| invalid(crate::i18n::tr("请输入有效数值")))?;
                    Edit::Number(n)
                }
                CellValue::Text(_) => text(raw)?,
                CellValue::Blank => {
                    let digits = raw.trim_start_matches(['+', '-']).as_bytes();
                    let padded = digits.first() == Some(&b'0')
                        && digits.get(1).is_some_and(u8::is_ascii_digit);
                    let significant = raw
                        .split(['e', 'E'])
                        .next()
                        .unwrap_or(raw)
                        .bytes()
                        .filter(u8::is_ascii_digit)
                        .skip_while(|b| *b == b'0')
                        .count();
                    if let Some(value) = raw.strip_prefix('\'') {
                        text(value)?
                    } else if !padded
                        && significant <= 15
                        && !self.formats.is_text(style)
                        && let Some(n) = self.formats.parse_input(style, raw)
                        && sheet.number_editable(addr)
                    {
                        Edit::Number(n)
                    } else {
                        text(raw)?
                    }
                }
                _ => return Err(invalid(crate::i18n::tr("此单元格为只读"))),
            }
        };
        let change = (edit.value() != *original).then_some(edit);
        Ok((old != change.as_ref()).then_some(change))
    }

    // Replace each override with its inverse in-place. Unrelated cells aren't copied.
    fn swap_inputs(&mut self, index: usize, edits: &mut [(String, Option<Edit>)]) {
        let sheet = &mut self.current.as_mut().unwrap().1;
        let changes = self.edits.entry(index).or_default();
        let mut refresh_extent = false;
        for (addr, edit) in edits {
            if let Some(summary) = &mut sheet.csv_visibility {
                let base = sheet
                    .cells
                    .get(addr)
                    .map_or(&CellValue::Blank, |cell| &cell.value);
                summary.update(
                    &sheet.visibility,
                    addr,
                    csv::populated(base, changes.get(addr)),
                    csv::populated(base, edit.as_ref()),
                );
            }
            *edit = if let Some(value) = edit.take() {
                sheet.include_address(addr);
                changes.insert(addr.clone(), value)
            } else {
                let previous = changes.remove(addr);
                refresh_extent |= previous.is_some()
                    && sheet
                        .cells
                        .get(addr)
                        .is_some_and(|c| c.value == CellValue::Blank);
                previous
            };
        }
        sheet.evaluation = None;
        if let Some((_, other)) = &mut self.previous {
            other.evaluation = None;
        }
        if changes.is_empty() {
            self.edits.remove(&index);
        }
        if refresh_extent {
            self.current = None;
        }
    }
    fn record_edit(&mut self, index: usize, addr: String, value: Edit) -> io::Result<()> {
        let unchanged = self
            .load(index)?
            .cells
            .get(&addr)
            .is_some_and(|c| c.value == value.value());
        let change = (!unchanged).then_some(value);
        if self.edits.get(&index).and_then(|m| m.get(&addr)) != change.as_ref() {
            self.commit_inputs(index, addr.parse()?, vec![(addr, change)]);
        }
        Ok(())
    }
    /// Clearing newly entered content restores the original blank cell.
    pub fn restore_blank(&mut self, index: usize, addr: &str) -> io::Result<()> {
        let addr = address(addr)?;
        if !self.number_editable(index, &addr)?
            || self
                .load(index)?
                .cells
                .get(&addr)
                .is_some_and(|c| c.value != CellValue::Blank)
        {
            return Err(invalid(crate::i18n::tr("请输入有效数值")));
        }
        if self
            .edits
            .get(&index)
            .is_some_and(|m| m.contains_key(&addr))
        {
            self.commit_inputs(index, addr.parse()?, vec![(addr, None)]);
        }
        Ok(())
    }
    pub fn save(&mut self) -> io::Result<()> {
        let path = self.path().to_owned();
        self.write(&path, true)
    }
    pub fn save_as(&mut self, path: &Path) -> io::Result<()> {
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("xlsx"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .xlsx 扩展名")));
        }
        let path = std::path::absolute(path)?;
        let target = path
            .parent()
            .ok_or_else(|| invalid(crate::i18n::tr("缺少输出目录")))?
            .canonicalize()?
            .join(
                path.file_name()
                    .ok_or_else(|| invalid(crate::i18n::tr("缺少输出文件名")))?,
            );
        self.write(&target, false)
    }
    fn write(&mut self, target: &Path, replace: bool) -> io::Result<()> {
        self.finish_cell_input();
        let main = self.package.main_name().to_owned();
        let lookup: BTreeMap<_, _> = self
            .sheets
            .iter()
            .enumerate()
            .map(|(i, s)| (s.part.as_str(), i))
            .collect();
        let shared = text::SharedEdits::new(
            &self.strings,
            self.edits.values().flat_map(|e| e.values()),
            !self.sorts.is_empty(),
        );
        let source = self.package.clone();
        let chain = if !self.sorts.is_empty()
            || self
                .edits
                .values()
                .flatten()
                .any(|(_, v)| matches!(v, Edit::Formula { .. }))
        {
            calc_chain::part(&source)?
        } else {
            None
        };
        let rels = source.relationships_name();
        let calculate = self.needs_calculation();
        self.package
            .write_parts(target, replace, chain.as_deref(), |name, zip| {
                if let Some(part) = &chain
                    && (name == rels || name == "[Content_Types].xml")
                {
                    let mut xml = String::new();
                    zip.by_name(name)?.read_to_string(&mut xml)?;
                    return Ok(Some(
                        calc_chain::remove_reference(&xml, name == rels, part)?
                            .into_bytes()
                            .into(),
                    ));
                }
                let pane_edit = lookup.get(name).and_then(|index| self.panes.get(index));
                if name == main {
                    let mut xml = std::borrow::Cow::Borrowed(self.main_xml.as_str());
                    if calculate {
                        xml.to_mut()
                            .replace_range(self.calc.clone(), &self.calc_tag);
                    }
                    if !self.panes.is_empty()
                        && let Some(with_view) = pane::ensure_book_view(&xml)?
                    {
                        xml = std::borrow::Cow::Owned(with_view);
                    }
                    for (index, edit) in &self.filters {
                        if let Some(range) = edit.created_range {
                            let (span, element) = filter::filter_name_patch(
                                &xml,
                                *index,
                                &self.sheets[*index].name,
                                range,
                            )?;
                            xml.to_mut().replace_range(span, &element);
                        }
                    }
                    return Ok(match xml {
                        std::borrow::Cow::Owned(value) => Some(value.into_bytes().into()),
                        std::borrow::Cow::Borrowed(_) => None,
                    });
                }
                let columns = lookup
                    .get(name)
                    .and_then(|index| self.column_edits.get(index));
                if !calculate {
                    let filter = lookup.get(name).and_then(|index| self.filters.get(index));
                    if pane_edit.is_some() || columns.is_some() || filter.is_some() {
                        let mut xml = String::new();
                        zip.by_name(name)?.read_to_string(&mut xml)?;
                        if let Some(edit) = pane_edit {
                            xml = pane::rewrite(&xml, *edit)?;
                        }
                        if let Some(edits) = columns {
                            xml = columns::rewrite(&xml, edits)?;
                        }
                        if let Some(edit) = filter {
                            xml = filter::rewrite(&xml, edit)?;
                        }
                        return Ok(Some(xml.into_bytes().into()));
                    }
                    return Ok(None);
                }
                if self.shared_part.as_deref() == Some(name) && shared.needs_append() {
                    let mut xml = String::new();
                    zip.by_name(name)?.read_to_string(&mut xml)?;
                    return Ok(Some(
                        shared.append(&xml, &self.strings)?.into_bytes().into(),
                    ));
                }
                let Some(&index) = lookup.get(name) else {
                    return Ok(None);
                };
                let mut xml = String::new();
                zip.by_name(name)?.read_to_string(&mut xml)?;
                let mut rewritten = false;
                if let Some(edit) = pane_edit {
                    xml = pane::rewrite(&xml, *edit)?;
                    rewritten = true;
                }
                if let Some(edits) = columns {
                    xml = columns::rewrite(&xml, edits)?;
                    rewritten = true;
                }
                if self.sorts.contains_key(&index) || self.filters.contains_key(&index) {
                    xml = sort::SheetChanges {
                        filters: &self.filters,
                        sorts: &self.sorts,
                    }
                    .apply(index, xml, &self.strings)?;
                    rewritten = true;
                }
                let mut sheet = Sheet::parse(&xml, &self.strings)?;
                if let Some(edits) = self.edits.get(&index)
                    && let Some(updated) = sparse::insert(&xml, &sheet, edits)?
                {
                    rewritten = true;
                    xml = updated;
                    sheet = Sheet::parse(&xml, &self.strings)?;
                }
                if sheet.grouped {
                    return Err(invalid(crate::i18n::tr(
                        "工作簿含组合公式，无法可靠更新全部公式缓存",
                    )));
                }
                let mut patches = vec![];
                let mut computed = sheet.recalculate(
                    index,
                    formula::Revision {
                        package: &source,
                        sheets: &self.sheets,
                        strings: &self.strings,
                        edits: &self.edits,
                        changes: sort::SheetChanges {
                            filters: &self.filters,
                            sorts: &self.sorts,
                        },
                    },
                )?;
                for (addr, cell) in sheet.cells {
                    let edit = self.edits.get(&index).and_then(|m| m.get(&addr));
                    if let Some(Edit::Formula { expression }) = edit
                        && let CellValue::Formula {
                            expression: original,
                            ..
                        } = &cell.value
                        && original != expression
                    {
                        patches.push((
                            cell.formula_body
                                .clone()
                                .ok_or_else(|| invalid(crate::i18n::tr("缺少公式正文")))?,
                            quick_xml::escape::escape(formula::spelling(expression, true))
                                .into_owned(),
                        ));
                    }
                    if let Some(value) = edit.filter(|v| !matches!(v, Edit::Formula { .. })) {
                        let replacement = match value {
                            Edit::Formula { .. } => unreachable!(),
                            Edit::Number(n) => n.to_string(),
                            Edit::Text {
                                text,
                                shared: Some(id),
                            } => shared.ids[&(*id, text.as_str())].to_string(),
                            Edit::Text { shared: None, .. } | Edit::Blank { .. } => continue,
                        };
                        patches.push((
                            cell.slot
                                .ok_or_else(|| invalid(crate::i18n::tr("缺少单元格值节点")))?,
                            replacement,
                        ));
                    } else if matches!(cell.value, CellValue::Formula { .. }) {
                        if let Some(value) = computed.remove(&addr).flatten()
                            && !cell.value_tag.is_empty()
                        {
                            let kind = value.kind();
                            if cell.formula_type != kind {
                                let mut reader =
                                    quick_xml::Reader::from_str(&xml[cell.opening.clone()]);
                                let Event::Start(tag) = reader.read_event().map_err(invalid)?
                                else {
                                    return Err(invalid(crate::i18n::tr("公式单元格缺少起始标签")));
                                };
                                patches.push((
                                    cell.opening,
                                    sparse::tag_with_attribute(
                                        &tag,
                                        "t",
                                        match kind {
                                            FormulaType::Text => Some("str"),
                                            FormulaType::Boolean => Some("b"),
                                            FormulaType::Error => Some("e"),
                                            _ => None,
                                        },
                                        false,
                                    )?,
                                ));
                            }
                            let span = cell.cache.unwrap_or(cell.formula_end..cell.formula_end);
                            let tag = cell.value_tag;
                            patches.push((span, format!("<{tag}>{}</{tag}>", value.xml_value())));
                        } else if let Some(span) = cell.cache {
                            patches.push((span, String::new()));
                        }
                    }
                }
                if patches.is_empty() {
                    return Ok(rewritten.then(|| xml.into_bytes().into()));
                }
                patches.sort_unstable_by_key(|(r, _)| r.start);
                let mut out = String::with_capacity(xml.len());
                let mut offset = 0;
                for (r, v) in patches {
                    out.push_str(&xml[offset..r.start]);
                    out.push_str(&v);
                    offset = r.end;
                }
                out.push_str(&xml[offset..]);
                Ok(Some(out.into_bytes().into()))
            })
    }
}

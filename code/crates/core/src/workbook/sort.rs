//! Stable sorting of visible detail records inside an existing worksheet filter range.
use super::{
    CellRange, CellValue, Edit, Item, Sheet, Workbook, attr, formula, invalid, sparse::ref_at,
    spreadsheet,
};
use quick_xml::{NsReader, events::Event};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    io,
};

// Older drafts carry just the new value and retain the destination format.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum SortedCell {
    Moved { value: Edit, style: Option<usize> },
    PreviousFormat(Edit),
}
impl SortedCell {
    fn value(&self) -> &Edit {
        match self {
            Self::Moved { value, .. } | Self::PreviousFormat(value) => value,
        }
    }
}
pub(super) type SortedSheets = BTreeMap<usize, BTreeMap<String, SortedCell>>;

// Sorting establishes new cell types at the destination. Subsequent editor input is
// applied over this revision, so a moved literal or formula stays editable normally.
#[derive(Clone, Copy)]
pub(super) struct SheetChanges<'a> {
    pub filters: &'a super::filter::Edits,
    pub sorts: &'a SortedSheets,
}
impl SheetChanges<'_> {
    pub(super) fn apply(
        self,
        index: usize,
        mut xml: String,
        strings: &[Item],
    ) -> io::Result<String> {
        if let Some(cells) = self.sorts.get(&index) {
            let sheet = Sheet::parse(&xml, strings)?;
            let entries = cells.iter().map(|(addr, cell)| {
                let style = match cell {
                    SortedCell::Moved { style, .. } => *style,
                    SortedCell::PreviousFormat(_) => sheet.styles.explicit(addr),
                };
                (addr, cell.value(), style)
            });
            if let Some(updated) = super::sparse::write_cells(&xml, &sheet, entries, true)? {
                xml = updated;
            }
        }
        if let Some(edit) = self.filters.get(&index) {
            xml = super::filter::rewrite(&xml, edit)?;
        }
        Ok(xml)
    }
}

pub(super) struct Transfer {
    addr: String,
    sorted: Option<SortedCell>,
    input: Option<Edit>,
}
impl Transfer {
    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.addr.capacity()
            + [
                self.sorted.as_ref().map(SortedCell::value),
                self.input.as_ref(),
            ]
            .into_iter()
            .flatten()
            .map(|e| match e {
                Edit::Text { text, .. } => text.capacity(),
                Edit::Formula { expression } => expression.capacity(),
                _ => 0,
            })
            .sum::<usize>()
    }
}
#[derive(Default)]
enum Key {
    Number(f64),
    Text(String),
    #[default]
    Empty,
}
impl Key {
    fn cmp(&self, other: &Self, descending: bool) -> Ordering {
        let order = match (self, other) {
            (Self::Empty, Self::Empty) => return Ordering::Equal,
            (Self::Empty, _) => return Ordering::Greater,
            (_, Self::Empty) => return Ordering::Less,
            (Self::Number(a), Self::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Number(_), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Number(_)) => Ordering::Greater,
        };
        if descending { order.reverse() } else { order }
    }
}

fn overlaps(a: CellRange, b: CellRange) -> bool {
    let (ar, ac) = a.top_left();
    let (br, bc) = b.top_left();
    let (az, ax) = a.bottom_right();
    let (bz, bx) = b.bottom_right();
    ar <= bz && br <= az && ac <= bx && bc <= ax
}

// A value transfer cannot move a note, hyperlink, validation rule or anchored object.
fn check_objects(
    book: &Workbook,
    sheet: usize,
    area: CellRange,
    table: bool,
) -> io::Result<BTreeMap<usize, f64>> {
    let part = &book.sheets[sheet].part;
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let rel = format!(
        "{}_rels/{file}.rels",
        if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        }
    );
    let archive = zip::ZipArchive::new(book.package.open_snapshot()?)?;
    if archive.index_for_name(&rel).is_some() {
        let xml = book.package.read_xml(&rel)?;
        let mut r = quick_xml::Reader::from_str(&xml);
        loop {
            match r.read_event().map_err(invalid)? {
                Event::Start(e) | Event::Empty(e)
                    if e.local_name().as_ref() == b"Relationship"
                        && !attr(&e, b"Type")?.is_some_and(|t| t.ends_with("/hyperlink") || (table && (t=="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" || t=="http://purl.oclc.org/ooxml/officeDocument/relationships/table"))) =>
                {
                    return Err(invalid(crate::i18n::tr("工作表关联了批注、表格或图形，暂不移动明细")));
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    let mut heights = BTreeMap::new();
    let mut row = 0;
    let mut detail_formula = false;
    let xml = book.package.read_xml(part)?;
    let mut r = NsReader::from_str(&xml);
    loop {
        let (ns, event) = r.read_resolved_event().map_err(invalid)?;
        match event {
            Event::Start(e) | Event::Empty(e) if spreadsheet(&ns) => {
                let local = e.local_name();
                if local.as_ref() == b"c" {
                    detail_formula = attr(&e, b"r")?
                        .and_then(|a| Workbook::cell_position(&a).ok())
                        .is_some_and(|(r, c)| area.contains(r, c));
                }
                if local.as_ref() == b"f"
                    && detail_formula
                    && !e.attributes().all(|a| {
                        a.is_ok_and(|a| a.key.as_ref() == b"t" && a.value.as_ref() == b"normal")
                    })
                {
                    return Err(invalid(crate::i18n::tr(
                        "明细含带额外计算属性的公式，无法保留其行语义",
                    )));
                }
                let attr_name = match local.as_ref() {
                    b"row" => {
                        row = attr(&e, b"r")?
                            .map(|v| v.parse::<usize>().map_err(invalid))
                            .transpose()?
                            .unwrap_or(row + 1);
                        if let Some(height) = attr(&e, b"ht")? {
                            heights.insert(row, height.parse().map_err(invalid)?);
                        }
                        continue;
                    }
                    b"ext"
                        if !matches!(
                            attr(&e, b"uri")?.as_deref(),
                            Some(super::filter::EXT | super::filter::TABLE_MANUAL_EXT)
                        ) =>
                    {
                        return Err(invalid(crate::i18n::tr(
                            "工作表含扩展对象，无法核实其行位置，已保留原顺序",
                        )));
                    }

                    b"hyperlink" | b"mergeCell" | b"sortState" => b"ref".as_slice(),
                    b"conditionalFormatting" | b"dataValidation" => b"sqref",
                    b"c" if [b"cm".as_slice(), b"vm", b"ph"]
                        .into_iter()
                        .any(|k| e.try_get_attribute(k).ok().flatten().is_some()) =>
                    {
                        b"r"
                    }
                    _ => continue,
                };
                for s in attr(&e, attr_name)?
                    .unwrap_or_default()
                    .split_ascii_whitespace()
                {
                    let bounds = s.replace('$', "").parse::<CellRange>()?;
                    if overlaps(area, bounds) {
                        return Err(invalid(crate::ui_format!(
                            "{bounds} 含合并区域、链接、规则或已记录的排序，暂不移动明细",
                            "Cannot move rows in {bounds} containing merges, links, rules or recorded sorts"
                        )));
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(heights)
}

impl Workbook {
    pub(super) fn swap_sorted(&mut self, index: usize, cells: &mut [Transfer]) {
        let sorted = self.sorts.entry(index).or_default();
        let inputs = self.edits.entry(index).or_default();
        for c in cells {
            c.sorted = match c.sorted.take() {
                Some(next) => sorted.insert(c.addr.clone(), next),
                None => sorted.remove(&c.addr),
            };
            c.input = match c.input.take() {
                Some(next) => inputs.insert(c.addr.clone(), next),
                None => inputs.remove(&c.addr),
            };
        }
        if inputs.is_empty() {
            self.edits.remove(&index);
        }
        if sorted.is_empty() {
            self.sorts.remove(&index);
        }
        self.clear_sheet_cache();
    }
    pub(super) fn restore_sort(
        &mut self,
        index: usize,
        cells: BTreeMap<String, SortedCell>,
    ) -> io::Result<()> {
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("排序草稿涉及受保护的工作表")));
        }
        let area = self
            .visibility(index)?
            .filter
            .ok_or_else(|| invalid(crate::i18n::tr("排序草稿缺少原筛选区域")))?;
        for (addr, edit) in &cells {
            let (r, c) = Self::cell_position(addr)?;
            if !area.contains(r, c) || r == area.top_left().0 || super::address(addr)? != *addr {
                return Err(invalid(crate::i18n::tr("排序草稿超出明细区域")));
            }
            match edit.value() {
                Edit::Formula { expression } => formula::validate(expression, index, &self.sheets)?,
                Edit::Text { text, .. } => super::text::validate(text)?,
                _ => {}
            }
        }
        self.sorts.insert(index, cells);
        self.clear_sheet_cache();
        Ok(())
    }
    /// Sort only the visible records. The header, filtered/manual hides, and
    /// columns outside the displayed range retain their physical positions.
    pub fn sort_visible_details(
        &mut self,
        index: usize,
        column: usize,
        descending: bool,
    ) -> io::Result<usize> {
        let range = self
            .visibility(index)?
            .filter
            .ok_or_else(|| invalid(crate::i18n::tr("请选择带筛选区域的明细表")))?;
        self.sort_range(index, range, column, descending, false)
    }

    pub(super) fn sort_range(
        &mut self,
        index: usize,
        range: CellRange,
        column: usize,
        descending: bool,
        table: bool,
    ) -> io::Result<usize> {
        if self.protected || self.load(index)?.protected {
            return Err(invalid(crate::i18n::tr("工作簿或工作表已受保护")));
        }
        let view = self.visibility(index)?;
        let (header, left) = range.top_left();
        let (last, right) = range.bottom_right();
        if !(left..=right).contains(&column) {
            return Err(invalid(crate::i18n::tr("请选择筛选区域内的排序列")));
        }
        if last == header {
            return Ok(0);
        }
        let area = format!("{}:{}", ref_at(left, header + 1), ref_at(right, last)).parse()?;
        let heights = check_objects(self, index, area, table)?;
        let sheet = &self.current.as_ref().unwrap().1;
        if sheet.grouped {
            return Err(invalid(crate::i18n::tr(
                "工作表含组合公式，无法安全移动明细",
            )));
        }
        let edits = self.edits.get(&index);
        let mut calculated = None;
        let mut records: BTreeMap<usize, BTreeMap<usize, CellValue>> = BTreeMap::new();
        let mut keys = BTreeMap::new();
        for (addr, cell) in &sheet.cells {
            let (c, r) = formula::coordinates(addr);
            if !area.contains(r, c) || !view.rows.contains(r) {
                continue;
            }
            let value = edits
                .and_then(|m| m.get(addr))
                .map(super::Edit::value)
                .unwrap_or_else(|| cell.value.clone());
            if !cell.inline.is_plain()
                || cell
                    .shared
                    .is_some_and(|id| !self.strings[id].layout.is_plain())
                || cell.locked_text
            {
                return Err(invalid(crate::ui_format!(
                    "{addr} 含富文本或附加信息，暂不移动",
                    "{addr} contains rich text or extra metadata and cannot be moved"
                )));
            }
            let key = match &value {
                CellValue::Blank if sheet.styles.explicit(addr).is_none() => continue,
                CellValue::Blank => Key::Empty,
                CellValue::Number(n) if n.is_finite() => Key::Number(*n),
                CellValue::Text(text) if text.is_empty() => Key::Empty,
                CellValue::Text(text) => {
                    if c == column {
                        Key::Text(text.to_lowercase())
                    } else {
                        Key::Empty
                    }
                }
                CellValue::Formula { expression, .. } => {
                    let base_formula = matches!(cell.value, CellValue::Formula { .. });
                    if base_formula && (cell.formula_body.is_none() || cell.value_tag.is_empty()) {
                        return Err(invalid(crate::ui_format!(
                            "{addr} 不是普通数值公式",
                            "{addr} is not a simple numeric formula"
                        )));
                    }
                    formula::validate(expression, index, &self.sheets)
                        .map_err(|e| invalid(format!("{addr}：{e}")))?;
                    if c != column {
                        Key::Empty
                    } else {
                        if calculated.is_none() {
                            calculated =
                                Some(sheet.recalculate(index, self.calculation_revision())?);
                        }
                        let key = calculated
                            .as_ref()
                            .and_then(|m| m.get(addr))
                            .cloned()
                            .flatten()
                            .ok_or_else(|| {
                                invalid(crate::ui_format!(
                                    "{addr} 的排序公式无法算出数值",
                                    "Sort formula at {addr} has no numeric result"
                                ))
                            })?;
                        match key {
                            formula::Calculated::Number(n) => Key::Number(n),
                            formula::Calculated::Text(t) => Key::Text(t.to_lowercase()),
                            formula::Calculated::Boolean(_) => {
                                return Err(invalid(crate::ui_format!(
                                    "{addr} 含布尔结果，暂不移动该明细",
                                    "Row at {addr} has a Boolean result and cannot be moved"
                                )));
                            }
                            formula::Calculated::Error(_) => {
                                return Err(invalid(crate::ui_format!(
                                    "{addr} 的排序公式出错 · {key}",
                                    "Sort formula error at {addr} · {key}"
                                )));
                            }
                        }
                    }
                }
                _ => {
                    return Err(invalid(crate::ui_format!(
                        "{addr} 含日期或特殊类型，暂不移动该明细",
                        "Row at {addr} has a date or special type and cannot be moved"
                    )));
                }
            };
            if c == column {
                keys.insert(r, key);
            }
            records.entry(r).or_default().insert(c, value);
        }
        let positions: Vec<_> = view
            .rows
            .positions(header + 1, last)
            .filter_map(|rank| view.rows.coordinate(rank))
            .collect();
        let mut sorted = positions.clone();
        sorted.sort_by(|a, b| {
            keys.get(a)
                .unwrap_or(&Key::Empty)
                .cmp(keys.get(b).unwrap_or(&Key::Empty), descending)
        });
        let mut changes = Vec::new();
        let mut moved = 0;
        for (dest, src) in positions.into_iter().zip(sorted) {
            if dest == src {
                continue;
            }
            let dest_cells = records.get(&dest);
            let src_cells = records.get(&src);
            if heights.get(&dest) != heights.get(&src) {
                return Err(invalid(crate::ui_format!(
                    "第 {src} 行和第 {dest} 行的行高不同，暂不移动",
                    "Rows {src} and {dest} have different heights and cannot be moved"
                )));
            }
            let previous_count = changes.len();
            let cols: BTreeSet<_> = dest_cells
                .into_iter()
                .flat_map(|m| m.keys())
                .chain(src_cells.into_iter().flat_map(|m| m.keys()))
                .copied()
                .collect();
            for col in cols {
                let old = dest_cells
                    .and_then(|m| m.get(&col))
                    .unwrap_or(&CellValue::Blank);
                let new = src_cells
                    .and_then(|m| m.get(&col))
                    .unwrap_or(&CellValue::Blank);
                let addr = ref_at(col, dest);
                let from = ref_at(col, src);
                let sheet = &self.current.as_ref().unwrap().1;
                let source_style = sheet.styles.at(&from);
                let style = sheet.styles.explicit(&from).or_else(|| {
                    (source_style != sheet.styles.inherited_at(&addr)).then_some(source_style)
                });
                let same_style = style == sheet.styles.explicit(&addr);
                let sorted = match new {
                    CellValue::Formula { expression, .. } => {
                        let expression = formula::move_rows(
                            expression,
                            index,
                            &self.sheets,
                            dest as isize - src as isize,
                        )
                        .map_err(|e| invalid(format!("{from} → {addr}：{e}")))?;
                        if same_style
                            && matches!(old,CellValue::Formula{expression:existing,..} if existing==&expression)
                        {
                            continue;
                        }
                        Edit::Formula { expression }
                    }
                    _ if same_style && old == new => continue,
                    CellValue::Blank => Edit::Blank {
                        cleared_shared: false,
                    },
                    CellValue::Number(n) => Edit::Number(*n),
                    CellValue::Text(text) => Edit::Text {
                        text: text.clone(),
                        shared: None,
                    },
                    _ => unreachable!(),
                };
                changes.push(Transfer {
                    addr,
                    sorted: Some(SortedCell::Moved {
                        value: sorted,
                        style,
                    }),
                    input: None,
                });
            }
            moved += usize::from(changes.len() != previous_count);
        }
        if !changes.is_empty() {
            self.commit_sort(index, ref_at(column, header).parse()?, changes);
        }
        Ok(moved)
    }
}

//! Rectangular clipboard transfers. Validate the complete destination before changing a sheet.
use super::{CellValue, Edit, SheetVisibility, Workbook, invalid, sparse::ref_at};
use std::{fmt, io, str::FromStr};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellRange {
    first: (usize, usize),
    last: (usize, usize),
}

impl FromStr for CellRange {
    type Err = io::Error;
    fn from_str(raw: &str) -> io::Result<Self> {
        let (a, b) = raw.split_once(':').unwrap_or((raw, raw));
        let (r1, c1) = Workbook::cell_position(a)?;
        let (r2, c2) = Workbook::cell_position(b)?;
        Ok(Self {
            first: (r1.min(r2), c1.min(c2)),
            last: (r1.max(r2), c1.max(c2)),
        })
    }
}
impl fmt::Display for CellRange {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(fmt, "{}", self.anchor())?;
        if self.first != self.last {
            write!(fmt, ":{}", ref_at(self.last.1, self.last.0))?;
        }
        Ok(())
    }
}
impl serde::Serialize for CellRange {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
impl<'de> serde::Deserialize<'de> for CellRange {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let address = <String as serde::Deserialize>::deserialize(deserializer)?;
        address.parse().map_err(serde::de::Error::custom)
    }
}
impl CellRange {
    pub fn top_left(self) -> (usize, usize) {
        self.first
    }
    pub fn bottom_right(self) -> (usize, usize) {
        self.last
    }
    pub fn is_single(self) -> bool {
        self.first == self.last
    }
    pub fn anchor(self) -> String {
        ref_at(self.first.1, self.first.0)
    }
    pub fn contains(self, row: usize, column: usize) -> bool {
        (self.first.0..=self.last.0).contains(&row)
            && (self.first.1..=self.last.1).contains(&column)
    }
}

// Limit a single clipboard operation to one full Excel column. File exports use their own streaming path.
const MAX_CELLS: usize = Workbook::MAX_ROWS;

impl Workbook {
    pub fn copy_values(&mut self, index: usize, range: CellRange) -> io::Result<String> {
        self.copy_from(index, range, SheetVisibility::default())
    }
    pub fn copy_visible_values(&mut self, index: usize, range: CellRange) -> io::Result<String> {
        let visible = self.visibility(index)?;
        self.copy_from(index, range, visible)
    }
    fn copy_from(
        &mut self,
        index: usize,
        range: CellRange,
        visible: SheetVisibility,
    ) -> io::Result<String> {
        let rows = visible.rows.positions(range.first.0, range.last.0);
        let columns = visible.columns.positions(range.first.1, range.last.1);
        if rows.is_empty() || columns.is_empty() {
            return Err(invalid(crate::i18n::tr("选区没有可见单元格")));
        }
        let (height, width) = (rows.clone().count(), columns.clone().count());
        if height > MAX_CELLS / width {
            return Err(invalid(crate::i18n::tr(
                "复制区域超过单次剪贴板容量，请缩小选区",
            )));
        }
        let mut result = String::new();
        for (i, rank) in rows.enumerate() {
            let row = visible.rows.coordinate(rank).unwrap();
            if i != 0 {
                result.push_str("\r\n");
            }
            for (j, rank) in columns.clone().enumerate() {
                let col = visible.columns.coordinate(rank).unwrap();
                if j != 0 {
                    result.push('\t');
                }
                let addr = ref_at(col, row);
                let value = match self.cell(index, &addr)? {
                    CellValue::Number(n) => n.to_string(),
                    CellValue::Boolean(b) => if b { "TRUE" } else { "FALSE" }.into(),
                    CellValue::Text(s) | CellValue::Date(s) | CellValue::Error(s) => s,
                    CellValue::Formula { cached, .. } => cached.ok_or_else(|| {
                        invalid(crate::ui_format!(
                            "{addr} 的公式待重算",
                            "Formula at {addr} needs recalculation"
                        ))
                    })?,
                    CellValue::Blank => String::new(),
                };
                // Quote an empty field too, so a final single-column blank row survives a round trip.
                if value.is_empty() || value.contains(['\t', '\r', '\n', '"']) {
                    result.push('"');
                    result.push_str(&value.replace('"', "\"\""));
                    result.push('"');
                } else {
                    result.push_str(&value);
                }
            }
        }
        Ok(result)
    }

    /// A single selected cell anchors the transfer. A larger selection must match the source shape.
    pub fn paste_values(
        &mut self,
        index: usize,
        target: CellRange,
        text: &str,
    ) -> io::Result<(CellRange, usize)> {
        self.paste_into(index, target, text, SheetVisibility::default())
    }
    pub fn paste_visible_values(
        &mut self,
        index: usize,
        target: CellRange,
        text: &str,
    ) -> io::Result<(CellRange, usize)> {
        let visible = self.visibility(index)?;
        self.paste_into(index, target, text, visible)
    }
    fn paste_into(
        &mut self,
        index: usize,
        target: CellRange,
        text: &str,
        visible: SheetVisibility,
    ) -> io::Result<(CellRange, usize)> {
        self.load(index)?;
        let row_positions = visible.rows.positions(target.first.0, target.last.0);
        let col_positions = visible.columns.positions(target.first.1, target.last.1);
        if row_positions.is_empty() || col_positions.is_empty() {
            return Err(invalid(crate::i18n::tr("选区没有可见单元格")));
        }
        let top = *row_positions.start();
        let left = *col_positions.start();
        let bounds = || invalid(crate::i18n::tr("粘贴区域超出工作表可见范围"));
        let mut edits = Vec::new();
        let (rows, cols) = visit_fields(text, |row, col, value| {
            let r = visible.rows.coordinate(top + row).ok_or_else(bounds)?;
            let c = visible.columns.coordinate(left + col).ok_or_else(bounds)?;
            let addr = ref_at(c, r);
            let edit = self
                .input_change(index, &addr, value, true)
                .map_err(|e| invalid(format!("{addr}：{e}")))?;
            if let Some(edit) = edit {
                edits.push((addr, edit));
            }
            Ok(())
        })?;
        if !target.is_single() && (row_positions.count(), col_positions.count()) != (rows, cols) {
            return Err(invalid(crate::ui_format!(
                "选区与剪贴板的 {rows} 行 × {cols} 列不匹配",
                "Selection does not match the clipboard's {rows} rows × {cols} columns"
            )));
        }
        let range = CellRange {
            first: (
                visible.rows.coordinate(top).unwrap(),
                visible.columns.coordinate(left).unwrap(),
            ),
            last: (
                visible.rows.coordinate(top + rows - 1).unwrap(),
                visible.columns.coordinate(left + cols - 1).unwrap(),
            ),
        };
        let changes = edits.len();
        if changes != 0 {
            self.commit_inputs(index, range, edits);
        }
        Ok((range, changes))
    }
}

// Excel and Calc use doubled quotes around embedded quotes and may terminate the last record.
fn visit_fields(
    input: &str,
    mut field: impl FnMut(usize, usize, &str) -> io::Result<()>,
) -> io::Result<(usize, usize)> {
    let mut chars = input.chars().peekable();
    let (mut row, mut col, mut width) = (0, 0, None);
    let mut count = 0;
    let mut value = String::new();
    loop {
        count += 1;
        if count > MAX_CELLS {
            return Err(invalid(crate::i18n::tr(
                "粘贴区域超过单次剪贴板容量，请分批粘贴",
            )));
        }
        value.clear();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                match chars.next() {
                    Some('"') if chars.next_if_eq(&'"').is_some() => value.push('"'),
                    Some('"') => break,
                    Some(ch) => value.push(ch),
                    None => return Err(invalid(crate::i18n::tr("剪贴板中的引号未闭合"))),
                }
            }
        } else {
            while let Some(ch) = chars.next_if(|c| !matches!(c, '\t' | '\r' | '\n')) {
                value.push(ch);
            }
        }
        field(row, col, &value)?;
        col += 1;
        match chars.next() {
            Some('\t') => continue,
            Some('\r') => {
                chars.next_if_eq(&'\n');
            }
            Some('\n') | None => {}
            _ => return Err(invalid(crate::i18n::tr("带引号的单元格后缺少分隔符"))),
        }
        if *width.get_or_insert(col) != col {
            return Err(invalid(crate::i18n::tr("剪贴板各行的列数不一致")));
        }
        row += 1;
        if chars.peek().is_none() {
            return Ok((row, col));
        }
        col = 0;
    }
}

#[derive(Default)]
pub(super) struct History {
    pub(super) version: std::sync::Arc<()>,
    editor: Option<(usize, CellRange, u64)>,
    undo: HistoryStack,
    redo: HistoryStack,
}
struct Transfer {
    sheet: usize,
    range: CellRange,
    change: Change,
}
enum Change {
    Structure(Box<Workbook>, usize),
    Cells(Vec<(String, Option<Edit>)>),
    Sort(Vec<super::sort::Transfer>),
    Columns(Vec<(usize, Option<bool>)>),
    Pane(Option<super::pane::PaneEdit>),
    Filter(Option<std::sync::Arc<super::filter::Edit>>),
}
impl Transfer {
    fn bytes(&self) -> usize {
        if let Change::Structure(_, size) = &self.change {
            return *size;
        }
        if let Change::Sort(cells) = &self.change {
            return cells.iter().map(|c| c.bytes()).sum();
        }
        if let Change::Columns(columns) = &self.change {
            return columns.capacity() * std::mem::size_of::<(usize, Option<bool>)>();
        }
        if let Change::Filter(Some(edit)) = &self.change {
            return edit.memory();
        }
        let Change::Cells(edits) = &self.change else {
            return 0;
        };
        edits.capacity() * std::mem::size_of::<(String, Option<Edit>)>()
            + edits
                .iter()
                .map(|(a, e)| {
                    a.capacity()
                        + match e {
                            Some(Edit::Text { text, .. }) => text.capacity(),
                            Some(Edit::Formula { expression }) => expression.capacity(),
                            _ => 0,
                        }
                })
                .sum::<usize>()
    }
}
#[derive(Default)]
struct HistoryStack {
    steps: std::collections::VecDeque<Transfer>,
    bytes: usize,
}
impl HistoryStack {
    fn push(&mut self, step: Transfer) {
        let bytes = step.bytes();
        // Retain the latest action even when one large paste exceeds the history budget.
        while !self.steps.is_empty()
            && (self.steps.len() >= 100 || self.bytes + bytes > 32 * 1024 * 1024)
        {
            self.bytes -= self.steps.pop_front().unwrap().bytes();
        }
        self.bytes += bytes;
        self.steps.push_back(step);
    }
    fn pop(&mut self) -> Option<Transfer> {
        let step = self.steps.pop_back()?;
        self.bytes -= step.bytes();
        Some(step)
    }
}
impl Workbook {
    pub(super) fn commit_structure(&mut self, sheet: usize, selection: CellRange, next: Workbook) {
        let mut previous = Box::new(next);
        self.swap_structure(&mut previous);
        let bytes = previous.package.snapshot_size();
        self.record_transfer(sheet, selection, Change::Structure(previous, bytes));
    }

    fn swap_structure(&mut self, other: &mut Workbook) {
        other.package.follow_identity(&self.package);
        self.clear_sheet_cache();
        std::mem::swap(&mut self.history, &mut other.history);
        std::mem::swap(self, other);
    }

    pub(super) fn commit_sort(
        &mut self,
        index: usize,
        selection: CellRange,
        mut cells: Vec<super::sort::Transfer>,
    ) {
        self.swap_sorted(index, &mut cells);
        self.record_transfer(index, selection, Change::Sort(cells));
    }
    pub(super) fn commit_inputs(
        &mut self,
        index: usize,
        range: CellRange,
        mut edits: Vec<(String, Option<Edit>)>,
    ) {
        self.swap_inputs(index, &mut edits);
        self.record_transfer(index, range, Change::Cells(edits));
    }
    pub(super) fn commit_columns(
        &mut self,
        sheet: usize,
        selection: CellRange,
        mut changes: Vec<(usize, Option<bool>)>,
    ) {
        self.swap_columns(sheet, &mut changes);
        self.record_transfer(sheet, selection, Change::Columns(changes));
    }
    pub fn finish_cell_input(&mut self) {
        self.history.editor = None;
    }
    pub(super) fn commit_cell_input(
        &mut self,
        sheet: usize,
        range: CellRange,
        addr: String,
        edit: Option<Edit>,
        editor: Option<u64>,
    ) {
        let group = editor.map(|id| (sheet, range, id));
        if group.is_some() && self.history.editor == group {
            std::sync::Arc::make_mut(&mut self.history.version);
            let reverted = self.history.undo.steps.back().is_some_and(
                |s| matches!(&s.change, Change::Cells(original) if original[0].1 == edit),
            );
            self.swap_inputs(sheet, &mut [(addr, edit)]);
            if reverted {
                self.history.undo.pop();
                self.finish_cell_input();
            }
        } else {
            self.commit_inputs(sheet, range, vec![(addr, edit)]);
            self.history.editor = group;
        }
    }
    fn swap_columns(&mut self, sheet: usize, changes: &mut [(usize, Option<bool>)]) {
        let edits = self.column_edits.entry(sheet).or_default();
        for (col, value) in changes {
            *value = match *value {
                Some(hidden) => edits.insert(*col, hidden),
                None => edits.remove(col),
            };
        }
        if edits.is_empty() {
            self.column_edits.remove(&sheet);
        }
        self.clear_sheet_cache();
    }
    pub(super) fn commit_filter(
        &mut self,
        index: usize,
        range: CellRange,
        edit: super::filter::Edit,
    ) {
        let previous = self.filters.insert(index, std::sync::Arc::new(edit));
        self.clear_sheet_cache();
        self.record_transfer(index, range, Change::Filter(previous));
    }
    pub(super) fn commit_pane(
        &mut self,
        index: usize,
        range: CellRange,
        edit: Option<super::pane::PaneEdit>,
    ) {
        let previous = self.swap_pane(index, edit);
        self.record_transfer(index, range, Change::Pane(previous));
    }
    fn swap_pane(
        &mut self,
        index: usize,
        edit: Option<super::pane::PaneEdit>,
    ) -> Option<super::pane::PaneEdit> {
        match edit {
            Some(value) => self.panes.insert(index, value),
            None => self.panes.remove(&index),
        }
    }
    fn record_transfer(&mut self, index: usize, range: CellRange, change: Change) {
        self.finish_cell_input();
        std::sync::Arc::make_mut(&mut self.history.version);
        self.history.redo = HistoryStack::default();
        self.history.undo.push(Transfer {
            sheet: index,
            range,
            change,
        });
    }
    pub fn can_undo(&self) -> bool {
        !self.history.undo.steps.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.history.redo.steps.is_empty()
    }
    pub fn undo(&mut self) -> io::Result<Option<(usize, CellRange)>> {
        self.replay(false)
    }
    pub fn redo(&mut self) -> io::Result<Option<(usize, CellRange)>> {
        self.replay(true)
    }
    fn replay(&mut self, redo: bool) -> io::Result<Option<(usize, CellRange)>> {
        self.finish_cell_input();
        let from = if redo {
            &self.history.redo
        } else {
            &self.history.undo
        };
        let Some(sheet) = from.steps.back().map(|s| s.sheet) else {
            return Ok(None);
        };
        self.load(sheet)?;
        std::sync::Arc::make_mut(&mut self.history.version);
        let mut step = if redo {
            self.history.redo.pop()
        } else {
            self.history.undo.pop()
        }
        .unwrap();
        match &mut step.change {
            Change::Structure(book, size) => {
                self.swap_structure(book);
                *size = book.package.snapshot_size();
            }
            Change::Columns(edits) => self.swap_columns(sheet, edits),
            Change::Cells(edits) => self.swap_inputs(sheet, edits),
            Change::Sort(cells) => self.swap_sorted(sheet, cells),
            Change::Filter(value) => {
                let previous = self.filters.remove(&sheet);
                if let Some(edit) = value.take() {
                    self.filters.insert(sheet, edit);
                }
                *value = previous;
                self.clear_sheet_cache();
            }
            Change::Pane(value) => *value = self.swap_pane(sheet, *value),
        }
        let range = step.range;
        let to = if redo {
            &mut self.history.undo
        } else {
            &mut self.history.redo
        };
        to.push(step);
        Ok(Some((sheet, range)))
    }
}

mod ribbon_actions;
pub(super) use ribbon_actions::RibbonAction;
mod colors;
mod csv;
mod fill;
mod filter;
#[cfg(feature = "native-checks")]
mod freeze_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod multi_criteria_check;
#[cfg(feature = "native-checks")]
pub(crate) use freeze_check::FreezeCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use multi_criteria_check::MultiCriteriaCheck;
mod viewport;
use super::*;
use gpui_component::{
    Disableable, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenu},
};
use std::rc::Rc;
use titora_core::{CellRange, CellValue, CsvDelimiter, Workbook};

#[derive(Clone, Copy)]
enum GridAxis {
    Rows,
    Columns,
}

#[derive(Clone, Copy)]
enum GridStructure {
    InsertRow,
    DeleteRows,
    InsertColumn,
    DeleteColumns,
}

actions!(
    titora_grid,
    [
        CreateFilter,
        EditFilter,
        GridUndo,
        GridRedo,
        FillDown,
        FreezeFirstRow,
        FreezeFirstColumn,
        FreezeAtSelection,
        UnfreezePanes,
        InsertRowAbove,
        InsertColumnLeft,
        DeleteSelectedRows,
        DeleteSelectedColumns,
        HideRows,
        ShowRows,
        HideColumns,
        ShowColumns,
        SortAscending,
        SortDescending
    ]
);
use viewport::{COLUMN_WIDTH, LABEL_WIDTH, ROW_HEIGHT, Surface};

const ROWS: usize = 24;
const COLUMNS: usize = 8;

pub(super) struct GridState {
    pub sheet: usize,
    surface: Rc<Surface>,
    preview_surface: Rc<Surface>,
    first_row: usize,
    first_column: usize,
    pub selected: Option<String>,
    pub editing: bool,
    pub(super) formula: Option<(Entity<InputState>, String)>,
    pub range: Option<CellRange>,
    pub(super) cursor: (usize, usize),
    pub(super) focus: FocusHandle,
    pub(super) location: Entity<InputState>,
    pub(super) filter_panel: Option<filter::FilterPanel>,
    show_export: bool,
    csv_mode: csv::Mode,
    fill_request: Option<Arc<()>>,
    delimiter: CsvDelimiter,
    bom: bool,
}
impl GridState {
    pub(super) fn filter_column(&self, range: CellRange) -> usize {
        self.cursor
            .1
            .clamp(range.top_left().1, range.bottom_right().1)
    }

    pub(super) fn scroll_handle(&self) -> &ScrollHandle {
        &self.surface.plain_scroll
    }
    pub(super) fn selected_input(&self, book: &mut Workbook) -> Option<String> {
        let addr = self.selected.as_ref()?;
        if !self.range?.is_single() || !book.input_editable(self.sheet, addr).ok()? {
            return None;
        }
        Some(display(book.cell(self.sheet, addr).ok()?, false))
    }
    fn refresh_selection(
        &mut self,
        book: &mut Workbook,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) {
        let Ok(v) = book.visibility(self.sheet) else {
            return;
        };
        self.first_row = v.rows.nearest(self.first_row).unwrap_or(1);
        self.first_column = v.columns.nearest(self.first_column).unwrap_or(1);
        if let Some(r) = self.range {
            let (row, col) = r.top_left();
            let (end_row, end_col) = r.bottom_right();
            if !v.contains(row, col) || !v.contains(end_row, end_col) {
                let nearest = v.rows.nearest(row).zip(v.columns.nearest(col));
                self.selected = nearest.map(|(r, k)| format!("{}{r}", column_label(k)));
                self.range = self.selected.as_ref().and_then(|a| a.parse().ok());
                self.cursor = nearest.unwrap_or((1, 1));
                let address = self.selected.clone().unwrap_or_default();
                self.location = c.new(|c| InputState::new(w, c).default_value(address));
            }
        }
    }
    pub(super) fn refresh_editor(
        &mut self,
        book: &mut Workbook,
        editor: &mut Entity<InputState>,
        changes: &mut Subscription,
        w: &mut Window,
        c: &mut Context<Workspace>,
    ) {
        self.refresh_selection(book, w, c);
        self.formula = None;
        self.filter_panel = None;
        let value = self.selected_input(book);
        self.editing = value.is_some();
        if let Some(value) = value
            && editor.read(c).value().as_str() != value
        {
            (*editor, *changes) = Workspace::editor(value, EditorKind::Cell, w, c);
        }
    }
    pub fn bookmark(&self, doc: &WorkspaceFile) -> Option<GridBookmark> {
        let WorkspaceFile::Excel(book) = doc else {
            return None;
        };
        let sheet = book.sheets().get(self.sheet).filter(|s| !s.hidden)?;
        Some(GridBookmark {
            sheet: sheet.name.clone(),
            first_row: self.first_row,
            first_column: self.first_column,
            selected: self.selected.as_ref().map(|a| {
                let (r, c) = self.cursor;
                let end = format!("{}{r}", column_label(c));
                if *a == end { end } else { format!("{a}:{end}") }
            }),
        })
    }

    pub fn new(
        book: &mut Workbook,
        bookmark: Option<GridBookmark>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let sheet = book.initial_sheet(bookmark.as_ref().map(|saved| saved.sheet.as_str()));
        let saved = bookmark.filter(|saved| {
            book.sheets()
                .get(sheet)
                .is_some_and(|info| !info.hidden && info.name == saved.sheet)
        });
        let pane = book.frozen_pane(sheet).ok().flatten();
        let (mut first_row, mut first_column) =
            pane.map_or((1, 1), |p| (p.first_row, p.first_column));
        let mut selected = None;
        if let Some(saved) = saved {
            first_row = saved.first_row.clamp(1, Workbook::MAX_ROWS);
            first_column = saved.first_column.clamp(1, Workbook::MAX_COLUMNS);
            selected = saved.selected.filter(|s| s.parse::<CellRange>().is_ok());
        }
        let visible = book.visibility(sheet).unwrap_or_default();
        let row = visible.rows.nearest(first_row);
        let column = visible.columns.nearest(first_column);
        first_row = row.unwrap_or(1);
        first_column = column.unwrap_or(1);
        let saved = selected.filter(|s| {
            s.split(':')
                .all(|a| Workbook::cell_position(a).is_ok_and(|(r, k)| visible.contains(r, k)))
        });
        let addr = saved
            .or_else(|| {
                row.zip(column)
                    .map(|(r, k)| format!("{}{r}", column_label(k)))
            })
            .unwrap_or_default();
        let range: Option<CellRange> = addr.parse().ok();
        let cursor = addr
            .rsplit(':')
            .next()
            .and_then(|a| Workbook::cell_position(a).ok())
            .unwrap_or((first_row, first_column));
        let selected = range.map(|_| addr.split(':').next().unwrap().trim().to_ascii_uppercase());
        Self {
            surface: Rc::default(),
            preview_surface: Rc::default(),
            sheet,
            first_row,
            first_column,
            range,
            cursor,
            selected,
            editing: false,
            formula: None,
            focus: cx.focus_handle(),
            filter_panel: None,
            show_export: false,
            csv_mode: csv::Mode::All,
            fill_request: None,
            delimiter: CsvDelimiter::Comma,
            bom: true,
            location: cx.new(|cx| InputState::new(window, cx).default_value(addr)),
        }
    }
}
fn column_label(mut column: usize) -> String {
    let mut letters = Vec::new();
    while column > 0 {
        column -= 1;
        letters.push((b'A' + (column % 26) as u8) as char);
        column /= 26;
    }
    letters.into_iter().rev().collect()
}
fn display(value: CellValue, formula: bool) -> String {
    match value {
        CellValue::Blank => String::new(),
        CellValue::Number(v) => v.to_string(),
        CellValue::Text(s) | CellValue::Date(s) | CellValue::Error(s) => s,
        CellValue::Boolean(v) => if v { "TRUE" } else { "FALSE" }.into(),
        CellValue::Formula { expression, .. } if formula => format!("={expression}"),
        CellValue::Formula { cached, .. } => cached.unwrap_or_else(|| crate::tr("待重算").into()),
    }
}
impl Workspace {
    pub(super) fn toggle_csv_options(&mut self, index: usize, c: &mut Context<Self>) {
        if let Some(grid) = &mut self.tabs[index].grid {
            grid.show_export = !grid.show_export;
        }
        c.notify();
    }

    pub(super) fn open_csv_options(&mut self, index: usize, c: &mut Context<Self>) {
        if let Some(grid) = &mut self.tabs[index].grid {
            grid.show_export = true;
            c.notify();
        }
    }

    pub(super) fn cancel_csv_export(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = &self.csv_cancel {
            token.store(true, Ordering::Relaxed);
            self.status = crate::tr("正在取消 CSV 导出").into();
            cx.notify();
        }
    }

    pub(super) fn start_csv_export(
        &mut self,
        owner: DocumentId,
        path: PathBuf,
        export: titora_core::CsvExport,
        delimiter: CsvDelimiter,
        bom: bool,
        cx: &mut Context<Self>,
    ) {
        self.status = ui_format!("正在导出 {}", "Exporting {}", name(&path));
        let token = Arc::new(AtomicBool::new(false));
        self.csv_owner = Some(owner);
        self.csv_cancel = Some(token.clone());
        let task = cx.background_executor().spawn(async move {
            let _permit = csv::CSV_JOBS.acquire().await;
            let result =
                export.write_cancellable(&path, delimiter, bom, || token.load(Ordering::Relaxed));
            (path, result)
        });
        cx.spawn(async move |view, cx| {
            let (path, result) = task.await;
            let _ = view.update(cx, |view, cx| {
                view.csv_owner = None;
                view.csv_cancel = None;
                match result {
                    Ok(()) => {
                        view.status = ui_format!("已导出 {}", "Exported {}", path.display());
                        if let Err(err) = view.file_created(&path) {
                            view.status.push_str(&ui_format!(
                                " · 目录刷新失败：{err}",
                                " · Could not refresh folder: {err}"
                            ));
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                        view.status = err.to_string()
                    }
                    Err(err) => {
                        view.status = ui_format!("CSV 导出失败：{err}", "CSV export failed: {err}")
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn grid_clipboard(&mut self, index: usize, paste: bool, w: &mut Window, c: &mut Context<Self>) {
        let result = (|| -> io::Result<String> {
            if paste {
                let text = c
                    .read_from_clipboard()
                    .and_then(|i| i.text())
                    .ok_or_else(|| io::Error::other(crate::tr("剪贴板没有文本")))?;
                return self.paste_grid_text(index, &text, w, c);
            }
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let target = grid
                .range
                .ok_or_else(|| io::Error::other(crate::tr("请选择单元格或区域")))?;
            c.write_to_clipboard(ClipboardItem::new_string(
                book.copy_visible_values(grid.sheet, target)?,
            ));
            Ok(ui_format!(
                "已复制 {target} 的可见值",
                "Copied visible values from {target}"
            ))
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }

    pub(super) fn paste_grid_text(
        &mut self,
        index: usize,
        text: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> io::Result<String> {
        let tab = &mut self.tabs[index];
        tab.sync_editor(c)?;
        let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
            return Err(io::Error::other(crate::tr("请选择工作表")));
        };
        let target = grid
            .range
            .ok_or_else(|| io::Error::other(crate::tr("请选择单元格或区域")))?;
        let (range, changes) = book.paste_visible_values(grid.sheet, target, text)?;
        let sheet = grid.sheet;
        self.finish_grid_edit(index, sheet, range, changes != 0, w, c)?;
        Ok(ui_format!(
            "已粘贴到 {range}，更新 {changes} 个单元格",
            "Pasted into {range} · {changes} cells updated"
        ))
    }

    fn start_formula(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let result = (|| -> io::Result<()> {
            self.checkpoint(index, c)?;
            let tab = &mut self.tabs[index];
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Ok(());
            };
            let range = grid
                .range
                .ok_or_else(|| io::Error::other(crate::tr("请选择单个单元格")))?;
            let addr = range.anchor();
            if range.top_left() != range.bottom_right()
                || !book.formula_editable(grid.sheet, &addr)?
            {
                return Err(io::Error::other(crate::tr(
                    "请选择可编辑的数值、普通公式或空白单元格",
                )));
            }
            let initial = match book.cell(grid.sheet, &addr)? {
                CellValue::Formula { expression, .. } => format!("={expression}"),
                _ => "=".into(),
            };
            let field = c.new(|cx| InputState::new(w, cx).default_value(initial.clone()));
            field.focus_handle(c).focus(w);
            grid.editing = false;
            grid.formula = Some((field, initial));
            tab.temporary = false;
            self.save_session(c);
            Ok(())
        })();
        if let Err(err) = result {
            self.status = err.to_string();
        }
        c.notify();
    }

    fn finish_formula(&mut self, index: usize, apply: bool, w: &mut Window, c: &mut Context<Self>) {
        let result = (|| -> io::Result<()> {
            let tab = &mut self.tabs[index];
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Ok(());
            };
            let Some((field, initial)) = &grid.formula else {
                return Ok(());
            };
            let range = grid
                .range
                .ok_or_else(|| io::Error::other(crate::tr("请选择单个单元格")))?;
            let input = field.read(c).committed_value();
            let changed = apply && input.as_str() != initial;
            if changed {
                let expression = input
                    .trim()
                    .strip_prefix('=')
                    .ok_or_else(|| io::Error::other(crate::tr("公式须以 = 开头")))?;
                book.set_formula(grid.sheet, &range.anchor(), expression)?;
            }
            let sheet = grid.sheet;
            grid.formula = None;
            self.finish_grid_edit(index, sheet, range, changed, w, c)?;
            if changed {
                self.status = ui_format!("已更新 {range} 的公式", "Updated the formula in {range}");
            }
            Ok(())
        })();
        if let Err(err) = result {
            self.status = err.to_string();
        }
        c.notify();
    }

    fn apply_pane(
        &mut self,
        index: usize,
        counts: Option<(usize, usize)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let selection = match grid.range {
                Some(range) => range,
                None => format!("{}{}", column_label(grid.cursor.1), grid.cursor.0).parse()?,
            };
            let (r, k) = selection.top_left();
            let (rows, cols) = match counts {
                Some(pair) => pair,
                None if (r, k) == (1, 1) => {
                    return Err(io::Error::other(crate::tr(
                        "请选择标题下方或编号右侧的单元格",
                    )));
                }
                None => (r - 1, k - 1),
            };
            let sheet = grid.sheet;
            if !book.set_frozen_pane(sheet, rows, cols, selection)? {
                return Ok(crate::tr("窗格设置相同").into());
            }
            let frozen = book.frozen_pane(sheet)?;
            (grid.first_row, grid.first_column) =
                frozen.map_or((1, 1), |p| (p.first_row, p.first_column));
            grid.surface.reset();
            self.finish_grid_edit(index, sheet, selection, true, w, c)?;
            Ok(if (rows, cols) == (0, 0) {
                crate::tr("已取消冻结窗格").into()
            } else {
                ui_format!(
                    "已冻结 {rows} 行、{cols} 列",
                    "Froze {rows} rows and {cols} columns"
                )
            })
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }

    fn change_axis_visibility(
        &mut self,
        index: usize,
        axis: GridAxis,
        hidden: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let range: CellRange = grid
                .location
                .read(c)
                .value()
                .trim()
                .to_ascii_uppercase()
                .parse()?;
            let sheet = grid.sheet;
            let (changed, label) = match axis {
                GridAxis::Rows => (
                    book.set_rows_hidden(sheet, range, hidden)?,
                    ui_format!(
                        "第 {} 至 {} 行",
                        "Rows {}–{}",
                        range.top_left().0,
                        range.bottom_right().0
                    ),
                ),
                GridAxis::Columns => (
                    book.set_columns_hidden(sheet, range, hidden)?,
                    ui_format!(
                        "{} 至 {} 列",
                        "Columns {}–{}",
                        column_label(range.top_left().1),
                        column_label(range.bottom_right().1)
                    ),
                ),
            };
            let visible_rows = book.visibility(sheet)?.rows;
            let count = visible_rows.count_through(range.bottom_right().0)
                - visible_rows.count_through(range.top_left().0 - 1);
            let excluded = matches!(axis, GridAxis::Rows)
                && !hidden
                && count < range.bottom_right().0 - range.top_left().0 + 1;
            if changed {
                self.finish_grid_edit(index, sheet, range, true, w, c)?;
            }
            if excluded {
                return Ok(ui_format!(
                    "{label} 中被当前筛选排除的行仍隐藏",
                    "Rows in {label} excluded by the current filter remain hidden"
                ));
            }
            if !changed {
                return Ok(ui_format!(
                    "{label} 的显示状态相同",
                    "Visibility of {label} is unchanged"
                ));
            }
            Ok(ui_format!(
                "已{}{label}",
                "{} {label}",
                if hidden {
                    crate::tr("隐藏")
                } else {
                    crate::tr("显示")
                }
            ))
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }

    fn sort_details(
        &mut self,
        index: usize,
        descending: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择报价明细")));
            };
            let (sheet, col) = (grid.sheet, grid.cursor.1);
            let view = book.visibility(sheet)?;
            let (scope, moved) =
                if let Some(table) = book.table_filter_at(sheet, grid.cursor.0, col)? {
                    (
                        table.range,
                        book.sort_table_details(sheet, table.range, col, descending)?,
                    )
                } else {
                    let scope = view
                        .filter
                        .ok_or_else(|| io::Error::other(crate::tr("请选择带筛选区域的明细表")))?;
                    (scope, book.sort_visible_details(sheet, col, descending)?)
                };
            if moved == 0 {
                return Ok(crate::tr("明细已按所选顺序排列").into());
            }
            let row = view
                .rows
                .nearest(scope.top_left().0)
                .unwrap_or(scope.top_left().0);
            let anchor = format!("{}{row}", column_label(col)).parse()?;
            grid.filter_panel = None;
            self.finish_grid_edit(index, sheet, anchor, true, w, c)?;
            Ok(ui_format!(
                "{scope} 已按 {} 列{}排列，{moved} 行位置变化",
                "Sorted {scope} by column {} ({}); {moved} rows moved",
                column_label(col),
                if descending {
                    crate::tr("降序")
                } else {
                    crate::tr("升序")
                }
            ))
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }
    fn change_grid_structure(
        &mut self,
        index: usize,
        change: GridStructure,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let selection = grid
                .range
                .ok_or_else(|| io::Error::other(crate::tr("请在网格中选择单元格")))?;
            let (row, col) = selection.top_left();
            let anchor = format!("{}{row}", column_label(col)).parse()?;
            let sheet = grid.sheet;
            let message = match change {
                GridStructure::InsertRow => {
                    book.insert_row_above(sheet, anchor)?;
                    ui_format!("已插入第 {row} 行", "Inserted row {row}")
                }
                GridStructure::DeleteRows => {
                    book.delete_rows(sheet, selection)?;
                    ui_format!(
                        "已删除第 {row} 至 {} 行",
                        "Deleted rows {row}–{}",
                        selection.bottom_right().0
                    )
                }
                GridStructure::DeleteColumns => {
                    book.delete_columns(sheet, selection)?;
                    ui_format!(
                        "已删除 {} 至 {} 列",
                        "Deleted columns {}–{}",
                        column_label(col),
                        column_label(selection.bottom_right().1)
                    )
                }
                GridStructure::InsertColumn => {
                    book.insert_column_left(sheet, anchor)?;
                    ui_format!("已插入 {} 列", "Inserted column {}", column_label(col))
                }
            };
            grid.filter_panel = None;
            self.finish_grid_edit(index, sheet, anchor, true, w, c)?;
            Ok(message)
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }

    pub(super) fn grid_history(
        &mut self,
        index: usize,
        redo: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let action = if redo {
            crate::tr("重做")
        } else {
            crate::tr("撤销")
        };
        let result = (|| -> io::Result<String> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let WorkspaceFile::Excel(book) = &mut tab.doc else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            if let Some((sheet, range)) = if redo { book.redo()? } else { book.undo()? } {
                if tab.source_peer.is_some() {
                    let grid = tab.grid.as_mut().unwrap();
                    grid.refresh_editor(book, &mut tab.editor, &mut tab._changes, w, c);
                    grid.focus.focus(w);
                    self.record_grid_change(index, range, c)?;
                } else {
                    self.finish_grid_edit(index, sheet, range, true, w, c)?;
                }
                Ok(ui_format!(
                    "已{action} {range} 的修改",
                    "{action}: edits to {range}"
                ))
            } else {
                Ok(ui_format!(
                    "没有可{action}的工作表修改",
                    "No sheet edits to {action}"
                ))
            }
        })();
        self.status = result.unwrap_or_else(|e| e.to_string());
        c.notify();
    }
    fn finish_grid_edit(
        &mut self,
        index: usize,
        sheet: usize,
        range: CellRange,
        changed: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> io::Result<()> {
        let tab = &mut self.tabs[index];
        let grid = tab.grid.as_mut().unwrap();
        // A stale single-cell input must never be synchronized over a paste or undo.
        grid.editing = false;
        grid.formula = None;
        grid.sheet = sheet;
        let WorkspaceFile::Excel(book) = &mut tab.doc else {
            return Err(io::Error::other(crate::tr("请选择工作表")));
        };
        let visibility = book.visibility(sheet)?;
        let (row, col) = range.top_left();
        let end = range.bottom_right();
        let range = if visibility.contains(row, col) && visibility.contains(end.0, end.1) {
            range
        } else {
            let row = visibility.rows.nearest(row).unwrap_or(row);
            let col = visibility.columns.nearest(col).unwrap_or(col);
            format!("{}{row}", column_label(col)).parse()?
        };
        grid.range = Some(range);
        grid.selected = Some(range.anchor());
        grid.cursor = range.bottom_right();
        grid.surface.visibility.replace(visibility);
        (grid.first_row, grid.first_column) = grid.surface.reveal(
            book.frozen_pane(sheet)?,
            (grid.first_row, grid.first_column),
            range.top_left(),
        );
        grid.preview_surface.reset();
        grid.location = c.new(|cx| InputState::new(w, cx).default_value(range.to_string()));
        grid.focus.focus(w);
        if changed {
            self.record_grid_change(index, range, c)?;
        } else {
            self.save_session(c);
        }
        Ok(())
    }

    fn record_grid_change(
        &mut self,
        index: usize,
        range: CellRange,
        c: &mut Context<Self>,
    ) -> io::Result<()> {
        let tab = &mut self.tabs[index];
        tab.temporary = false;
        tab.dirty = true;
        tab.local_edits += 1;
        tab.pending = None;
        self.checkpoint(index, c).map_err(|e| {
            io::Error::other(ui_format!(
                "{range} 已更新，草稿写入失败：{e}",
                "Updated {range}, but could not write the draft: {e}"
            ))
        })
    }

    pub(super) fn change_grid(
        &mut self,
        index: usize,
        sheet: usize,
        row: usize,
        column: usize,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let update = (|| -> io::Result<()> {
            self.checkpoint(index, cx)?;
            let tab = &mut self.tabs[index];
            let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, &mut tab.grid) else {
                return Ok(());
            };
            if row > Workbook::MAX_ROWS || column > Workbook::MAX_COLUMNS {
                return Err(io::Error::other(crate::tr("地址超出当前工作表数据范围")));
            }
            let range = select.as_deref().map(str::parse::<CellRange>).transpose()?;
            let visibility = book.visibility(sheet)?;
            if let Some(addr) = select.as_deref() {
                for end in addr.split(':') {
                    let (r, k) = Workbook::cell_position(end)?;
                    if !visibility.contains(r, k) {
                        return Err(io::Error::other(ui_format!(
                            "{end} 位于隐藏的行或列",
                            "{end} is in a hidden row or column"
                        )));
                    }
                }
            }
            let anchor = select
                .as_deref()
                .map(|s| s.split(':').next().unwrap().trim().to_ascii_uppercase());
            let mut editing = false;
            if let Some(addr) = &anchor
                && select.as_ref().is_some_and(|s| !s.contains(':'))
                && book.input_editable(sheet, addr)?
            {
                let (editor, changes) = Self::editor(
                    display(book.cell(sheet, addr)?, false),
                    EditorKind::Cell,
                    window,
                    cx,
                );

                tab.editor = editor;
                tab._changes = changes;
                editing = true;
            }
            tab.pending = None;
            grid.formula = None;
            let (row, column) = if grid.sheet != sheet && select.is_none() {
                book.frozen_pane(sheet)?
                    .map_or((row, column), |p| (p.first_row, p.first_column))
            } else {
                (row, column)
            };
            grid.surface.reset();
            grid.preview_surface.reset();
            grid.sheet = sheet;
            grid.first_row = visibility.rows.nearest(row).unwrap_or(row);
            grid.first_column = visibility.columns.nearest(column).unwrap_or(column);
            grid.cursor = select
                .as_deref()
                .and_then(|s| s.rsplit(':').next())
                .and_then(|s| Workbook::cell_position(s).ok())
                .unwrap_or((grid.first_row, grid.first_column));
            grid.filter_panel = None;
            grid.selected = anchor;
            grid.range = range;
            grid.focus.focus(window);
            grid.editing = editing;
            let location = range
                .map(|r| r.to_string())
                .unwrap_or_else(|| format!("{}{row}", column_label(column)));
            grid.location = cx.new(|cx| InputState::new(window, cx).default_value(location));
            Ok(())
        })();
        match update {
            Ok(()) => self.save_session(cx),
            Err(err) => self.status = err.to_string(),
        }
        cx.notify();
    }

    pub(super) fn sheet_view(
        tab: &mut Tab,
        index: usize,
        interactive: bool,
        peer: bool,
        pane_width: f32,
        ribbon_out: Option<&mut Option<ribbon::SheetTools>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut pane = div()
            .id((
                if interactive {
                    "sheet-edit"
                } else {
                    "sheet-preview"
                },
                index,
            ))
            .flex()
            .flex_col()
            .size_full();
        let other = tab
            .source_peer
            .as_ref()
            .filter(|p| peer && p.grid.is_some());
        let grid = other.and_then(|p| p.grid.as_ref()).or(tab.grid.as_ref());
        let editor = other.map_or(&tab.editor, |p| &p.editor);
        let (WorkspaceFile::Excel(book), Some(grid)) = (&mut tab.doc, grid) else {
            return pane;
        };
        let sheet = grid.sheet;
        if book.sheets().get(sheet).is_none_or(|s| s.hidden) {
            return pane.child(crate::tr("没有可显示的工作表"));
        }
        let frozen = match book.frozen_pane(sheet) {
            Ok(pane) => pane,
            Err(err) => return pane.child(err.to_string()),
        };
        let surface = if interactive {
            grid.surface.clone()
        } else {
            grid.preview_surface.clone()
        };
        let visible = match book.visibility(sheet) {
            Ok(v) => v,
            Err(err) => return pane.child(err.to_string()),
        };
        let virtual_grid = frozen.is_some() || visible.has_hidden();
        surface.visibility.replace(visible.clone());
        let origin = if !interactive && virtual_grid {
            surface.preview_origin.get()
        } else {
            None
        }
        .unwrap_or((grid.first_row, grid.first_column));
        let (row, column) = origin;
        let (rows, cols) = match book.sheet_size(sheet) {
            Ok(size) => size,
            Err(err) => return pane.child(err.to_string()),
        };
        let (rows, cols) = if interactive {
            (Workbook::MAX_ROWS, Workbook::MAX_COLUMNS)
        } else {
            (rows.max(row), cols.max(column))
        };
        let (row_axis, col_axis) = surface.axes(frozen, origin, (rows, cols));
        let (row, column) = (row_axis.first(), col_axis.first());
        let mut sheets = div()
            .id(("sheet-list", index))
            .flex()
            .overflow_x_scroll()
            .flex_shrink_0();
        for (i, sheet_info) in book.sheets().iter().enumerate().filter(|(_, s)| !s.hidden) {
            let mut item = div()
                .id(("sheet-name", i))
                .px_2()
                .py_1()
                .flex_shrink_0()
                .child(sheet_info.name.clone());
            if sheet == i {
                item = item.border_b_2().border_color(cx.theme().primary);
            }
            if interactive {
                item = item
                    .cursor_pointer()
                    .when(sheet != i, |row| {
                        row.hover(|s| {
                            s.bg(cx.theme().secondary_hover)
                                .text_color(cx.theme().secondary_foreground)
                        })
                    })
                    .on_click(cx.listener(move |this, _, w, c| {
                        this.change_grid(index, i, 1, 1, None, w, c)
                    }));
            }
            if interactive || i == sheet {
                sheets = sheets.child(item);
            }
        }

        let selected_table = match book.table_filter_at(sheet, grid.cursor.0, grid.cursor.1) {
            Ok(table) => table,
            Err(error) => {
                pane = pane.child(error.to_string());
                None
            }
        };
        let active_filter = selected_table.as_ref().map(|t| t.range).or(visible.filter);
        let mut filter_details = div().flex().flex_col().flex_shrink_0();
        if let Some(range) = active_filter {
            let mut bar = div()
                .id((
                    if interactive {
                        "sheet-filter"
                    } else {
                        "preview-filter"
                    },
                    index,
                ))
                .flex()
                .gap_2()
                .px_2()
                .flex_shrink_0()
                .overflow_x_scroll()
                .child(
                    div()
                        .flex_shrink_0()
                        .child(selected_table.as_ref().map_or_else(
                            || ui_format!("筛选区域 {range}", "Filter range {range}"),
                            |t| {
                                ui_format!(
                                    "{} · 筛选区域 {range}",
                                    "{} · Filter range {range}",
                                    t.name
                                )
                            },
                        )),
                );
            let conditions = selected_table
                .as_ref()
                .map_or(&visible.filter_columns, |t| &t.conditions);
            for (column, condition) in conditions.iter() {
                let label = match column {
                    Some(c) => ui_format!(
                        "{} 列 · {condition}",
                        "Column {} · {condition}",
                        column_label(*c)
                    ),
                    None => {
                        ui_format!("未定位列 · {condition}", "Column unavailable · {condition}")
                    }
                };
                if let Some(col) = *column
                    && interactive
                {
                    bar = bar.child(
                        content_tools::button(("active-filter-column", col), label).on_click(
                            cx.listener(move |s, _, w, c| s.toggle_filter(index, col, w, c)),
                        ),
                    );
                } else {
                    bar = bar.child(div().flex_shrink_0().child(label));
                }
            }
            if !conditions.is_empty() || !interactive {
                filter_details = filter_details.child(bar);
            }
            if interactive && let Some(controls) = Self::filter_controls(index, grid, cx) {
                filter_details = filter_details.child(controls);
            }
        }
        if visible.rows.count_through(rows) == 0 || visible.columns.count_through(cols) == 0 {
            return pane
                .child(filter_details)
                .child(crate::tr("工作表没有可见单元格"))
                .child(sheets);
        }
        if interactive {
            let compact = pane_width < 480.;
            let mut tools = if OFFICE.sheet_ribbon {
                div().flex().items_center().flex_shrink_0().gap_1()
            } else {
                content_tools::bar(cx)
            };
            if !OFFICE.sheet_ribbon {
                for (id, label, icon, paste) in [
                    (
                        "grid-copy-values",
                        crate::tr("复制值"),
                        Icon::new(IconName::Copy),
                        false,
                    ),
                    (
                        "grid-paste-values",
                        crate::tr("粘贴值"),
                        Icon::default().path("brand/clipboard.svg"),
                        true,
                    ),
                ] {
                    tools = tools.child(
                        content_tools::icon_button(id, icon, label)
                            .disabled(grid.range.is_none())
                            .on_click(
                                cx.listener(move |s, _, w, c| s.grid_clipboard(index, paste, w, c)),
                            ),
                    );
                }
                tools = tools.child(content_tools::divider(cx));
            }
            let pages = [
                (
                    crate::tr("上一页"),
                    row_axis.page(-1),
                    column,
                    row_axis.page(-1) != row,
                ),
                (
                    crate::tr("下一页"),
                    row_axis.page(1),
                    column,
                    row_axis.has_next_page(),
                ),
                (
                    crate::tr("向左翻页"),
                    row,
                    col_axis.page(-1),
                    col_axis.page(-1) != column,
                ),
                (
                    crate::tr("向右翻页"),
                    row,
                    col_axis.page(1),
                    col_axis.has_next_page(),
                ),
            ];
            let workspace = cx.weak_entity();
            let focus = grid.focus.clone();
            let filter_col = active_filter.map(|range| grid.filter_column(range));
            let sort_range = active_filter
                .filter(|r| (r.top_left().1..=r.bottom_right().1).contains(&grid.cursor.1));
            let has_range = grid.range.is_some();
            let undo = book.can_undo();
            let redo = book.can_redo();
            let filling = grid.fill_request.is_some();
            let fillable = grid
                .range
                .is_some_and(|r| r.top_left().0 != r.bottom_right().0);
            let data_items = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                let mut menu = content_tools::popup(menu).action_context(focus.clone());
                if let Some(col) = filter_col {
                    menu = menu.menu(
                        ui_format!("筛选 {} 列…", "Filter column {}…", column_label(col)),
                        Box::new(EditFilter),
                    );
                } else {
                    menu = menu.menu_with_enable(
                        crate::tr("从选区建立筛选"),
                        Box::new(CreateFilter),
                        has_range,
                    );
                }
                if let Some(range) = sort_range {
                    menu = menu
                        .menu(
                            ui_format!(
                                "{range} 可见明细升序",
                                "Sort visible rows in {range} ascending"
                            ),
                            Box::new(SortAscending),
                        )
                        .menu(
                            ui_format!(
                                "{range} 可见明细降序",
                                "Sort visible rows in {range} descending"
                            ),
                            Box::new(SortDescending),
                        );
                }
                menu.separator()
                    .when(OFFICE.fill, |menu| {
                        menu.menu_with_enable(
                            if filling {
                                crate::tr("取消填充")
                            } else {
                                crate::tr("向下填充公式…")
                            },
                            Box::new(FillDown),
                            filling || fillable,
                        )
                    })
                    .menu_with_enable(crate::tr("撤销单元格操作"), Box::new(GridUndo), undo)
                    .menu_with_enable(crate::tr("重做单元格操作"), Box::new(GridRedo), redo)
            };
            let focus = grid.focus.clone();
            let anchor = grid.range.map(CellRange::top_left);
            let delete_label = grid.range.map_or_else(
                || crate::tr("删除选中行").to_owned(),
                |range| {
                    let first = range.top_left().0;
                    let last = range.bottom_right().0;
                    if first == last {
                        ui_format!("删除第 {first} 行", "Delete row {first}")
                    } else {
                        ui_format!(
                            "删除第 {first} 至 {last} 行（含隐藏行）",
                            "Delete rows {first}–{last} (including hidden rows)"
                        )
                    }
                },
            );
            let delete_columns = grid.range.map_or_else(
                || crate::tr("删除选中列").to_owned(),
                |range| {
                    let first = column_label(range.top_left().1);
                    let last = column_label(range.bottom_right().1);
                    if first == last {
                        ui_format!("删除 {first} 列", "Delete column {first}")
                    } else {
                        ui_format!(
                            "删除 {first} 至 {last} 列（含隐藏列）",
                            "Delete columns {first}–{last} (including hidden columns)"
                        )
                    }
                },
            );
            let pane_items = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                let mut menu = content_tools::popup(menu)
                    .scrollable(true)
                    .action_context(focus.clone())
                    .menu(crate::tr("冻结首行"), Box::new(FreezeFirstRow))
                    .menu(crate::tr("冻结首列"), Box::new(FreezeFirstColumn))
                    .menu_with_enable(
                        crate::tr("冻结选区上方和左侧"),
                        Box::new(FreezeAtSelection),
                        anchor.is_some_and(|position| position != (1, 1)),
                    )
                    .separator()
                    .menu_with_enable(
                        crate::tr("取消冻结"),
                        Box::new(UnfreezePanes),
                        frozen.is_some(),
                    )
                    .separator()
                    .menu_with_enable(
                        crate::tr("在选区上方插入一行"),
                        Box::new(InsertRowAbove),
                        anchor.is_some(),
                    )
                    .menu_with_enable(
                        delete_label.clone(),
                        Box::new(DeleteSelectedRows),
                        anchor.is_some(),
                    )
                    .menu_with_enable(
                        crate::tr("在选区左侧插入一列"),
                        Box::new(InsertColumnLeft),
                        anchor.is_some(),
                    )
                    .menu_with_enable(
                        delete_columns.clone(),
                        Box::new(DeleteSelectedColumns),
                        anchor.is_some(),
                    )
                    .menu(crate::tr("隐藏地址框中的行"), Box::new(HideRows))
                    .menu(crate::tr("显示地址框中的行"), Box::new(ShowRows))
                    .menu(crate::tr("隐藏地址框中的列"), Box::new(HideColumns))
                    .menu(crate::tr("显示地址框中的列"), Box::new(ShowColumns));
                if pages.iter().any(|p| p.3) {
                    menu = menu.separator();
                    for (label, r, k, enabled) in pages {
                        let workspace = workspace.clone();
                        menu = menu.item(
                            gpui_component::menu::PopupMenuItem::new(label)
                                .disabled(!enabled)
                                .on_click(move |_, w, c| {
                                    let _ = workspace.update(c, |s, c| {
                                        if s.active == Some(index) {
                                            s.change_grid(index, sheet, r, k, None, w, c);
                                        }
                                    });
                                }),
                        );
                    }
                }
                menu
            };
            if compact && !OFFICE.sheet_ribbon {
                let focus = grid.focus.clone();
                tools = tools.child(
                    content_tools::text_menu(
                        ("sheet-more", index),
                        crate::tr("更多"),
                        crate::tr("更多表格工具"),
                    )
                    .dropdown_menu_with_anchor(
                        Corner::TopRight,
                        move |m, w, c| {
                            content_tools::popup(m)
                                .action_context(focus.clone())
                                .submenu(crate::tr("数据"), w, c, data_items.clone())
                                .submenu(crate::tr("行列与窗格"), w, c, pane_items.clone())
                        },
                    ),
                );
            } else {
                let data_menu = content_tools::text_menu(
                    ("sheet-data", index),
                    crate::tr("数据"),
                    crate::tr("数据 · 筛选与排序"),
                )
                .dropdown_menu_with_anchor(Corner::TopRight, data_items);
                let pane_menu = content_tools::text_menu(
                    ("freeze-menu", index),
                    crate::tr("行列"),
                    crate::tr("行列与窗格"),
                )
                .dropdown_menu_with_anchor(Corner::TopRight, pane_items);
                #[cfg(feature = "native-checks")]
                let pane_menu = freeze_check::measure_menu(pane_menu, cx);
                tools = tools
                    .when(!OFFICE.sheet_ribbon, |row| row.child(data_menu))
                    .child(pane_menu);
            }
            if let Some(out) = ribbon_out {
                *out = Some(ribbon::SheetTools {
                    menu: Some(tools),
                    filter_col,
                    sortable: sort_range.is_some(),
                    frozen: frozen.is_some(),
                    filling,
                    fillable,
                    undo,
                    redo,
                });
            } else if !OFFICE.sheet_ribbon {
                pane = pane.child(tools);
            }
            if grid.show_export {
                let sep = match grid.delimiter {
                    CsvDelimiter::Comma => crate::tr("逗号"),
                    CsvDelimiter::Semicolon => crate::tr("分号"),
                    CsvDelimiter::Tab => crate::tr("制表符"),
                };
                let mut modes = div().flex().flex_wrap().gap_1().items_center();
                for (n, mode) in [csv::Mode::All, csv::Mode::Visible, csv::Mode::Selection]
                    .into_iter()
                    .enumerate()
                {
                    if !OFFICE.csv && mode != csv::Mode::All {
                        continue;
                    }
                    let label = if mode == csv::Mode::Selection
                        && let Some(range) = grid.range
                    {
                        format!("{} · {range}", mode.label())
                    } else {
                        mode.label().to_string()
                    };
                    let button = content_tools::button(("csv-mode", n), label)
                        .when(grid.csv_mode == mode, |b| b.primary())
                        .disabled(mode == csv::Mode::Selection && grid.range.is_none())
                        .on_click(cx.listener(move |s, _, _, c| {
                            if let Some(g) = &mut s.tabs[index].grid {
                                g.csv_mode = mode;
                            }
                            c.notify();
                        }));
                    modes = modes.child(button);
                }
                let controls = div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .child(
                        content_tools::button(
                            "csv-separator",
                            ui_format!("分隔符 · {sep}", "Delimiter · {sep}"),
                        )
                        .on_click(cx.listener(move |s, _, _, c| {
                            if let Some(g) = &mut s.tabs[index].grid {
                                g.delimiter = match g.delimiter {
                                    CsvDelimiter::Comma => CsvDelimiter::Semicolon,
                                    CsvDelimiter::Semicolon => CsvDelimiter::Tab,
                                    CsvDelimiter::Tab => CsvDelimiter::Comma,
                                };
                            }
                            c.notify();
                        })),
                    )
                    .child(
                        content_tools::button(
                            "csv-encoding",
                            if grid.bom {
                                crate::tr("UTF-8（带 BOM）")
                            } else {
                                "UTF-8"
                            },
                        )
                        .on_click(cx.listener(move |s, _, _, c| {
                            if let Some(g) = &mut s.tabs[index].grid {
                                g.bom = !g.bom;
                            }
                            c.notify();
                        })),
                    )
                    .child(
                        content_tools::button("csv-write", crate::tr("预览并导出…"))
                            .disabled(grid.csv_mode == csv::Mode::Selection && grid.range.is_none())
                            .on_click(cx.listener(move |s, _, _, c| s.export_sheet(index, c))),
                    )
                    .child(
                        Button::new("close-csv")
                            .small()
                            .ghost()
                            .label(crate::tr("收起"))
                            .on_click(
                                cx.listener(move |s, _, _, c| s.toggle_csv_options(index, c)),
                            ),
                    );
                let note = if grid.csv_mode != csv::Mode::All {
                    ui_format!("跳过隐藏行列。公式按原工作簿计算，可能包含未导出的数据。","Hidden rows and columns are skipped. Formula results may include other data.").to_string()
                } else {
                    match book.csv_visibility(sheet, || false) {
                        Ok(impact) => impact.describe(&book.sheets()[sheet].name),
                        Err(error) => ui_format!(
                            "无法检查 CSV 导出内容：{error}",
                            "Could not check CSV contents: {error}"
                        ),
                    }
                };
                #[cfg(any(target_os = "macos", windows))]
                #[cfg(feature = "native-checks")]
                let note = super::grid_check::csv_note(note, cx);
                pane = pane.child(div().px_2().py_1().child(modes).child(note).child(controls));
            }
            let location = grid.location.clone();
            let address = div()
                .w(px(90.))
                .flex_shrink_0()
                .child(Input::new(&location).small())
                .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                    if e.keystroke.key != "enter" || location.read(c).is_composing() {
                        return;
                    }
                    let text = location.read(c).value().trim().to_ascii_uppercase();
                    match text.parse::<CellRange>() {
                        Ok(range) => {
                            let (r, k) = range.top_left();
                            s.change_grid(index, sheet, r, k, Some(text), w, c);
                        }
                        Err(err) => {
                            s.status = err.to_string();
                            c.notify();
                        }
                    }
                    w.prevent_default();
                    c.stop_propagation();
                }));
            let detail = div()
                .min_h_10()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .bg(cx.theme().muted)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(address)
                .child(div().text_color(cx.theme().muted_foreground).child("ƒx"));
            if let Some(addr) = &grid.selected {
                let notice = book.display_cell(sheet, addr).ok().and_then(|v| v.notice);
                let mut detail = if let Some((field, _)) = &grid.formula {
                    let input = field.clone();
                    let mut bar =
                        detail.child(div().flex_1().child(Input::new(field)).capture_key_down(
                            cx.listener(move |s, e: &KeyDownEvent, w, c| {
                                let key = e.keystroke.key.as_str();
                                if !matches!(key, "enter" | "escape")
                                    || input.update(c, |i, c| i.marked_text_range(w, c).is_some())
                                {
                                    return;
                                }
                                s.finish_formula(index, key == "enter", w, c);
                                w.prevent_default();
                                c.stop_propagation();
                            }),
                        ));
                    for (id, label, apply) in [
                        ("formula-apply", crate::tr("确认"), true),
                        ("formula-cancel", crate::tr("取消"), false),
                    ] {
                        bar = bar.child(content_tools::button(id, label).on_click(
                            cx.listener(move |s, _, w, c| s.finish_formula(index, apply, w, c)),
                        ));
                    }
                    bar
                } else if grid.editing {
                    detail.child(div().flex_1().child(Input::new(editor)).capture_key_down(
                        cx.listener(move |s, event: &KeyDownEvent, w, c| {
                            if event.keystroke.key != "f2"
                                || event.keystroke.modifiers != Modifiers::default()
                            {
                                return;
                            }
                            let tab = &s.tabs[index];
                            if tab
                                .editor
                                .update(c, |input, c| input.marked_text_range(w, c).is_some())
                            {
                                return;
                            }
                            match s.checkpoint(index, c) {
                                Ok(()) => s.tabs[index].grid.as_ref().unwrap().focus.focus(w),
                                Err(err) => s.status = err.to_string(),
                            }
                            c.notify();
                            w.prevent_default();
                            c.stop_propagation();
                        }),
                    ))
                } else {
                    detail.child(
                        div().flex_1().min_w_0().truncate().child(
                            book.cell(sheet, addr)
                                .map(|v| display(v, true))
                                .unwrap_or_else(|e| e.to_string()),
                        ),
                    )
                };
                if grid.formula.is_none()
                    && grid.range.is_some_and(|r| r.top_left() == r.bottom_right())
                    && book.formula_editable(sheet, addr).unwrap_or(false)
                {
                    detail = detail.child(
                        content_tools::button("grid-edit-formula", crate::tr("编辑公式"))
                            .on_click(cx.listener(move |s, _, w, c| s.start_formula(index, w, c))),
                    );
                }
                if let Some(reason) = notice {
                    detail = detail.child(div().truncate().child(reason));
                }
                pane = pane.child(detail);
            } else {
                pane = pane.child(detail);
            }
        }
        pane = pane.child(filter_details);
        let mut gridview = div()
            .id((if interactive { "grid" } else { "grid-copy" }, index))
            .flex_1()
            .min_h_0();
        if virtual_grid {
            let layout = surface.clone();
            let id = cx.entity_id();
            gridview = gridview
                .relative()
                .overflow_hidden()
                .child(
                    canvas(
                        move |bounds, w, _| {
                            if layout.bounds.replace(bounds).size != bounds.size {
                                w.on_next_frame(move |_, c| c.notify(id));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .on_scroll_wheel(cx.listener(move |s, e: &ScrollWheelEvent, _, c| {
                    let scroll = |origin| {
                        surface.scroll(frozen, origin, (rows, cols), e.delta, e.modifiers.shift)
                    };
                    if interactive {
                        let tab = &mut s.tabs[index];
                        let target = tab
                            .grid
                            .iter_mut()
                            .chain(tab.source_peer.iter_mut().filter_map(|p| p.grid.as_mut()))
                            .find(|g| Rc::ptr_eq(&g.surface, &surface));
                        if let Some(g) = target {
                            (g.first_row, g.first_column) = scroll((g.first_row, g.first_column));
                        }
                    } else {
                        surface
                            .preview_origin
                            .set(Some(scroll(surface.preview_origin.get().unwrap_or(origin))));
                    }
                    c.stop_propagation();
                    c.notify();
                }));
        } else {
            gridview = gridview
                .overflow_x_scroll()
                .overflow_y_scroll()
                .track_scroll(if interactive {
                    grid.scroll_handle()
                } else {
                    &surface.plain_scroll
                });
        }
        if interactive {
            let key_rows = row_axis.clone();
            let key_columns = col_axis.clone();
            gridview = gridview
                .track_focus(&grid.focus)
                .on_action(
                    cx.listener(move |s, _: &CreateFilter, w, c| s.create_grid_filter(index, w, c)),
                )
                .on_action(cx.listener(move |s, _: &EditFilter, w, c| {
                    if let Some(range) = active_filter
                        && let Some(grid) = &s.tabs[index].grid
                    {
                        let col = grid.filter_column(range);
                        s.toggle_filter(index, col, w, c);
                    }
                }))
                .when(OFFICE.fill, |el| {
                    el.on_action(cx.listener(move |s, _: &FillDown, w, c| s.fill_down(index, w, c)))
                })
                .on_action(
                    cx.listener(move |s, _: &GridUndo, w, c| s.grid_history(index, false, w, c)),
                )
                .on_action(
                    cx.listener(move |s, _: &GridRedo, w, c| s.grid_history(index, true, w, c)),
                )
                .on_action(
                    cx.listener(move |s, _: &SortAscending, w, c| {
                        s.sort_details(index, false, w, c)
                    }),
                )
                .on_action(
                    cx.listener(move |s, _: &SortDescending, w, c| {
                        s.sort_details(index, true, w, c)
                    }),
                )
                .on_action(cx.listener(move |s, _: &InsertRowAbove, w, c| {
                    s.change_grid_structure(index, GridStructure::InsertRow, w, c)
                }))
                .on_action(cx.listener(move |s, _: &InsertColumnLeft, w, c| {
                    s.change_grid_structure(index, GridStructure::InsertColumn, w, c)
                }))
                .on_action(cx.listener(move |s, _: &DeleteSelectedColumns, w, c| {
                    s.change_grid_structure(index, GridStructure::DeleteColumns, w, c)
                }))
                .on_action(cx.listener(move |s, _: &DeleteSelectedRows, w, c| {
                    s.change_grid_structure(index, GridStructure::DeleteRows, w, c)
                }))
                .on_action(cx.listener(move |s, _: &HideRows, w, c| {
                    s.change_axis_visibility(index, GridAxis::Rows, true, w, c)
                }))
                .on_action(cx.listener(move |s, _: &ShowRows, w, c| {
                    s.change_axis_visibility(index, GridAxis::Rows, false, w, c)
                }))
                .on_action(cx.listener(move |s, _: &HideColumns, w, c| {
                    s.change_axis_visibility(index, GridAxis::Columns, true, w, c)
                }))
                .on_action(cx.listener(move |s, _: &ShowColumns, w, c| {
                    s.change_axis_visibility(index, GridAxis::Columns, false, w, c)
                }))
                .on_action(cx.listener(move |s, _: &FreezeFirstRow, w, c| {
                    s.apply_pane(index, Some((1, 0)), w, c)
                }))
                .on_action(cx.listener(move |s, _: &FreezeFirstColumn, w, c| {
                    s.apply_pane(index, Some((0, 1)), w, c)
                }))
                .on_action(cx.listener(move |s, _: &FreezeAtSelection, w, c| {
                    s.apply_pane(index, None, w, c)
                }))
                .on_action(cx.listener(move |s, _: &UnfreezePanes, w, c| {
                    s.apply_pane(index, Some((0, 0)), w, c)
                }))
                .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                    let Some(grid) = &s.tabs[index].grid else {
                        return;
                    };
                    if !grid.focus.is_focused(w) {
                        return;
                    }
                    let modifiers = e.keystroke.modifiers;
                    let shortcut = if cfg!(target_os = "macos") {
                        modifiers.platform
                    } else {
                        modifiers.control
                    };
                    match e.keystroke.key.as_str() {
                        "c" | "v" if shortcut && !modifiers.alt && !modifiers.shift => {
                            s.grid_clipboard(index, e.keystroke.key == "v", w, c)
                        }
                        "z" if shortcut && !modifiers.alt => {
                            s.grid_history(index, modifiers.shift, w, c)
                        }
                        "y" if cfg!(windows) && shortcut && !modifiers.alt && !modifiers.shift => {
                            s.grid_history(index, true, w, c)
                        }
                        "f2" if modifiers.shift => s.start_formula(index, w, c),
                        "enter" | "f2" if grid.range.is_some() => {
                            let addr = grid.selected.clone();
                            let sheet = grid.sheet;
                            s.change_grid(index, sheet, row, column, addr, w, c);
                            if s.tabs[index].grid.as_ref().is_some_and(|g| g.editing) {
                                s.tabs[index].editor.focus_handle(c).focus(w);
                            } else if s.tabs[index].grid.as_ref().is_some_and(|g| {
                                g.range.is_some_and(|r| r.top_left() == r.bottom_right())
                            }) {
                                s.start_formula(index, w, c);
                            }
                        }
                        key @ ("up" | "down" | "left" | "right") if !shortcut && !modifiers.alt => {
                            let (mut r, mut k) = grid.cursor;
                            match key {
                                "up" => r = key_rows.advance(r, -1),
                                "down" => r = key_rows.advance(r, 1),
                                "left" => k = key_columns.advance(k, -1),
                                _ => k = key_columns.advance(k, 1),
                            }
                            let end = format!("{}{r}", column_label(k));
                            let select = if modifiers.shift {
                                let anchor = grid.selected.clone().unwrap_or_else(|| {
                                    format!("{}{}", column_label(grid.cursor.1), grid.cursor.0)
                                });
                                format!("{anchor}:{end}")
                            } else {
                                end
                            };
                            let first_row = key_rows.reveal(r);
                            let first_col = key_columns.reveal(k);
                            s.change_grid(index, sheet, first_row, first_col, Some(select), w, c);
                        }
                        _ => return,
                    }
                    w.prevent_default();
                    c.stop_propagation();
                }));
        }
        let border = cx.theme().border;
        let paper = cx.theme().background;
        let ink = cx.theme().foreground;
        let accent = cx.theme().primary;
        let cell = || {
            div()
                .w(px(COLUMN_WIDTH))
                .h(px(ROW_HEIGHT))
                .px_2()
                .flex_shrink_0()
                .overflow_hidden()
                .border_1()
                .border_color(border)
        };
        let heading = |label: String, active: bool, width: f32| {
            let (fill, text) = if active {
                (cx.theme().accent, cx.theme().accent_foreground)
            } else {
                (paper, ink)
            };
            let item = cell()
                .w(px(width))
                .bg(fill)
                .text_color(text)
                .when(active, |v| v.font_weight(FontWeight::SEMIBOLD))
                .child(label.clone());
            #[cfg(any(target_os = "macos", windows))]
            #[cfg(feature = "native-checks")]
            if cx.has_global::<super::grid_check::PaintedCells>()
                && matches!(label.as_str(), "3" | "5" | "C" | "D")
            {
                return super::grid_check::observe_colors(
                    item,
                    format!("header-{label}"),
                    [fill, text, border],
                    active,
                );
            }
            item
        };
        let mut header = div().flex().child(cell().w(px(LABEL_WIDTH)));
        for col in col_axis.cells(virtual_grid) {
            header = header.child(heading(
                column_label(col),
                grid.range.is_some() && grid.cursor.1 == col,
                COLUMN_WIDTH,
            ));
        }
        gridview = gridview.child(header);
        for r in row_axis.cells(virtual_grid) {
            let mut strip = div().flex().child(heading(
                r.to_string(),
                grid.range.is_some() && grid.cursor.0 == r,
                LABEL_WIDTH,
            ));
            for k in col_axis.cells(virtual_grid) {
                let addr = format!("{}{r}", column_label(k));
                let mut item = cell()
                    .truncate()
                    .when(r == row_axis.fixed(), |cell| cell.border_b_2())
                    .when(k == col_axis.fixed(), |cell| cell.border_r_2());
                let mut background = paper;
                #[cfg(feature = "native-checks")]
                let mut foreground = ink;
                match book.display_cell(sheet, &addr) {
                    Ok(value) => {
                        let (fill, text) =
                            colors::cell_colors(value.fill, value.foreground, paper, ink);
                        background = fill;
                        #[cfg(feature = "native-checks")]
                        {
                            foreground = text;
                        }
                        item = item.bg(fill).text_color(text);
                        if value.numeric {
                            item = item.text_right();
                        }
                        item = item.child(if value.numeric && value.notice.is_some() {
                            ui_format!("{}（原值）", "{} (original value)", value.text)
                        } else {
                            value.text
                        });
                    }
                    Err(err) => item = item.child(err.to_string()),
                }
                let selected = grid.range.is_some_and(|range| range.contains(r, k));
                let active = selected && grid.cursor == (r, k);
                #[cfg(feature = "native-checks")]
                let mut outline = border;
                if selected {
                    let marker = colors::contrasting(accent, background, 3.0);
                    #[cfg(feature = "native-checks")]
                    {
                        outline = marker;
                    }
                    item = item.border_color(marker);
                    if active {
                        item = item
                            .relative()
                            .child(div().absolute().inset_0().border_1().border_color(marker));
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                #[cfg(feature = "native-checks")]
                if cx.has_global::<super::grid_check::PaintedCells>()
                    && matches!(addr.as_str(), "B3" | "C3" | "D3" | "B5" | "C5" | "D5")
                {
                    item = super::grid_check::observe_colors(
                        item,
                        addr.clone(),
                        [background, foreground, outline],
                        active,
                    );
                }
                let mut item = item.id(("cell", (r - 1) * Workbook::MAX_COLUMNS + k - 1));
                if interactive {
                    let anchor = grid.selected.clone();
                    item = item.cursor_pointer().on_click(cx.listener(
                        move |s, event: &ClickEvent, w, c| {
                            let selected = if event.modifiers().shift {
                                anchor
                                    .as_ref()
                                    .map_or_else(|| addr.clone(), |a| format!("{a}:{addr}"))
                            } else {
                                addr.clone()
                            };
                            s.change_grid(index, sheet, row, column, Some(selected), w, c);
                            if event.click_count() >= 2
                                && s.tabs[index].grid.as_ref().is_some_and(|g| g.editing)
                            {
                                s.tabs[index].editor.focus_handle(c).focus(w);
                            }
                        },
                    ));
                }
                strip = strip.child(item);
            }
            gridview = gridview.child(strip);
        }
        pane.child(gridview).child(
            sheets
                .bg(cx.theme().muted)
                .border_t_1()
                .border_color(cx.theme().border),
        )
    }
}

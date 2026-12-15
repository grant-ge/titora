//! Ribbon, key bindings and context menus share the grid's edit handlers.
use super::*;
#[derive(Clone, Copy)]
pub(in crate::workspace) enum RibbonAction {
    Undo,
    Redo,
    Copy,
    Paste,
    Filter(Option<usize>),
    Sort(bool),
    Fill,
    Formula,
    Example(&'static str),
    InsertRow,
    InsertColumn,
    RowVisibility(bool),
    ColumnVisibility(bool),
    FirstRow,
    FirstColumn,
    Freeze,
    Unfreeze,
    Csv,
    All,
    Visible,
    Selection,
}
impl Workspace {
    pub(in crate::workspace) fn ribbon_sheet_action(
        &mut self,
        i: usize,
        cmd: RibbonAction,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        use RibbonAction::*;
        let Some(grid) = self.tabs[i].grid.as_ref() else {
            return;
        };
        if grid.formula.is_some() && !matches!(cmd, Example(_)) {
            return;
        }
        match cmd {
            Undo | Redo => self.grid_history(i, matches!(cmd, Redo), w, c),
            Copy | Paste => self.grid_clipboard(i, matches!(cmd, Paste), w, c),
            Filter(Some(col)) => self.toggle_filter(i, col, w, c),
            Filter(None) => self.create_grid_filter(i, w, c),
            Sort(desc) => self.sort_details(i, desc, w, c),
            Fill => self.fill_down(i, w, c),
            Formula => self.start_formula(i, w, c),
            Example(s) => self.status = ui_format!("公式示例　{s}", "Example formula  {s}"),
            InsertRow => self.change_grid_structure(i, GridStructure::InsertRow, w, c),
            InsertColumn => self.change_grid_structure(i, GridStructure::InsertColumn, w, c),
            RowVisibility(hidden) => self.change_axis_visibility(i, GridAxis::Rows, hidden, w, c),
            ColumnVisibility(hidden) => {
                self.change_axis_visibility(i, GridAxis::Columns, hidden, w, c)
            }
            FirstRow => self.apply_pane(i, Some((1, 0)), w, c),
            FirstColumn => self.apply_pane(i, Some((0, 1)), w, c),
            Freeze => self.apply_pane(i, None, w, c),
            Unfreeze => self.apply_pane(i, Some((0, 0)), w, c),
            Csv => self.toggle_csv_options(i, c),
            All | Visible | Selection => {
                if let Some(g) = self.tabs[i].grid.as_mut() {
                    g.csv_mode = match cmd {
                        All => csv::Mode::All,
                        Visible => csv::Mode::Visible,
                        _ => csv::Mode::Selection,
                    };
                }
                self.open_csv_options(i, c);
            }
        }
    }
}

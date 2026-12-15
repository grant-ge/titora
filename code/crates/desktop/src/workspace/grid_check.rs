//! Keyboard acceptance in a real window, using an independent workbook and profile.
use super::clipboard_check as clipboard;
use super::*;
use titora_core::Workbook;

const FILE: &str = "键盘报价.xlsx";
const COPIED: &str = "7\t80.5\t563.5\r\n3\t60\t180";

#[derive(Default)]
struct PaintedCsvNote(String);
impl gpui::Global for PaintedCsvNote {}

pub(super) fn csv_note(note: String, c: &App) -> AnyElement {
    if !c.has_global::<PaintedCsvNote>() {
        return note.into_any_element();
    }
    div()
        .child(note.clone())
        .on_children_prepainted(move |bounds, _, c| {
            if bounds
                .first()
                .is_some_and(|b| b.size.width > px(0.) && b.size.height > px(0.))
            {
                c.global_mut::<PaintedCsvNote>().0.clone_from(&note);
            }
        })
        .into_any_element()
}

#[derive(Default)]
pub(super) struct PaintedCells(pub std::collections::BTreeMap<String, serde_json::Value>);
impl gpui::Global for PaintedCells {}

pub(super) fn observe_colors(
    mut item: gpui::Div,
    addr: String,
    colors: [Hsla; 3],
    active: bool,
) -> gpui::Div {
    let style = item.style();
    let applied = style.background.as_ref().and_then(Fill::color) == Some(colors[0].into())
        && style.text.as_ref().and_then(|t| t.color) == Some(colors[1])
        && style.border_color == Some(colors[2]);
    item.on_children_prepainted(move |children, _, cx| {
        if let Some(b) = children.first().filter(|b| b.size.width > px(0.) && b.size.height > px(0.)) {
            let [fill, text, border] = colors.map(|c| {
                let Rgba { r,g,b,.. } = c.into();
                format!("#{:02x}{:02x}{:02x}",(r*255.).round() as u8,(g*255.).round() as u8,(b*255.).round() as u8)
            });
            cx.global_mut::<PaintedCells>().0.insert(addr.clone(), serde_json::json!({
                "fill":fill,"text":text,"border":border,"active":active, "applied":applied,
                "bounds":[f32::from(b.origin.x),f32::from(b.origin.y),f32::from(b.size.width),f32::from(b.size.height)]
            }));
        }
    })
}

enum Step {
    GridTheme(crate::settings::Appearance),
    GridColors(&'static str),
    ToggleCsvOptions,
    OpenPaper,
    ClosePendingPaper,
    ExportReadyPaper(&'static str),
    VerifyPaperDelivery(&'static str),
    EnablePaperWrap,
    ChooseMiddlePages,
    StartCsv,
    CancelCsv,
    WaitForCsv { cancelled: bool },
    CreateFilter(&'static str),
    GridRedo,
    ColumnFilter(&'static str, Option<&'static str>, bool),
    SetGridValue(&'static str, &'static str),
    ReapplyNumber,
    SaveCurrent,
    GridUndo,
    Key(&'static str),
    Selection(&'static str),
    Editor,
    FormulaEntry(&'static str, &'static str),
    FormulaSave(&'static str),
    SaveWorkbookCopy(&'static str),
    OpenFilter,
    FilterValue(Option<&'static str>),
    Exports(&'static str),
    InsertRow,
    DeleteRows,
    InsertColumn,
    DeleteColumns,
    Sort(bool),
    Columns(&'static str, bool),
    Rows(&'static str, bool),
    Copy(&'static str),
    Saved(&'static str, bool),
    Rejected,
}

use Step::*;
const STEPS: &[Step] = &[
    Selection("A1"),
    Key("right"),
    Key("down"),
    Selection("B2"),
    Key("f2"),
    Editor,
    Key("secondary-a"),
    Key("x"),
    Key("f2"),
    Editor,
    Key("secondary-a"),
    Key("7"),
    Key("f2"),
    Selection("B2"),
    Key("shift-right"),
    Key("shift-right"),
    Key("shift-down"),
    Selection("B2:D3"),
    Copy(COPIED),
    Key("right"),
    Key("up"),
    Selection("E2"),
    Key("secondary-v"),
    Selection("E2:G3"),
    Key("secondary-s"),
    Saved("区域粘贴", true),
    Key("secondary-z"),
    Key("secondary-s"),
    Saved("整块撤销", false),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    Saved("整块重做", true),
    Key("left"),
    Key("left"),
    Key("left"),
    Key("left"),
    Key("up"),
    Selection("C2"),
    Key("secondary-v"),
    Rejected,
    Key("secondary-s"),
    Saved("拒绝部分覆盖", true),
];

const FORMULA_STEPS: &[Step] = &[
    Key("right"),
    Key("right"),
    Key("right"),
    Key("down"),
    Selection("D2"),
    Key("f2"),
    FormulaEntry("=B2*$C$2", "=SUM("),
    Key("enter"),
    FormulaEntry("=SUM(", "=123"),
    Key("escape"),
    Selection("D2"),
    Key("f2"),
    FormulaEntry("=B2*$C$2", "=ROUND(B2*C2*90%,2)"),
    Key("enter"),
    Selection("D2"),
    Key("secondary-s"),
    FormulaSave("折后报价"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销折扣"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("right"),
    Selection("E2"),
    Key("shift-f2"),
    FormulaEntry("=", "=D4+5"),
    Key("enter"),
    Selection("E2"),
    Exports("折后明细"),
    Key("secondary-s"),
    FormulaSave("附加费用"),
    Key("f2"),
    FormulaEntry("=D4+5", "=AVERAGE(MIN(D2:D3),MAX(D2:D3))"),
    Key("enter"),
    Key("secondary-s"),
    FormulaSave("统计复核"),
    Key("f2"),
    FormulaEntry(
        "=AVERAGE(MIN(D2:D3),MAX(D2:D3))",
        "=ROUNDDOWN(ROUNDUP(D4/12,0)*1.239,2)",
    ),
    Key("enter"),
    Exports("整箱费用"),
    Key("secondary-s"),
    FormulaSave("整箱费用"),
    Key("f2"),
    FormulaEntry("=ROUNDDOWN(ROUNDUP(D4/12,0)*1.239,2)", "=COUNT(A2:C3)"),
    Key("enter"),
    Key("right"),
    Selection("F2"),
    Key("shift-f2"),
    FormulaEntry("=", "=COUNTA(A2:C3)"),
    Key("enter"),
    Exports("报价填写统计"),
    Key("secondary-s"),
    FormulaSave("报价填写统计"),
    Key("f2"),
    FormulaEntry("=COUNTA(A2:C3)", "=VLOOKUP(A2,$A$2:$C$3,3,FALSE)"),
    Key("enter"),
    Key("right"),
    Selection("G2"),
    Key("shift-f2"),
    FormulaEntry("=", "=VLOOKUP(B2,$B$2:$C$3,2)"),
    Key("enter"),
    Key("right"),
    Selection("H2"),
    Key("shift-f2"),
    FormulaEntry("=", "=VLOOKUP(A2,$A$2:$C$3,1,FALSE)"),
    Key("enter"),
    Exports("查价明细"),
    Key("secondary-s"),
    FormulaSave("查价明细"),
    Key("f2"),
    FormulaEntry(
        "=VLOOKUP(A2,$A$2:$C$3,1,FALSE)",
        r#"=IFNA(VLOOKUP("新增",$A$2:$C$3,3,FALSE),"待询价")"#,
    ),
    Key("enter"),
    Key("right"),
    Selection("I2"),
    Key("shift-f2"),
    FormulaEntry("=", r#"=IFNA(VLOOKUP(A2,$A$2:$C$3,4,FALSE),"待询价")"#),
    Key("enter"),
    Exports("等待询价"),
    Key("secondary-s"),
    FormulaSave("等待询价"),
    SetGridValue("A3", "新增"),
    Exports("补入价格"),
    Key("secondary-s"),
    FormulaSave("补入价格"),
    SetGridValue("C3", "0"),
    Exports("零元报价"),
    Key("secondary-s"),
    FormulaSave("零元报价"),
];

const CONDITIONAL_STEPS: &[Step] = &[
    Selection("C2"),
    Key("right"),
    Key("right"),
    Selection("E2"),
    Key("shift-f2"),
    FormulaEntry("=", r#"=SUMIF(C2:C6,"East",D2:D6)"#),
    Key("enter"),
    Key("right"),
    Selection("G2"),
    Key("shift-f2"),
    FormulaEntry("=", r#"=COUNTIF(C2:C6,"e*")"#),
    Key("enter"),
    Key("secondary-s"),
    FormulaSave("东区统计"),
    Key("left"),
    Key("left"),
    Selection("D2"),
    Key("f2"),
    Editor,
    Key("secondary-a"),
    Key("1"),
    Key("7"),
    Key("f2"),
    Exports("改量后统计"),
    Key("secondary-s"),
    FormulaSave("改量后统计"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销改量"),
];

const CREATE_FILTER_STEPS: &[Step] = &[
    CreateFilter("A1:D3"),
    SaveCurrent,
    FormulaSave("建立区域"),
    GridUndo,
    SaveCurrent,
    FormulaSave("撤销建立"),
    GridRedo,
    SaveCurrent,
    FormulaSave("重做建立"),
    ColumnFilter("D1", Some(">=180"), false),
    SaveCurrent,
    FormulaSave("金额达标"),
    Exports("报价交付"),
];

const COLUMN_FILTER_STEPS: &[Step] = &[
    ColumnFilter("B1", Some("Open"), false),
    SaveCurrent,
    FormulaSave("两列筛选"),
    Exports("两列交付"),
    ColumnFilter("C1", None, true),
    SaveCurrent,
    FormulaSave("清除地区"),
    GridUndo,
    SaveCurrent,
    FormulaSave("撤销清除"),
    ColumnFilter("B1", None, false),
    SaveCurrent,
    FormulaSave("清除状态"),
    ColumnFilter("C1", None, true),
    SaveCurrent,
    FormulaSave("清除全部"),
    ColumnFilter("C1", Some("East"), false),
    ColumnFilter("D1", Some(">7"), false),
    SaveCurrent,
    FormulaSave("大于七"),
    ColumnFilter("D1", Some(">=7 && <=9"), false),
    SaveCurrent,
    FormulaSave("七至九"),
    SetGridValue("D6", "6"),
    ReapplyNumber,
    SaveCurrent,
    FormulaSave("改价重筛"),
    Exports("金额交付"),
    GridUndo,
    SaveCurrent,
    FormulaSave("撤销重筛"),
];

const FILTER_STEPS: &[Step] = &[
    ToggleCsvOptions,
    Selection("C2"),
    OpenFilter,
    FilterValue(Some("West")),
    Key("enter"),
    Selection("C1"),
    Key("secondary-s"),
    FormulaSave("西区"),
    Exports("折后明细"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销筛选"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    FormulaSave("重做筛选"),
    OpenFilter,
    FilterValue(None),
    Key("secondary-s"),
    FormulaSave("清除筛选"),
    ToggleCsvOptions,
    Key("right"),
    Selection("D1"),
    Sort(false),
    Key("secondary-s"),
    FormulaSave("数量升序"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销排序"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    FormulaSave("重做排序"),
    Sort(true),
    Key("secondary-s"),
    FormulaSave("数量降序"),
    Exports("排序明细"),
    Columns("C1:D2", true),
    Selection("E1"),
    Key("secondary-s"),
    FormulaSave("隐藏报价列"),
    Exports("隐藏报价列"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销隐藏列"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    FormulaSave("重做隐藏列"),
    Columns("B1:C1", false),
    Selection("B1:C1"),
    Key("secondary-s"),
    FormulaSave("显示报价列"),
];

const FORMULA_SORT_STEPS: &[Step] = &[
    Selection("A2"),
    Key("right"),
    Key("right"),
    Key("right"),
    Selection("D2"),
    Sort(false),
    Key("secondary-s"),
    FormulaSave("公式升序"),
    Exports("升序明细"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销公式排序"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    FormulaSave("重做公式排序"),
    Sort(true),
    Key("secondary-s"),
    FormulaSave("公式降序"),
    Exports("降序明细"),
];

const DELETE_COLUMN_STEPS: &[Step] = &[
    Selection("C2"),
    DeleteColumns,
    Key("secondary-s"),
    FormulaSave("删除地区列"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销删列"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Exports("删列后报价"),
    Key("secondary-s"),
    FormulaSave("重做删列"),
];

const INSERT_COLUMN_STEPS: &[Step] = &[
    Selection("C2"),
    InsertColumn,
    Selection("C2"),
    Key("secondary-s"),
    FormulaSave("插入报价列"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销插列"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Selection("C2"),
    Key("shift-f2"),
    FormulaEntry("=", "=E2*2"),
    Key("enter"),
    Selection("C2"),
    Exports("新列金额"),
    Key("secondary-s"),
    FormulaSave("新列金额"),
];

const DELETE_ROW_STEPS: &[Step] = &[
    Selection("A2"),
    DeleteRows,
    Key("secondary-s"),
    FormulaSave("删除明细"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销删除"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Exports("删除后明细"),
    Key("secondary-s"),
    FormulaSave("重做删除"),
];

const INSERT_ROW_STEPS: &[Step] = &[
    Selection("C2"),
    Key("down"),
    Key("right"),
    Selection("D4"),
    InsertRow,
    Selection("D4"),
    Key("secondary-s"),
    FormulaSave("空白明细"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销插行"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Selection("D4"),
    Key("f2"),
    Editor,
    Key("6"),
    Key("f2"),
    Selection("D4"),
    Exports("新增报价"),
    Key("secondary-s"),
    FormulaSave("新增报价"),
];

const TABLE_SORT_STEPS: &[Step] = &[
    Selection("A1"),
    Key("right"),
    Key("right"),
    Key("down"),
    Selection("C3"),
    Sort(true),
    SaveCurrent,
    FormulaSave("西区数量降序"),
    Exports("西区数量降序"),
    GridUndo,
    SaveCurrent,
    FormulaSave("撤销西区排序"),
    GridRedo,
    SaveCurrent,
    FormulaSave("重做西区排序"),
    Sort(false),
    SaveCurrent,
    FormulaSave("西区数量升序"),
    Exports("西区数量升序"),
];

const STRUCTURED_FILTER_STEPS: &[Step] = &[
    Rows("A10", true),
    ColumnFilter("B2", Some("West"), true),
    SaveCurrent,
    FormulaSave("结构化表西区"),
    Exports("结构化表西区"),
    GridUndo,
    SaveCurrent,
    FormulaSave("撤销地区"),
    GridRedo,
    SaveCurrent,
    FormulaSave("重做地区"),
    ColumnFilter("B3", None, true),
    SaveCurrent,
    FormulaSave("全部地区"),
    Exports("全部地区"),
];

const TABLE_ROW_STEPS: &[Step] = &[
    Rows("A10", true),
    SaveCurrent,
    FormulaSave("隐藏备注"),
    Rows("A2:A3", true),
    SaveCurrent,
    FormulaSave("隐藏明细"),
    Exports("隐藏明细"),
    GridUndo,
    SaveCurrent,
    FormulaSave("撤销明细"),
    GridRedo,
    SaveCurrent,
    FormulaSave("重做明细"),
    Rows("A2:A10", false),
    SaveCurrent,
    FormulaSave("恢复明细"),
    Exports("恢复明细"),
];

const ROW_STEPS: &[Step] = &[
    Selection("C2"),
    Rows("C2:C3", true),
    Selection("C4"),
    Key("secondary-s"),
    FormulaSave("隐藏行"),
    Exports("隐藏行"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("撤销隐藏行"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    FormulaSave("重做隐藏行"),
    OpenFilter,
    FilterValue(Some("West")),
    Key("enter"),
    Key("secondary-s"),
    FormulaSave("手动隐藏与西区"),
    Rows("C3", false),
    Selection("C3"),
    Key("secondary-s"),
    FormulaSave("显示西区行"),
    OpenFilter,
    FilterValue(None),
    Key("secondary-s"),
    FormulaSave("清除后仍隐藏"),
    Rows("C2", false),
    Key("secondary-s"),
    FormulaSave("显示东区行"),
];

const VISIBLE_STEPS: &[Step] = &[
    Selection("C2"),
    Key("left"),
    Selection("A2"),
    Key("shift-right"),
    Key("shift-down"),
    Selection("A2:C4"),
    Copy("Valve\tEast\r\nBolt\tEast"),
    Key("right"),
    Key("right"),
    Key("up"),
    Selection("E2"),
    Key("secondary-v"),
    Selection("E2:G4"),
    Key("secondary-s"),
    FormulaSave("可见粘贴"),
    Key("secondary-z"),
    Key("secondary-s"),
    FormulaSave("可见撤销"),
    #[cfg(target_os = "macos")]
    Key("cmd-shift-z"),
    #[cfg(not(target_os = "macos"))]
    Key("ctrl-y"),
    Key("secondary-s"),
    FormulaSave("可见重做"),
    Exports("折后明细"),
];

pub(crate) struct GridCheck {
    pub(crate) directory: PathBuf,
    step: usize,
    steps: &'static [Step],
    clipboard_revision: Option<i64>,
}

impl GridCheck {
    pub(crate) fn quote_export(
        mode: &str,
        directory: PathBuf,
        source: PathBuf,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        fs::copy(source, directory.join(FILE))?;
        initial.push(directory.join(FILE));
        Ok(Self {
            directory,
            step: 0,
            clipboard_revision: None,
            steps: if mode == "--verify-worksheet-layout" {
                &[
                    OpenPaper,
                    ExportReadyPaper("重试报价"),
                    VerifyPaperDelivery("重试报价"),
                    EnablePaperWrap,
                    ExportReadyPaper("换行报价"),
                    VerifyPaperDelivery("换行报价"),
                    ChooseMiddlePages,
                    ExportReadyPaper("中段报价"),
                    VerifyPaperDelivery("中段报价"),
                ]
            } else if mode == "--verify-quote-preview" {
                &[
                    SetGridValue("A2", "K00002"),
                    OpenPaper,
                    ClosePendingPaper,
                    SetGridValue("A2", "K00003"),
                    OpenPaper,
                    ExportReadyPaper("重试报价"),
                    VerifyPaperDelivery("重试报价"),
                ]
            } else {
                &[
                    SetGridValue("A2", "K00002"),
                    StartCsv,
                    CancelCsv,
                    WaitForCsv { cancelled: true },
                    StartCsv,
                    WaitForCsv { cancelled: false },
                ]
            },
        })
    }

    pub(crate) fn prepare(
        directory: PathBuf,
        initial: &mut Vec<PathBuf>,
        mode: &str,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let (steps, fixture): (&[Step], &[u8]) = match mode {
            "--verify-formulas" => (
                FORMULA_STEPS,
                include_bytes!("../../../core/tests/fixtures/quote.xlsx"),
            ),
            "--verify-create-filter" => (
                CREATE_FILTER_STEPS,
                include_bytes!("../../../core/tests/fixtures/quote.xlsx"),
            ),
            "--verify-column-filters" => (
                COLUMN_FILTER_STEPS,
                include_bytes!("../../../core/tests/fixtures/project-filter-quote.xlsx"),
            ),
            "--verify-text-filter" => (
                FILTER_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            "--verify-formula-sort" => (
                FORMULA_SORT_STEPS,
                include_bytes!("../../../core/tests/fixtures/formula-sort-quote.xlsx"),
            ),
            "--verify-conditional-formulas" => (
                CONDITIONAL_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            "--verify-delete-columns" => (
                DELETE_COLUMN_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            "--verify-insert-column" => (
                INSERT_COLUMN_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            "--verify-delete-rows" => (
                DELETE_ROW_STEPS,
                include_bytes!("../../../core/tests/fixtures/formula-sort-quote.xlsx"),
            ),
            "--verify-insert-row" => (
                INSERT_ROW_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            "--verify-grid-colors" | "--verify-theme-colors" => (
                &[
                    GridTheme(crate::settings::Appearance::Light),
                    Key("right"),
                    Key("right"),
                    Key("right"),
                    Key("down"),
                    Selection("D3"),
                    GridColors("浅色选中"),
                    GridTheme(crate::settings::Appearance::Dark),
                    Selection("D3"),
                    GridColors("深色选中"),
                    Key("down"),
                    Selection("D5"),
                    GridColors("深色移开"),
                    Sort(false),
                    Selection("D1"),
                    GridColors("升序后"),
                    SaveWorkbookCopy("配色升序"),
                    Exports("带颜色报价"),
                    GridUndo,
                    GridColors("撤销排序"),
                ],
                if mode == "--verify-theme-colors" {
                    include_bytes!("../../../core/tests/fixtures/theme-quote.xlsx")
                } else {
                    include_bytes!("../../../core/tests/fixtures/grid-colors.xlsx")
                },
            ),
            "--verify-table-sort" => (
                TABLE_SORT_STEPS,
                include_bytes!("../../../core/tests/fixtures/styled-west-table-quote.xlsx"),
            ),
            "--verify-table-filter" => (
                STRUCTURED_FILTER_STEPS,
                include_bytes!("../../../core/tests/fixtures/table-filter-quote.xlsx"),
            ),
            "--verify-table-rows" => (
                TABLE_ROW_STEPS,
                include_bytes!("../../../core/tests/fixtures/table-filter-quote.xlsx"),
            ),
            "--verify-row-visibility" => (
                ROW_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            "--verify-visible-grid" => (
                VISIBLE_STEPS,
                include_bytes!("../../../core/tests/fixtures/filtered-quote.xlsx"),
            ),
            _ => (
                STEPS,
                include_bytes!("../../../core/tests/fixtures/quote.xlsx"),
            ),
        };
        let file = directory.join(FILE);
        fs::write(&file, fixture)?;
        if matches!(
            mode,
            "--verify-text-filter"
                | "--verify-row-visibility"
                | "--verify-table-rows"
                | "--verify-table-filter"
        ) {
            let mut book = Workbook::open(&file)?;
            book.set_formula(0, "H8", "SUBTOTAL(109,D2:D6)")?;
            book.save()?;
        }
        initial.push(file);
        Ok(Self {
            directory,
            step: 0,
            steps,
            clipboard_revision: None,
        })
    }

    pub(crate) fn run_column_filters(
        mut self,
        view: Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) {
        w.defer(c, move |w, c| {
            let result = self
                .steps
                .iter()
                .try_for_each(|step| self.advance(step, &view, w, c));
            let report = result.map_or_else(|e| e.to_string(), |_| "OK".into());
            if let Err(e) = fs::write(self.directory.join("column-filters.txt"), report) {
                eprintln!("{e}");
            }
            c.quit();
        });
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            if matches!(self.steps.get(self.step), Some(Step::WaitForCsv { .. }))
                && view.read(c).csv_cancel.is_some()
            {
                return self.run(view, w);
            }
            if matches!(
                self.steps.get(self.step),
                Some(ExportReadyPaper(_) | VerifyPaperDelivery(_))
            ) && view
                .read(c)
                .paper
                .as_ref()
                .is_some_and(|p| p.error.is_empty() && !p.ready(c))
            {
                return self.run(view, w);
            }
            let result = self
                .steps
                .get(self.step)
                .map(|step| self.advance(step, &view, w, c));
            let message = match result {
                Some(Ok(())) => {
                    self.step += 1;
                    return self.run(view, w);
                }
                Some(Err(err)) => format!("第 {} 步失败 · {err}\n", self.step + 1),
                None => "OK\n".to_owned(),
            };
            if let Some(revision) = self.clipboard_revision {
                clipboard::clear_if_owned(revision);
            }
            if let Err(err) = fs::write(self.directory.join("grid.txt"), message) {
                eprintln!("记录网格验收结果失败：{err}");
            }
            c.quit();
        });
        w.refresh();
    }

    fn advance(
        &mut self,
        step: &Step,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<()> {
        let ws = view.read(c);
        let tab = ws
            .active
            .and_then(|i| ws.tabs.get(i))
            .ok_or_else(|| io::Error::other("没有活动报价表"))?;
        let grid = tab
            .grid
            .as_ref()
            .ok_or_else(|| io::Error::other("当前标签没有网格"))?;
        match step {
            GridTheme(appearance) => {
                c.set_global(PaintedCells::default());
                apply_theme(*appearance, w, c);
                w.refresh();
            }
            GridColors(name) => {
                let painted = &c.global::<PaintedCells>().0;
                fs::write(
                    self.directory.join(format!("{name}.json")),
                    serde_json::to_vec_pretty(painted)?,
                )?;
            }
            OpenPaper => view.update(c, |s, c| s.open_paper(w, c)),
            ClosePendingPaper => {
                let preview = ws
                    .paper
                    .as_ref()
                    .ok_or_else(|| io::Error::other("排印预览没有打开"))?;
                if preview.full.is_some() || !preview.error.is_empty() {
                    return Err(io::Error::other("关闭时未处于排印中"));
                }
                view.update(c, |s, c| s.close_paper(w, c));
                if view.read(c).paper.is_some() {
                    return Err(io::Error::other("排印预览没有关闭"));
                }
            }
            EnablePaperWrap => view.update(c, |s, c| {
                s.change_sheet_options(|o| o.wrap_text = true, w, c)
            }),
            ChooseMiddlePages => {
                let preview = ws
                    .paper
                    .as_ref()
                    .ok_or_else(|| io::Error::other("找不到报价预览"))?;
                let pages = preview.full.as_ref().unwrap().doc.page_count();
                let first = pages.div_ceil(2);
                let value = format!("{first}-{}", (first + 1).min(pages));
                preview.range.clone().update(c, |input, c| {
                    let end = input.value().encode_utf16().count();
                    input.replace_text_in_range(Some(0..end), &value, w, c);
                });
            }
            ExportReadyPaper(stem) | VerifyPaperDelivery(stem) => {
                let preview = ws
                    .paper
                    .as_ref()
                    .ok_or_else(|| io::Error::other("重开预览失败"))?;
                if !preview.ready(c) {
                    return Err(io::Error::other(format!(
                        "报价预览不可导出 · {}",
                        preview.error
                    )));
                }
                let path = self.directory.join(format!("{stem}.pdf"));
                if matches!(step, ExportReadyPaper(_)) {
                    view.update(c, |s, c| {
                        s.set_paper_target(path.clone(), w, c);
                        s.export_paper(path, None, false, c);
                    });
                } else {
                    let shown = &preview.displayed.as_ref().unwrap().0;
                    let count = shown.doc.page_count();
                    if !path.is_file() || preview.destination.is_some() {
                        return Err(io::Error::other("预览未交付 PDF"));
                    }
                    let label = match *stem {
                        "重试报价" => "预览页数.txt",
                        "换行报价" => "换行页数.txt",
                        _ => "节选页数.txt",
                    };
                    fs::write(self.directory.join(label), count.to_string())?;
                    if let Some(scope) = &shown.sheet {
                        fs::write(
                            self.directory.join(format!("{stem}-范围.txt")),
                            &scope.description,
                        )?;
                    }
                }
            }
            StartCsv => {
                if ws.csv_cancel.is_some() {
                    return Err(io::Error::other("另一个 CSV 导出仍在进行"));
                }
                let WorkspaceFile::Excel(book) = &tab.doc else {
                    return Err(io::Error::other("报价未打开"));
                };
                let job = book.csv_export(grid.sheet)?;
                let path = self.directory.join("查价.csv");
                view.update(c, |s, c| {
                    s.start_csv_export(
                        s.tabs[s.active.unwrap()].document_id(),
                        path,
                        job,
                        titora_core::CsvDelimiter::Comma,
                        false,
                        c,
                    )
                });
            }
            CancelCsv => {
                if ws.csv_cancel.is_none() {
                    return Err(io::Error::other("提交取消前导出已结束"));
                }
                view.update(c, |s, c| s.cancel_csv_export(c));
            }
            WaitForCsv { cancelled } => {
                let path = self.directory.join("查价.csv");
                let expected = if *cancelled {
                    "CSV 导出已取消".into()
                } else {
                    format!("已导出 {}", path.display())
                };
                if ws.status != expected || path.exists() == *cancelled {
                    return Err(io::Error::other(format!(
                        "CSV 状态与交付结果不符 · {}",
                        ws.status
                    )));
                }
                fs::write(
                    self.directory.join(if *cancelled {
                        "取消.txt"
                    } else {
                        "重试.txt"
                    }),
                    &ws.status,
                )?;
            }
            Key(key) => {
                if *key == "secondary-v" && self.clipboard_revision != Some(clipboard::revision()) {
                    return Err(io::Error::other("系统剪贴板已被其他应用更新"));
                }
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
            }
            Selection(addr) => {
                if grid.range != Some(addr.parse()?) || !grid.focus.is_focused(w) {
                    return Err(io::Error::other(format!(
                        "预期网格选区 {addr}，当前 {:?} · {}",
                        grid.range, ws.status
                    )));
                }
            }
            Editor if !tab.editor.focus_handle(c).is_focused(w) => {
                return Err(io::Error::other("编辑栏未获得焦点"));
            }
            Editor => {}
            FormulaEntry(expected, replacement) => {
                let (field, _) = grid
                    .formula
                    .as_ref()
                    .ok_or_else(|| io::Error::other(format!("公式栏未打开 · {}", ws.status)))?;
                if !field.focus_handle(c).is_focused(w)
                    || field.read(c).value().as_str() != *expected
                {
                    return Err(io::Error::other("公式栏焦点或已有表达式不匹配"));
                }
                field
                    .clone()
                    .update(c, |i, c| i.set_value(*replacement, w, c));
            }
            SaveCurrent => view.update(c, |s, c| s.save(false, c)),
            CreateFilter(address) => {
                let area: titora_core::CellRange = address.parse()?;
                let (row, col) = area.top_left();
                let i = ws.active.unwrap();
                let sheet = grid.sheet;
                view.update(c, |s, c| {
                    s.change_grid(i, sheet, row, col, Some((*address).into()), w, c);
                    s.create_grid_filter(i, w, c);
                    let WorkspaceFile::Excel(book) = &mut s.tabs[i].doc else {
                        return Err(io::Error::other("工作表未打开"));
                    };
                    if book.visibility(sheet)?.filter != Some(area) {
                        return Err(io::Error::other(&*s.status));
                    }
                    Ok(())
                })?;
            }
            GridUndo | GridRedo => {
                let index = ws.active.unwrap();
                view.update(c, |s, c| {
                    s.grid_history(index, matches!(step, GridRedo), w, c)
                });
            }
            SetGridValue(addr, value) => {
                let (row, col) = Workbook::cell_position(addr)?;
                let i = ws.active.unwrap();
                let sheet = grid.sheet;
                view.update(c, |s, c| {
                    s.change_grid(i, sheet, row, col, Some((*addr).into()), w, c);
                    s.paste_grid_text(i, value, w, c)
                })?;
            }
            ReapplyNumber => {
                let i = ws.active.unwrap();
                view.update(c, |s, c| {
                    s.toggle_filter(i, 4, w, c);
                    let panel = s.tabs[i]
                        .grid
                        .as_ref()
                        .and_then(|g| g.filter_panel.as_ref())
                        .ok_or_else(|| io::Error::other(&*s.status))?;
                    if panel.value.read(c).value().as_str() != ">=7 && <=9" {
                        return Err(io::Error::other("金额条件未回填"));
                    }
                    s.apply_filter(i, titora_core::TextFilter::Reapply, w, c);
                    if s.tabs[i].grid.as_ref().unwrap().filter_panel.is_some() {
                        return Err(io::Error::other(&*s.status));
                    }
                    Ok(())
                })?;
            }
            ColumnFilter(addr, value, restore_unknown) => {
                let (row, column) = Workbook::cell_position(addr)?;
                let index = ws.active.unwrap();
                let sheet = grid.sheet;
                view.update(c, |s, c| {
                    s.change_grid(index, sheet, row, column, Some((*addr).into()), w, c);
                    let tab = &mut s.tabs[index];
                    let WorkspaceFile::Excel(book) = &mut tab.doc else {
                        return Err(io::Error::other("工作表未打开"));
                    };
                    let area = book
                        .table_filter_at(sheet, row, column)?
                        .map(|t| t.range)
                        .or(book.visibility(sheet)?.filter)
                        .ok_or_else(|| io::Error::other("缺少筛选区域"))?;
                    let current = tab.grid.as_ref().unwrap().filter_column(area);
                    s.toggle_filter(index, current, w, c);
                    let panel = s.tabs[index]
                        .grid
                        .as_mut()
                        .and_then(|g| g.filter_panel.as_mut())
                        .ok_or_else(|| io::Error::other(&*s.status))?;
                    if panel.column != column {
                        return Err(io::Error::other("筛选面板打开了另一列"));
                    }
                    panel.restore_unknown = *restore_unknown;
                    if let Some(v) = value {
                        panel.value.update(c, |f, c| f.set_value(*v, w, c));
                        s.submit_filter_value(index, w, c);
                    } else {
                        s.apply_filter(index, titora_core::TextFilter::Clear, w, c);
                    }
                    if s.tabs[index].grid.as_ref().unwrap().filter_panel.is_some() {
                        return Err(io::Error::other(&*s.status));
                    }
                    Ok(())
                })?;
            }
            ToggleCsvOptions => {
                let index = ws.active.unwrap();
                c.set_global(PaintedCsvNote::default());
                view.update(c, |s, c| s.toggle_csv_options(index, c));
            }
            SaveWorkbookCopy(stage) => view.update(c, |ws, _| -> io::Result<()> {
                let index = ws
                    .active
                    .ok_or_else(|| io::Error::other("没有活动工作簿"))?;
                let WorkspaceFile::Excel(book) = &mut ws.tabs[index].doc else {
                    return Err(io::Error::other("当前文件不是工作簿"));
                };
                book.save_as(&self.directory.join(format!("{stage}.xlsx")))
            })?,
            FormulaSave(stage) => {
                if let Some(note) = c.try_global::<PaintedCsvNote>()
                    && !note.0.is_empty()
                {
                    fs::write(self.directory.join(format!("{stage}-CSV说明.txt")), &note.0)?;
                }
                if tab.dirty {
                    return Err(io::Error::other(&*ws.status));
                }
                fs::copy(tab.doc.path(), self.directory.join(format!("{stage}.xlsx")))?;
            }
            OpenFilter => {
                let index = ws.active.unwrap();
                view.update(c, |s, c| s.toggle_filter(index, 3, w, c));
            }
            FilterValue(value) => {
                let index = ws.active.unwrap();
                let panel = grid
                    .filter_panel
                    .as_ref()
                    .ok_or_else(|| io::Error::other(&*ws.status))?;
                if !panel.value.focus_handle(c).is_focused(w) {
                    return Err(io::Error::other("筛选输入框未获得焦点"));
                }
                view.update(c, |s, c| {
                    let panel = s.tabs[index]
                        .grid
                        .as_mut()
                        .unwrap()
                        .filter_panel
                        .as_mut()
                        .unwrap();
                    panel.restore_unknown = true;
                    if let Some(text) = value {
                        panel.value.update(c, |f, c| f.set_value(*text, w, c));
                    } else {
                        s.apply_filter(index, titora_core::TextFilter::Clear, w, c);
                    }
                });
            }
            Rows(address, hidden) => {
                grid.location
                    .clone()
                    .update(c, |field, c| field.set_value(*address, w, c));
                if *hidden {
                    w.dispatch_action(Box::new(super::grid::HideRows), c);
                } else {
                    w.dispatch_action(Box::new(super::grid::ShowRows), c);
                }
            }
            Columns(address, hidden) => {
                grid.location
                    .clone()
                    .update(c, |field, c| field.set_value(*address, w, c));
                if *hidden {
                    w.dispatch_action(Box::new(super::grid::HideColumns), c);
                } else {
                    w.dispatch_action(Box::new(super::grid::ShowColumns), c);
                }
            }
            InsertColumn => w.dispatch_action(Box::new(super::grid::InsertColumnLeft), c),
            DeleteColumns => w.dispatch_action(Box::new(super::grid::DeleteSelectedColumns), c),
            DeleteRows => w.dispatch_action(Box::new(super::grid::DeleteSelectedRows), c),
            InsertRow => w.dispatch_action(Box::new(super::grid::InsertRowAbove), c),
            Sort(descending) => {
                if *descending {
                    w.dispatch_action(Box::new(super::grid::SortDescending), c);
                } else {
                    w.dispatch_action(Box::new(super::grid::SortAscending), c);
                }
            }
            Exports(stem) => {
                let WorkspaceFile::Excel(book) = &tab.doc else {
                    return Err(io::Error::other("报价文件未打开"));
                };
                book.csv_export(0)?.write(
                    &self.directory.join(format!("{stem}.csv")),
                    titora_core::CsvDelimiter::Comma,
                    false,
                )?;
                book.sheet_print_revision(0)
                    .job(titora_core::SheetPrintOptions {
                        area: titora_core::SheetPrintArea::UsedCells,
                        scaling: titora_core::SheetScaling::FitWidth,
                        ..Default::default()
                    })(&self.directory.join(format!("{stem}.pdf")), None, &|| {
                    false
                })?;
            }
            Copy(expected) => {
                if !clipboard::empty() {
                    return Err(io::Error::other(
                        "系统剪贴板已有内容，请在独立测试桌面运行剪贴板验收",
                    ));
                }
                w.dispatch_keystroke(Keystroke::parse("secondary-c").unwrap(), c);
                let revision = clipboard::revision();
                let text = c.read_from_clipboard().and_then(|item| item.text());
                if text.as_deref() != Some(*expected) || revision != clipboard::revision() {
                    return Err(io::Error::other("系统剪贴板中的区域文本不匹配"));
                }
                self.clipboard_revision = Some(revision);
                fs::write(self.directory.join("复制的值.tsv"), text.unwrap())?;
            }
            Saved(stage, pasted) => {
                if tab.dirty {
                    return Err(io::Error::other(&*ws.status));
                }
                let mut book = Workbook::open(tab.doc.path())?;
                let source = book.copy_values(0, "B2:D3".parse()?)?;
                let target = book.copy_values(0, "E2:G3".parse()?)?;
                if source != COPIED
                    || target
                        != if *pasted {
                            COPIED
                        } else {
                            "\"\"\t\"\"\t\"\"\r\n\"\"\t\"\"\t\"\""
                        }
                {
                    return Err(io::Error::other(format!(
                        "{stage}的原区域或目标区域值不匹配"
                    )));
                }
                fs::copy(tab.doc.path(), self.directory.join(format!("{stage}.xlsx")))?;
            }
            Rejected if !ws.status.contains("D2") => {
                return Err(io::Error::other(format!(
                    "缺少公式格 D2 的错误说明 · {}",
                    ws.status
                )));
            }
            Rejected => {}
        }
        Ok(())
    }
}

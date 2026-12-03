//! Hit-test the fixed and moving cells in the packaged application window.
use super::*;
#[cfg(windows)]
use crate::workspace::native_pointer_check::HeldShift;
#[cfg(target_os = "macos")]
use crate::workspace::native_pointer_check::native_wheel;

#[derive(Clone, Copy)]
enum Step {
    Origin(usize, usize),
    Scroll,
    Click(usize, usize, bool),
    Range(&'static str),
    Key(&'static str),
    Sheet(usize),
    Menu,
    Pane(usize, usize),
    Capture(&'static str),
}
use Step::*;

const EDIT: &[Step] = &[
    Origin(8, 4),
    Scroll,
    Origin(12, 5),
    Click(1, 1, false),
    Range("A1"),
    Click(3, 2, true),
    Range("A1:E12"),
    Sheet(1),
    Origin(6, 1),
    Scroll,
    Origin(10, 2),
    Click(1, 1, false),
    Range("B1"),
    Click(2, 1, true),
    Range("B1:B10"),
    Sheet(2),
    Origin(1, 5),
    Scroll,
    Origin(5, 6),
    Click(1, 1, false),
    Range("A5"),
    Click(1, 2, true),
    Range("A5:F5"),
    Sheet(0),
    Origin(8, 4),
    Scroll,
    Origin(12, 5),
    Click(3, 2, false),
    Range("E12"),
    Key("f2"),
    Key("secondary-a"),
    Key("7"),
    Key("f2"),
    Key("secondary-s"),
    Click(1, 1, false),
    Range("A1"),
    Click(3, 2, true),
    Range("A1:E12"),
];
const REOPEN: &[Step] = &[
    Origin(12, 5),
    Range("A1:E12"),
    Click(2, 1, false),
    Range("A2"),
    Click(3, 2, false),
    Range("E12"),
];

const CONFIGURE: &[Step] = &[
    Origin(8, 4),
    Click(3, 2, false),
    Range("D8"),
    Menu,
    Key("down"),
    Key("enter"),
    Pane(1, 0),
    Key("secondary-s"),
    Capture("首行"),
    Menu,
    Key("down"),
    Key("down"),
    Key("enter"),
    Pane(0, 1),
    Key("secondary-s"),
    Capture("首列"),
    Menu,
    Key("down"),
    Key("down"),
    Key("down"),
    Key("enter"),
    Pane(7, 3),
    Key("secondary-z"),
    Pane(0, 1),
    Key("secondary-shift-z"),
    Pane(7, 3),
    Key("secondary-s"),
    Capture("选区"),
    Menu,
    Key("down"),
    Key("down"),
    Key("down"),
    Key("down"),
    Key("enter"),
    Pane(0, 0),
];
const FILTERED: &[Step] = &[
    Origin(2, 3),
    Click(3, 2, false),
    Range("C4"),
    Key("shift-up"),
    Range("C2:C4"),
    Scroll,
    Origin(8, 4),
    Click(2, 1, false),
    Range("A8"),
    Click(2, 2, true),
    Range("A8:D8"),
    Sheet(1),
    Origin(3, 2),
    Click(1, 1, false),
    Range("B3"),
    Key("left"),
    Range("B3"),
];
const RECOVER: &[Step] = &[Pane(0, 0), Range("D8"), Key("secondary-s"), Capture("取消")];

#[derive(Default)]
struct MenuBounds(Option<Bounds<Pixels>>);
impl Global for MenuBounds {}

// Only measure the trigger when running the packaged window check.
pub(super) fn measure_menu(menu: impl IntoElement, cx: &App) -> AnyElement {
    if !cx.has_global::<MenuBounds>() {
        return menu.into_any_element();
    }
    div()
        .child(menu)
        .on_children_prepainted(|bounds, _, cx| {
            cx.global_mut::<MenuBounds>().0 = bounds.first().copied();
        })
        .into_any_element()
}

pub(crate) struct FreezeCheck {
    pub(crate) directory: PathBuf,
    phase: &'static str,
    #[cfg(windows)]
    shift: Option<HeldShift>,
    step: usize,
    start: std::time::Instant,
    last_step: std::time::Instant,
}
impl FreezeCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        phase: &str,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        let phase = match phase {
            "edit" => "edit",
            "reopen" => "reopen",
            "configure" => "configure",
            "filtered" => "filtered",
            "recover" => "recover",
            _ => return Err(io::Error::other("未知窗格验收阶段")),
        };
        let previous = match phase {
            "reopen" => Some("edit"),
            "recover" => Some("configure"),
            _ => None,
        };
        if previous.is_none() {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        if let Some(previous) = previous {
            if fs::read_to_string(directory.join(format!("{previous}.txt")))? != "OK\n" {
                return Err(io::Error::other("上一轮窗格验收未完成"));
            }
        } else {
            let path = directory.join("冻结报价.xlsx");
            fs::write(
                &path,
                if phase == "filtered" {
                    include_bytes!("../../../../core/tests/fixtures/filtered-quote.xlsx").as_slice()
                } else {
                    include_bytes!("../../../../core/tests/fixtures/frozen-quote.xlsx").as_slice()
                },
            )?;
            initial.push(path);
        }
        Ok(Self {
            directory,
            phase,
            #[cfg(windows)]
            shift: None,
            step: 0,
            start: std::time::Instant::now(),
            last_step: std::time::Instant::now(),
        })
    }
    pub(crate) fn start(self, view: Entity<Workspace>, w: &mut Window, c: &mut App) {
        if self.phase == "configure" {
            c.set_global(MenuBounds::default());
        }
        self.run(view, w);
    }
    fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let steps = match self.phase {
                "edit" => EDIT,
                "reopen" => REOPEN,
                "configure" => CONFIGURE,
                "filtered" => FILTERED,
                _ => RECOVER,
            };
            let result = match steps.get(self.step) {
                Some(step) => self.advance(*step, &view, w, c),
                None => Ok(false),
            };
            match result {
                Ok(true) => self.run(view, w),
                done => {
                    let msg = done
                        .map(|_| "OK\n".to_owned())
                        .unwrap_or_else(|e| format!("第 {} 步失败 · {e}\n", self.step + 1));
                    if let Err(e) =
                        fs::write(self.directory.join(format!("{}.txt", self.phase)), msg)
                    {
                        eprintln!("{e}");
                    }
                    c.quit();
                }
            }
        });
        w.refresh();
    }
    fn advance(
        &mut self,
        step: Step,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        if self.start.elapsed() > Duration::from_secs(30) {
            return Err(io::Error::other("等待网格布局超时"));
        }
        let ws = view.read(c);
        let Some(i) = ws.active else {
            return Ok(true);
        };
        let grid = ws.tabs[i]
            .grid
            .as_ref()
            .ok_or_else(|| io::Error::other("活动标签不是报价表"))?;
        let bounds = grid.surface.bounds.get();
        if matches!(step, Origin(..) | Scroll | Click(..)) && bounds.size.width <= px(0.) {
            return Ok(true);
        }
        match step {
            Origin(r, k) if (grid.first_row, grid.first_column) != (r, k) => {
                if self.last_step.elapsed() < Duration::from_secs(2) {
                    return Ok(true);
                }
                return Err(io::Error::other(format!(
                    "期望滚动起点 ({r}, {k})，实际 ({}, {})",
                    grid.first_row, grid.first_column
                )));
            }
            Range(expected) if grid.range != Some(expected.parse()?) => {
                if self.last_step.elapsed() < Duration::from_secs(2) {
                    return Ok(true);
                }
                return Err(io::Error::other(format!(
                    "期望选区 {expected}，实际 {:?}",
                    grid.range
                )));
            }
            Origin(..) => (),
            Range(_) => {
                #[cfg(windows)]
                self.shift.take();
            }
            Capture(label) => {
                fs::copy(
                    self.directory.join("冻结报价.xlsx"),
                    self.directory.join(format!("{label}.xlsx")),
                )?;
            }
            Menu => {
                let Some(bounds) = c.global::<MenuBounds>().0 else {
                    return Ok(true);
                };
                super::super::composition_check::native_click(bounds.center(), false, w)?;
            }
            Pane(rows, cols) => {
                let actual = view.update(c, |ws, _| -> io::Result<_> {
                    let tab = &mut ws.tabs[i];
                    let WorkspaceFile::Excel(book) = &mut tab.doc else {
                        return Err(io::Error::other("缺少工作簿"));
                    };
                    Ok(book
                        .frozen_pane(tab.grid.as_ref().unwrap().sheet)?
                        .map_or((0, 0), |p| (p.rows, p.columns)))
                })?;
                if actual != (rows, cols) {
                    if self.last_step.elapsed() < Duration::from_secs(2) {
                        return Ok(true);
                    }
                    return Err(io::Error::other(format!(
                        "期望冻结 ({rows},{cols})，实际 {actual:?}，{}",
                        view.read(c).status
                    )));
                }
            }
            Sheet(sheet) => view.update(c, |s, c| s.change_grid(i, sheet, 1, 1, None, w, c)),
            Key(key) => {
                if self.phase == "configure"
                    && matches!(key, "down" | "enter")
                    && !w.context_stack().iter().any(|k| k.contains("PopupMenu"))
                {
                    if self.last_step.elapsed() < Duration::from_secs(2) {
                        return Ok(true);
                    }
                    return Err(io::Error::other(format!(
                        "冻结菜单未收到焦点 · {:?} · {:?}",
                        w.context_stack(),
                        c.global::<MenuBounds>().0
                    )));
                }
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
            }
            #[cfg(target_os = "macos")]
            Scroll => native_wheel(bounds.center(), -4, w)?,
            #[cfg(not(target_os = "macos"))]
            Scroll => {
                view.update(c, |ws, c| -> io::Result<()> {
                    let tab = &mut ws.tabs[i];
                    let (WorkspaceFile::Excel(book), Some(g)) = (&mut tab.doc, &mut tab.grid)
                    else {
                        return Err(io::Error::other("缺少工作表"));
                    };
                    (g.first_row, g.first_column) = g.surface.scroll(
                        book.frozen_pane(g.sheet)?,
                        (g.first_row, g.first_column),
                        (Workbook::MAX_ROWS, Workbook::MAX_COLUMNS),
                        ScrollDelta::Lines(point(-1., -4.)),
                        false,
                    );
                    c.notify();
                    Ok(())
                })?;
            }
            Click(row, col, shift) => {
                let position = bounds.origin
                    + point(
                        px(LABEL_WIDTH + (col as f32 - 0.5) * COLUMN_WIDTH),
                        px((row as f32 + 0.5) * ROW_HEIGHT),
                    );
                #[cfg(windows)]
                if shift {
                    self.shift = Some(HeldShift::press()?);
                }
                super::super::composition_check::native_click(position, shift, w)?;
            }
        }
        self.last_step = std::time::Instant::now();
        self.step += 1;
        Ok(true)
    }
}

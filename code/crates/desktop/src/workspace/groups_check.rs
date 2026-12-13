//! Two live documents, focus-routed saves and restoration in a second process.
use super::*;

const CONTRACT: &[u8] = include_bytes!("../../../core/tests/fixtures/keep-contract.docx");
const QUOTE: &[u8] = include_bytes!("../../../core/tests/fixtures/quote.xlsx");
const CLAUSE: &str = "本期结算 42 台";

pub(crate) struct GroupsCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
    step: usize,
    click_deadline: Option<std::time::Instant>,
}

impl GroupsCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        if !reopen {
            let word = directory.join("合同.docx");
            let sheet = directory.join("报价.xlsx");
            fs::write(&word, CONTRACT)?;
            fs::write(&sheet, QUOTE)?;
            initial.extend([directory.clone(), sheet, word]);
        } else if fs::read_to_string(directory.join("groups.txt"))? != "OK\n" {
            return Err(io::Error::other("双栏编辑验收未通过"));
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
            click_deadline: None,
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        Workspace::after_text_save_frame(view, w, move |view, w, c| {
            if let Some(deadline) = self.click_deadline {
                // AppKit and Win32 queue the physical click independently of GPUI frame callbacks.
                let ws = view.read(c);
                let arrived = if self.step == 1 {
                    ws.show_delivery
                        && ws.edit_groups.is_some()
                        && w.is_action_available(&crate::FindWord, c)
                } else {
                    ws.active
                        .and_then(|i| ws.tabs[i].grid.as_ref())
                        .is_some_and(|grid| grid.selected.as_deref() == Some("B2"))
                };
                if !arrived && std::time::Instant::now() < deadline {
                    self.run(view, w);
                    return;
                }
                self.click_deadline = None;
            }
            match self.advance(&view, w, c) {
                Ok(false) => {
                    if matches!(self.step, 0 | 3) && !self.reopen {
                        self.click_deadline =
                            Some(std::time::Instant::now() + Duration::from_secs(1));
                    }
                    self.step += 1;
                    self.run(view, w);
                    return;
                }
                result => {
                    let report = result.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step + 1),
                        |_| "OK\n".into(),
                    );
                    if let Err(e) = fs::write(
                        self.directory.join(if self.reopen {
                            "groups-reopen.txt"
                        } else {
                            "groups.txt"
                        }),
                        report,
                    ) {
                        eprintln!("{e}");
                    }
                    c.quit();
                }
            }
        });
    }

    fn advance(&self, view: &Entity<Workspace>, w: &mut Window, c: &mut App) -> io::Result<bool> {
        let ws = view.read(c);
        let word = ws
            .tabs
            .iter()
            .position(|t| t.doc.path() == self.directory.join("合同.docx"))
            .ok_or_else(|| io::Error::other("缺少合同"))?;
        let sheet = ws
            .tabs
            .iter()
            .position(|t| t.doc.path() == self.directory.join("报价.xlsx"))
            .ok_or_else(|| io::Error::other("缺少报价"))?;
        let group_is = |right| {
            ws.active == Some(if right { sheet } else { word })
                && ws.edit_groups.is_some_and(|g| {
                    g.right == right && g.peer == Some(if right { word } else { sheet })
                })
        };
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        if self.reopen {
            if !group_is(true)
                || ws.tabs[word].paragraph != Some(1)
                || ws.tabs[sheet]
                    .grid
                    .as_ref()
                    .and_then(|g| g.selected.as_deref())
                    != Some("B2")
            {
                return Err(io::Error::other("重启后的双栏、段落或单元格不符"));
            }
            return Ok(true);
        }
        match self.step {
            0 => {
                super::composition_check::native_click(
                    point(w.viewport_size().width - px(25.), px(20.)),
                    false,
                    w,
                )?;
                key("secondary-alt-2", w, c);
            }
            1 => {
                if !ws.show_delivery || !group_is(false) {
                    return Err(io::Error::other("打开双栏后合同位置错误"));
                }
                if !w.is_action_available(&crate::FindWord, c) {
                    return Err(io::Error::other("合同缺少正文查找命令"));
                }
                view.update(c, |s, c| s.edit_paragraph(word, 1, w, c));
            }
            2 => {
                ws.tabs[word]
                    .editor
                    .clone()
                    .update(c, |e, c| e.set_value(CLAUSE, w, c));
            }
            3 => {
                let bounds = ws.tabs[word].word_scroll.as_ref().unwrap().bounds();
                if bounds.size.width < px(250.)
                    || bounds.right() > w.viewport_size().width - px(200.)
                {
                    return Err(io::Error::other(format!("两个编辑栏宽度不符 {bounds:?}")));
                }
                let grid = ws.tabs[sheet].grid.as_ref().unwrap().scroll_handle();
                let row = grid
                    .bounds_for_item(2)
                    .ok_or_else(|| io::Error::other("未绘制报价第二行"))?;
                // In the ordinary grid the row label is 52 px and each column is 112 px.
                let position = point(
                    grid.bounds().left() + px(52. + 1.5 * 112.),
                    row.center().y + grid.offset().y,
                );
                super::composition_check::native_click(position, false, w)?;
            }
            4 => {
                if !group_is(true)
                    || ws.tabs[sheet]
                        .grid
                        .as_ref()
                        .and_then(|g| g.selected.as_deref())
                        != Some("B2")
                {
                    return Err(io::Error::other(format!(
                        "点击右栏数量后焦点或选区不符 · {:?}",
                        ws.tabs[sheet]
                            .grid
                            .as_ref()
                            .and_then(|g| g.selected.as_ref())
                    )));
                }
            }
            5 => {
                if !ws.show_delivery || w.is_action_available(&crate::FindWord, c) {
                    return Err(io::Error::other("切换报价后交付面板或系统菜单状态错误"));
                }
                let ws = view.read(c);
                ws.tabs[sheet]
                    .editor
                    .clone()
                    .update(c, |e, c| e.set_value("4", w, c));
            }
            6 => key("secondary-s", w, c),
            7 => {
                if !group_is(true)
                    || !ws.tabs[word].dirty
                    || ws.tabs[sheet].dirty
                    || fs::read(self.directory.join("合同.docx"))? != CONTRACT
                    || fs::read(self.directory.join("报价.xlsx"))? == QUOTE
                {
                    return Err(io::Error::other("保存右栏时写错文件或丢失左栏修改"));
                }
                ws.tabs[sheet]
                    .grid
                    .as_ref()
                    .unwrap()
                    .scroll_handle()
                    .set_offset(point(px(0.), px(-84.)));
                key("f8", w, c);
            }
            8 => {
                if !group_is(false)
                    || ws.tabs[word].editor.read(c).value().as_str() != CLAUSE
                    || !ws.tabs[word].editor.focus_handle(c).is_focused(w)
                {
                    return Err(io::Error::other("左栏段落或编辑焦点丢失"));
                }
                key("secondary-s", w, c);
            }
            9 => {
                if ws.tabs[word].dirty || fs::read(self.directory.join("合同.docx"))? == CONTRACT
                {
                    return Err(io::Error::other("左栏未保存"));
                }
                w.resize(size(px(560.), px(520.)));
            }
            10 => key("f8", w, c),
            11 => {
                if !group_is(true)
                    || w.viewport_size().width >= px(721.)
                    || ws.tabs[sheet]
                        .grid
                        .as_ref()
                        .unwrap()
                        .scroll_handle()
                        .offset()
                        .y
                        != px(-84.)
                    || ws.tabs[sheet]
                        .grid
                        .as_ref()
                        .and_then(|g| g.selected.as_deref())
                        != Some("B2")
                {
                    return Err(io::Error::other("窄窗未恢复报价选区"));
                }
                view.update(c, |s, c| s.save_session(c));
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
}

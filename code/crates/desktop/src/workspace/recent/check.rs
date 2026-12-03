use super::*;
use std::time::Instant;

const NORTH: &str = "北区/项目/报价.md";
const SOUTH: &str = "南区/项目/报价.md";
const DRAFT: &str = "南区未保存报价 245.00";

pub(crate) struct RecentCheck {
    pub(crate) directory: PathBuf,
    phase: String,
    step: usize,
    deadline: Instant,
}

impl RecentCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        phase: String,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        let start = match phase.as_str() {
            "prepare" => {
                fs::create_dir(&directory)?;
                0
            }
            "reopen" => 8,
            "empty" => 21,
            _ => return Err(io::Error::other("未知最近文件验收阶段")),
        };
        let directory = directory.canonicalize()?;
        if start == 0 {
            for (name, text) in [(NORTH, "北区原件"), (SOUTH, "南区原件")] {
                let path = directory.join(name);
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(path, text)?;
            }
            fs::write(
                directory.join("附件.pdf"),
                include_bytes!("../../../../core/tests/fixtures/page-review.pdf"),
            )?;
            fs::write(
                directory.join("合同.docx"),
                include_bytes!("../../../../core/tests/fixtures/keep-contract.docx"),
            )?;
            fs::write(
                directory.join("明细.xlsx"),
                include_bytes!("../../../../core/tests/fixtures/quote.xlsx"),
            )?;
            fs::write(directory.join("损坏.docx"), b"invalid")?;
            initial.extend(
                [
                    "附件.pdf",
                    "合同.docx",
                    "明细.xlsx",
                    NORTH,
                    SOUTH,
                    "损坏.docx",
                ]
                .map(|p| directory.join(p)),
            );
        } else if start == 8 {
            fs::rename(directory.join(NORTH), directory.join("归档报价.md"))?;
        }
        Ok(Self {
            directory,
            phase,
            step: start,
            deadline: Instant::now() + Duration::from_secs(40),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                Err(io::Error::other("最近文件验收超时"))
            } else {
                self.advance(&view, w, c)
            };
            let last = match self.phase.as_str() {
                "prepare" => 7,
                "reopen" => 20,
                _ => 22,
            };
            match result {
                Ok(ready) if !ready || self.step < last => {
                    if ready {
                        self.step += 1;
                    }
                    self.run(view, w);
                }
                result => {
                    let message = result.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step),
                        |_| "OK\n".into(),
                    );
                    if let Err(e) = fs::write(
                        self.directory.join(format!("recent-{}.txt", self.phase)),
                        message,
                    ) {
                        eprintln!("{e}");
                    }
                    c.quit();
                }
            }
        });
        w.refresh();
    }

    fn advance(&self, view: &Entity<Workspace>, w: &mut Window, c: &mut App) -> io::Result<bool> {
        let ws = view.read(c);
        let panel = || {
            ws.quick_open
                .as_ref()
                .and_then(|(v, _)| v.clone().downcast::<RecentPanel>().ok())
                .ok_or_else(|| io::Error::other("最近打开面板不可用"))
        };
        let menu = |w: &mut Window, c: &mut App| -> io::Result<()> {
            let action = c
                .get_menus()
                .unwrap_or_default()
                .into_iter()
                .find(|m| m.name == "文件")
                .into_iter()
                .flat_map(|m| m.items)
                .find_map(|i| match i {
                    OwnedMenuItem::Action { name, action, .. } if name == "最近打开…" => {
                        Some(action)
                    }
                    _ => None,
                })
                .ok_or_else(|| io::Error::other("文件菜单缺少最近打开"))?;
            w.dispatch_action(action, c);
            Ok(())
        };
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        let expect = |ok: bool, text: &str| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(text.to_owned()))
            }
        };
        let paths = |names: &[&str]| {
            names
                .iter()
                .map(|n| self.directory.join(n))
                .collect::<Vec<_>>()
        };
        let disk = || docone_core::RecentFiles::load(&ws.data);
        let draft = || {
            ws.tabs
                .iter()
                .find(|t| t.doc.path() == self.directory.join(SOUTH))
                .is_some_and(|t| {
                    t.dirty
                        && t.draft.as_ref().is_some_and(|p| p.is_file())
                        && t.editor.read(c).committed_value() == DRAFT
                })
        };
        match self.step {
            0 => {
                if !ws.opening.pending.is_empty() {
                    return Ok(false);
                }
                expect(
                    disk()?.paths().eq(paths(&[
                        SOUTH,
                        NORTH,
                        "明细.xlsx",
                        "合同.docx",
                        "附件.pdf",
                    ])),
                    "成功打开顺序或失败文件过滤有误",
                )?;
                let i = ws.active.ok_or_else(|| io::Error::other("缺少活动报价"))?;
                expect(
                    ws.tabs[i].doc.path() == self.directory.join(SOUTH),
                    "PDF 完成时抢占了活动页",
                )?;
                ws.tabs[i]
                    .editor
                    .clone()
                    .update(c, |f, c| f.set_value(DRAFT, w, c));
            }
            1 => {
                let i = ws.active.unwrap();
                if !ws.tabs[i].dirty {
                    return Ok(false);
                }
                view.update(c, |s, c| s.checkpoint(i, c))?;
                menu(w, c)?;
            }
            2 => {
                let p = panel()?;
                let panel = p.read(c);
                expect(panel.paths[0..2] == paths(&[SOUTH, NORTH]), "面板顺序有误")?;
                for path in &panel.paths[..2] {
                    let expected = path
                        .strip_prefix(&self.directory)
                        .unwrap()
                        .parent()
                        .unwrap();
                    expect(
                        Path::new(&parent_label(path, &panel.paths)) == expected,
                        "同名文档未显示可区分的目录",
                    )?;
                }
                key("down", w, c);
            }
            3 => key("enter", w, c),
            4 => {
                expect(
                    ws.active
                        .is_some_and(|i| ws.tabs[i].doc.path() == self.directory.join(NORTH)),
                    "重开了错误的同名报价",
                )?;
                view.update(c, |s, c| s.close_document(w, c));
            }
            5 => menu(w, c)?,
            6 => {
                expect(
                    panel()?.read(c).paths
                        == paths(&[NORTH, SOUTH, "明细.xlsx", "合同.docx", "附件.pdf"]),
                    "关闭标签后遗漏记录",
                )?;
                expect(
                    !ws.tabs
                        .iter()
                        .any(|t| t.doc.path() == self.directory.join(NORTH)),
                    "北区报价仍在标签中",
                )?;
                key("enter", w, c);
            }
            7 => {
                expect(draft(), "旧会话缺少待恢复草稿")?;
                expect(
                    ws.active.is_some_and(|i| {
                        ws.tabs[i].doc.path() == self.directory.join(NORTH)
                            && ws.tabs[i].editor.read(c).committed_value() == "北区原件"
                    }),
                    "从最近记录重开已关闭原件失败",
                )?;
                view.update(c, |s, c| s.close_document(w, c));
            }
            8 | 21 => {
                expect(draft(), "重启后草稿丢失")?;
                menu(w, c)?;
            }
            9 => {
                expect(
                    panel()?.read(c).paths.first() == Some(&self.directory.join(NORTH)),
                    "重启改变了顺序",
                )?;
                key("enter", w, c);
            }
            10 => {
                expect(
                    panel()?
                        .read(c)
                        .message
                        .as_ref()
                        .is_some_and(|m| m.contains("移动或删除")),
                    "缺少移走文件的处理提示",
                )?;
                key("delete", w, c);
            }
            11 => {
                expect(
                    panel()?.read(c).paths == paths(&[SOUTH, "明细.xlsx", "合同.docx", "附件.pdf"]),
                    "移除单条记录有误",
                )?;
                for _ in 0..5 {
                    key("down", w, c);
                }
            }
            12 | 16 => key("enter", w, c),
            13 => {
                expect(panel()?.read(c).confirm, "缺少清除范围确认")?;
                key("escape", w, c);
            }
            14 => expect(disk()?.paths().len() == 4, "取消清除却丢失记录")?,
            15 => {
                let panel = panel()?;
                let panel = panel.read(c);
                expect(
                    matches!(panel.controls()[panel.cursor], Control::ReviewClear),
                    "取消确认后焦点未回到清除按钮",
                )?;
            }
            17 => key("right", w, c),
            18 => key("enter", w, c),
            19 => {
                expect(
                    panel()?.read(c).paths.is_empty() && disk()?.paths().len() == 0,
                    "未能单独清除历史",
                )?;
                key("escape", w, c);
            }
            20 | 22 => {
                if self.step == 22 {
                    expect(panel()?.read(c).paths.is_empty(), "重启后历史复现")?;
                }
                expect(
                    draft()
                        && fs::read_to_string(self.directory.join(SOUTH))? == "南区原件"
                        && fs::read_to_string(self.directory.join("归档报价.md"))? == "北区原件",
                    "清理历史影响草稿或原件",
                )?;
            }
            _ => unreachable!(),
        };
        Ok(true)
    }
}

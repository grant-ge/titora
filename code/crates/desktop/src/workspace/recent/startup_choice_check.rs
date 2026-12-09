//! Launch the real workspace with one profile across chooser, restore and interrupted runs.
use super::*;
use std::time::Instant;
use titora_core::{WordDocument, Workbook};

const CONTRACT: &str = "合同.docx";
const QUOTE: &str = "报价.xlsx";
const NOTE: &str = "说明.md";
const DISK: &str = "客户外部修订 319.00";
const DRAFT: &str = "待签条款 245.00";

pub(crate) struct StartupChoiceCheck {
    pub(crate) directory: PathBuf,
    phase: String,
    step: usize,
    deadline: Instant,
}

impl StartupChoiceCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        phase: String,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if phase == "prepare" {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        let project = directory.join("客户资料");
        match phase.as_str() {
            "prepare" => {
                fs::create_dir(&project)?;
                let store = DraftStore::new(directory.join("state/drafts"))?;
                let file = project.join(CONTRACT);
                fs::write(
                    &file,
                    include_bytes!("../../../../core/tests/fixtures/keep-contract.docx"),
                )?;
                let mut word = WordDocument::open(&file)?;
                word.set_text(1, DRAFT)?;
                store.checkpoint_word(None, &word)?;
                let mut external = WordDocument::open(&file)?;
                external.set_text(1, DISK)?;
                external.save()?;
                let file = project.join(QUOTE);
                Workbook::create(&file)?;
                let mut book = Workbook::open(&file)?;
                book.set_text(0, "C3", "245.00")?;
                store.checkpoint_workbook(None, &book)?;
                fs::write(project.join(NOTE), "项目说明")?;
                fs::write(directory.join("系统传入 #1.md"), "系统打开")?;
                initial.extend([project.clone(), project.join(NOTE)]);
            }
            "cancel" | "choose" | "explicit" | "interrupt" | "recover" | "after-recovery"
            | "postpone" => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "未知启动验收阶段",
                ));
            }
        }
        Ok(Self {
            directory,
            phase,
            step: 0,
            deadline: Instant::now() + Duration::from_secs(25),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            let result = if Instant::now() > self.deadline {
                Err(io::Error::other(format!("第 {} 步超时", self.step)))
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(false) => self.run(view, w),
                done => {
                    let message = done
                        .map(|_| "OK\n".to_string())
                        .unwrap_or_else(|e| format!("第 {} 步 · {e}\n", self.step));
                    let path = self.directory.join(format!("startup-{}.txt", self.phase));
                    if let Err(e) = fs::write(&path, &message) {
                        eprintln!("{} · {e}", path.display());
                    }
                    if self.phase == "interrupt" && message == "OK\n" {
                        // Terminate this isolated verifier before GPUI's graceful quit handlers.
                        std::process::exit(0);
                    }
                    c.quit();
                }
            }
        });
        w.refresh();
    }

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<bool> {
        let project = self.directory.join("客户资料");
        let s = view.read(c);
        let check = |ok, msg| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(msg))
            }
        };
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        let word_draft = || {
            s.tabs.iter().any(|t| {
                t.dirty && matches!(&t.doc,WorkspaceFile::Word(d) if d.text(1)==Some(DRAFT))
            })
        };
        let chooser = || {
            s.startup_pending
                && s.tabs.is_empty()
                && s.tree().is_none()
                && s.quick_open
                    .as_ref()
                    .is_some_and(|(v, _)| v.clone().downcast::<RecentPanel>().is_ok())
        };
        match (self.phase.as_str(), self.step) {
            ("prepare", 0) => {
                check(
                    s.tree().is_some_and(|t| t.root == project)
                        && word_draft()
                        && !s.settings.choose_file_on_startup,
                    "旧设置未恢复工作区",
                )?;
                key("secondary-,", w, c);
            }
            ("prepare", 1) => {
                key("tab", w, c);
                key("tab", w, c);
                key("enter", w, c);
            }
            ("prepare", 2) => {
                check(
                    s.settings_page == preferences::Page::Files,
                    "文件设置未打开",
                )?;
                // Activate each option in the startup row through normal Tab/Enter dispatch.
                for _ in 0..32 {
                    key("tab", w, c);
                    let ws = view.read(c);
                    if ws.settings_rows[4].contains_focused(w, c) {
                        key("tab", w, c);
                        key("enter", w, c);
                        break;
                    }
                }
            }
            ("prepare", 3) => {
                check(
                    s.settings.choose_file_on_startup
                        && Settings::load(&s.data)?.choose_file_on_startup,
                    "启动偏好未写入磁盘",
                )?;
                return Ok(true);
            }
            ("cancel", 0) => {
                check(
                    chooser() && !s._instance.interrupted,
                    "正常重启未显示文件选择",
                )?;
                let session = fs::read(s.data.join("session.json"))?;
                check(view.update(c, |s, c| s.may_close(c)), "空选择器应允许关闭")?;
                check(
                    fs::read(self.directory.join("state/session.json"))? == session,
                    "关闭选择器覆盖了会话",
                )?;
                key("escape", w, c);
            }
            ("cancel", 1) => {
                if s.restoring.is_some() {
                    return Ok(false);
                }
                check(
                    !s.startup_pending
                        && s.tree().is_some_and(|t| t.root == project)
                        && word_draft()
                        && s.tabs
                            .iter()
                            .any(|t| t.dirty && t.doc.path() == project.join(QUOTE)),
                    "取消后没有恢复合同和报价",
                )?;
                return Ok(true);
            }
            ("choose", 0) => {
                check(chooser(), "未显示文件选择器")?;
                key("enter", w, c);
            }
            ("choose", 1) | ("explicit", 0) => {
                let expected = if self.phase == "choose" {
                    project.join(NOTE)
                } else {
                    self.directory.join("系统传入 #1.md")
                };
                check(
                    !s.startup_pending
                        && s.quick_open.is_none()
                        && s.tree().map(|t| t.root.as_path()) == expected.parent()
                        && s.tabs.len() == 1
                        && s.tabs[0].doc.path() == expected,
                    "未单独打开指定文档",
                )?;
                return Ok(true);
            }
            ("interrupt", 0) => {
                check(chooser(), "启动状态错误")?;
                view.update(c, |s, c| {
                    s.change_settings(|p| p.choose_file_on_startup = false, w, c)
                });
                check(
                    !Settings::load(&self.directory.join("state"))?.choose_file_on_startup,
                    "未恢复默认启动偏好",
                )?;
                return Ok(true);
            }
            ("postpone", 0) => {
                check(chooser() && s._instance.interrupted, "中断后缺少恢复入口")?;
                key("shift-tab", w, c);
            }
            ("postpone", 1) => {
                let panel = s
                    .quick_open
                    .as_ref()
                    .unwrap()
                    .0
                    .clone()
                    .downcast::<RecentPanel>()
                    .unwrap();
                let panel = panel.read(c);
                if !matches!(panel.controls()[panel.cursor], Control::Close)
                    || !panel.focus.is_focused(w)
                {
                    return Err(io::Error::other(format!(
                        "Shift+Tab 未到达恢复工作区，光标 {}，焦点 {}",
                        panel.cursor,
                        panel.focus.is_focused(w)
                    )));
                }
                check(
                    view.update(c, |s, c| s.may_close(c)),
                    "未选择草稿时无法关闭窗口",
                )?;
                return Ok(true);
            }
            ("recover", 0) => {
                check(
                    chooser() && s._instance.interrupted && !s.settings.choose_file_on_startup,
                    "意外退出后未单独提供恢复入口",
                )?;
                key("up", w, c);
            }
            ("recover", 1) => {
                key("up", w, c);
            }
            ("recover", 2) => {
                let panel = s
                    .quick_open
                    .as_ref()
                    .and_then(|(p, _)| p.clone().downcast::<RecentPanel>().ok())
                    .ok_or_else(|| io::Error::other("启动面板已关闭"))?;
                let panel = panel.read(c);
                if !matches!(panel.controls()[panel.cursor], Control::Recover)
                    || !panel.focus.is_focused(w)
                {
                    return Err(io::Error::other(format!(
                        "恢复入口未选中 · 光标 {}，记录 {}，草稿 {:?}，焦点 {}",
                        panel.cursor,
                        panel.paths.len(),
                        panel.startup_drafts,
                        panel.focus.is_focused(w)
                    )));
                }
                key("enter", w, c);
            }
            ("recover", 3) => {
                check(
                    s.show_settings && s.settings_page == preferences::Page::LocalData,
                    "恢复清单未打开",
                )?;
                let store = s.store.as_ref().unwrap();
                let inv = store.inventory(&Default::default())?;
                check(inv.drafts.len() == 2, "恢复文件数量有误")?;
                let row = inv
                    .drafts
                    .iter()
                    .position(|d| d.original.as_ref() == Some(&project.join(CONTRACT)))
                    .unwrap();
                if s.settings_rows.len() < 3 + inv.drafts.len() * 2 {
                    return Ok(false);
                }
                s.settings_rows[3 + 2 * row].focus(w);
                key("enter", w, c);
            }
            ("recover", 4) => {
                if s.show_settings {
                    return Ok(false);
                }
                check(
                    s.tabs.len() == 1
                        && word_draft()
                        && !s.startup_pending
                        && s.quick_open.is_none(),
                    "未单独恢复已选合同",
                )?;
                check(
                    WordDocument::open(&project.join(CONTRACT))?.text(1) == Some(DISK),
                    "草稿改变了客户原件",
                )?;
                return Ok(true);
            }
            ("after-recovery", 0) => {
                check(
                    !s._instance.interrupted
                        && !s.startup_pending
                        && s.tabs.len() == 1
                        && word_draft(),
                    "重启时打开了未选择的报价草稿",
                )?;
                check(
                    s.store.as_ref().unwrap().entries()?.len() == 2,
                    "未选草稿没有保留",
                )?;
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.step += 1;
        Ok(false)
    }
}

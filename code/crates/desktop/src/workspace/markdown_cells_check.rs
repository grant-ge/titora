use super::markdown_cell::CellForm;
use super::*;
use std::time::Instant;

const FILE: &str = "服务报价.md";
const SOURCE: &str = "| 名称 |   备注   |\n| :--- | ---: |\n| **交付** |  `A\\|B`  |\n| **交付** |  `A\\|B`  |\n\n```md\n| 示例 |\n```\n";
const LABEL: &str = "服务 | 项目";
const CONTENT: &str = "**确认** 😀 | [附件](清单.md)";
fn disk(text: &str) -> Vec<u8> {
    format!("\u{feff}{}", text.replace('\n', "\r\n")).into_bytes()
}

pub(crate) struct MarkdownCellsCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
    step: usize,
    attempts: usize,
    deadline: Instant,
}

impl MarkdownCellsCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        if reopen {
            if fs::read_to_string(directory.join("cells.txt"))? != "OK\n" {
                return Err(io::Error::other("缺少表格草稿"));
            }
        } else {
            fs::write(directory.join(FILE), disk(SOURCE))?;
            initial.push(directory.join(FILE));
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
            attempts: 0,
            deadline: Instant::now() + Duration::from_secs(40),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        Workspace::after_text_save_frame(view, w, move |view, w, c| {
            let result = if Instant::now() > self.deadline {
                let workspace = view.read(c);
                let detail = workspace
                    .quick_open
                    .as_ref()
                    .and_then(|(view, _)| view.clone().downcast::<CellForm>().ok())
                    .map(|form| {
                        let form = form.read(c);
                        format!(
                            "单元格输入框焦点 {}，错误 {}",
                            form.input.focus_handle(c).is_focused(w),
                            form.error
                        )
                    });
                Err(io::Error::other(format!(
                    "等待表格操作超时 · {} · {detail:?} · {:?}",
                    workspace.status,
                    w.context_stack()
                )))
            } else {
                self.advance(&view, w, c)
            };
            match result {
                Ok(Some(false)) => {
                    self.step += 1;
                    self.run(view, w);
                }
                Ok(None) => self.run(view, w),
                done => {
                    let report = done.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step),
                        |_| "OK\n".into(),
                    );
                    if let Err(e) = fs::write(
                        self.directory.join(if self.reopen {
                            "cells-reopen.txt"
                        } else {
                            "cells.txt"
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

    fn advance(
        &mut self,
        view: &Entity<Workspace>,
        w: &mut Window,
        c: &mut App,
    ) -> io::Result<Option<bool>> {
        let ws = view.read(c);
        let Some(i) = ws.active else { return Ok(None) };
        let tab = &ws.tabs[i];
        let path = self.directory.join(FILE);
        let editor = tab.editor.clone();
        let value = editor.read(c).committed_value();
        let header = SOURCE.replace("名称", "服务 \\| 项目");
        let final_text = header.replacen("`A\\|B`", "**确认** 😀 \\| [附件](清单.md)", 1);
        let revised = format!("{final_text}\n复核中\n");
        let form = ws
            .quick_open
            .as_ref()
            .and_then(|(v, _)| v.clone().downcast::<CellForm>().ok());
        // A newly created form is observable before its input has a keyboard dispatch path.
        if form.is_some()
            && matches!(self.step, 1 | 6 | 9)
            && !w.context_stack().iter().any(|ctx| {
                ctx.primary()
                    .is_some_and(|p| p.key.as_ref() == "TitoraCell")
            })
        {
            return Ok(None);
        }
        let key = |k: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(k).unwrap(), c);
        };
        let require = |ok: bool, msg: &str| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(format!("{msg} · {value}")))
            }
        };
        if self.reopen {
            if self.step == 0 {
                require(
                    tab.dirty && value.as_str() == revised && fs::read(&path)? == disk(&header),
                    "未恢复表格草稿或原件变化",
                )?;
                key("secondary-s", w, c);
                return Ok(Some(false));
            }
            require(
                !tab.dirty && fs::read(&path)? == disk(&revised),
                "恢复保存后的文件字节错误",
            )?;
            return Ok(Some(true));
        }
        match self.step {
            0 => {
                if !ws.preview {
                    view.update(c, |s, c| s.toggle_preview(c));
                }
            }
            1 => {
                if let Some(form) = form {
                    let field = form.read(c).input.clone();
                    require(
                        field.read(c).committed_value().as_str() == "名称",
                        "双击定位了错误的单元格",
                    )?;
                    field.update(c, |f, c| f.set_value(LABEL, w, c));
                    key("enter", w, c);
                } else {
                    let Some(pane) = ws.markdown_pane.as_ref().map(|v| v.read(c)) else {
                        return Ok(None);
                    };
                    if pane.viewport.bounds().size.width < px(80.) {
                        return Ok(None);
                    }
                    if self.attempts >= 80 {
                        return Err(io::Error::other("双击未打开表格编辑器"));
                    }
                    if self.attempts.is_multiple_of(4) {
                        let n = self.attempts / 4;
                        let location = pane.viewport.bounds().origin
                            + point(px(6. + (n % 4) as f32 * 5.), px(3. + (n / 4) as f32 * 3.));
                        super::composition_check::native_double_click(location, w)?;
                    }
                    self.attempts += 1;
                    return Ok(None);
                }
            }
            2 => {
                if form.is_some() {
                    return Ok(None);
                }
                require(
                    value.as_str() == header && tab.dirty && fs::read(&path)? == disk(SOURCE),
                    "表头转义或修改范围错误",
                )?;
                key("secondary-z", w, c);
            }
            3 => {
                require(value.as_str() == SOURCE, "未能单步撤销表头")?;
                key("secondary-shift-z", w, c);
            }
            4 => {
                require(value.as_str() == header, "重做错误")?;
                key("secondary-s", w, c);
            }
            5 => {
                require(fs::read(&path)? == disk(&header), "表头保存丢失原始字节")?;
                let at = header.find("A\\|B").unwrap();
                editor.update(c, |f, c| f.select_source_range(at..at, w, c));
                key("secondary-alt-e", w, c);
            }
            6 | 9 => {
                let Some(form) = form else { return Ok(None) };
                let field = form.read(c).input.clone();
                require(
                    field.read(c).committed_value().as_str() == "`A\\|B`",
                    "未加载原始行内 Markdown",
                )?;
                field.update(c, |f, c| f.set_value(CONTENT, w, c));
                key(if self.step == 6 { "escape" } else { "enter" }, w, c);
            }
            7 => {
                require(
                    form.is_none() && value.as_str() == header,
                    "取消修改改变了原文",
                )?;
            }
            8 => key("secondary-alt-e", w, c),
            10 => {
                if form.is_some() {
                    return Ok(None);
                }
                require(value.as_str() == final_text, "内容错位或相邻重复行发生变化")?;
                let ready = ws.markdown_pane.as_ref().is_some_and(|v| {
                    v.read(c)
                        .display
                        .as_ref()
                        .is_some_and(|t| t.as_str() == final_text)
                });
                if !ready {
                    return Ok(None);
                }
                key("secondary-alt-e", w, c);
            }
            11 => {
                let Some(form) = form else { return Ok(None) };
                let field = form.read(c).input.clone();
                field.update(c, |f, c| f.set_value("过期备注", w, c));
                editor.update(c, |f, c| f.set_value(revised.clone(), w, c));
            }
            12 => {
                let form = form.ok_or_else(|| io::Error::other("修订时丢失单元格草稿"))?;
                form.read(c).input.focus_handle(c).focus(w);
                key("enter", w, c);
            }
            13 => {
                let form = form.ok_or_else(|| io::Error::other("尝试应用时丢失单元格草稿"))?;
                if form.read(c).error.is_empty() {
                    return Ok(None);
                }
                require(
                    value.as_str() == revised
                        && form.read(c).input.read(c).committed_value().as_str() == "过期备注",
                    "过期输入覆盖了新版本",
                )?;
                key("escape", w, c);
            }
            14 => {
                view.update(c, |s, c| {
                    s.checkpoint(i, c)?;
                    s.save_session(c);
                    Ok::<_, io::Error>(())
                })?;
                return Ok(Some(true));
            }
            _ => unreachable!(),
        }
        Ok(Some(false))
    }
}

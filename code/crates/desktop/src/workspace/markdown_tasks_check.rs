use super::*;
use gpui_component::text::ToggleMarkdownTask;
use std::time::Instant;

const FILE: &str = "客户交付清单.md";
const SOURCE: &str = "![印章][章]\n\n- [ ] 核价 😀\n  1. [X] 核验附件\n  2. [ ] 核验附件\n\n```md\n- [ ] 示例\n```\n\n[章]: <印章 样本.png>\n";
fn disk(source: &str) -> Vec<u8> {
    format!("\u{feff}{}", source.replace('\n', "\r\n")).into_bytes()
}

pub(crate) struct MarkdownTasksCheck {
    pub(crate) directory: PathBuf,
    reopen: bool,
    step: usize,
    clicks: usize,
    deadline: Instant,
}
impl MarkdownTasksCheck {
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
            if fs::read_to_string(directory.join("tasks.txt"))? != "OK\n" {
                return Err(io::Error::other("缺少任务草稿验收"));
            }
        } else {
            fs::write(directory.join(FILE), disk(SOURCE))?;
            fs::write(
                directory.join("印章 样本.png"),
                include_bytes!("../../../core/tests/fixtures/registration.png"),
            )?;
            initial.push(directory.join(FILE));
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
            clicks: 0,
            deadline: Instant::now() + Duration::from_secs(42),
        })
    }

    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        Workspace::after_text_save_frame(view, w, move |view, w, c| {
            let result = if Instant::now() > self.deadline {
                Err(io::Error::other(format!(
                    "等待任务交互超时，点击次数 {} · {}",
                    self.clicks,
                    view.read(c).status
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
                    let path = self.directory.join(if self.reopen {
                        "tasks-reopen.txt"
                    } else {
                        "tasks.txt"
                    });
                    if let Err(e) = fs::write(path, report) {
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
        let path = self.directory.join(FILE);
        let ws = view.read(c);
        let Some(i) = ws.active else { return Ok(None) };
        let t = &ws.tabs[i];
        if t.doc.path() != path {
            return Err(io::Error::other("恢复的文件路径错误"));
        }
        let editor = t.editor.clone();
        let value = editor.read(c).committed_value();
        let clicked = SOURCE.replacen("[ ]", "[x]", 1);
        let saved = clicked.replace("[X]", "[ ]");
        let draft = saved.replacen("[x]", "[ ]", 1);
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        let require = |yes: bool, why: &str| {
            if yes {
                Ok(())
            } else {
                Err(io::Error::other(format!("{why} · {value}")))
            }
        };
        if self.reopen {
            match self.step {
                0 => {
                    require(
                        t.dirty && value.as_str() == draft && fs::read(&path)? == disk(&saved),
                        "草稿与磁盘版本未分开",
                    )?;
                    view.update(c, |s, c| s.save(false, c));
                }
                _ => {
                    require(
                        fs::read(&path)? == disk(&draft) && !t.dirty,
                        "恢复后保存丢失 BOM、CRLF 或其他内容",
                    )?;
                    return Ok(Some(true));
                }
            }
            return Ok(Some(false));
        }

        match self.step {
            0 => {
                if !ws.preview {
                    view.update(c, |s, c| s.toggle_preview(c));
                }
            }
            1 => {
                if value.as_str() == clicked {
                    return Ok(Some(false));
                }
                require(value.as_str() == SOURCE, "鼠标切换了错误的任务")?;
                let Some(pane) = ws.markdown_pane.as_ref().map(|v| v.read(c)) else {
                    return Ok(None);
                };
                if pane.display.as_ref().map(|s| s.as_str()) != Some(SOURCE)
                    || pane.viewport.bounds().size.width < px(80.)
                {
                    return Ok(None);
                }
                // Search the first checkbox column below the 32 × 16 inline image.
                if self.clicks >= 160 {
                    return Err(io::Error::other(format!(
                        "未命中复选框 · {:?}",
                        pane.viewport.bounds()
                    )));
                }
                let position = pane.viewport.bounds().origin
                    + point(
                        px(4. + (self.clicks % 4) as f32 * 3.),
                        px(2. + (self.clicks / 4) as f32 * 3.),
                    );
                self.clicks += 1;
                super::composition_check::native_click(position, false, w)?;
                return Ok(None);
            }
            2 => {
                require(
                    t.dirty && fs::read(&path)? == disk(SOURCE),
                    "预览勾选没有保留原件",
                )?;
                let Some(pane) = ws.markdown_pane.as_ref().map(|v| v.read(c)) else {
                    return Ok(None);
                };
                if pane.display.as_ref().map(|s| s.as_str()) != Some(clicked.as_str()) {
                    return Ok(None);
                }
                w.dispatch_action(
                    Box::new(ToggleMarkdownTask {
                        owner: editor.entity_id().as_u64(),
                        revision: t.local_edits.wrapping_sub(1),
                        item_start: SOURCE.find("- [ ]").unwrap(),
                        checked: true,
                    }),
                    c,
                );
            }
            3 => {
                require(value.as_str() == clicked, "过期预览改变了源文")?;
                key("secondary-z", w, c);
            }
            4 => {
                require(value.as_str() == SOURCE, "一次撤销没有恢复原始字节")?;
                key("secondary-shift-z", w, c);
            }
            5 => {
                require(value.as_str() == clicked, "重做未恢复勾选")?;
                let caret = clicked.find("核验附件").unwrap();
                editor.update(c, |f, c| f.select_source_range(caret..caret, w, c));
                key("secondary-alt-x", w, c);
            }
            6 => {
                require(
                    value.as_str() == saved,
                    "嵌套任务、重复标题或大写 X 处理有误",
                )?;
                key("secondary-s", w, c);
            }
            7 => {
                require(
                    fs::read(&path)? == disk(&saved),
                    "保存未保留图像引用、BOM 和换行",
                )?;
                let caret = saved.find("核价").unwrap();
                editor.update(c, |f, c| f.select_source_range(caret..caret, w, c));
                key("secondary-alt-x", w, c);
            }
            8 => {
                require(
                    t.dirty && value.as_str() == draft,
                    "第二次任务修改没有进入草稿",
                )?;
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

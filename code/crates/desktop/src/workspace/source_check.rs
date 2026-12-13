//! Exercise alternate writers, marked text, undo, one draft and independent bookmarks.
use super::*;

const FILE: &str = "验收记录.md";
const EXTERNAL: &str = "外部版本\n";
fn initial() -> String {
    let mut s = String::from("# 项目甲📄\n");
    for n in 1..=120 {
        s.push_str(&format!("第 {n} 行 · 验收记录\n"));
    }
    s.push_str("签署栏\n");
    s
}
pub(crate) struct SourceCheck {
    pub(crate) directory: PathBuf,
    step: u8,
    reopen: bool,
}
impl SourceCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        files: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        let path = directory.join(FILE);
        if reopen {
            if fs::read_to_string(directory.join("source.txt"))? != "OK\n"
                || fs::read_to_string(&path)? != EXTERNAL
            {
                return Err(io::Error::other("恢复测试目录缺少外部修改或验收记录"));
            }
        } else {
            fs::write(&path, initial())?;
            files.extend([directory.clone(), path]);
        }
        Ok(Self {
            directory,
            step: 0,
            reopen,
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        Workspace::after_text_save_frame(view, w, move |view, w, c| {
            match self.advance(&view, w, c) {
                Ok(false) => {
                    self.step += 1;
                    self.run(view, w);
                    return;
                }
                result => {
                    let report = result.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step),
                        |_| "OK\n".into(),
                    );
                    if let Err(e) = fs::write(
                        self.directory.join(if self.reopen {
                            "source-reopen.txt"
                        } else {
                            "source.txt"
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
        let i = ws.active.ok_or_else(|| io::Error::other("没有活动文档"))?;
        let tab = &ws.tabs[i];
        let key = |key: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), c);
        };
        if self.step == 0 && !self.reopen {
            key("secondary-alt-shift-2", w, c);
            return Ok(false);
        }
        let peer = tab
            .source_peer
            .as_ref()
            .ok_or_else(|| io::Error::other("没有第二编辑视图"))?
            .editor
            .clone();
        let active = tab.editor.clone();
        let require = |ok: bool, msg: &str| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(msg.to_owned()))
            }
        };
        let same = |s: &str, c: &App| {
            require(
                active.read(c).committed_value().as_str() == s
                    && peer.read(c).committed_value().as_str() == s,
                "两栏正文不同或不符预期",
            )
        };
        let base = initial();
        let saved = base
            .replace("项目甲", "项目乙公司")
            .replace("签署栏", "签署栏已核");
        let draft = saved.replace("项目乙公司", "项目乙公司✅");
        require(
            ws.tabs.len() == 1 && ws.edit_groups.is_some_and(|g| g.peer == Some(i)),
            "出现第二个文档标签或活动栏错误",
        )?;
        if self.reopen {
            same(&draft, c)?;
            require(
                tab.dirty
                    && tab.draft.is_some()
                    && ws.store.as_ref().unwrap().entries()?.len() == 1,
                "草稿数量不符",
            )?;
            require(
                active.read(c).cursor() == 2
                    && peer.read(c).cursor() == draft.find("签署栏").unwrap(),
                "重开后的两个光标不符",
            )?;
            require(
                active.read(c).source_scroll_offset().y == px(0.)
                    && peer.read(c).source_scroll_offset().y < px(-400.),
                "重开后两栏的滚动位置不符",
            )?;
            if self.step == 0 {
                view.update(c, |s, c| s.save(false, c));
                return Ok(false);
            }
            let target = self.directory.join("恢复副本.md");
            view.update(c, |s, c| {
                require(s.tabs[i].dirty, "冲突未阻止写回")?;
                s.write_tab(i, Some(&target), &draft, c);
                require(
                    !s.tabs[i].dirty && s.tabs[i].source_peer.is_some(),
                    "双视图恢复另存失败",
                )
            })?;
            require(
                fs::read_to_string(target)? == draft
                    && fs::read_to_string(self.directory.join(FILE))? == EXTERNAL,
                "原件或副本不符",
            )?;
            return Ok(true);
        }
        match self.step {
            1 => {
                same(&base, c)?;
                let end = base.find("签署栏").unwrap();
                active.update(c, |f, c| {
                    f.restore_source_selection(end + 9, end, c);
                    f.restore_source_scroll(point(px(0.), px(-1100.)), c);
                });
            }
            2 => key("f8", w, c),
            3 => {
                active.update(c, |f, c| {
                    f.restore_source_selection(2, 2 + "项目甲".len(), c);
                    f.replace_and_mark_text_in_range(None, "houxuan", Some(7..7), w, c);
                });
            }
            4 => {
                require(
                    active.read(c).is_composing() && !peer.read(c).is_composing(),
                    "候选输入状态传播到另一栏",
                )?;
                same(&base, c)?;
                active.update(c, |f, c| f.replace_text_in_range(None, "项目乙公司", w, c));
            }
            5 => {
                let s = base.replace("项目甲", "项目乙公司");
                same(&s, c)?;
                let start = s.find("签署栏").unwrap();
                require(
                    peer.read(c).source_selection() == (start..start + "签署栏".len())
                        && peer.read(c).cursor() == start
                        && peer.read(c).source_scroll_offset().y < px(-400.),
                    "后方反向选区或滚动位置丢失",
                )?;
                key("f8", w, c);
            }
            6 => {
                let end = active.read(c).source_selection().end;
                active.update(c, |f, c| {
                    f.restore_source_selection(end, end, c);
                    f.replace_text_in_range(None, "已核", w, c);
                });
            }
            7 => {
                same(&saved, c)?;
                key("f8", w, c);
            }
            8 => key("secondary-z", w, c),
            9 => {
                same(&base.replace("项目甲", "项目乙公司"), c)?;
                key("secondary-z", w, c);
            }
            10 => {
                same(&base, c)?;
                key("secondary-shift-z", w, c);
            }
            11 => {
                same(&base.replace("项目甲", "项目乙公司"), c)?;
                key("secondary-shift-z", w, c);
            }
            12 => {
                same(&saved, c)?;
                key("secondary-s", w, c);
            }
            13 => {
                require(
                    !tab.dirty && fs::read_to_string(self.directory.join(FILE))? == saved,
                    "当前栏保存未写入两侧修改",
                )?;
                let after = 2 + "项目乙公司".len();
                active.update(c, |f, c| {
                    f.restore_source_selection(after, after, c);
                    f.replace_and_mark_text_in_range(None, "✅", None, w, c);
                    f.unmark_text(w, c);
                });
            }
            14 => {
                same(&draft, c)?;
                active.update(c, |f, c| {
                    f.restore_source_selection(2, 2, c);
                    f.restore_source_scroll(point(px(0.), px(0.)), c);
                });
                let tail = draft.find("签署栏").unwrap();
                peer.update(c, |f, c| {
                    f.restore_source_selection(tail + 9, tail, c);
                    f.restore_source_scroll(point(px(0.), px(-1100.)), c);
                });
            }
            15 => {
                require(
                    active.read(c).source_scroll_offset().y == px(0.)
                        && peer.read(c).source_scroll_offset().y < px(-400.),
                    "两栏未分别停在文档首尾",
                )?;
                view.update(c, |s, c| s.checkpoint(i, c))?;
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
}

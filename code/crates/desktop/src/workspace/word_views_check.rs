//! Exercise one contract through two independent paragraph views.
use super::*;

const FILE: &str = "采购合同.docx";
const FIXTURE: &[u8] = include_bytes!("../../../core/tests/fixtures/keep-contract.docx");

pub(crate) struct WordViewsCheck {
    pub(crate) directory: PathBuf,
    step: u8,
    reopen: bool,
    click_sent: Option<std::time::Instant>,
}
impl WordViewsCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        reopen: bool,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        if !reopen {
            fs::create_dir(&directory)?;
        }
        let directory = directory.canonicalize()?;
        let source = directory.join(FILE);
        if reopen {
            if fs::read_to_string(directory.join("word-views.txt"))? != "OK\n"
                || fs::read(&source)? != FIXTURE
            {
                return Err(io::Error::other("缺少初次验收或外部修订的测试原件"));
            }
        } else {
            fs::write(&source, FIXTURE)?;
            initial.extend([directory.clone(), source]);
        }
        Ok(Self {
            directory,
            reopen,
            step: 0,
            click_sent: None,
        })
    }
    pub(crate) fn run(mut self, view: Entity<Workspace>, w: &mut Window) {
        w.on_next_frame(move |w, c| {
            // A redraw can precede delivery of a queued native click.
            // Wait without replaying it, then check both paragraph positions.
            if self.step == 7
                && view.read(c).edit_groups.is_some_and(|g| g.right)
                && self
                    .click_sent
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
            {
                self.run(view, w);
                return;
            }
            match self.advance(&view, w, c) {
                Ok(false) => {
                    if self.step == 6 {
                        self.click_sent = Some(std::time::Instant::now());
                    }
                    self.step += 1;
                    self.run(view, w);
                    return;
                }
                result => {
                    let report = result.map_or_else(
                        |e| format!("第 {} 步 · {e}\n", self.step),
                        |_| "OK\n".into(),
                    );
                    let name = if self.reopen {
                        "word-views-reopen.txt"
                    } else {
                        "word-views.txt"
                    };
                    if let Err(e) = fs::write(self.directory.join(name), report) {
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
        let i = ws.active.ok_or_else(|| io::Error::other("缺少合同"))?;
        let tab = &ws.tabs[i];
        let require = |ok: bool, reason: &str| {
            if ok {
                Ok(())
            } else {
                Err(io::Error::other(reason.to_owned()))
            }
        };
        require(
            ws.tabs.len() == 1 && tab.doc.path() == self.directory.join(FILE),
            "合同标签或路径有误",
        )?;
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return Err(io::Error::other("文件应为 DOCX"));
        };
        let field = tab.editor.clone();
        let enter = |text: &str, w: &mut Window, c: &mut App| {
            field.update(c, |f, c| f.set_value(text.to_owned(), w, c))
        };
        let key = |name: &str, w: &mut Window, c: &mut App| {
            w.dispatch_keystroke(Keystroke::parse(name).unwrap(), c);
        };
        let positions = |right: bool, left: usize, other: usize| {
            let p = tab
                .source_peer
                .as_ref()
                .ok_or_else(|| io::Error::other("缺少合同副视图"))?;
            let pair = if right {
                (p.paragraph, tab.paragraph)
            } else {
                (tab.paragraph, p.paragraph)
            };
            require(
                ws.edit_groups
                    .is_some_and(|g| g.peer == Some(i) && g.right == right)
                    && pair == (Some(left), Some(other)),
                "活动栏或合同段落有误",
            )
        };
        if self.reopen {
            positions(true, 1, 11)?;
            require(
                tab.dirty && ws.store.as_ref().unwrap().entries()?.len() == 1,
                "恢复的草稿数量错误",
            )?;
            require(
                doc.text(1) == Some("交付数量 42 台") && doc.text(11) == Some("确认签章✅"),
                "缺少退出前的编辑",
            )?;
            let peer = tab.source_peer.as_ref().unwrap();
            require(
                field.read(c).source_selection() == (0..6)
                    && peer.editor.read(c).source_selection() == (0..6),
                "两侧文字选区未恢复",
            )?;
            require(
                tab.word_scroll.as_ref().unwrap().offset().y == px(-150.)
                    && peer.word_scroll.as_ref().unwrap().offset().y == px(-50.),
                "两侧页面滚动位置未恢复",
            )?;
            let target = self.directory.join("恢复合同.docx");
            view.update(c, |s, c| {
                s.save(false, c);
                require(s.tabs[i].dirty, "外部修改未阻止覆盖")?;
                s.write_tab(i, Some(&target), "", c);
                require(
                    !s.tabs[i].dirty && s.tabs[i].doc.path() == target,
                    "另存恢复合同失败",
                )
            })?;
            require(
                fs::read(self.directory.join(FILE))? == FIXTURE,
                "外部合同被覆盖",
            )?;
            return Ok(true);
        }
        match self.step {
            0 => view.update(c, |s, c| s.edit_paragraph(i, 1, w, c)),
            1 => key("secondary-alt-shift-2", w, c),
            2 => {
                positions(false, 1, 1)?;
                enter("交付数量 42 台", w, c);
            }
            3 => {
                require(
                    tab.source_peer
                        .as_ref()
                        .unwrap()
                        .editor
                        .read(c)
                        .value()
                        .as_str()
                        == "交付数量 42 台",
                    "同段另一栏没有更新",
                )?;
                key("f8", w, c);
            }
            4 => {
                positions(true, 1, 1)?;
                view.update(c, |s, c| {
                    s.edit_paragraph(i, 11, w, c);
                    s.tabs[i].scroll_to_word_paragraph(11);
                });
            }
            5 => enter("确认签章", w, c),
            6 => {
                let left = tab
                    .source_peer
                    .as_ref()
                    .unwrap()
                    .word_scroll
                    .as_ref()
                    .unwrap()
                    .bounds();
                super::composition_check::native_click(
                    point(left.center().x, left.top() - px(15.)),
                    false,
                    w,
                )?;
            }
            7 => {
                positions(false, 1, 11)?;
                key("secondary-z", w, c);
            }
            8 => {
                positions(false, 1, 11)?;
                require(
                    doc.text(11) == Some("页末签章") && doc.text(1) == Some("交付数量 42 台"),
                    &format!(
                        "跨栏撤销后 {:?} / {:?}，状态 {}，正文焦点 {}",
                        doc.text(1),
                        doc.text(11),
                        ws.status,
                        field.focus_handle(c).is_focused(w)
                    ),
                )?;
                key("secondary-shift-z", w, c);
            }
            9 => {
                require(doc.text(11) == Some("确认签章"), "跨栏重做未还原修改")?;
                view.update(c, |s, c| {
                    s.change_clause(word_alignment::ClauseChange::Insert, w, c)
                });
            }
            10 => {
                positions(false, 2, 12)?;
                require(doc.text(12) == Some("确认签章"), "插入条款后签章栏指向错误")?;
                key("secondary-z", w, c);
            }
            11 => {
                positions(false, 1, 11)?;
                require(doc.text(11) == Some("确认签章"), "撤销插入条款影响签章")?;
                key("secondary-s", w, c);
            }
            12 => {
                require(!tab.dirty && tab.draft.is_none(), "保存后仍有草稿")?;
                field.update(c, |f, c| f.restore_source_selection(0, 6, c));
                key("f8", w, c);
            }
            13 => {
                positions(true, 1, 11)?;
                enter("确认签章✅", w, c);
            }
            14 => {
                view.update(c, |ws, _| {
                    let tab = &mut ws.tabs[i];
                    tab.word_scroll
                        .as_mut()
                        .unwrap()
                        .restore(None, point(px(0.), px(-150.)));
                    tab.source_peer
                        .as_mut()
                        .unwrap()
                        .word_scroll
                        .as_mut()
                        .unwrap()
                        .restore(None, point(px(0.), px(-50.)));
                });
                field.update(c, |f, c| f.restore_source_selection(6, 0, c));
            }
            15 => {
                view.update(c, |s, c| s.checkpoint(i, c))?;
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
}

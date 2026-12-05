use super::*;
use titora_core::{WordFindIndex, WordMatch, WordMatches, WordReplacement};

pub(super) struct Find {
    pub(super) visible: bool,
    pub(super) query: Entity<InputState>,
    pub(super) replacement: Entity<InputState>,
    _query_change: Subscription,
    index: Option<Arc<WordFindIndex>>,
    hits: Option<WordMatches>,
    hit: Option<WordMatch>,
    selected: usize,
    task: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    undo: Vec<WordReplacement>,
    redo: Vec<WordReplacement>,
}

impl Find {
    pub(super) fn progress(&self) -> (usize, usize) {
        (
            self.selected,
            self.hits.as_ref().map_or(0, WordMatches::len),
        )
    }
    pub(super) fn current(&self) -> Option<&WordMatch> {
        self.hit.as_ref()
    }

    pub(super) fn hide(&mut self) {
        self.visible = false;
        self.cancel.store(true, Ordering::Relaxed);
        self.task = None;
        self.index = None;
        self.hits = None;
        self.hit = None;
    }
}

impl Workspace {
    pub(super) fn open_word_find(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        if !matches!(tab.doc, WorkspaceFile::Word(_))
            || tab.editor.read(c).is_composing()
            || self.show_settings
            || self.quick_open.is_some()
            || self.link_panel.is_some()
        {
            return;
        }
        if let Some(find) = tab.word_find.as_ref().filter(|f| f.visible) {
            find.query.focus_handle(c).focus(w);
            return;
        }
        if let Err(e) = tab.sync_editor(c) {
            self.status = e.to_string();
            c.notify();
            return;
        }
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return;
        };
        let find = tab.word_find.get_or_insert_with(|| {
            let query = c.new(|c| {
                InputState::new(w, c).placeholder_label(|| crate::tr("查找文字（区分大小写）"))
            });
            let replacement =
                c.new(|c| InputState::new(w, c).placeholder_label(|| crate::tr("替换为")));
            let changes = c.subscribe(&query, |s, field, e: &InputEvent, c| {
                if matches!(e, InputEvent::Change)
                    && let Some(i) = s.tabs.iter().position(|t| {
                        t.word_find
                            .as_ref()
                            .is_some_and(|f| f.visible && f.query == field)
                    })
                {
                    s.refresh_word_find(i, None, c);
                }
            });
            Find {
                visible: false,
                query,
                replacement,
                _query_change: changes,
                index: None,
                hits: None,
                hit: None,
                selected: 0,
                task: None,
                cancel: Arc::default(),
                undo: vec![],
                redo: vec![],
            }
        });
        find.index = Some(Arc::new(doc.find_index()));
        find.visible = true;
        let at = tab
            .paragraph
            .map(|p| (p, tab.editor.read(c).source_selection().start));
        tab.paragraph = None;
        self.narrow_preview = false;
        self.narrow_tree = false;
        find.query.focus_handle(c).focus(w);
        self.refresh_word_find(i, at, c);
    }

    fn refresh_word_find(&mut self, i: usize, at: Option<(usize, usize)>, c: &mut Context<Self>) {
        let Some(find) = self.tabs[i].word_find.as_mut() else {
            return;
        };
        find.cancel.store(true, Ordering::Relaxed);
        find.task = None;
        find.hits = None;
        find.hit = None;
        find.selected = 0;
        c.notify();
        let needle = find.query.read(c).committed_value();
        let Some(index) = find.index.clone().filter(|_| !needle.is_empty()) else {
            return;
        };
        let token = Arc::new(AtomicBool::new(false));
        find.cancel = token.clone();
        let field = find.query.clone();
        let pool = c.background_executor().clone();
        find.task = Some(c.spawn(async move |view, c| {
            pool.timer(Duration::from_millis(70)).await;
            let matches = pool
                .spawn(
                    async move { index.matches(needle.as_ref(), || token.load(Ordering::Relaxed)) },
                )
                .await;
            let _ = view.update(c, |s, c| {
                let Some(i) = s.tabs.iter().position(|t| {
                    t.word_find
                        .as_ref()
                        .is_some_and(|f| f.visible && f.query == field)
                }) else {
                    return;
                };
                let find = s.tabs[i].word_find.as_mut().unwrap();
                find.task = None;
                if let Ok(hits) = matches {
                    find.selected = at
                        .and_then(|(p, offset)| hits.at_or_after(p, offset))
                        .unwrap_or(0);
                    find.hit = hits.get(find.selected);
                    find.hits = Some(hits);
                    s.scroll_word_find(i);
                }
                c.notify();
            });
        }));
    }

    fn scroll_word_find(&self, i: usize) {
        let tab = &self.tabs[i];
        let Some(find) = &tab.word_find else { return };
        let Some(hit) = find.current() else { return };
        tab.scroll_to_word_paragraph(hit.paragraph);
    }

    fn word_step(&mut self, back: bool, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let Some(f) = &mut self.tabs[i].word_find else {
            return;
        };
        let Some(hits) = &f.hits else { return };
        if hits.is_empty() || f.query.read(c).is_composing() {
            return;
        }
        f.selected = (f.selected + if back { hits.len() - 1 } else { 1 }) % hits.len();
        f.hit = hits.get(f.selected);
        self.scroll_word_find(i);
        c.notify();
    }

    fn word_replace(&mut self, all: bool, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        let Some(f) = tab
            .word_find
            .as_mut()
            .filter(|f| f.visible && f.hit.is_some())
        else {
            return;
        };
        let WorkspaceFile::Word(doc) = &mut tab.doc else {
            return;
        };
        if f.query.read(c).is_composing() || f.replacement.read(c).is_composing() {
            return;
        }
        let query = f.query.read(c).committed_value();
        if f.hits.as_ref().is_none_or(|h| h.query() != query.as_str()) {
            return;
        }
        let replacement = f.replacement.read(c).committed_value();
        let current = f.hit.as_ref().unwrap();
        let at = (!all).then_some((current.paragraph, current.range.start + replacement.len()));
        let operation = if all {
            doc.replace_all_matches(f.hits.as_ref().unwrap(), &replacement)
        } else {
            doc.replace_matches(std::slice::from_ref(current), &query, &replacement)
        };
        match operation {
            Ok(op) => {
                self.status = ui_format!(
                    "已替换 {} 处，跳过 {} 处只读内容",
                    "Replaced {} matches. Skipped {} read-only matches.",
                    op.count,
                    op.skipped
                );
                if op.count > 0 {
                    f.undo.push(op);
                    f.redo.clear();
                    self.finish_word_replacement(i, at, c);
                }
            }
            Err(e) => self.status = e.to_string(),
        }
        c.notify();
    }

    fn word_history(&mut self, redo: bool, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        let Some(f) = &mut tab.word_find else { return };
        let WorkspaceFile::Word(doc) = &mut tab.doc else {
            return;
        };
        let (from, to) = if redo {
            (&mut f.redo, &mut f.undo)
        } else {
            (&mut f.undo, &mut f.redo)
        };
        let Some(op) = from.last() else {
            return;
        };
        match doc.replay_replacement(op, redo) {
            Ok(()) => {
                to.push(from.pop().unwrap());
                if from.is_empty() {
                    f.replacement.focus_handle(c).focus(w);
                }
                self.status = if redo {
                    crate::tr("已重做替换")
                } else {
                    crate::tr("已撤销替换")
                }
                .into();
                self.finish_word_replacement(i, None, c);
            }
            Err(e) => self.status = e.to_string(),
        }
        c.notify();
    }

    fn finish_word_replacement(
        &mut self,
        i: usize,
        at: Option<(usize, usize)>,
        c: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[i];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return;
        };
        tab.word_find.as_mut().unwrap().index = Some(Arc::new(doc.find_index()));
        tab.temporary = false;
        tab.dirty = true;
        tab.local_edits += 1;
        if let Err(e) = self.checkpoint(i, c) {
            self.status = ui_format!(
                "正文已更新，草稿写入失败：{e}",
                "Document updated, but draft could not be saved: {e}"
            );
        }
        self.refresh_word_find(i, at, c);
    }

    pub(super) fn close_word_find(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let Some(f) = &mut self.tabs[i].word_find else {
            return;
        };
        if f.query.read(c).is_composing() || f.replacement.read(c).is_composing() {
            return;
        }
        let target = f.current().filter(|h| h.editable).cloned();
        f.hide();
        if let Some(hit) = target {
            self.edit_paragraph(i, hit.paragraph, w, c);
            if self.tabs[i].paragraph == Some(hit.paragraph) {
                self.tabs[i]
                    .editor
                    .update(c, |e, c| e.select_source_range(hit.range, w, c));
            }
        } else {
            self.focus_document(w, c);
        }
        c.notify();
    }

    pub(super) fn word_find_panel(&self, f: &Find, c: &Context<Self>) -> Div {
        let size = px(crate::settings::control_size(c));
        let (_, total) = f.progress();
        let current = if f.task.is_some() {
            crate::tr("查找中…").into()
        } else if f.query.read(c).committed_value().is_empty() {
            "".into()
        } else if total == 0 {
            crate::tr("无匹配").into()
        } else {
            let suffix = if f.current().is_some_and(|h| !h.editable) {
                crate::tr(" · 只读")
            } else {
                ""
            };
            format!("{} / {total}{suffix}", f.selected + 1)
        };
        let button = |id, label, action: fn(&mut Self, &mut Context<Self>)| {
            self.keyboard_button(id, label, c, move |s, _, c| action(s, c))
                .key_context("TitoraWordFindButton")
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(c.theme().border)
            .key_context("TitoraWordFind")
            .tab_group()
            .on_action(c.listener(|_, _: &crate::NextFindField, w, _| w.focus_next()))
            .on_action(c.listener(|_, _: &crate::PrevFindField, w, _| w.focus_prev()))
            .on_action(
                c.listener(|s, _: &crate::ReplaceAllWordMatches, _, c| s.word_replace(true, c)),
            )
            .on_action(c.listener(|s, _: &crate::NextWordMatch, _, c| s.word_step(false, c)))
            .on_action(c.listener(|s, _: &crate::PreviousWordMatch, _, c| s.word_step(true, c)))
            .on_action(c.listener(|s, _: &crate::ReplaceWordMatch, _, c| s.word_replace(false, c)))
            .on_action(c.listener(|s, _: &crate::CloseWordFind, w, c| s.close_word_find(w, c)))
            .child(
                div()
                    .key_context("TitoraWordQuery")
                    .w(px(190.))
                    .child(Input::new(&f.query).text_size(size)),
            )
            .child(current)
            .child(button("word-find-prev", crate::tr("上一处"), |s, c| {
                s.word_step(true, c)
            }))
            .child(button("word-find-next", crate::tr("下一处"), |s, c| {
                s.word_step(false, c)
            }))
            .child(
                div()
                    .key_context("TitoraWordReplace")
                    .w(px(145.))
                    .child(Input::new(&f.replacement).text_size(size)),
            )
            .child(button("word-replace-one", crate::tr("替换"), |s, c| {
                s.word_replace(false, c)
            }))
            .child(button(
                "word-replace-all",
                crate::tr("全部替换"),
                |s, c| s.word_replace(true, c),
            ));
        if !f.undo.is_empty() {
            row = row.child(
                self.keyboard_button("word-find-undo", crate::tr("撤销替换"), c, |s, w, c| {
                    s.word_history(false, w, c)
                })
                .key_context("TitoraWordFindButton"),
            );
        }
        if !f.redo.is_empty() {
            row = row.child(
                self.keyboard_button("word-find-redo", crate::tr("重做替换"), c, |s, w, c| {
                    s.word_history(true, w, c)
                })
                .key_context("TitoraWordFindButton"),
            );
        }
        row.child(self.keyboard_button(
            "word-find-close",
            crate::tr("关闭查找"),
            c,
            |s, w, c| s.close_word_find(w, c),
        ))
    }
}

impl Tab {
    pub(super) fn word_row_index(&self, paragraph: usize) -> Option<usize> {
        let WorkspaceFile::Word(doc) = &self.doc else {
            return None;
        };
        // Each table row is one child of the scroll view, even with several cell paragraphs.
        let mut row = 0;
        let mut previous = None;
        for p in doc.paragraphs().get(..=paragraph)? {
            let cell = p.cell.map(|a| (a.table, a.row));
            if cell.is_none() || cell != previous {
                row += 1;
            }
            previous = cell;
        }
        Some(row)
    }
    pub(super) fn scroll_to_word_paragraph(&self, paragraph: usize) {
        if let Some(scroll) = &self.word_scroll
            && let Some(row) = self.word_row_index(paragraph)
        {
            scroll.reveal(row);
        }
    }
}

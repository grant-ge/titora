//! Workspace snapshot, draft checkpoints and the exit barrier.
use super::*;
impl Workspace {
    pub(super) fn save_session(&mut self, cx: &App) {
        self.persist_session(cx);
    }

    // Navigation can be coalesced. A delayed writer only prepares a private
    // file. The UI publishes it if no newer navigation or exit superseded it.
    pub(super) fn schedule_session(&mut self, cx: &mut Context<Self>) {
        if self.restoring.is_some() || self.startup_pending {
            return;
        }
        self.session_epoch = self.session_epoch.wrapping_add(1);
        let epoch = self.session_epoch;
        let dir = self.data.clone();
        let executor = cx.background_executor().clone();
        self.session_task = Some(cx.spawn(async move |view, c| {
            executor.timer(Duration::from_millis(180)).await;
            let Ok(Some(session)) = view.update(c, |s, c| {
                if epoch != s.session_epoch {
                    return None;
                }
                s.snapshot(c)
            }) else {
                return;
            };
            let prepared = resources::prepare_write(&executor, move || session.prepare(&dir)).await;
            let _ = view.update(c, |s, c| {
                if epoch != s.session_epoch {
                    return;
                }
                if let Err(e) = prepared.and_then(|p| p.publish()) {
                    s.status =
                        ui_format!("工作区记录保存失败：{e}", "Could not save workspace: {e}");
                    c.notify();
                }
            });
        }));
    }
    pub(super) fn persist_session(&mut self, cx: &App) -> bool {
        self.session_task = None;
        self.session_epoch = self.session_epoch.wrapping_add(1);
        let Some(session) = self.snapshot(cx) else {
            return true;
        };
        if let Err(err) = session.save(&self.data) {
            self.status = ui_format!(
                "工作区记录保存失败：{err}",
                "Could not save workspace: {err}"
            );
            return false;
        }
        true
    }

    fn snapshot(&mut self, cx: &App) -> Option<Session> {
        if self.restoring.is_some() {
            return None;
        }
        if self.startup_pending {
            if self.tree().is_none() && self.tabs.is_empty() {
                return None;
            }
            self.startup_pending = false;
            self._instance.keep_recovery_prompt = false;
            self.review_unopened_drafts = true;
            self.quick_open = None;
        }
        let session = Session {
            review_unopened_drafts: self.review_unopened_drafts,
            folders: self.folders.iter().map(folders::Folder::saved).collect(),
            root: self.tree().map(|tree| tree.root.clone()),
            expanded: self.tree().map(Tree::expanded_paths).unwrap_or_default(),
            plugin_bindings: self
                .tabs
                .iter()
                .filter_map(|t| {
                    let WorkspaceFile::Text(d) = &t.doc else {
                        return None;
                    };
                    Some((d.path().to_owned(), d.plugin_view.as_ref()?.binding.clone()))
                })
                .collect(),
            format_views: self
                .tabs
                .iter()
                .filter(|t| {
                    t.format_views != [titora_core::formats::ViewPosition::default(); 2]
                        && (t.deferred.is_some()
                            || matches!(&t.doc, WorkspaceFile::Text(d) if d.projection().is_some()))
                })
                .map(|t| (t.doc.path().to_owned(), t.format_views))
                .collect(),
            tabs: self
                .tabs
                .iter()
                .map(|tab| SavedTab {
                    path: tab.doc.path().into(),
                    draft: tab.draft.clone(),
                    text_position: tab.text_bookmark(cx),
                    grid: tab
                        .deferred
                        .as_ref()
                        .and_then(|d| d.grid.clone())
                        .or_else(|| tab.grid.as_ref().and_then(|g| g.bookmark(&tab.doc))),
                })
                .collect(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            pdf_pages: self
                .tabs
                .iter()
                .filter_map(|t| {
                    Some((
                        t.doc.path().into(),
                        t.deferred
                            .as_ref()
                            .and_then(|d| d.page)
                            .or_else(|| t.pdf.as_ref().map(|p| p.page))?,
                    ))
                })
                .collect(),
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            pdf_pages: Default::default(),
            active: self.active,
            preview: self.preview,
            show_outline: self.show_outline,
            pinned: self.pinned,
            editing_peer: self.edit_groups.and_then(|g| g.peer),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            pdf_views: self.active.and_then(|i| self.tabs[i].pdf_views(cx)),
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            pdf_views: None,
            word_scroll_rows: self.active.and_then(|i| {
                let tab = &self.tabs[i];
                Some([
                    tab.word_scroll.as_ref()?.bookmark()?,
                    tab.source_peer.as_ref()?.word_scroll.as_ref()?.bookmark()?,
                ])
            }),
            source_scroll: self.active.and_then(|i| {
                let t = &self.tabs[i];
                let p = t.source_peer.as_ref()?;
                Some(
                    [
                        (&t.editor, &t.grid, &t.word_scroll),
                        (&p.editor, &p.grid, &p.word_scroll),
                    ]
                    .map(|(e, g, word)| {
                        let pos = g.as_ref().map_or_else(
                            || {
                                word.as_ref().map_or_else(
                                    || e.read(cx).source_scroll_offset(),
                                    |s| s.offset(),
                                )
                            },
                            |g| g.scroll_handle().offset(),
                        );
                        [pos.x.into(), pos.y.into()]
                    }),
                )
            }),
            peer_grid: self.active.and_then(|i| {
                let t = &self.tabs[i];
                t.source_peer.as_ref()?.grid.as_ref()?.bookmark(&t.doc)
            }),
            peer_selection: self
                .active
                .and_then(|i| self.tabs[i].source_peer.as_ref())
                .filter(|p| p.grid.is_none())
                .and_then(|p| Tab::source_bookmark(p.editor.read(cx), p.paragraph)),
            active_on_right: self.edit_groups.is_some_and(|g| g.right),
            temporary: self.tabs.iter().position(|tab| tab.temporary),
        };
        Some(session)
    }

    pub(super) fn checkpoint(&mut self, index: usize, cx: &App) -> io::Result<()> {
        self.checkpoint_only(index, cx)?;
        self.save_session(cx);
        Ok(())
    }

    fn checkpoint_only(&mut self, index: usize, cx: &App) -> io::Result<()> {
        let tab = &mut self.tabs[index];
        tab.check_formula_entry(cx)?;
        if tab.dirty && tab.deferred.is_none() {
            let store = self
                .store
                .as_ref()
                .ok_or_else(|| io::Error::other(crate::tr("无法访问恢复目录")))?;
            let text = tab.editor.read(cx).committed_value();
            tab.sync_editor(cx)?;
            tab.draft = Some(match &tab.doc {
                WorkspaceFile::Markdown(doc) | WorkspaceFile::Text(doc) => {
                    store.checkpoint(tab.draft.as_deref(), doc, text.as_ref())?
                }
                WorkspaceFile::Excel(book) => {
                    store.checkpoint_workbook(tab.draft.as_deref(), book)?
                }
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                WorkspaceFile::Pdf(doc) => store.checkpoint_pdf(tab.draft.as_deref(), doc)?,
                WorkspaceFile::Word(doc) => store.checkpoint_word(tab.draft.as_deref(), doc)?,
            });
            self.local_data.refresh();
        }
        Ok(())
    }

    // Stage one text snapshot at a time to bound memory. Recheck every tab
    // before publishing a stage or quitting: edits can arrive during disk I/O.
    fn exit_revisions(&self) -> impl Iterator<Item = (DocumentId, u64, bool)> + '_ {
        self.tabs
            .iter()
            .map(|t| (t.document_id(), t.local_edits, t.dirty))
    }
    fn continue_exit(
        &mut self,
        from: usize,
        versions: Vec<(DocumentId, u64, bool)>,
        cx: &mut Context<Self>,
    ) {
        for i in from..self.tabs.len() {
            let t = &mut self.tabs[i];
            if !t.dirty {
                continue;
            }
            if t.deferred.is_some() {
                if t.draft.as_ref().is_none_or(|p| !p.is_file()) {
                    self.exit_failed(io::Error::other(crate::tr("无法访问恢复目录")), cx);
                    return;
                }
                continue;
            }
            if let WorkspaceFile::Markdown(doc) | WorkspaceFile::Text(doc) = &t.doc {
                let Some(store) = self.store.clone() else {
                    self.exit_failed(io::Error::other(crate::tr("无法访问恢复目录")), cx);
                    return;
                };
                let doc = doc.clone();
                let text = t.editor.read(cx).committed_value();
                let work = resources::prepare_write(cx.background_executor(), move || {
                    store.prepare_text(&doc, &text)
                });
                cx.spawn(async move |view, cx| {
                    let result = work.await;
                    let _ = view.update(cx, |s, c| {
                        if !s.exit_revisions().eq(versions.iter().copied()) {
                            s.closing = false;
                            s.status = ui_format!(
                                "文档已有新修改，请重新确认关闭",
                                "Document changed. Confirm closing again."
                            );
                            c.notify();
                            return;
                        }
                        match result.and_then(|p| p.commit(s.tabs[i].draft.as_deref())) {
                            Ok(path) => {
                                s.tabs[i].draft = Some(path);
                                s.local_data.refresh();
                                s.continue_exit(i + 1, versions, c);
                            }
                            Err(e) => s.exit_failed(e, c),
                        }
                    });
                })
                .detach();
                return;
            }
            if let Err(err) = self.checkpoint_only(i, cx) {
                self.exit_failed(err, cx);
                return;
            }
        }
        self.closing = false;
        if self.persist_session(cx) {
            cx.quit();
        } else {
            cx.notify();
        }
    }

    fn exit_failed(&mut self, error: io::Error, cx: &mut Context<Self>) {
        self.closing = false;
        self.status = ui_format!("无法保留草稿：{error}", "Could not keep drafts: {error}");
        cx.notify();
    }

    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if let Err(err) = self.tabs.iter().try_for_each(|t| t.check_formula_entry(cx)) {
            self.status = err.to_string();
            cx.notify();
            return false;
        }
        if !self.tabs.iter().any(|tab| tab.dirty) {
            let persisted = self.persist_session(cx);
            if !persisted {
                cx.notify();
            }
            return persisted;
        }
        if self.closing {
            return false;
        }
        self.closing = true;
        let response = self
            .message_dialog
            .clone()
            .set_title(crate::tr("关闭 titora"))
            .set_description(crate::tr(
                "有未保存的文档。保留草稿后，下次打开 titora 可继续编辑。",
            ))
            .set_buttons(MessageButtons::OkCancelCustom(
                crate::tr("保留草稿并关闭").into(),
                crate::tr("继续编辑").into(),
            ))
            .show();
        dialogs::run(cx, response, |s, choice, cx| {
            s.closing = false;
            if choice != MessageDialogResult::Ok
                && choice != MessageDialogResult::Custom(crate::tr("保留草稿并关闭").into())
            {
                return;
            }
            let revisions = s.exit_revisions().collect();
            s.closing = true;
            s.continue_exit(0, revisions, cx);
        });
        false
    }
}

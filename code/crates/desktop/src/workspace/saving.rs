//! Save requests, revision validation and post-commit effects.
use super::*;
impl Workspace {
    /// Advance native checks only after the real save callback publishes or fails.
    #[cfg(feature = "native-checks")]
    pub(super) fn after_text_save_frame(
        view: Entity<Self>,
        window: &mut Window,
        ready: impl FnOnce(Entity<Self>, &mut Window, &mut App) + 'static,
    ) {
        window.on_next_frame(move |w, c| {
            if view.read(c).tabs.iter().any(|tab| tab.text_save.is_some()) {
                Self::after_text_save_frame(view, w, ready);
            } else {
                ready(view, w, c);
            }
        });
        window.refresh();
    }

    pub(super) fn stage_text_draft(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let tab = &self.tabs[index];
        let (WorkspaceFile::Markdown(doc) | WorkspaceFile::Text(doc)) = &tab.doc else {
            return false;
        };
        let Some(store) = self.store.clone() else {
            return false;
        };
        if !tab.dirty {
            return true;
        }
        let doc = doc.clone();
        let text = tab.editor.read(cx).committed_value();
        let owner = tab.document_id();
        let revision = tab.local_edits;
        let write = resources::prepare_write(cx.background_executor(), move || {
            store.prepare_text(&doc, &text)
        });
        self.tabs[index].pending = Some(cx.spawn(async move |view, cx| {
            let result = write.await;
            let _ = view.update(cx, |s, cx| {
                let Some(t) = s
                    .tabs
                    .iter_mut()
                    .find(|t| t.document_id() == owner && t.dirty && t.local_edits == revision)
                else {
                    return;
                };
                match result.and_then(|draft| draft.commit(t.draft.as_deref())) {
                    Ok(path) => {
                        let first = t.draft.is_none();
                        t.draft = Some(path);
                        s.local_data.refresh();
                        if first {
                            s.save_session(cx);
                        } else {
                            s.schedule_session(cx);
                        }
                    }
                    Err(e) => {
                        s.status = ui_format!("草稿写入失败：{e}", "Could not save draft: {e}")
                    }
                }
                cx.notify();
            });
        }));
        true
    }

    pub(super) fn save(&mut self, copy: bool, cx: &mut Context<Self>) {
        let Some(index) = self.active else { return };
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if self.tabs[index].pdf_copy.is_some() {
            self.status = crate::tr("PDF 正在另存，请稍候").into();
            cx.notify();
            return;
        }
        let tab = &mut self.tabs[index];
        if tab.read_only_source() {
            return;
        }
        let text = tab.editor.read(cx).committed_value();
        if let Err(err) = tab.sync_editor(cx) {
            self.status = ui_format!("保存失败：{err}", "Save failed: {err}");
            cx.notify();
            return;
        }
        if copy {
            let version = tab.document_id();
            let dialog = match &tab.doc {
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                WorkspaceFile::Pdf(_) => FileDialog::new().add_filter("PDF", &["pdf"]),
                WorkspaceFile::Excel(_) => FileDialog::new().add_filter("Excel", &["xlsx"]),
                WorkspaceFile::Word(_) => FileDialog::new().add_filter("Word", &["docx"]),
                WorkspaceFile::Text(_) => {
                    FileDialog::new().add_filter(crate::tr("UTF-8 文本"), &["txt"])
                }
                WorkspaceFile::Markdown(_) => FileDialog::new().add_filter("Markdown", &["md"]),
            };
            dialogs::run(
                cx,
                dialog.set_file_name(name(tab.doc.path())).save_file(),
                move |s, target, cx| {
                    let Some(target) = target else { return };
                    let Some(index) = s.tabs.iter().position(|t| t.document_id() == version) else {
                        return;
                    };
                    let text = s.tabs[index].editor.read(cx).committed_value();
                    if let Err(err) = s.tabs[index].sync_editor(cx) {
                        s.status = ui_format!("保存失败：{err}", "Save failed: {err}");
                        cx.notify();
                        return;
                    }
                    let tab = &mut s.tabs[index];
                    if let WorkspaceFile::Text(doc) | WorkspaceFile::Markdown(doc) = &tab.doc {
                        let source = doc.clone();
                        let revision = tab.local_edits;
                        let target = target.path().to_owned();
                        let write = resources::prepare_write(cx.background_executor(), move || {
                            source.prepare_copy(&target, &text)
                        });
                        tab.text_save = Some(cx.spawn(async move |view, cx| {
                            let result = write.await;
                            let _ = view.update(cx, |s, cx| {
                                let Some(i) =
                                    s.tabs.iter().position(|t| t.document_id() == version)
                                else {
                                    return;
                                };
                                s.tabs[i].text_save = None;
                                if s.tabs[i].local_edits != revision {
                                    s.status = ui_format!(
                                        "另存期间正文已变化，请重新另存",
                                        "Document changed. Save a new copy again."
                                    );
                                } else {
                                    match result.and_then(|copy| copy.publish()) {
                                        Ok(doc) => {
                                            if let WorkspaceFile::Text(d)
                                            | WorkspaceFile::Markdown(d) = &mut s.tabs[i].doc
                                            {
                                                *d = doc;
                                            }
                                            s.did_save(i, true, cx);
                                            s.save_session(cx);
                                        }
                                        Err(err) => {
                                            s.status =
                                                ui_format!("保存失败：{err}", "Save failed: {err}")
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        }));
                    } else {
                        s.write_tab(index, Some(target.path()), text.as_ref(), cx);
                    }
                },
            );
        } else if let WorkspaceFile::Text(doc) | WorkspaceFile::Markdown(doc) = &tab.doc {
            let doc = doc.clone();
            let owner = tab.document_id();
            let revision = tab.local_edits;
            let write =
                resources::prepare_write(cx.background_executor(), move || doc.prepare_save(&text));
            tab.text_save = Some(cx.spawn(async move |view, cx| {
                let prepared = write.await;
                let _ = view.update(cx, |s, cx| {
                    let Some(i) = s.tabs.iter().position(|t| t.document_id() == owner) else {
                        return;
                    };
                    let t = &mut s.tabs[i];
                    t.text_save = None;
                    let (WorkspaceFile::Text(doc) | WorkspaceFile::Markdown(doc)) = &mut t.doc
                    else {
                        return;
                    };
                    let slot = if t.local_edits == revision {
                        t.draft.as_deref()
                    } else {
                        None
                    };
                    match prepared.and_then(|save| save.commit_recoverable(doc, slot)) {
                        Ok(()) if t.local_edits == revision => s.did_save(i, false, cx),
                        Ok(()) => {
                            t.advance_document();
                            s.stage_text_draft(i, cx);
                        }
                        Err(e) => s.status = ui_format!("保存失败：{e}", "Save failed: {e}"),
                    }
                    s.save_session(cx);
                    cx.notify();
                });
            }));
        } else {
            self.write_tab(index, None, text.as_ref(), cx);
        }
    }

    pub(super) fn write_tab(
        &mut self,
        index: usize,
        target: Option<&Path>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let (Some(path), WorkspaceFile::Pdf(_)) = (target, &self.tabs[index].doc) {
            self.start_pdf_copy(index, path.to_owned(), cx).detach();
            return;
        }
        let tab = &mut self.tabs[index];
        // A close dialog can save an inactive draft before its editor was loaded.
        if tab.deferred.is_some() {
            let Some(slot) = tab.draft.as_ref() else {
                return;
            };
            let result = DraftStore::read_linked(slot, tab.doc.path())
                .and_then(|(mut doc, body)| doc.save(&body));
            match result {
                Ok(()) => self.did_save(index, false, cx),
                Err(err) => self.status = ui_format!("保存失败：{err}", "Save failed: {err}"),
            }
            return;
        }
        let result = match target {
            Some(path) => tab.doc.save_as(path, text),
            None => match &mut tab.doc {
                WorkspaceFile::Markdown(doc) | WorkspaceFile::Text(doc) => doc
                    .prepare_save(text)
                    .and_then(|p| p.commit_recoverable(doc, tab.draft.as_deref())),
                _ => tab.doc.save(text),
            },
        };
        match result {
            Ok(()) => self.did_save(index, target.is_some(), cx),
            Err(err) => self.status = ui_format!("保存失败：{err}", "Save failed: {err}"),
        }
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn did_save(&mut self, index: usize, copy: bool, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let WorkspaceFile::Pdf(doc) = &tab.doc {
            for pdf in tab.pdf.iter().chain(tab.pdf_peer.iter()) {
                pdf.view.update(cx, |v, c| v.saved(doc.clone(), c));
            }
        }
        if self
            .disk_preview
            .as_ref()
            .is_some_and(|(owner, _)| Arc::ptr_eq(owner, &tab.watch))
        {
            self.disk_preview = None;
        }
        tab.advance_document();
        tab.external = None;
        tab.pending = None;
        tab.temporary = false;
        tab.dirty = false;
        tab.recovered_checkpoint = None;
        tab.saved_revision = Some(tab.local_edits);
        if self.active == Some(index) {
            self.status.clear();
        }
        if let Some(path) = tab.draft.take() {
            match DraftStore::remove(&path) {
                Ok(()) => {}
                Err(err) => {
                    // A successful save must not point back to a stale recovery slot.
                    self.review_unopened_drafts = true;
                    self.status = ui_format!(
                        "{} 的旧草稿清理失败：{err}",
                        "Could not remove the old draft for {}: {err}",
                        name(tab.doc.path())
                    )
                }
            }
        }
        if copy {
            let path = tab.doc.path().to_owned();
            if self.active == Some(index) {
                self.reveal_document(&path, cx);
                self.prune_folders();
            }
            self.register_saved_copy(&path);
            let order = self.recent.request();
            self.remember_open(&path, order, cx);
        }
    }

    pub(super) fn register_saved_copy(&mut self, path: &Path) {
        if let Err(err) = self.file_created(path) {
            self.status.push_str(&ui_format!(
                "，目录刷新失败：{err}",
                "; could not refresh folder: {err}"
            ));
        }
    }
}

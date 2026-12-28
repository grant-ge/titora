//! Stable tab identity is separate from the current document and its edit count.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TabId(u64);
impl TabId {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DocumentId(TabId, u64);
impl Tab {
    pub(super) fn document_id(&self) -> DocumentId {
        DocumentId(self.identity, self.generation)
    }
    pub(super) fn advance_document(&mut self) {
        self.text_save = None;
        self.review = None;
        self.generation = self.generation.wrapping_add(1);
        self.watch = Arc::new(std::sync::Mutex::new(self.doc.watch_disk()));
    }
}

#[cfg(test)]
mod tests {
    use super::{DocumentId, TabId};
    #[test]
    fn results_cannot_cross_replacement_or_reopen() {
        let tab = TabId::new();
        let initial = DocumentId(tab, 0);
        assert_ne!(initial, DocumentId(tab, 1));
        assert_ne!(initial, DocumentId(TabId::new(), 0));
    }
}

impl Workspace {
    pub(super) fn tab_index(&self, id: EntityId) -> Option<usize> {
        self.tabs.iter().position(|t| {
            t.editor.entity_id() == id
                || t.source_peer
                    .as_ref()
                    .is_some_and(|p| p.editor.entity_id() == id)
        })
    }

    pub(super) fn close_document(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.opening.leave(None);
        let count = self.tabs.len();
        self.close_active(c);
        if self.tabs.len() < count {
            self.focus_document(w, c);
        }
    }

    pub(super) fn close_active(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.active else { return };
        self.close_tab(index, cx);
    }

    pub(super) fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Err(err) = self.tabs[index].check_formula_entry(cx) {
            self.status = err.to_string();
            cx.notify();
            return;
        }
        if self.tabs[index].dirty {
            let version = self.tabs[index].document_id();
            let revision = self.tabs[index].local_edits;
            let response = self
                .message_dialog
                .clone()
                .set_title(crate::tr("关闭文档"))
                .set_description(ui_format!(
                    "保存对 {} 的修改？",
                    "Save changes to {}?",
                    self.tabs[index].doc.path().display()
                ))
                .set_buttons(MessageButtons::YesNoCancelCustom(
                    crate::tr("保存").into(),
                    crate::tr("放弃修改").into(),
                    crate::tr("取消").into(),
                ))
                .show();
            dialogs::run(cx, response, move |s, result, cx| {
                let Some(index) = s.tabs.iter().position(|t| version == t.document_id()) else {
                    return;
                };
                if s.tabs[index].local_edits != revision {
                    s.status = ui_format!(
                        "文档已有新修改，请重新确认关闭",
                        "Document changed. Confirm closing again."
                    );
                    cx.notify();
                    return;
                }
                match result {
                    MessageDialogResult::Custom(ref text) if text == crate::tr("保存") => {
                        let text = s.tabs[index].editor.read(cx).committed_value();
                        if let Err(err) = s.tabs[index].sync_editor(cx) {
                            s.status = ui_format!("保存失败：{err}", "Save failed: {err}");
                            cx.notify();
                            return;
                        }
                        s.write_tab(index, None, text.as_ref(), cx);
                    }
                    MessageDialogResult::Yes => {
                        let text = s.tabs[index].editor.read(cx).committed_value();
                        if s.tabs[index].sync_editor(cx).is_err() {
                            return;
                        }
                        s.write_tab(index, None, text.as_ref(), cx);
                    }
                    MessageDialogResult::Custom(ref text) if text == crate::tr("放弃修改") => {
                        s.tabs[index].dirty = false;
                    }
                    MessageDialogResult::No => s.tabs[index].dirty = false,
                    _ => return,
                }
                if !s.tabs[index].dirty {
                    // The sheet returns after close_document has already finished.
                    let active = s.active == Some(index);
                    let count = s.tabs.len();
                    s.finish_close(index, cx);
                    s.focus_after_close = active && s.tabs.len() < count;
                }
            });
            return;
        }
        self.finish_close(index, cx);
    }

    pub(super) fn finish_close(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(path) = &self.tabs[index].draft
            && let Err(err) = DraftStore::remove(path)
        {
            self.tabs[index].dirty = true;
            self.status = ui_format!("草稿清理失败：{err}", "Could not clean up draft: {err}");
            cx.notify();
            return;
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if self.tabs[index].pdf_copy.is_some() {
            self.status = crate::tr("已关闭文档，并取消此次另存").into();
        }
        navigation::Place::push(
            &mut self.recently_closed,
            navigation::Place::capture(&self.tabs[index], cx),
        );
        let was_active = self.active == Some(index);
        self.remove_tab(index);
        self.prune_folders();
        if was_active && let Some(i) = self.active {
            let path = self.tabs[i].doc.path().to_owned();
            self.reveal_document(&path, cx);
        }
        self.save_session(cx);
        cx.notify();
    }

    pub(super) fn remove_tab(&mut self, index: usize) {
        let remap = |i: usize| {
            if i == index {
                None
            } else {
                Some(i - usize::from(i > index))
            }
        };
        self.clear_disk_preview(index);
        if self.csv_owner == Some(self.tabs[index].document_id())
            && let Some(job) = &self.csv_cancel
        {
            job.store(true, Ordering::Relaxed)
        }
        self.forget_amounts(self.tabs[index].document_id());
        self.tabs.remove(index);
        self.pinned = self.pinned.and_then(remap);
        let peer = self.edit_groups.and_then(|g| g.peer).and_then(remap);
        let active = self.active.and_then(remap).or_else(|| {
            (index..self.tabs.len())
                .chain((0..index).rev())
                .find(|i| Some(*i) != peer)
        });
        self.active = active.or(peer);
        if let Some(g) = &mut self.edit_groups {
            if active.is_none() || (g.peer.is_some() && peer.is_none()) {
                self.edit_groups = None;
            } else {
                g.peer = peer;
            }
        }
    }
}

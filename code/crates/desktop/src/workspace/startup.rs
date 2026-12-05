use super::*;
use titora_core::RestoredTabs;

#[cfg(any(windows, target_os = "macos"))]
pub(super) mod check;

impl Workspace {
    pub(super) fn show_recovery(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.settings_page = preferences::Page::LocalData;
        self.settings_scroll.set_offset(Point::default());
        if self.show_settings {
            self.local_data = Default::default();
            self.settings_first.focus(w);
            c.notify();
        } else {
            self.toggle_preferences(w, c);
        }
    }

    pub(super) fn startup_draft_count(&mut self) -> usize {
        match self.store.as_ref().map(DraftStore::entries).transpose() {
            Ok(entries) => entries.map_or(0, |v| v.len()),
            Err(e) => {
                self.status = ui_format!(
                    "无法读取恢复草稿 · {e}",
                    "Could not read recovery drafts · {e}"
                );
                0
            }
        }
    }

    pub(super) fn restore_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.startup_pending = false;
        self.quick_open = None;
        self.opening.cancel_all();
        self.restoring = Some(Vec::new());
        self.focus.focus(window);
        let data = self.data.clone();
        let store = self.store.clone();
        // Give the window a frame to display the loading state before applying restored tabs.
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, app| {
            let _ = entity.update(app, |_, cx| {
                let prepared = cx.background_executor().spawn(async move {
                    let session = Session::load(&data)?;
                    let mut tabs = session.restore_for_editing(store.as_ref());
                    let tree = session
                        .root
                        .as_ref()
                        .and_then(|root| match Tree::open(root) {
                            Ok(mut tree) => {
                                tabs.warnings
                                    .extend(tree.restore_expanded(&session.expanded));
                                Some(tree)
                            }
                            Err(error) => {
                                tabs.warnings.push(format!("{}：{error}", root.display()));
                                None
                            }
                        });
                    Ok::<_, io::Error>((session, tabs, tree))
                });
                cx.spawn_in(window, async move |view, cx| {
                    let result = prepared.await;
                    let _ = view.update_in(cx, |s, w, c| {
                        let paths = s.restoring.take().unwrap_or_default();
                        s._instance.keep_recovery_prompt = false;
                        match result {
                            Ok((session, tabs, tree)) => {
                                s.apply_restored_workspace(session, tabs, tree, w, c)
                            }
                            Err(error) => {
                                s.status = ui_format!(
                                    "无法读取上次工作区：{error}",
                                    "Could not read previous workspace: {error}"
                                )
                            }
                        }
                        s.open_files(&paths, w, c);
                        c.notify();
                    });
                })
                .detach();
            });
        });
        cx.notify();
    }

    fn apply_restored_workspace(
        &mut self,
        session: Session,
        mut restored: RestoredTabs,
        tree: Option<Tree>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_unopened_drafts = session.review_unopened_drafts;
        if let Some(tree) = tree {
            self.set_tree(tree);
        }
        let drafts = restored
            .tabs
            .iter()
            .filter(|tab| tab.draft.is_some())
            .count();
        for tab in restored.tabs {
            #[cfg(any(windows, target_os = "macos"))]
            let page = session
                .pdf_pages
                .get(tab.document.path())
                .copied()
                .unwrap_or(1);
            self.add_tab(tab.document, tab.text, tab.draft, tab.grid, window, cx);
            if let Some(mark) = tab.text_position {
                let restored = self.tabs.last_mut().unwrap();
                Self::restore_text_bookmark(restored, mark, window, cx);
            }
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(pdf) = self.tabs.last_mut().and_then(|tab| tab.pdf.as_mut()) {
                pdf.page = pdf.view.update(cx, |v, _| {
                    v.page = page.clamp(1, v.document.page_count());
                    v.page
                });
            }
        }
        self.active = restored.active;
        self.pinned = restored.pinned;
        self.edit_groups = restored.editing_peer.map(|peer| edit_groups::Groups {
            peer: Some(peer),
            right: session.active_on_right,
        });
        if let Some(i) = self.active
            && restored.editing_peer == Some(i)
        {
            self.attach_source_peer(i, session.peer_selection, session.peer_grid, window, cx);
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(marks) = session.pdf_views {
                self.tabs[i].restore_pdf_views(marks, cx);
            }
            if let Some(offsets) = session.source_scroll {
                let tab = &mut self.tabs[i];
                let peer = tab.source_peer.as_mut().unwrap();
                for (side, ((editor, grid, word), [x, y])) in [
                    (&tab.editor, &tab.grid, &mut tab.word_scroll),
                    (&peer.editor, &peer.grid, &mut peer.word_scroll),
                ]
                .into_iter()
                .zip(offsets)
                .enumerate()
                {
                    if x.is_finite() && y.is_finite() {
                        let position = point(px(x.min(0.)), px(y.min(0.)));
                        if let Some(scroll) = word {
                            scroll.restore(
                                session.word_scroll_rows.map(|marks| marks[side]),
                                position,
                            );
                        } else if let Some(g) = grid {
                            g.scroll_handle().set_offset(position);
                        } else {
                            editor.update(cx, |f, c| f.restore_source_scroll(position, c));
                        }
                    }
                }
            }
        }
        if let Some(i) = restored.temporary {
            self.tabs[i].temporary = true;
        }
        self.preview = session.preview;
        self.show_outline = session.show_outline;
        if drafts > 0 {
            restored.warnings.insert(
                0,
                ui_format!(
                    "已恢复 {drafts} 份草稿，可核对后保存",
                    "Recovered {drafts} drafts. Review them before saving."
                ),
            );
        }
        if !restored.warnings.is_empty() {
            if !self.status.is_empty() {
                restored
                    .warnings
                    .insert(0, std::mem::take(&mut self.status));
            }
            self.status = restored.warnings.join(" · ");
        }
        self.focus_document(window, cx);
    }
}

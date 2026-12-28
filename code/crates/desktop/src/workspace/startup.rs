use super::*;
use titora_core::RestoredTabs;

#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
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
            let _ = entity.update(app, |s, cx| {
                let requested = s.restoring.as_ref().and_then(|paths| paths.last()).cloned();
                let prepared = cx.background_executor().spawn(async move {
                    let mut session = Session::load(&data)?;
                    // Finder supplies its document before this first-frame callback.
                    if let Some(path) = requested
                        .and_then(|p| p.canonicalize().ok())
                        .filter(|p| p.is_file())
                    {
                        if let Some(index) = session.tabs.iter().position(|t| t.path == path) {
                            session.active = Some(index);
                        } else {
                            session.active = Some(session.tabs.len());
                            session.tabs.push(SavedTab {
                                path,
                                draft: None,
                                grid: None,
                                text_position: None,
                            });
                        }
                    }
                    let tabs = session.restore_visible(store.as_ref());
                    let mut saved = session.folders.clone();
                    if saved.is_empty()
                        && let Some(root) = &session.root
                    {
                        saved.push(titora_core::SavedFolder {
                            root: root.clone(),
                            expanded: session.expanded.clone(),
                            collapsed: false,
                            automatic: false,
                        });
                    }
                    Ok::<_, io::Error>((session, tabs, saved))
                });
                cx.spawn_in(window, async move |view, cx| {
                    let result = prepared.await;
                    let _ = view.update_in(cx, |s, w, c| {
                        let paths = s.restoring.take().unwrap_or_default();
                        s._instance.keep_recovery_prompt = false;
                        match result {
                            Ok((session, tabs, trees)) => {
                                s.apply_restored_workspace(session, tabs, trees, w, c)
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
        folders: Vec<titora_core::SavedFolder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_unopened_drafts = session.review_unopened_drafts;
        for folder in folders {
            self.restore_folder(folder, cx);
        }
        let drafts = restored
            .tabs
            .iter()
            .filter(|tab| tab.draft.is_some())
            .count();
        for tab in restored.tabs {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let page = session
                .pdf_pages
                .get(tab.document.path())
                .copied()
                .unwrap_or(1);
            let views = session.format_views.get(tab.document.path()).copied();
            if !matches!(&tab.document, WorkspaceFile::Text(d) if d.is_deferred())
                && self.owner(tab.document.path()).is_none()
                && let Some(parent) = tab.document.path().parent()
            {
                self.open_directory(parent.to_owned(), true, cx);
            }
            let deferred =
                matches!(&tab.document, WorkspaceFile::Text(d) if d.is_deferred()).then(|| {
                    DeferredTab {
                        grid: tab.grid.clone(),
                        position: tab.text_position,
                        page: session.pdf_pages.get(tab.document.path()).copied(),
                        load: None,
                        error: None,
                    }
                });
            self.tabs.push(Self::make_tab(
                &self.data,
                tab.document,
                tab.text,
                tab.draft,
                tab.grid,
                window,
                cx,
            ));
            self.tabs.last_mut().unwrap().deferred = deferred;
            if let (Some(views), Some(tab)) = (views, self.tabs.last_mut()) {
                tab.format_views = views;
            }
            if let Some(mark) = tab.text_position {
                let restored = self.tabs.last_mut().unwrap();
                Self::restore_text_bookmark(restored, mark, window, cx);
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            if let Some(pdf) = self.tabs.last_mut().and_then(|tab| tab.pdf.as_mut()) {
                pdf.page = pdf.view.update(cx, |v, _| {
                    v.page = page.clamp(1, v.document.page_count());
                    v.page
                });
            }
        }
        self.active = restored.active;
        self.folder_scope = session
            .root
            .as_deref()
            .and_then(|p| self.owner(p))
            .or(self.folder_scope);
        self.pinned = restored.pinned;
        self.edit_groups = restored.editing_peer.map(|peer| edit_groups::Groups {
            peer: Some(peer),
            right: session.active_on_right,
        });
        if let Some(i) = self.active
            && restored.editing_peer == Some(i)
        {
            self.attach_source_peer(i, session.peer_selection, session.peer_grid, window, cx);
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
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

pub(super) struct DeferredTab {
    pub(super) grid: Option<GridBookmark>,
    pub(super) position: Option<TextBookmark>,
    pub(super) page: Option<usize>,
    pub(super) load: Option<Task<()>>,
    pub(super) error: Option<String>,
}
impl Workspace {
    pub(super) fn materialize(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let Some(info) = &mut tab.deferred else {
            return;
        };
        if info.load.is_some() || info.error.is_some() {
            return;
        }
        let path = tab.doc.path().to_owned();
        let id = tab.identity;
        let draft = tab.draft.clone();
        let workers = self.opening.workers.clone();
        let lifetime = Arc::new(());
        let weak = Arc::downgrade(&lifetime);
        let task = c.background_executor().spawn(async move {
            let _permit = workers.acquire().await;
            if let Some(slot) = draft {
                if weak.strong_count() == 0 {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                return DraftStore::read_linked(&slot, &path);
            }
            WorkspaceFile::open_for_editing(&path, &|| {
                if weak.strong_count() == 0 {
                    Err(io::Error::from(io::ErrorKind::Interrupted))
                } else {
                    Ok(())
                }
            })
        });
        info.load = Some(c.spawn_in(w, async move |view, c| {
            let _lifetime = lifetime;
            let loaded = task.await;
            let _ = view.update_in(c, |s, w, c| {
                let Some(i) = s.tabs.iter().position(|t| t.identity == id) else {
                    return;
                };
                let (doc, text) = match loaded {
                    Ok(result) => result,
                    Err(e) => {
                        if let Some(d) = &mut s.tabs[i].deferred {
                            d.error = Some(e.to_string());
                        }
                        c.notify();
                        return;
                    }
                };
                let info = s.tabs[i].deferred.take().unwrap();
                let mut ready =
                    Self::make_tab(&s.data, doc, text, s.tabs[i].draft.clone(), info.grid, w, c);
                ready.identity = id;
                ready.generation = s.tabs[i].generation.wrapping_add(1);
                ready.temporary = s.tabs[i].temporary;
                ready.format_views = s.tabs[i].format_views;
                if let Some(mark) = info.position {
                    Self::restore_text_bookmark(&mut ready, mark, w, c);
                }
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                if let (Some(page), Some(pdf)) = (info.page, &mut ready.pdf) {
                    pdf.page = pdf.view.update(c, |v, _| {
                        v.page = page.clamp(1, v.document.page_count());
                        v.page
                    });
                }
                s.tabs[i] = ready;
                if s.active == Some(i) && s.quick_open.is_none() && !s.show_settings {
                    s.focus_document(w, c);
                }
                c.notify();
            });
        }));
    }
}

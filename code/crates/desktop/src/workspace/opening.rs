#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(super) mod check;
use super::*;
use std::collections::BTreeMap;
use titora_core::folder_search::Location;

pub(super) struct PendingOpen {
    pub(super) book_fragment: Option<String>,
    pub(super) place: Option<navigation::Place>,
    pub(super) right_of: Option<TabId>,
    temporary: bool,
    pub(super) recent_order: Option<u64>,
    order: u64,
    cancel: Arc<AtomicBool>,
    pub(super) hit: Option<(Location, String)>,
}

pub(super) struct OpenQueue {
    pub(super) pending: BTreeMap<PathBuf, PendingOpen>,
    foreground: Option<PathBuf>,
    pub(super) workers: Arc<async_lock::Semaphore>,
}

impl Default for OpenQueue {
    fn default() -> Self {
        Self {
            pending: Default::default(),
            foreground: None,
            workers: Arc::new(async_lock::Semaphore::new(2)),
        }
    }
}

impl Drop for OpenQueue {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl OpenQueue {
    pub(super) fn cancel_all(&mut self) {
        for pending in self.pending.values() {
            pending.cancel.store(true, Ordering::Release);
        }
        self.pending.clear();
        self.foreground = None;
    }

    pub(super) fn leave(&mut self, keep: Option<&Path>) {
        if self.foreground.as_deref() == keep {
            return;
        }
        if let Some(path) = self.foreground.take()
            && let Some(entry) = self.pending.get_mut(&path)
        {
            entry.hit = None;
            entry.right_of = None;
            entry.place = None;
            entry.book_fragment = None;
            if entry.temporary {
                entry.cancel.store(true, Ordering::Release);
                self.pending.remove(&path);
            }
        }
    }

    pub(super) fn latest(&self) -> Option<&PathBuf> {
        self.pending
            .iter()
            .max_by_key(|(_, p)| p.order)
            .map(|(path, _)| path)
    }
}

impl Workspace {
    /// Native acceptance steps that act on a tab must wait for the ordinary open to finish.
    #[cfg(feature = "native-checks")]
    pub(crate) fn after_open(
        view: Entity<Self>,
        w: &mut Window,
        ready: impl FnOnce(Entity<Self>, &mut Window, &mut App) + 'static,
    ) {
        w.on_next_frame(move |w, c| {
            let workspace = view.read(c);
            if workspace.restoring.is_none()
                && workspace.opening.pending.is_empty()
                && !workspace.folder_listings_pending()
            {
                ready(view, w, c);
            } else {
                Self::after_open(view, w, ready);
            }
        });
        w.refresh();
    }

    pub(super) fn cancel_open(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(pending) = self.opening.pending.remove(path) {
            pending.cancel.store(true, Ordering::Release);
            if self.opening.foreground.as_deref() == Some(path) {
                self.opening.foreground = None;
            }
            self.status = ui_format!("已取消打开 {}", "Canceled opening {}", name(path));
            cx.notify();
        }
    }

    pub(super) fn open_package(
        &mut self,
        path: PathBuf,
        temporary: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order = self.recent.request();
        self.opening.foreground = Some(path.clone());
        if let Some(pending) = self.opening.pending.get_mut(&path) {
            pending.temporary &= temporary;
            pending.recent_order = Some(order);
            pending.order = order;
            pending.hit = None;
            pending.right_of = None;
            pending.place = None;
            pending.book_fragment = None;
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.opening.pending.insert(
            path.clone(),
            PendingOpen {
                temporary,
                order,
                recent_order: Some(order),
                cancel: cancel.clone(),
                hit: None,
                right_of: None,
                place: None,
                book_fragment: None,
            },
        );
        let source = path.clone();
        let stopped = cancel.clone();
        let workers = self.opening.workers.clone();
        let task = cx.background_executor().spawn(async move {
            let _permit = workers.acquire().await;
            WorkspaceFile::open_for_editing(&source, &|| {
                if stopped.load(Ordering::Acquire) {
                    Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        crate::tr("已取消打开"),
                    ))
                } else {
                    Ok(())
                }
            })
        });
        cx.spawn_in(w, async move |view, c| {
            let result = task.await;
            let _ = view.update_in(c, |s, w, c| {
                if !s
                    .opening
                    .pending
                    .get(&path)
                    .is_some_and(|p| Arc::ptr_eq(&p.cancel, &cancel))
                {
                    return;
                }
                let pending = s.opening.pending.remove(&path).unwrap();
                let requested = s.opening.foreground.as_ref() == Some(&path);
                if requested {
                    s.opening.foreground = None;
                }
                let activate = requested
                    && !s.show_settings
                    && s.link_panel.is_none()
                    && (s.quick_open.is_none() || s.startup_pending);
                if !activate && pending.temporary {
                    c.notify();
                    return;
                }
                match result {
                    Ok((doc, text)) => {
                        s.navigating = pending.place.is_some();
                        if let Some(i) = s.tabs.iter().position(|t| t.doc.path() == path) {
                            if activate {
                                s.select_document(i, w, c);
                            }
                        } else if activate {
                            s.opened_tab(doc, text, pending.temporary, w, c);
                        } else {
                            s.tabs
                                .push(Self::make_tab(&s.data, doc, text, None, None, w, c));
                            if s.active.is_none() {
                                s.active = Some(s.tabs.len() - 1);
                            }
                        }
                        s.navigating = false;
                        if !activate && s.owner(&path).is_none() {
                            if let Some(parent) = path.parent() {
                                let i = s.register_folder(Tree::pending(parent.into()), true);
                                s.folder_scope.get_or_insert(i);
                                s.load_directory(i, parent.to_owned(), c);
                            }
                        }
                        if activate {
                            if let Some(anchor) = pending.right_of {
                                s.pair_on_right(&anchor, w, c);
                            }
                            if let Some(place) = pending.place {
                                s.restore_place(place, w, c);
                            }
                            s.focus_document(w, c);
                            if let Some(fragment) = pending.book_fragment {
                                s.follow_book_location(&path, &fragment, w, c);
                            }
                            if let Some((location, query)) = pending.hit
                                && let Some(i) = s.active.filter(|&i| s.tabs[i].doc.path() == path)
                            {
                                s.reveal_folder_hit(i, &location, &query, w, c);
                            }
                        }
                        if let Some(order) = pending.recent_order {
                            s.remember_open(&path, order, c);
                        }
                        s.save_session(c);
                    }
                    Err(e) => {
                        #[cfg(target_os = "macos")]
                        if activate && titora_core::ebook::missing_calibre(&e) {
                            s.kindle_reader(c);
                        }
                        s.report_open_error(&path, e);
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
}

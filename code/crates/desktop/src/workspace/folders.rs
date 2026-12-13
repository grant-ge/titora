use super::*;
use titora_core::SavedFolder;

pub(super) struct Folder {
    pub tree: Tree,
    index: Option<Arc<FileIndex>>,
    generation: Arc<()>,
    reveal: Option<PathBuf>,
    listings: HashMap<PathBuf, Task<()>>,
    restore_expanded: Option<Vec<PathBuf>>,
    revision: u64,
    pub collapsed: bool,
    pub automatic: bool,
}

impl Folder {
    pub fn index_file(&self, path: &Path) {
        if let Some(index) = &self.index {
            index.file_created(path);
        }
    }
    pub fn saved(&self) -> SavedFolder {
        SavedFolder {
            root: self.tree.root.clone(),
            expanded: self
                .restore_expanded
                .clone()
                .unwrap_or_else(|| self.tree.expanded_paths()),
            collapsed: self.collapsed,
            automatic: self.automatic,
        }
    }

    pub fn refresh(&mut self, expansion_changed: &mut bool) -> bool {
        if self.collapsed {
            return false;
        }
        let Some(index) = &self.index else {
            return false;
        };
        let Some(revision) = index.try_revision() else {
            return false;
        };
        if revision == self.revision {
            return false;
        }
        let expanded = self.tree.expanded_paths();
        let Some(changed) = index.try_sync_tree(&mut self.tree) else {
            return false;
        };
        self.revision = revision;
        if changed {
            *expansion_changed |= self.tree.expanded_paths() != expanded;
        }
        changed
    }
}

impl Workspace {
    pub(super) fn file_created(&mut self, path: &Path) -> io::Result<()> {
        for folder in &mut self.folders {
            if path.starts_with(&folder.tree.root) {
                folder.index_file(path);
                folder.tree.file_created(path)?;
            }
        }
        Ok(())
    }

    pub(super) fn tree(&self) -> Option<&Tree> {
        Some(&self.folders.get(self.folder_scope?)?.tree)
    }

    #[cfg(feature = "native-checks")]
    pub(super) fn tree_mut(&mut self) -> Option<&mut Tree> {
        Some(&mut self.folders.get_mut(self.folder_scope?)?.tree)
    }

    pub(super) fn index(&self) -> Option<&Arc<FileIndex>> {
        self.folders.get(self.folder_scope?)?.index.as_ref()
    }

    pub(super) fn scope_index(&mut self) -> Option<Arc<FileIndex>> {
        let folder = self.folders.get_mut(self.folder_scope?)?;
        if folder.index.is_none() {
            match FileIndex::start(&folder.tree.root) {
                Ok(index) => folder.index = Some(Arc::new(index)),
                Err(e) => self.status = e.to_string(),
            }
        }
        folder.index.clone()
    }

    pub(super) fn owner(&self, path: &Path) -> Option<usize> {
        self.folders
            .iter()
            .enumerate()
            .filter(|(_, f)| path.starts_with(&f.tree.root))
            .max_by_key(|(_, f)| f.tree.root.components().count())
            .map(|(i, _)| i)
    }

    pub(super) fn register_folder(&mut self, tree: Tree, automatic: bool) -> usize {
        if let Some(i) = self.folders.iter().position(|f| f.tree.root == tree.root) {
            self.folders[i].automatic &= automatic;
            i
        } else {
            self.folders.push(Folder {
                tree,
                index: None,
                generation: Arc::new(()),
                reveal: None,
                listings: Default::default(),
                restore_expanded: None,
                revision: 0,
                collapsed: false,
                automatic,
            });
            self.folders.len() - 1
        }
    }

    pub(super) fn scope_folder(&mut self, i: usize) {
        if self.folder_scope != Some(i) {
            self.folder_scope = Some(i);
            self.quick_open = None;
            self.tree_menu = None;
            self.search_usage = None;
        }
    }

    #[cfg(feature = "native-checks")]
    pub(super) fn folder_listings_pending(&self) -> bool {
        self.folders.iter().any(|f| !f.listings.is_empty())
    }
    pub(super) fn open_directory(
        &mut self,
        root: PathBuf,
        automatic: bool,
        cx: &mut Context<Self>,
    ) -> usize {
        let i = self.register_folder(Tree::pending(root.clone()), automatic);
        self.scope_folder(i);
        self.folders[i].collapsed = false;
        if !self.folders[i].tree.is_expanded(&root) {
            self.load_directory(i, root, cx);
        } else if !automatic {
            self.scope_index();
        }
        i
    }
    pub(super) fn toggle_directory(&mut self, i: usize, path: PathBuf, c: &mut Context<Self>) {
        self.scope_folder(i);
        self.folders[i].reveal = None;
        if self.folders[i].listings.remove(&path).is_some() {
            c.notify();
            return;
        }
        if self.folders[i].tree.is_expanded(&path) {
            self.folders[i]
                .listings
                .retain(|p, _| !p.starts_with(&path));
            if let Err(e) = self.folders[i].tree.toggle(&path) {
                self.status = e.to_string();
            }
            self.save_session(c);
        } else {
            self.load_directory(i, path, c);
        }
        c.notify();
    }
    pub(super) fn restore_folder(&mut self, folder: SavedFolder, c: &mut Context<Self>) {
        let root = folder.root;
        let i = self.register_folder(Tree::pending(root.clone()), folder.automatic);
        self.folders[i].collapsed = folder.collapsed;
        self.folders[i].restore_expanded = Some(folder.expanded);
        self.folder_scope.get_or_insert(i);
        if !folder.collapsed {
            self.load_directory(i, root, c);
        }
    }
    pub(super) fn toggle_root(&mut self, i: usize, c: &mut Context<Self>) {
        self.scope_folder(i);
        self.folders[i].collapsed = !self.folders[i].collapsed;
        let folder = &mut self.folders[i];
        if folder.collapsed {
            folder.reveal = None;
            folder.listings.clear();
            if folder.restore_expanded.is_none() {
                folder.restore_expanded = Some(folder.tree.expanded_paths());
            }
            folder.tree = Tree::pending(folder.tree.root.clone());
        } else if !folder.tree.is_expanded(&folder.tree.root) {
            let root = folder.tree.root.clone();
            self.load_directory(i, root, c);
        }
        self.save_session(c);
        c.notify();
    }

    pub(super) fn load_directory(&mut self, i: usize, path: PathBuf, c: &mut Context<Self>) {
        if self.folders[i].listings.contains_key(&path) {
            return;
        }
        let root = self.folders[i].tree.root.clone();
        let dir = path.clone();
        let generation = self.folders[i].generation.clone();
        let expanded = if path == root {
            self.folders[i].restore_expanded.clone()
        } else {
            self.folders[i]
                .tree
                .remembered_children(&path)
                .map(<[_]>::to_vec)
        };
        let lifetime = Arc::new(());
        let token = Arc::downgrade(&lifetime);
        let task = c.background_executor().spawn(async move {
            let check = || {
                if token.strong_count() == 0 {
                    Err(io::ErrorKind::Interrupted.into())
                } else {
                    Ok(())
                }
            };
            let mut tree = Tree::open_checked(&dir, &check)?;
            let warnings =
                expanded.map_or_else(Vec::new, |saved| tree.restore_checked(&saved, &check));
            check()?;
            Ok::<_, io::Error>((tree, warnings))
        });
        self.folders[i].listings.insert(
            path.clone(),
            c.spawn(async move |view, c| {
                let _lifetime = lifetime;
                let result = task.await;
                let _ = view.update(c, |s, c| {
                    let Some(i) = s
                        .folders
                        .iter()
                        .position(|f| Arc::ptr_eq(&generation, &f.generation))
                    else {
                        return;
                    };
                    s.folders[i].listings.remove(&path);
                    match result {
                        Ok((tree, warnings)) if tree.root == path => {
                            if path == root {
                                s.folders[i].restore_expanded = None;
                            }
                            if !warnings.is_empty() {
                                s.status = warnings.join(" · ");
                            }
                            s.folders[i].tree.install_listing(tree);
                            if path == root
                                && !s.folders[i].automatic
                                && s.folders[i].index.is_none()
                            {
                                match FileIndex::start(&root) {
                                    Ok(index) => s.folders[i].index = Some(Arc::new(index)),
                                    Err(e) => s.status = e.to_string(),
                                }
                            }
                            if let Some(target) = s.folders[i].reveal.clone() {
                                s.continue_reveal(i, target, Some(&path), c);
                            }
                            // A root loaded above the active file shifts its absolute row too.
                            if path == root {
                                s.scroll_to_active_file();
                            }
                            // Opening or restoring the root already owns its session update.
                            // Only an explicit expansion creates new persisted child state.
                            if path != root {
                                s.save_session(c);
                            }
                        }
                        Ok(_) => (),
                        Err(e) => s.status = format!("{} · {e}", path.display()),
                    }
                    c.notify();
                });
            }),
        );
    }
    pub(super) fn reveal_document(&mut self, path: &Path, cx: &mut Context<Self>) {
        let i = match self.owner(path) {
            Some(i) => i,
            None => {
                let Some(parent) = path.parent() else {
                    return;
                };
                self.open_directory(parent.to_owned(), true, cx)
            }
        };
        self.scope_folder(i);
        self.folders[i].collapsed = false;
        self.continue_reveal(i, path.to_owned(), None, cx);
    }

    fn continue_reveal(
        &mut self,
        i: usize,
        target: PathBuf,
        completed: Option<&Path>,
        c: &mut Context<Self>,
    ) {
        // A deleted file or a moved directory can stay missing after a refresh.
        // Stop instead of reissuing the same I/O on each frame.
        if let Some(path) = self.folders[i].tree.missing_listing(&target)
            && Some(path.as_path()) != completed
        {
            self.folders[i].reveal = Some(target);
            self.load_directory(i, path, c);
        } else {
            self.folders[i].reveal = None;
            if self.folder_scope == Some(i) {
                self.scroll_to_document(i, &target);
            }
        }
    }

    pub(super) fn scroll_to_active_file(&self) {
        if let Some(index) = self.active {
            let path = self.tabs[index].doc.path();
            if let Some(i) = self.owner(path) {
                self.scroll_to_document(i, path);
            }
        }
    }

    fn scroll_to_document(&self, i: usize, path: &Path) {
        let mut row = 0;
        for (j, folder) in self.folders.iter().enumerate() {
            row += 1;
            if folder.collapsed {
                continue;
            }
            if j == i {
                if let Some(offset) = folder.tree.visible_file_index(path) {
                    self.directory_scroll
                        .scroll_to_item(row + offset, ScrollStrategy::Center);
                }
                break;
            }
            row += folder.tree.visible_count();
        }
    }

    pub(super) fn remove_folder(&mut self, i: usize) {
        let folder = self.folders.remove(i);
        if let Some(index) = folder.index {
            index.cancel();
        }
        self.folder_scope = self.folder_scope.and_then(|scope| {
            if self.folders.is_empty() {
                None
            } else if scope > i {
                Some(scope - 1)
            } else {
                Some(scope.min(self.folders.len() - 1))
            }
        });
        self.tree_menu = None;
        self.quick_open = None;
        self.search_usage = None;
    }

    pub(super) fn prune_folders(&mut self) {
        for i in (0..self.folders.len()).rev() {
            if self.folders[i].automatic
                && !self
                    .tabs
                    .iter()
                    .any(|t| self.owner(t.doc.path()) == Some(i))
                && !self
                    .opening
                    .pending
                    .keys()
                    .any(|p| self.owner(p) == Some(i))
            {
                self.remove_folder(i);
            }
        }
    }

    pub(super) fn close_folder(&mut self, root: PathBuf, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.folders.iter().position(|f| f.tree.root == root) else {
            return;
        };
        self.tree_menu = None;
        let mut dirty = Vec::new();
        for t in self
            .tabs
            .iter()
            .filter(|t| self.owner(t.doc.path()) == Some(i))
        {
            if let Err(e) = t.check_formula_entry(c) {
                self.status = e.to_string();
                c.notify();
                return;
            }
            if t.dirty {
                dirty.push((t.doc.path().to_owned(), t.document_id(), t.local_edits));
            }
        }
        if dirty.is_empty() {
            self.finish_close_folder(&root, &dirty, false, w, c);
            return;
        }
        let names = dirty
            .iter()
            .map(|(p, _, _)| p.strip_prefix(&root).unwrap_or(p).display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let dialog = self
            .message_dialog
            .clone()
            .set_title(crate::tr("关闭目录"))
            .set_description(ui_format!(
                "关闭 {} 前保存以下文件？\n{names}",
                "Save these files before closing {}?\n{names}",
                root.display()
            ))
            .set_buttons(MessageButtons::YesNoCancelCustom(
                crate::tr("全部保存并关闭").into(),
                crate::tr("放弃修改并关闭").into(),
                crate::tr("取消").into(),
            ))
            .show();
        let generation = self.folders[i].generation.clone();
        dialogs::run_in(w, c, dialog, move |s, result, w, c| {
            if !s
                .folders
                .iter()
                .any(|f| Arc::ptr_eq(&generation, &f.generation))
            {
                return;
            }
            let save = match result {
                MessageDialogResult::Yes => true,
                MessageDialogResult::No => false,
                MessageDialogResult::Custom(ref label) if label == crate::tr("全部保存并关闭") => {
                    true
                }
                MessageDialogResult::Custom(ref label) if label == crate::tr("放弃修改并关闭") => {
                    false
                }
                _ => return,
            };
            s.finish_close_folder(&root, &dirty, save, w, c);
        });
    }

    fn finish_close_folder(
        &mut self,
        root: &Path,
        confirmed: &[(PathBuf, DocumentId, u64)],
        save: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(folder) = self.folders.iter().position(|f| f.tree.root == root) else {
            return;
        };
        let indices: Vec<_> = (0..self.tabs.len())
            .filter(|&i| self.owner(self.tabs[i].doc.path()) == Some(folder))
            .collect();
        for &i in &indices {
            if self.tabs[i].dirty
                && !confirmed.iter().any(|(p, id, rev)| {
                    p == self.tabs[i].doc.path()
                        && *id == self.tabs[i].document_id()
                        && *rev == self.tabs[i].local_edits
                })
            {
                self.close_folder(root.to_owned(), w, c);
                return;
            }
            if let Err(e) = self.tabs[i].check_formula_entry(c) {
                self.status = e.to_string();
                c.notify();
                return;
            }
        }
        for &i in &indices {
            if save && self.tabs[i].dirty {
                let text = self.tabs[i].editor.read(c).committed_value();
                if let Err(e) = self.tabs[i].sync_editor(c) {
                    self.status = e.to_string();
                    c.notify();
                    return;
                }
                if let WorkspaceFile::Text(doc) | WorkspaceFile::Markdown(doc) = &self.tabs[i].doc {
                    // Stage one file at a time. A close/reopen or edit in the meantime
                    // invalidates the pending publish without touching its destination.
                    let id = self.tabs[i].document_id();
                    let revision = self.tabs[i].local_edits;
                    let mut snapshot = doc.clone();
                    let slot = self.tabs[i].draft.clone();
                    let dir = root.to_owned();
                    let generation = self.folders[folder].generation.clone();
                    let confirmed = confirmed.to_vec();
                    let stage = resources::prepare_write(c.background_executor(), move || {
                        let body = if snapshot.is_deferred() {
                            let path = slot
                                .as_deref()
                                .ok_or_else(|| io::Error::other(crate::tr("恢复目录不可用")))?;
                            let (restored, body) = DraftStore::read_linked(path, snapshot.path())?;
                            let (WorkspaceFile::Text(d) | WorkspaceFile::Markdown(d)) = restored
                            else {
                                return Err(io::ErrorKind::InvalidData.into());
                            };
                            snapshot = d;
                            body.into()
                        } else {
                            text
                        };
                        let prepared = snapshot.prepare_save(&body)?;
                        Ok::<_, io::Error>((snapshot, prepared))
                    });
                    self.tabs[i].text_save = Some(c.spawn_in(w, async move |view, c| {
                        let result = stage.await;
                        let _ = view.update_in(c, |s, w, c| {
                            let Some(i) = s.tabs.iter().position(|t| t.document_id() == id) else {
                                return;
                            };
                            s.tabs[i].text_save = None;
                            let Some(folder) = s.owner(s.tabs[i].doc.path()) else {
                                return;
                            };
                            if !Arc::ptr_eq(&s.folders[folder].generation, &generation) {
                                return;
                            }
                            if s.tabs[i].local_edits != revision || !s.tabs[i].dirty {
                                s.status = ui_format!(
                                    "文档已有新修改，请重新确认关闭",
                                    "Document changed. Confirm closing again."
                                );
                                c.notify();
                                return;
                            }
                            match result.and_then(|(mut doc, prepared)| {
                                prepared
                                    .commit_recoverable(&mut doc, s.tabs[i].draft.as_deref())?;
                                Ok(doc)
                            }) {
                                Ok(doc) => {
                                    let tab = &mut s.tabs[i];
                                    if tab.deferred.is_none()
                                        && let WorkspaceFile::Text(d) | WorkspaceFile::Markdown(d) =
                                            &mut tab.doc
                                    {
                                        *d = doc;
                                    }
                                    s.did_save(i, false, c);
                                    s.finish_close_folder(&dir, &confirmed, true, w, c);
                                }
                                Err(e) => {
                                    s.status = ui_format!("保存失败：{e}", "Save failed: {e}");
                                    s.save_session(c);
                                    c.notify();
                                }
                            }
                        });
                    }));
                    return;
                }
                self.write_tab(i, None, text.as_ref(), c);
                if self.tabs[i].dirty {
                    return;
                }
            }
        }
        let drafts = indices
            .iter()
            .filter_map(|&i| self.tabs[i].draft.as_deref())
            .collect::<Vec<_>>();
        if let Err(e) = DraftStore::retire(&drafts) {
            self.status = e.to_string();
            c.notify();
            return;
        }
        let pending: Vec<_> = self
            .opening
            .pending
            .keys()
            .filter(|p| self.owner(p) == Some(folder))
            .cloned()
            .collect();
        for path in pending {
            self.cancel_open(&path, c);
        }
        let nested: Vec<_> = self
            .folders
            .iter()
            .map(|f| &f.tree.root)
            .filter(|p| p.as_path() != root && p.starts_with(root))
            .collect();
        self.history.retain(|place| {
            !place.path.starts_with(root)
                || nested.iter().any(|child| place.path.starts_with(child))
        });
        for i in indices.into_iter().rev() {
            self.remove_tab(i);
        }
        let removed_scope = self.folder_scope == Some(folder);
        self.remove_folder(folder);
        if removed_scope && let Some(i) = self.active {
            let path = self.tabs[i].doc.path().to_owned();
            self.reveal_document(&path, c);
        }
        self.focus_document(w, c);
        self.save_session(c);
        c.notify();
    }
}

use super::*;
use titora_core::SavedFolder;

pub(super) struct Folder {
    pub tree: Tree,
    index: Option<Arc<FileIndex>>,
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
        let Some(index) = &self.index else {
            return false;
        };
        let revision = index.revision();
        if revision == self.revision {
            return false;
        }
        self.revision = revision;
        let expanded = self.tree.expanded_paths();
        let changed = index.sync_tree(&mut self.tree);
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
        let folder = &self.folders[i];
        if !folder.collapsed && !folder.tree.is_expanded(&folder.tree.root) {
            self.load_directory(i, folder.tree.root.clone(), c);
        }
        self.save_session(c);
        c.notify();
    }

    fn load_directory(&mut self, i: usize, path: PathBuf, c: &mut Context<Self>) {
        if self.folders[i].listings.contains_key(&path) {
            return;
        }
        let root = self.folders[i].tree.root.clone();
        let dir = path.clone();
        let expanded = (path == root)
            .then(|| self.folders[i].restore_expanded.clone())
            .flatten();
        let task = c.background_executor().spawn(async move {
            let mut tree = Tree::open(&dir)?;
            let warnings = expanded.map_or_else(Vec::new, |saved| tree.restore_expanded(&saved));
            Ok::<_, io::Error>((tree, warnings))
        });
        self.folders[i].listings.insert(
            path.clone(),
            c.spawn(async move |view, c| {
                let result = task.await;
                let _ = view.update(c, |s, c| {
                    let Some(i) = s.folders.iter().position(|f| f.tree.root == root) else {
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
        if self.folders[i]
            .listings
            .contains_key(&self.folders[i].tree.root)
        {
            return;
        }
        if let Err(e) = self.folders[i].tree.reveal(path) {
            self.status = e.to_string();
        }
        self.scroll_to_document(i, path);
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
        self.folders.remove(i);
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
                dirty.push((t.doc.path().to_owned(), t.local_edits));
            }
        }
        if dirty.is_empty() {
            self.finish_close_folder(&root, &dirty, false, w, c);
            return;
        }
        let names = dirty
            .iter()
            .map(|(p, _)| p.strip_prefix(&root).unwrap_or(p).display().to_string())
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
        dialogs::run_in(w, c, dialog, move |s, result, w, c| {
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
        confirmed: &[(PathBuf, u64)],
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
                && !confirmed.iter().any(|(p, rev)| {
                    p == self.tabs[i].doc.path() && *rev == self.tabs[i].local_edits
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
                self.write_tab(i, None, text.as_ref(), c);
                if self.tabs[i].dirty {
                    return;
                }
            }
        }
        // Complete fallible draft cleanup before removing any tabs.
        for &i in &indices {
            if let Some(draft) = &self.tabs[i].draft {
                if let Err(e) = DraftStore::remove(draft) {
                    self.status = e.to_string();
                    c.notify();
                    return;
                }
                self.tabs[i].draft = None;
            }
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

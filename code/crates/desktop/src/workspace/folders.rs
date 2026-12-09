use super::*;
use titora_core::SavedFolder;

pub(super) struct Folder {
    pub tree: Tree,
    index: Option<Arc<FileIndex>>,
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
            expanded: self.tree.expanded_paths(),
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

    pub(super) fn add_folder(&mut self, tree: Tree, automatic: bool) -> usize {
        let i = self.register_folder(tree, automatic);
        self.scope_folder(i);
        self.folders[i].collapsed = false;
        if !automatic {
            self.scope_index();
        }
        i
    }

    pub(super) fn register_folder(&mut self, tree: Tree, automatic: bool) -> usize {
        if let Some(i) = self.folders.iter().position(|f| f.tree.root == tree.root) {
            self.folders[i].automatic &= automatic;
            i
        } else {
            self.folders.push(Folder {
                tree,
                index: None,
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

    pub(super) fn reveal_document(&mut self, path: &Path) {
        let i = match self.owner(path) {
            Some(i) => i,
            None => {
                let Some(tree) = path.parent().and_then(|p| Tree::open(p).ok()) else {
                    return;
                };
                self.add_folder(tree, true)
            }
        };
        self.scope_folder(i);
        self.folders[i].collapsed = false;
        if let Err(e) = self.folders[i].tree.reveal(path) {
            self.status = e.to_string();
        }
        let mut row = 0;
        for (j, folder) in self.folders.iter().enumerate() {
            row += 1;
            if folder.collapsed {
                continue;
            }
            let entries = folder.tree.visible();
            if j == i {
                if let Some(offset) = entries.iter().position(|(entry, _, _)| entry.path == path) {
                    self.directory_scroll.scroll_to_item(row + offset);
                }
                break;
            }
            row += entries.len();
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
            self.reveal_document(&path);
        }
        self.focus_document(w, c);
        self.save_session(c);
        c.notify();
    }
}

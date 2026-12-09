use crate::external::DirectoryHandle;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Eq, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub directory: bool,
}

pub struct Tree {
    pub root: PathBuf,
    handles: BTreeMap<PathBuf, DirectoryHandle>,
    expanded: BTreeMap<PathBuf, Arc<[Entry]>>,
}

impl Tree {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let mut tree = Self {
            root: root.clone(),
            handles: BTreeMap::new(),
            expanded: BTreeMap::new(),
        };
        tree.toggle(&root)?;
        Ok(tree)
    }

    pub fn toggle(&mut self, path: &Path) -> io::Result<()> {
        if self.expanded.remove(path).is_some() {
            self.handles.remove(path);
            return Ok(());
        }
        if !path.starts_with(&self.root) || !path.canonicalize()?.starts_with(&self.root) {
            return Err(io::Error::other(crate::i18n::tr("目录已移出工作区")));
        }
        let entries = read_children(path)?;
        if let Ok(handle) = DirectoryHandle::open(path) {
            self.handles.insert(path.into(), handle);
        }
        self.expanded.insert(path.into(), entries.into());
        Ok(())
    }

    pub fn expand(&mut self, path: &Path) -> io::Result<()> {
        if self.expanded.contains_key(path) {
            self.refresh_directory(path)
        } else {
            self.toggle(path)
        }
    }

    pub fn reveal(&mut self, file: &Path) -> io::Result<()> {
        let Some(parent) = file.parent() else {
            return Ok(());
        };
        let Ok(relative) = parent.strip_prefix(&self.root) else {
            return Ok(());
        };
        let mut path = self.root.clone();
        for component in relative.components() {
            path.push(component);
            if !self.expanded.contains_key(&path) {
                self.toggle(&path)?;
            }
        }
        if self
            .expanded
            .get(parent)
            .is_some_and(|entries| !entries.iter().any(|e| e.path == file))
        {
            self.refresh_directory(parent)?;
        }
        Ok(())
    }

    pub fn expanded_paths(&self) -> Vec<PathBuf> {
        self.expanded
            .keys()
            .filter_map(|path| path.strip_prefix(&self.root).ok())
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_owned)
            .collect()
    }

    /// Re-expand surviving directories in parent-first order, within this tree.
    pub fn restore_expanded(&mut self, saved: &[PathBuf]) -> Vec<String> {
        let mut errors = Vec::new();
        let mut paths = saved.to_vec();
        paths.sort();
        paths.dedup();
        for relative in paths {
            let path = self.root.join(relative);
            if path
                .parent()
                .and_then(|p| self.expanded.get(p))
                .is_some_and(|children| {
                    children
                        .iter()
                        .any(|child| child.directory && child.path == path)
                })
                && !self.expanded.contains_key(&path)
                && let Err(error) = self.toggle(&path)
            {
                errors.push(format!("{}：{error}", path.display()));
            }
        }
        errors
    }

    /// Update an expanded parent after a write, leaving collapsed directories lazy.
    pub fn file_created(&mut self, file: &Path) -> io::Result<()> {
        if let Some(parent) = file.parent() {
            self.refresh_directory(parent)?;
        }
        Ok(())
    }
    pub fn refresh_directory(&mut self, directory: &Path) -> io::Result<()> {
        if let Some(children) = self.expanded.get_mut(directory) {
            *children = read_children(directory)?.into();
        }
        Ok(())
    }

    pub(crate) fn reconcile(&mut self, catalog: &BTreeMap<PathBuf, Arc<[Entry]>>) -> bool {
        let mut changed = false;
        // Reattach expanded branches to the same directory after a move, including their descendants.
        let moves: Vec<_> = self
            .handles
            .iter()
            .filter(|(p, _)| *p != &self.root)
            .filter_map(|(p, h)| {
                let new = h.location()?;
                (new != *p && catalog.contains_key(&new) && h.still_at(&new))
                    .then(|| (p.clone(), new))
            })
            .collect();
        let branches: Vec<_> = moves
            .into_iter()
            .filter_map(|(old, new)| {
                self.expanded.remove(&old)?;
                Some((new, self.handles.remove(&old)?))
            })
            .collect();
        for (new, handle) in branches {
            self.expanded.insert(new.clone(), catalog[&new].clone());
            self.handles.insert(new, handle);
            changed = true;
        }
        self.expanded.retain(|path, entries| {
            if let Some(current) = catalog.get(path) {
                if !Arc::ptr_eq(current, entries) {
                    changed |= entries.as_ref() != current.as_ref();
                    *entries = current.clone();
                }
                true
            } else if path == &self.root {
                changed |= !entries.is_empty();
                *entries = Arc::from([]);
                true
            } else {
                changed = true;
                false
            }
        });
        self.handles
            .retain(|path, _| self.expanded.contains_key(path));
        for path in self.expanded.keys().filter(|p| catalog.contains_key(*p)) {
            if !self.handles.get(path).is_some_and(|h| h.still_at(path))
                && let Ok(handle) = DirectoryHandle::open(path)
            {
                self.handles.insert(path.clone(), handle);
            }
        }
        changed
    }
    pub fn visible(&self) -> Vec<(&Entry, usize, bool)> {
        let mut rows = Vec::new();
        self.descendants(&self.root, 0, &mut rows);
        rows
    }

    fn descendants<'a>(
        &'a self,
        path: &Path,
        depth: usize,
        rows: &mut Vec<(&'a Entry, usize, bool)>,
    ) {
        if let Some(entries) = self.expanded.get(path) {
            for entry in entries.iter() {
                rows.push((entry, depth, self.expanded.contains_key(&entry.path)));
                if entry.directory {
                    self.descendants(&entry.path, depth + 1, rows);
                }
            }
        }
    }
}

fn read_children(path: &Path) -> io::Result<Vec<Entry>> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::other(crate::i18n::tr(
            "目录已移动或不再是普通目录",
        )));
    }
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        let item = item?;
        entries.push(Entry {
            path: item.path(),
            directory: item.file_type()?.is_dir(),
        });
    }
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(entries)
}

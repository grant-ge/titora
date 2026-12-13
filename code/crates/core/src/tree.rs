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

struct RowSpan {
    start: usize,
    depth: usize,
    entries: Arc<[Entry]>,
    range: std::ops::Range<usize>,
}

pub struct Tree {
    pub root: PathBuf,
    rows: std::sync::OnceLock<Vec<RowSpan>>,
    handles: BTreeMap<PathBuf, DirectoryHandle>,
    // Keep expansion preferences but no handles or entry lists below collapsed nodes.
    dormant: BTreeMap<PathBuf, Vec<PathBuf>>,
    expanded: BTreeMap<PathBuf, Arc<[Entry]>>,
}

impl Tree {
    pub fn open(root: &Path) -> io::Result<Self> {
        Self::open_checked(root, &|| Ok(()))
    }

    pub fn open_checked(root: &Path, check: &dyn Fn() -> io::Result<()>) -> io::Result<Self> {
        check()?;
        let root = root.canonicalize()?;
        let mut tree = Self::pending(root.clone());
        tree.toggle_checked(&root, check)?;
        Ok(tree)
    }

    pub fn pending(root: PathBuf) -> Self {
        Self {
            root,
            rows: Default::default(),
            handles: Default::default(),
            dormant: Default::default(),
            expanded: Default::default(),
        }
    }
    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded.contains_key(path)
    }

    pub fn install_listing(&mut self, mut listing: Self) {
        let branch = &listing.root;
        if branch != &self.root
            && !branch.parent().is_some_and(|p| {
                self.expanded.get(p).is_some_and(|rows| {
                    rows.iter()
                        .any(|entry| entry.directory && &entry.path == branch)
                })
            })
        {
            return;
        }
        self.rows.take();
        self.dormant.remove(branch);
        self.handles.append(&mut listing.handles);
        self.expanded.append(&mut listing.expanded);
    }

    pub fn toggle(&mut self, path: &Path) -> io::Result<()> {
        self.toggle_checked(path, &|| Ok(()))
    }
    fn toggle_checked(
        &mut self,
        path: &Path,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        check()?;
        self.rows.take();
        if self.expanded.remove(path).is_some() {
            let mut hidden = Vec::new();
            self.expanded.retain(|key, _| {
                if let Ok(sub) = key.strip_prefix(path) {
                    hidden.push(sub.to_owned());
                    false
                } else {
                    true
                }
            });
            self.handles.retain(|key, _| !key.starts_with(path));
            if !hidden.is_empty() {
                self.dormant.insert(path.into(), hidden);
            }
            return Ok(());
        }
        if !path.starts_with(&self.root) || !path.canonicalize()?.starts_with(&self.root) {
            return Err(io::Error::other(crate::i18n::tr("目录已移出工作区")));
        }
        let entries = read_children(path, check)?;
        if let Ok(handle) = DirectoryHandle::open(path) {
            self.handles.insert(path.into(), handle);
        }
        self.expanded.insert(path.into(), entries.into());
        if let Some(saved) = self.dormant.remove(path) {
            let saved = saved
                .into_iter()
                .filter_map(|sub| {
                    path.join(sub)
                        .strip_prefix(&self.root)
                        .ok()
                        .map(Path::to_owned)
                })
                .collect::<Vec<_>>();
            self.restore_expanded(&saved);
        }
        Ok(())
    }

    pub fn expand(&mut self, path: &Path) -> io::Result<()> {
        if self.expanded.contains_key(path) {
            self.refresh_directory(path)
        } else {
            self.toggle(path)
        }
    }

    /// Find the next listing needed for a reveal without touching the filesystem.
    pub fn missing_listing(&self, file: &Path) -> Option<PathBuf> {
        let parent = file.parent()?;
        let relative = parent.strip_prefix(&self.root).ok()?;
        let mut path = self.root.clone();
        for part in relative.components() {
            let Some(rows) = self.expanded.get(&path) else {
                return Some(path);
            };
            let child = path.join(part);
            if !rows.iter().any(|r| r.directory && r.path == child) {
                return Some(path);
            }
            path = child;
        }
        if self
            .expanded
            .get(parent)
            .is_some_and(|rows| rows.iter().any(|e| e.path == file))
        {
            None
        } else {
            Some(path)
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

    pub fn remembered_children(&self, path: &Path) -> Option<&[PathBuf]> {
        self.dormant.get(path).map(Vec::as_slice)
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
        self.restore_checked(saved, &|| Ok(()))
    }
    pub fn restore_checked(
        &mut self,
        saved: &[PathBuf],
        check: &dyn Fn() -> io::Result<()>,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        let mut paths = saved.to_vec();
        paths.sort();
        paths.dedup();
        for relative in paths {
            if check().is_err() {
                break;
            }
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
                && let Err(error) = self.toggle_checked(&path, check)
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
            *children = read_children(directory, &|| Ok(()))?.into();
            self.rows.take();
        }
        Ok(())
    }

    pub(crate) fn catalog_paths(&self) -> Vec<PathBuf> {
        // Resolve possible moves outside the catalog lock.
        self.expanded
            .keys()
            .cloned()
            .chain(self.handles.values().filter_map(|h| h.location()))
            .collect()
    }

    pub(crate) fn reconcile(&mut self, catalog: &BTreeMap<PathBuf, Arc<[Entry]>>) -> bool {
        let mut changed = false;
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
        if changed {
            self.rows.take();
        }
        changed
    }
    // A flat 100,000-file folder occupies one span. Expanded branches split
    // the parent's immutable listing without duplicating filenames.
    fn spans(&self) -> &[RowSpan] {
        self.rows.get_or_init(|| {
            let mut spans = Vec::new();
            let mut start = 0;
            let Some(root) = self.expanded.get(&self.root) else {
                return spans;
            };
            let mut stack = vec![(root, 0, 0)];
            while let Some((entries, from, depth)) = stack.pop() {
                if from == entries.len() {
                    continue;
                }
                let branch = if self.expanded.len() > 1 {
                    entries[from..]
                        .iter()
                        .take_while(|entry| entry.directory)
                        .enumerate()
                        .find_map(|(i, entry)| {
                            self.expanded
                                .get(&entry.path)
                                .map(|children| (from + i, children))
                        })
                } else {
                    None
                };
                let end = branch.map_or(entries.len(), |(index, _)| index + 1);
                spans.push(RowSpan {
                    start,
                    depth,
                    entries: entries.clone(),
                    range: from..end,
                });
                start += end - from;
                if let Some((_, children)) = branch {
                    stack.push((entries, end, depth));
                    stack.push((children, 0, depth + 1));
                }
            }
            spans
        })
    }
    pub fn visible_count(&self) -> usize {
        self.spans().last().map_or(0, |s| s.start + s.range.len())
    }
    pub fn visible_at(&self, row: usize) -> Option<(&Entry, usize, bool)> {
        let spans = self.spans();
        let span = spans.get(spans.partition_point(|s| s.start <= row).checked_sub(1)?)?;
        let index = span.range.start + (row - span.start);
        if index >= span.range.end {
            return None;
        }
        let entry = &span.entries[index];
        Some((entry, span.depth, self.is_expanded(&entry.path)))
    }
    pub fn visible_file_index(&self, path: &Path) -> Option<usize> {
        self.spans().iter().find_map(|span| {
            let rows = &span.entries[span.range.clone()];
            if rows.first()?.path.parent() != path.parent() {
                return None;
            }
            let i = rows
                .binary_search_by(|e| {
                    if e.directory {
                        std::cmp::Ordering::Less
                    } else {
                        e.path.as_path().cmp(path)
                    }
                })
                .ok()?;
            Some(span.start + i)
        })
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

fn read_children(path: &Path, check: &dyn Fn() -> io::Result<()>) -> io::Result<Vec<Entry>> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::other(crate::i18n::tr(
            "目录已移动或不再是普通目录",
        )));
    }
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        check()?;
        let item = item?;
        entries.push(Entry {
            path: item.path(),
            directory: item.file_type()?.is_dir(),
        });
    }
    check()?;
    // All entries have the same parent. Native string comparison preserves
    // sibling order without parsing the common path components on every comparison.
    entries.sort_unstable_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.path.as_os_str().cmp(b.path.as_os_str()))
    });
    Ok(entries)
}

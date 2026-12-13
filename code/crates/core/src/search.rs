mod monitor;
mod usage;
use crate::{Entry, Tree};
use std::{
    collections::{BTreeMap, BinaryHeap},
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
pub use usage::IndexUsage;
pub(crate) use usage::SearchScratch;

/// Holds only names relative to one folder. Dropping the handle cancels its scan.
pub struct FileIndex {
    markdown_cache: Arc<std::sync::Mutex<crate::folder_search::MarkdownCache>>,
    scratch: Arc<SearchScratch>,
    root: PathBuf,
    state: Arc<RwLock<Entries>>,
    cancelled: Arc<AtomicBool>,
    wake: mpsc::SyncSender<()>,
}

#[derive(Default)]
struct Entries {
    notified: BTreeMap<PathBuf, std::collections::BTreeSet<PathBuf>>,
    directories: BTreeMap<PathBuf, Arc<[Entry]>>,
    files: BTreeMap<PathBuf, String>,
    skipped: usize,
    finished: bool,
    revision: u64,
}

#[derive(Default)]
pub struct SearchResults {
    pub paths: Vec<PathBuf>,
    pub total: usize,
    pub skipped: usize,
    pub finished: bool,
    pub revision: u64,
}

impl FileIndex {
    pub fn start(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        fs::read_dir(&root)?;
        let state = Arc::new(RwLock::new(Entries::default()));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (wake, receiver) = mpsc::sync_channel(1);
        let index = Self {
            markdown_cache: Arc::default(),
            scratch: Arc::default(),
            root: root.clone(),
            state: state.clone(),
            cancelled: cancelled.clone(),
            wake: wake.clone(),
        };
        thread::Builder::new()
            .name("titora-file-index".into())
            .spawn(move || monitor::run(root, state, cancelled, wake, receiver))?;
        Ok(index)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }

    pub fn refresh(&self) {
        let _ = self.wake.try_send(());
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn file_created(&self, path: &Path) {
        if let Ok(relative) = path.strip_prefix(&self.root)
            && path.is_file()
            && let Some(parent) = path.parent()
        {
            let mut state = self.state.write().unwrap();
            state
                .notified
                .entry(parent.into())
                .or_default()
                .insert(relative.into());
            state.files.insert(relative.into(), search_key(relative));
            state.revision += 1;
        }
    }

    /// Bring the expanded tree to the same directory snapshot as quick open.
    pub fn sync_tree(&self, tree: &mut Tree) -> bool {
        self.try_sync_tree(tree).unwrap_or(false)
    }

    /// A busy catalog is retried on the next UI tick. Never stall a frame
    /// waiting for the index worker to publish a large changed directory.
    pub fn try_sync_tree(&self, tree: &mut Tree) -> Option<bool> {
        if self.root != tree.root {
            return Some(false);
        }
        let paths = tree.catalog_paths();
        let snapshot = {
            let state = self.state.try_read().ok()?;
            if !state.finished {
                return Some(false);
            }
            paths
                .into_iter()
                .filter_map(|path| {
                    state
                        .directories
                        .get(&path)
                        .map(|rows| (path, rows.clone()))
                })
                .collect()
        };
        Some(tree.reconcile(&snapshot))
    }

    /// Take one complete catalog for a background content search.
    pub fn document_paths(&self) -> Option<(Vec<PathBuf>, usize)> {
        self.document_paths_in(&Default::default())
    }

    pub fn document_paths_in(
        &self,
        excluded: &crate::preferences::SearchExclusions,
    ) -> Option<(Vec<PathBuf>, usize)> {
        let state = self.state.read().unwrap();
        state.finished.then(|| {
            (
                state
                    .files
                    .keys()
                    .filter(|p| crate::folder_search::supported(p) && !excluded.excludes_file(p))
                    .cloned()
                    .collect(),
                state.skipped,
            )
        })
    }

    pub fn try_revision(&self) -> Option<u64> {
        self.state.try_read().ok().map(|s| s.revision)
    }
    pub fn revision(&self) -> u64 {
        self.state.read().unwrap().revision
    }

    pub fn search(&self, query: &str, limit: usize) -> SearchResults {
        let state = self.state.read().unwrap();
        let query = query.trim().replace('\\', "/").to_lowercase();
        let mut best = BinaryHeap::new();
        let mut total = 0;
        for (path, key) in &state.files {
            let name = key.rsplit('/').next().unwrap_or(key);
            let rank = if name == query || key == &query {
                0
            } else if name.starts_with(&query) {
                1
            } else if name.contains(&query) {
                2
            } else if key.contains(&query) {
                3
            } else {
                continue;
            };
            total += 1;
            best.push((rank, key.len(), path));
            if best.len() > limit {
                best.pop();
            }
        }
        SearchResults {
            paths: best
                .into_sorted_vec()
                .into_iter()
                .map(|(_, _, path)| path.clone())
                .collect(),
            total,
            skipped: state.skipped,
            finished: state.finished,
            revision: state.revision,
        }
    }
}

impl Drop for FileIndex {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn search_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
        .to_lowercase()
}

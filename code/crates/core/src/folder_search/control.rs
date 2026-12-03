use std::{
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicU8, Ordering},
    },
};

pub(crate) trait Monitor {
    fn markdown_cache(&self) -> Option<&super::CacheSession> {
        None
    }
    fn scratch_directory(&self) -> std::io::Result<Option<std::sync::Arc<tempfile::TempDir>>> {
        Ok(None)
    }
    fn cancelled(&self) -> bool;
    /// May park the search worker. Call only outside shared native-library locks.
    fn checkpoint(&self) -> bool {
        self.cancelled()
    }
    fn position(&self, _completed: usize, _total: usize, _current: Option<&Path>) {}
}

impl<F: Fn() -> bool> Monitor for F {
    fn cancelled(&self) -> bool {
        self()
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct SearchProgress {
    pub completed: usize,
    pub total: usize,
    pub current: Option<PathBuf>,
    pub pause_requested: bool,
    pub paused: bool,
}

const RUNNING: u8 = 0;
const REQUESTED: u8 = 1;
const PAUSED: u8 = 2;
const CANCELLED: u8 = 3;

#[derive(Default)]
pub struct SearchControl {
    cache: Option<super::CacheSession>,
    scratch: Option<std::sync::Arc<crate::search::SearchScratch>>,
    state: AtomicU8,
    progress: Mutex<SearchProgress>,
    wake: Condvar,
}

impl SearchControl {
    pub(crate) fn for_workspace(
        scratch: std::sync::Arc<crate::search::SearchScratch>,
        cache: std::sync::Arc<Mutex<super::MarkdownCache>>,
    ) -> Self {
        Self {
            cache: Some(super::CacheSession::new(cache)),
            scratch: Some(scratch),
            ..Default::default()
        }
    }
    pub fn progress(&self) -> SearchProgress {
        let locked = self.progress.lock().unwrap();
        let mut snapshot = locked.clone();
        match self.state.load(Ordering::Acquire) {
            REQUESTED => snapshot.pause_requested = true,
            PAUSED => snapshot.paused = true,
            _ => {}
        }
        snapshot
    }

    pub fn toggle_pause(&self) {
        let _guard = self.progress.lock().unwrap();
        let next = match self.state.load(Ordering::Relaxed) {
            RUNNING => REQUESTED,
            REQUESTED | PAUSED => RUNNING,
            _ => return,
        };
        self.state.store(next, Ordering::Release);
        self.wake.notify_all();
    }

    pub fn cancel(&self) {
        let _guard = self.progress.lock().unwrap();
        self.state.store(CANCELLED, Ordering::Release);
        self.wake.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == CANCELLED
    }

    pub fn wait_if_paused(&self) -> bool {
        match self.state.load(Ordering::Acquire) {
            RUNNING => return false,
            CANCELLED => return true,
            _ => {}
        }
        let mut guard = self.progress.lock().unwrap();
        while matches!(self.state.load(Ordering::Relaxed), REQUESTED | PAUSED) {
            self.state.store(PAUSED, Ordering::Release);
            guard = self.wake.wait(guard).unwrap();
        }
        self.is_cancelled()
    }
}

impl Monitor for SearchControl {
    fn markdown_cache(&self) -> Option<&super::CacheSession> {
        self.cache.as_ref()
    }
    fn scratch_directory(&self) -> std::io::Result<Option<std::sync::Arc<tempfile::TempDir>>> {
        self.scratch.as_ref().map(|s| s.directory()).transpose()
    }
    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }
    fn checkpoint(&self) -> bool {
        self.wait_if_paused()
    }
    fn position(&self, completed: usize, total: usize, current: Option<&Path>) {
        let mut progress = self.progress.lock().unwrap();
        progress.completed = completed;
        progress.total = total;
        progress.current = current.map(Path::to_owned);
    }
}

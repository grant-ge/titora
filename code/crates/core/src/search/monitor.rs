//! Re-read changed directory listings. An idle pass stats directories, never document bodies.
use super::*;
use std::{
    collections::{BTreeSet, VecDeque},
    time::{Duration, Instant, SystemTime},
};

// Bound concurrent disk walks across roots. Waiting and idle watchers do not
// hold permits, and cancellation never waits for the worker on the UI thread.
static ACTIVE: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static READY: std::sync::Condvar = std::sync::Condvar::new();
struct ScanPermit;
impl ScanPermit {
    fn acquire(stop: &AtomicBool) -> Option<Self> {
        let mut n = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= 2 && !stop.load(Ordering::Acquire) {
            n = READY
                .wait_timeout(n, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        if stop.load(Ordering::Acquire) {
            return None;
        }
        *n += 1;
        Some(Self)
    }
}
impl Drop for ScanPermit {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        READY.notify_one();
    }
}

#[derive(Default)]
struct Changes {
    all: bool,
    dirs: BTreeSet<PathBuf>,
}
impl Changes {
    fn note(&mut self, event: notify::Result<notify::Event>) {
        let Ok(event) = event else {
            self.all = true;
            return;
        };
        if event.need_rescan() || event.paths.is_empty() {
            self.all = true;
            return;
        }
        for path in event.paths {
            if self.dirs.len() >= 512 {
                self.all = true;
                break;
            }
            if let Some(parent) = path.parent() {
                self.dirs.insert(parent.to_owned());
            }
            self.dirs.insert(path);
        }
    }
}

struct Memo {
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    audit: Instant,
    subdirs: Vec<PathBuf>,
}

pub(super) fn run(
    root: PathBuf,
    state: Arc<RwLock<Entries>>,
    stop: Arc<AtomicBool>,
    signal: mpsc::SyncSender<()>,
    wake: mpsc::Receiver<()>,
) {
    use notify::{RecursiveMode, Watcher};
    let changes = Arc::new(std::sync::Mutex::new(Changes::default()));
    let queued = changes.clone();
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if !matches!(&event,Ok(e) if matches!(e.kind,notify::EventKind::Access(_))) {
            queued.lock().unwrap_or_else(|e| e.into_inner()).note(event);
            let _ = signal.try_send(());
        }
    })
    .ok()
    .and_then(|mut watcher| {
        watcher.watch(&root, RecursiveMode::Recursive).ok()?;
        Some(watcher)
    });
    let mut known = BTreeMap::<PathBuf, Memo>::new();
    let mut initial = true;
    let mut last_audit = Instant::now();
    loop {
        let Some(permit) = ScanPermit::acquire(&stop) else {
            return;
        };
        let dirty = std::mem::take(&mut *changes.lock().unwrap_or_else(|e| e.into_inner()));
        let full = initial
            || dirty.all
            || dirty.dirs.is_empty()
            || last_audit.elapsed() >= Duration::from_secs(60);
        if full {
            last_audit = Instant::now();
        }
        let mut pending = VecDeque::from([root.clone()]);
        let mut seen = BTreeSet::new();
        let mut skipped = 0;
        let mut changed_dirs = vec![];
        while let Some(dir) = pending.pop_front() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let touched = dirty.dirs.contains(&dir);
            if !full
                && !touched
                && let Some(memo) = known.get(&dir)
                && Instant::now() < memo.audit
            {
                seen.insert(dir);
                pending.extend(memo.subdirs.iter().cloned());
                continue;
            }
            let metadata = match fs::symlink_metadata(&dir) {
                Ok(m) if m.is_dir() => m,
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    skipped += 1;
                    seen.extend(known.keys().filter(|p| p.starts_with(&dir)).cloned());
                    continue;
                }
                _ => {
                    skipped += 1;
                    continue;
                }
            };
            seen.insert(dir.clone());
            let modified = metadata.modified().ok();
            let created = metadata.created().ok();
            if let Some(memo) = known.get(&dir)
                && !touched
                && !dirty.all
                && modified.is_some()
                && memo.modified == modified
                && memo.created == created
                && Instant::now() < memo.audit
            {
                pending.extend(memo.subdirs.iter().cloned());
                continue;
            }
            let mut listing = Vec::new();
            let mut searchable = Vec::new();
            let mut subdirs = Vec::new();
            let items = match fs::read_dir(&dir) {
                Ok(it) => it,
                Err(_) => {
                    skipped += 1;
                    if let Some(m) = known.get(&dir) {
                        pending.extend(m.subdirs.iter().cloned());
                    }
                    continue;
                }
            };
            let mut complete = true;
            for item in items {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let Ok((path, kind)) = item.and_then(|e| Ok((e.path(), e.file_type()?))) else {
                    skipped += 1;
                    complete = false;
                    continue;
                };
                if kind.is_dir() {
                    subdirs.push(path.clone());
                } else if kind.is_file() || (kind.is_symlink() && path.is_file()) {
                    searchable.push(path.strip_prefix(&root).unwrap().to_path_buf());
                    if initial && searchable.len().is_multiple_of(256) {
                        let mut data = state.write().unwrap();
                        for p in &searchable[searchable.len() - 256..] {
                            data.files.insert(p.clone(), search_key(p));
                            data.notified
                                .entry(dir.clone())
                                .or_default()
                                .insert(p.clone());
                        }
                        data.revision += 1;
                    }
                }
                listing.push(Entry {
                    path,
                    directory: kind.is_dir(),
                });
            }
            if !complete {
                if let Some(m) = known.get(&dir) {
                    pending.extend(m.subdirs.iter().cloned());
                }
                continue;
            }
            if stop.load(Ordering::Acquire) {
                return;
            }
            listing.sort_by(|a, b| {
                b.directory
                    .cmp(&a.directory)
                    .then_with(|| a.path.cmp(&b.path))
            });
            pending.extend(subdirs.iter().cloned());
            let audit = known.get(&dir).map_or_else(
                || {
                    // Spread periodic checks on filesystems with coarse or stale directory timestamps.
                    use std::hash::{Hash, Hasher};
                    let mut hash = std::collections::hash_map::DefaultHasher::new();
                    dir.hash(&mut hash);
                    Instant::now() + Duration::from_secs(30 + hash.finish() % 30)
                },
                |_| Instant::now() + Duration::from_secs(60),
            );
            known.insert(
                dir.clone(),
                Memo {
                    modified,
                    created,
                    subdirs,
                    audit,
                },
            );
            if stop.load(Ordering::Acquire) {
                return;
            }
            if initial {
                publish(&mut state.write().unwrap(), &root, dir, listing, searchable);
            } else {
                changed_dirs.push((dir, listing, searchable));
            }
        }
        let removed: Vec<_> = known
            .keys()
            .filter(|p| !seen.contains(*p))
            .cloned()
            .collect();
        {
            let mut data = state.write().unwrap();
            for (dir, listing, searchable) in changed_dirs {
                publish(&mut data, &root, dir, listing, searchable);
            }
            let vanished: Vec<_> = data
                .notified
                .keys()
                .filter(|d| !seen.contains(*d) && !d.is_dir())
                .cloned()
                .collect();
            for dir in vanished {
                for path in data.notified.remove(&dir).unwrap() {
                    data.files.remove(&path);
                }
                data.revision += 1;
            }
            for dir in removed {
                known.remove(&dir);
                if let Some(entries) = data.directories.remove(&dir) {
                    for entry in entries.iter().filter(|e| !e.directory) {
                        data.files.remove(entry.path.strip_prefix(&root).unwrap());
                    }
                    data.revision += 1;
                }
            }
            if !data.finished || data.skipped != skipped {
                data.finished = true;
                data.skipped = skipped;
                data.revision += 1;
            }
        }
        drop(permit);
        initial = false;
        // Small trees and disappeared roots are cheap to reconcile; keep the
        // fallback live if the OS loses a subscription on rename or disconnect.
        let idle = if watcher.is_some() && known.len() > 32 {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(2)
        };
        if wake.recv_timeout(idle) == Err(mpsc::RecvTimeoutError::Disconnected) {
            return;
        }
    }
}
fn publish(
    data: &mut Entries,
    root: &Path,
    dir: PathBuf,
    listing: Vec<Entry>,
    searchable: Vec<PathBuf>,
) {
    let mut changed = false;
    let included: BTreeSet<_> = searchable.iter().map(PathBuf::as_path).collect();
    if let Some(previous) = data.directories.get(&dir).cloned() {
        for entry in previous.iter().filter(|e| !e.directory) {
            let relative = entry.path.strip_prefix(root).unwrap();
            if !included.contains(relative) && data.files.remove(relative).is_some() {
                changed = true;
            }
        }
    }
    if let Some(immediate) = data.notified.remove(&dir) {
        changed = true;
        for relative in immediate {
            if !included.contains(relative.as_path()) && data.files.remove(&relative).is_some() {
                changed = true;
            }
        }
    }
    if !data
        .directories
        .get(&dir)
        .is_some_and(|entries| entries.as_ref() == listing.as_slice())
    {
        data.directories.insert(dir, listing.into());
        changed = true;
    }
    for path in searchable {
        if let std::collections::btree_map::Entry::Vacant(slot) = data.files.entry(path) {
            let key = search_key(slot.key());
            slot.insert(key);
            changed = true;
        }
    }
    if changed {
        data.revision += 1;
    }
}

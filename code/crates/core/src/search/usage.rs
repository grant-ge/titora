//! Count the current catalog without reading document bodies.
use super::*;
use std::{mem::size_of, sync::Mutex};
use tempfile::TempDir;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct IndexUsage {
    pub revision: u64,
    pub finished: bool,
    pub files: usize,
    pub directories: usize,
    pub candidates: usize,
    pub skipped: usize,
    /// Entries, stored paths and normalized keys. Excludes allocator and watcher overhead.
    pub estimated_catalog_bytes: usize,
}

#[derive(Default)]
pub(crate) struct SearchScratch(Mutex<Option<Arc<TempDir>>>);

impl SearchScratch {
    pub(crate) fn directory(&self) -> io::Result<Arc<TempDir>> {
        let mut dir = self.0.lock().unwrap();
        if let Some(dir) = dir.as_ref() {
            return Ok(dir.clone());
        }
        let created = Arc::new(
            tempfile::Builder::new()
                .prefix("docone-search-")
                .tempdir()?,
        );
        *dir = Some(created.clone());
        Ok(created)
    }

    fn bytes(&self) -> io::Result<u64> {
        let Some(dir) = self.0.lock().unwrap().clone() else {
            return Ok(0);
        };
        let mut bytes = 0;
        for entry in fs::read_dir(dir.path())? {
            match entry.and_then(|e| e.metadata()) {
                Ok(meta) if meta.is_file() => bytes += meta.len(),
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
        }
        Ok(bytes)
    }
}

impl FileIndex {
    pub fn search_control(&self) -> crate::folder_search::SearchControl {
        crate::folder_search::SearchControl::for_workspace(
            self.scratch.clone(),
            self.markdown_cache.clone(),
        )
    }

    /// Cached file versions and estimated bytes for summary entries at allocated capacity.
    pub fn markdown_cache_usage(&self) -> (usize, usize) {
        self.markdown_cache.lock().unwrap().usage()
    }

    pub fn clear_markdown_cache(&self) {
        self.markdown_cache.lock().unwrap().clear();
    }

    /// Logical lengths of live source snapshots created by searches in this workspace.
    pub fn search_snapshot_bytes(&self) -> io::Result<u64> {
        self.scratch.bytes()
    }

    pub fn usage(&self, excluded: &crate::preferences::SearchExclusions) -> IndexUsage {
        let state = self.state.read().unwrap();
        let mut bytes = size_of::<Entries>();
        let mut candidates = 0;
        for (path, key) in &state.files {
            bytes += size_of::<(PathBuf, String)>() + path.capacity() + key.capacity();
            if crate::folder_search::supported(path) && !excluded.excludes_file(path) {
                candidates += 1;
            }
        }
        for (path, listing) in &state.directories {
            bytes += size_of::<(PathBuf, Arc<[Entry]>)>()
                + path.capacity()
                + size_of_val(listing.as_ref());
            bytes += listing
                .iter()
                .map(|entry| entry.path.capacity())
                .sum::<usize>();
        }
        for (dir, paths) in &state.notified {
            bytes += size_of_val(dir) + dir.capacity() + size_of_val(paths);
            bytes += paths
                .iter()
                .map(|p| size_of_val(p) + p.capacity())
                .sum::<usize>();
        }
        IndexUsage {
            revision: state.revision,
            finished: state.finished,
            files: state.files.len(),
            directories: state.directories.len(),
            candidates,
            skipped: state.skipped,
            estimated_catalog_bytes: bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn samples_only_live_files_in_this_workspace_without_creating_idle_storage() -> io::Result<()> {
        let scratch = SearchScratch::default();
        assert_eq!(scratch.bytes()?, 0);
        assert!(scratch.0.lock().unwrap().is_none());
        let directory = scratch.directory()?;
        let mut first = tempfile::NamedTempFile::new_in(directory.path())?;
        let second = tempfile::NamedTempFile::new_in(directory.path())?;
        first.write_all(b"snapshot")?;
        second.as_file().set_len(4096)?;
        assert_eq!(scratch.bytes()?, 4104);
        let other = SearchScratch::default();
        let unrelated = tempfile::NamedTempFile::new_in(other.directory()?.path())?;
        unrelated.as_file().set_len(512)?;
        drop(second);
        assert_eq!(scratch.bytes()?, 8);
        drop(first);
        assert_eq!(scratch.bytes()?, 0);
        assert_eq!(other.bytes()?, 512);
        Ok(())
    }
}

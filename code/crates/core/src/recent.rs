//! Paths explicitly opened by the user. Session restoration does not add entries.
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const LIMIT: usize = 12;

#[derive(Default)]
pub struct RecentFiles {
    entries: Vec<(u64, PathBuf)>,
    latest: u64,
    cleared_through: u64,
}

impl RecentFiles {
    pub fn load(dir: &Path) -> io::Result<Self> {
        let file = match File::open(dir.join("recent.json")) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let paths: Vec<PathBuf> = serde_json::from_reader(file)?;
        let mut entries = Vec::new();
        for path in paths {
            if path.is_absolute() && !entries.iter().any(|(_, p)| p == &path) {
                entries.push(((LIMIT - entries.len()) as u64, path));
                if entries.len() == LIMIT {
                    break;
                }
            }
        }
        Ok(Self {
            entries,
            latest: LIMIT as u64,
            cleared_through: 0,
        })
    }

    pub fn paths(&self) -> impl ExactSizeIterator<Item = &Path> {
        self.entries.iter().map(|(_, p)| p.as_path())
    }

    /// PDF decoding can finish after a later document has already opened.
    pub fn request(&mut self) -> u64 {
        self.latest += 1;
        self.latest
    }

    pub fn opened(&mut self, dir: &Path, path: &Path, order: u64) -> io::Result<()> {
        if order <= self.cleared_through
            || self.entries.iter().any(|(r, p)| p == path && *r >= order)
        {
            return Ok(());
        }
        let mut next = self.entries.clone();
        next.retain(|(_, p)| p != path);
        let index = next.partition_point(|(r, _)| *r > order);
        next.insert(index, (order, path.into()));
        next.truncate(LIMIT);
        self.replace(dir, next)
    }

    pub fn forget(&mut self, dir: &Path, path: &Path) -> io::Result<()> {
        let mut next = self.entries.clone();
        next.retain(|(_, p)| p != path);
        self.replace(dir, next)
    }

    pub fn moved(&mut self, dir: &Path, old: &Path, new: &Path) -> io::Result<()> {
        let mut next = Vec::new();
        for (order, path) in &self.entries {
            let rewritten = match path.strip_prefix(old) {
                Ok(rest) if rest.as_os_str().is_empty() => new.into(),
                Ok(rest) => new.join(rest),
                Err(_) => path.clone(),
            };
            if !next.iter().any(|(_, p)| p == &rewritten) {
                next.push((*order, rewritten));
            }
        }
        self.replace(dir, next)
    }

    pub fn clear(&mut self, dir: &Path) -> io::Result<()> {
        self.replace(dir, Vec::new())?;
        self.cleared_through = self.latest;
        Ok(())
    }

    fn replace(&mut self, dir: &Path, next: Vec<(u64, PathBuf)>) -> io::Result<()> {
        if !self.paths().eq(next.iter().map(|(_, p)| p.as_path())) {
            let tmp = NamedTempFile::new_in(dir)?;
            serde_json::to_writer(
                tmp.as_file(),
                &next.iter().map(|(_, p)| p).collect::<Vec<_>>(),
            )?;
            tmp.as_file().sync_all()?;
            tmp.persist(dir.join("recent.json"))?;
        }
        self.entries = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn successful_requests_keep_their_order_after_restart_and_clear() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().canonicalize()?;
        let mut h = RecentFiles::load(&dir)?;
        let a = dir.join("北区/报价.md");
        let b = dir.join("南区/报价.md");
        let pending = h.request();
        let newest = h.request();
        h.opened(&dir, &b, newest)?;
        h.opened(&dir, &a, pending)?;
        assert_eq!(
            RecentFiles::load(&dir)?.paths().collect::<Vec<_>>(),
            [b.as_path(), a.as_path()]
        );
        let old = h.request();
        h.clear(&dir)?;
        h.opened(&dir, &a, old)?;
        assert_eq!(RecentFiles::load(&dir)?.paths().len(), 0);
        for i in 0..14 {
            let order = h.request();
            h.opened(&dir, &dir.join(format!("报价{i}.md")), order)?;
        }
        assert_eq!(h.paths().len(), LIMIT);
        assert_eq!(h.paths().last(), Some(dir.join("报价2.md").as_path()));
        let dest = dir.join("报价9.md");
        h.moved(&dir, &dir.join("报价13.md"), &dest)?;
        assert_eq!(h.paths().next(), Some(dest.as_path()));
        assert_eq!(h.paths().len(), 11);
        h.forget(&dir, &dest)?;
        assert_eq!(RecentFiles::load(&dir)?.paths().len(), 10);
        Ok(())
    }
}

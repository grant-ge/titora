//! Retire a batch with one atomic decision. A committed decision is replayable:
//! deleting an attachment can never make a discarded version recoverable again.
use super::*;
use std::collections::BTreeSet;

fn slot_name(path: &Path) -> io::Result<&str> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| io::Error::other("Invalid draft name"))?;
    if !matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("draft" | "worddraft" | "sheetdraft" | "pdfdraft")
    ) {
        return Err(io::Error::other("Invalid draft suffix"));
    }
    Ok(name)
}

impl DraftStore {
    pub fn remove(path: &Path) -> io::Result<()> {
        Self::retire(&[path])
    }

    /// Err means no slot in the batch has been touched. Once committed, cleanup
    /// failures are retried on launch and must not reverse the user's decision.
    pub fn retire(paths: &[&Path]) -> io::Result<()> {
        let Some(first) = paths.first() else {
            return Ok(());
        };
        let dir = first
            .parent()
            .ok_or_else(|| io::Error::other("Missing draft directory"))?;
        let mut names = BTreeSet::new();
        for &path in paths {
            if path.parent() != Some(dir) {
                return Err(io::Error::other("Mixed draft directories"));
            }
            match fs::symlink_metadata(path) {
                Ok(m) if !m.is_file() => return Err(io::Error::other("Invalid draft slot")),
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            names.insert(slot_name(path)?);
        }
        let mut temp = NamedTempFile::new_in(dir)?;
        let mut marker = temp.path().as_os_str().to_owned();
        marker.push(".retired");
        let marker = PathBuf::from(marker);
        temp.write_all(&serde_json::to_vec(&names)?)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(&marker)?;
        if paths.iter().all(|p| Self::unlink(p).is_ok()) {
            let _ = fs::remove_file(marker);
        }
        Ok(())
    }

    // If the process dies between replacing the original and retiring its old
    // recovery slot, recognize only this precise slot and this exact output.
    pub(crate) fn record_save(slot: &Path, source: &Path, next: [u8; 32]) -> io::Result<()> {
        let file = match crate::external::open_regular(slot) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let version = crate::external::Stamp::read(&file)?;
        let mut receipt = NamedTempFile::new_in(
            slot.parent()
                .ok_or_else(|| io::Error::other("Missing draft directory"))?,
        )?;
        receipt.write_all(&serde_json::to_vec(&(version, source, next))?)?;
        receipt.as_file().sync_all()?;
        receipt.persist(slot.with_extension("saving"))?;
        Ok(())
    }
    fn saved_slot(marker: &Path) -> io::Result<Option<PathBuf>> {
        let slot = marker.with_extension("draft");
        let (version, path, digest): (crate::external::Stamp, PathBuf, [u8; 32]) =
            serde_json::from_reader(io::BufReader::new(fs::File::open(marker)?))?;
        let current = crate::external::Stamp::read(&crate::external::open_regular(&slot)?)?;
        if version != current {
            return Ok(None);
        }
        let mut source = crate::external::open_regular(&path)?;
        let stamp = crate::external::Stamp::read(&source)?;
        if source.metadata()?.len() > crate::document::MARKDOWN_EDIT_LIMIT {
            return Ok(None);
        }
        let matches = crate::file_snapshot::digest(&mut source)? == digest
            && stamp == crate::external::Stamp::read(&source)?;
        Ok(matches.then_some(slot))
    }

    fn retirements(&self) -> io::Result<Vec<(PathBuf, Vec<PathBuf>)>> {
        let mut batches = Vec::new();
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|s| s == "saving") && entry.file_type()?.is_file() {
                // Unreadable or changed originals never authorize deleting a draft.
                if let Ok(Some(slot)) = Self::saved_slot(&path) {
                    batches.push((path, vec![slot]));
                }
                continue;
            }
            if path.extension().is_none_or(|s| s != "retired") || !entry.file_type()?.is_file() {
                continue;
            }
            // Ignore a truncated or foreign record as a whole. It must not
            // prevent access to healthy slots, or authorize a partial deletion.
            let Some(names) = fs::File::open(&path).ok().and_then(|file| {
                serde_json::from_reader::<_, Vec<String>>(io::BufReader::new(file)).ok()
            }) else {
                continue;
            };
            if !names
                .iter()
                .all(|name| slot_name(Path::new(name)).is_ok_and(|n| n == name))
            {
                continue;
            }
            let slots = names.into_iter().map(|name| self.0.join(name)).collect();
            batches.push((path, slots));
        }
        Ok(batches)
    }
    pub(super) fn retry_retired(&self) -> io::Result<()> {
        for (marker, slots) in self.retirements()? {
            if slots.iter().all(|p| Self::unlink(p).is_ok()) {
                let _ = fs::remove_file(marker);
            }
        }
        Ok(())
    }
    pub(super) fn retired_slots(&self) -> io::Result<BTreeSet<PathBuf>> {
        Ok(self
            .retirements()?
            .into_iter()
            .flat_map(|(_, slots)| slots)
            .collect())
    }
}

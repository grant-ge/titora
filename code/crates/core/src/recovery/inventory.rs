//! Recovery metadata and owned companions, without opening the original Office/PDF package.
use super::*;
use crate::external::{Stamp, open_regular};
use std::{collections::BTreeMap, ffi::OsStr, time::SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftInfo {
    pub slot: PathBuf,
    pub original: Option<PathBuf>,
    pub bytes: u64,
    pub modified: SystemTime,
    parts: std::sync::Arc<BTreeMap<PathBuf, Stamp>>,
}

#[derive(Default)]
pub struct DraftInventory {
    pub drafts: Vec<DraftInfo>,
    pub detached_bytes: u64,
    pub detached_files: usize,
}

fn owner(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?;
    let versioned = |prefix| {
        ext.strip_prefix(prefix)
            .is_some_and(|s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let kind = match ext {
        "draft" | "worddraft" | "sheetdraft" | "pdfdraft" => return Some(path.into()),
        "wordbase" => "worddraft",
        "sheetbase" => "sheetdraft",
        "pdfbase" => "pdfdraft",
        _ if versioned("wordimage-") => "worddraft",
        _ if versioned("sheetbase-") => "sheetdraft",
        _ => return None,
    };
    Some(path.with_extension(kind))
}

#[derive(Deserialize)]
struct StoredPath {
    path: PathBuf,
}

fn original_path(path: &Path) -> io::Result<PathBuf> {
    let reader = io::BufReader::new(open_regular(path)?);
    if path.extension() == Some(OsStr::new("draft")) {
        #[derive(Deserialize)]
        struct Header {
            document: StoredPath,
        }
        Ok(serde_json::from_reader::<_, Header>(reader)?.document.path)
    } else {
        Ok(serde_json::from_reader::<_, StoredPath>(reader)?.path)
    }
}

impl DraftStore {
    pub fn inventory(&self, open: &BTreeMap<PathBuf, PathBuf>) -> io::Result<DraftInventory> {
        let retired = self.retired_slots()?;
        let mut groups = BTreeMap::<PathBuf, Vec<PathBuf>>::new();
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            let path = entry.path();
            if let Some(id) = owner(&path)
                && !retired.contains(&id)
                && entry.file_type()?.is_file()
            {
                groups.entry(id).or_default().push(path);
            }
        }
        let mut inventory = DraftInventory::default();
        for (slot, files) in groups {
            let mut bytes = 0;
            let mut parts = BTreeMap::new();
            let mut modified = None;
            for path in files {
                let file = match open_regular(&path) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    other => other?,
                };
                let meta = file.metadata()?;
                bytes += meta.len();
                if path == slot {
                    modified = Some(meta.modified()?);
                }
                parts.insert(path, Stamp::read(&file)?);
            }
            if let Some(modified) = modified {
                let original = open
                    .get(&slot)
                    .cloned()
                    .or_else(|| original_path(&slot).ok());
                inventory.drafts.push(DraftInfo {
                    slot,
                    original,
                    bytes,
                    modified,
                    parts: parts.into(),
                });
            } else {
                inventory.detached_bytes += bytes;
                inventory.detached_files += parts.len();
            }
        }
        inventory
            .drafts
            .sort_by(|a, b| b.modified.cmp(&a.modified).then(a.slot.cmp(&b.slot)));
        Ok(inventory)
    }

    fn verify_selection(&self, selected: &DraftInfo) -> io::Result<()> {
        let slot = &selected.slot;
        if slot.parent() != Some(self.0.as_path()) || owner(slot).as_ref() != Some(slot) {
            return Err(io::Error::other(crate::i18n::tr("草稿不属于当前恢复目录")));
        }
        let mut parts = BTreeMap::new();
        for entry in fs::read_dir(&self.0)? {
            let path = entry?.path();
            if owner(&path).as_ref() == Some(slot) {
                parts.insert(path.clone(), Stamp::read(&open_regular(&path)?)?);
            }
        }
        if parts != *selected.parts {
            return Err(io::Error::other(crate::i18n::tr(
                "草稿已更新，请刷新后重新选择",
            )));
        }
        Ok(())
    }

    pub fn discard_selected(&self, selected: &DraftInfo) -> io::Result<()> {
        self.verify_selection(selected)?;
        Self::remove(&selected.slot)
    }

    pub fn restore_selected(&self, selected: &DraftInfo) -> io::Result<RestoredTab> {
        self.verify_selection(selected)?;
        let tab = Self::read_tab(&selected.slot)?;
        self.verify_selection(selected)?;
        Ok(tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_only_owned_files_and_invalidates_stale_confirmation() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let store = DraftStore::new(root.into())?;
        let slot = root.join("contract.worddraft");
        fs::write(&slot, br#"{"path":"/client/contract.docx","edits":{}}"#)?;
        let image = slot.with_extension(format!("wordimage-{}", "a".repeat(64)));
        let base = slot.with_extension("wordbase");
        fs::write(&image, b"jpeg")?;
        fs::write(&base, b"original")?;
        let stray = slot.with_extension("wordimage-manual");
        fs::write(&stray, b"keep")?;
        fs::write(root.join("old.sheetbase"), b"lost")?;
        let inv = store.inventory(&BTreeMap::new())?;
        assert_eq!(
            (inv.drafts.len(), inv.detached_files, inv.detached_bytes),
            (1, 1, 4)
        );
        let info = &inv.drafts[0];
        assert_eq!(info.bytes, fs::metadata(&slot)?.len() + 12);
        assert_eq!(
            info.original.as_deref(),
            Some(Path::new("/client/contract.docx"))
        );
        fs::write(&image, b"new jpeg")?;
        assert!(store.discard_selected(info).is_err());
        assert!(slot.is_file());
        store.discard_selected(&store.inventory(&BTreeMap::new())?.drafts[0])?;
        assert!(!slot.exists() && !image.exists() && !base.exists());
        assert_eq!(fs::read(stray)?, b"keep");
        Ok(())
    }
}

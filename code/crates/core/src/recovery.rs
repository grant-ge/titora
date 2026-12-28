mod inventory;
mod retirement;
use crate::{Document, RestoredTab, WordDocument, Workbook, WorkspaceFile};
pub use inventory::{DraftInfo, DraftInventory};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Serialize, Deserialize)]
pub struct Draft {
    pub document: Document,
    pub text: String,
}

#[derive(Clone)]
pub struct DraftStore(PathBuf);

pub struct PreparedDraft(NamedTempFile);
impl PreparedDraft {
    pub fn commit(self, existing: Option<&Path>) -> io::Result<PathBuf> {
        if let Some(path) = existing {
            self.0.persist(path)?;
            Ok(path.into())
        } else {
            let mut name = self.0.path().file_name().unwrap().to_owned();
            name.push(".draft");
            let path = self.0.path().with_file_name(name);
            self.0.persist_noclobber(&path)?;
            Ok(path)
        }
    }
}

impl DraftStore {
    pub fn new(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        let store = Self(directory);
        store.retry_retired()?;
        Ok(store)
    }

    /// Each editing session owns a different recovery file, even for the same document.
    pub fn checkpoint(
        &self,
        existing: Option<&Path>,
        document: &Document,
        text: &str,
    ) -> io::Result<PathBuf> {
        self.prepare_text(document, text)?.commit(existing)
    }

    pub fn prepare_text(&self, document: &Document, text: &str) -> io::Result<PreparedDraft> {
        document.require_editable()?;
        let mut file = NamedTempFile::new_in(&self.0)?;
        #[derive(Serialize)]
        struct Snapshot<'a> {
            document: &'a Document,
            text: &'a str,
        }
        let mut writer = io::BufWriter::new(file.as_file_mut());
        serde_json::to_writer(&mut writer, &Snapshot { document, text })?;
        writer.flush()?;
        drop(writer);
        file.as_file().sync_all()?;
        Ok(PreparedDraft(file))
    }

    /// Store the immutable Office package once per draft. Subsequent checkpoints
    /// replace only the edits and the original-file conflict fingerprint.
    pub fn checkpoint_word(
        &self,
        existing: Option<&Path>,
        doc: &WordDocument,
    ) -> io::Result<PathBuf> {
        self.package_checkpoint(
            existing,
            "worddraft",
            "wordbase",
            &doc.checkpoint(),
            |slot| doc.checkpoint_pictures(slot),
            |output| doc.copy_snapshot(output),
        )
    }
    pub fn checkpoint_workbook(
        &self,
        existing: Option<&Path>,
        doc: &Workbook,
    ) -> io::Result<PathBuf> {
        let draft = doc.checkpoint();
        self.package_checkpoint(
            existing,
            "sheetdraft",
            &draft.base_suffix(),
            &draft,
            |_| Ok(()),
            |output| doc.copy_snapshot(output),
        )
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub fn checkpoint_pdf(
        &self,
        existing: Option<&Path>,
        doc: &crate::PdfDocument,
    ) -> io::Result<PathBuf> {
        self.package_checkpoint(
            existing,
            "pdfdraft",
            "pdfbase",
            &doc.checkpoint(),
            |_| Ok(()),
            |output| doc.copy_snapshot(output),
        )
    }
    fn package_checkpoint(
        &self,
        existing: Option<&Path>,
        suffix: &str,
        base_suffix: &str,
        metadata: &impl Serialize,
        assets: impl FnOnce(&Path) -> io::Result<()>,
        copy: impl FnOnce(&mut fs::File) -> io::Result<()>,
    ) -> io::Result<PathBuf> {
        let mut meta = NamedTempFile::new_in(&self.0)?;
        let mut writer = io::BufWriter::new(meta.as_file_mut());
        serde_json::to_writer(&mut writer, metadata)?;
        writer.flush()?;
        drop(writer);
        meta.as_file().sync_all()?;
        if let Some(id) = existing {
            if !id.with_extension(base_suffix).try_exists()? {
                let mut base = NamedTempFile::new_in(&self.0)?;
                copy(base.as_file_mut())?;
                base.as_file().sync_all()?;
                base.persist_noclobber(id.with_extension(base_suffix))?;
            }
            assets(id)?;
            meta.persist(id)?;
            return Ok(id.to_owned());
        }
        let mut slot = meta.path().as_os_str().to_owned();
        slot.push(".");
        slot.push(suffix);
        let slot = PathBuf::from(slot);
        let base = slot.with_extension(base_suffix);
        let mut temp = NamedTempFile::new_in(&self.0)?;
        copy(temp.as_file_mut())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(&base)?;
        if let Err(err) = assets(&slot) {
            Self::remove(&slot)?;
            return Err(err);
        }
        if let Err(err) = meta.persist_noclobber(&slot) {
            let _ = fs::remove_file(base);
            return Err(err.into());
        }
        Ok(slot)
    }

    fn unlink(path: &Path) -> io::Result<()> {
        if let Err(err) = fs::remove_file(path)
            && err.kind() != io::ErrorKind::NotFound
        {
            return Err(err);
        }
        if path.extension().is_some_and(|ext| ext == "draft") {
            let _ = fs::remove_file(path.with_extension("saving"));
        }
        if let Some(prefix) = match path.extension().and_then(|ext| ext.to_str()) {
            Some("sheetdraft") => Some("sheetbase-"),
            Some("worddraft") => Some("wordimage-"),
            _ => None,
        } && let Some(parent) = path.parent().filter(|p| p.is_dir())
        {
            for entry in fs::read_dir(parent)? {
                let file = entry?.path();
                if file.file_stem() == path.file_stem()
                    && file
                        .extension()
                        .and_then(|s| s.to_str())
                        .and_then(|s| s.strip_prefix(prefix))
                        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    fs::remove_file(file)?;
                }
            }
        }
        if let Some(base) = match path.extension().and_then(|s| s.to_str()) {
            Some("pdfdraft") => Some(path.with_extension("pdfbase")),
            Some("worddraft") => Some(path.with_extension("wordbase")),
            Some("sheetdraft") => Some(path.with_extension("sheetbase")),
            _ => None,
        } {
            match fs::remove_file(base) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn read_tab(path: &Path) -> io::Result<RestoredTab> {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if path.extension().is_some_and(|ext| ext == "pdfdraft") {
            let draft = serde_json::from_reader(io::BufReader::new(fs::File::open(path)?))?;
            let doc = crate::PdfDocument::from_checkpoint(&path.with_extension("pdfbase"), draft)?;
            return Ok(RestoredTab {
                document: WorkspaceFile::Pdf(doc),
                text: String::new(),
                draft: Some(path.into()),
                text_position: None,
                grid: None,
            });
        }
        let (document, text) = if path.extension().is_some_and(|ext| ext == "worddraft") {
            let draft = serde_json::from_reader(io::BufReader::new(fs::File::open(path)?))?;
            let doc = WordDocument::from_checkpoint(&path.with_extension("wordbase"), draft)?;
            (WorkspaceFile::Word(Box::new(doc)), String::new())
        } else if path.extension().is_some_and(|e| e == "sheetdraft") {
            let draft: crate::workbook::WorkbookDraft =
                serde_json::from_reader(io::BufReader::new(fs::File::open(path)?))?;
            let book = Workbook::from_checkpoint(&path.with_extension(draft.base_suffix()), draft)?;
            (WorkspaceFile::Excel(Box::new(book)), String::new())
        } else {
            let draft = Self::read(path)?;
            draft.document.require_editable()?;
            (WorkspaceFile::from_document(draft.document), draft.text)
        };
        Ok(RestoredTab {
            document,
            text,
            draft: Some(path.into()),
            text_position: None,
            grid: None,
        })
    }

    pub fn entries(&self) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        let retired = self.retired_slots()?;
        for entry in fs::read_dir(&self.0)? {
            let path = entry?.path();
            if !retired.contains(&path)
                && path.extension().is_some_and(|ext| {
                    ext == "draft" || ext == "worddraft" || ext == "sheetdraft" || ext == "pdfdraft"
                })
            {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    }

    pub fn read_linked(path: &Path, original: &Path) -> io::Result<(WorkspaceFile, String)> {
        let draft = Self::read(path)?;
        draft.document.require_editable()?;
        if draft.document.path() != original {
            return Err(io::Error::other(crate::ui_format!(
                "草稿与原文件不匹配",
                "Draft source does not match"
            )));
        }
        Ok((WorkspaceFile::from_document(draft.document), draft.text))
    }

    pub fn read(path: &Path) -> io::Result<Draft> {
        Ok(serde_json::from_reader(io::BufReader::new(
            fs::File::open(path)?,
        ))?)
    }
}

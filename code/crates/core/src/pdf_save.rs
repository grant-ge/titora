//! Stage the complete PDF beside its destination before committing the new pathname.
use crate::{PdfDocument, external::open_regular, file_snapshot::digest};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

/// Dropping a prepared copy discards its private file. Publishing never replaces an existing file.
pub struct PreparedPdfCopy {
    staged: TempPath,
    destination: PathBuf,
    document: PdfDocument,
}

impl PreparedPdfCopy {
    pub fn publish(self) -> io::Result<PdfDocument> {
        self.staged.persist_noclobber(&self.destination)?;
        Ok(self.document)
    }
}

fn require_pdf_extension(path: &Path) -> io::Result<()> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    {
        return Err(io::Error::other(crate::i18n::tr("请使用 .pdf 扩展名")));
    }
    Ok(())
}

impl PdfDocument {
    fn stage_pdf(&self, path: &Path) -> io::Result<PreparedPdfCopy> {
        let path = std::path::absolute(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?
            .canonicalize()?;
        let destination = parent.join(
            path.file_name()
                .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少文件名")))?,
        );
        let mut output = NamedTempFile::new_in(parent)?;
        let (staged, mut document) = if self.has_changes() {
            self.stage_pdf_edits(output)?
        } else {
            self.copy_snapshot(output.as_file_mut())?;
            output.as_file().sync_all()?;
            (output.into_temp_path(), self.clone())
        };
        document.path = destination.clone();
        Ok(PreparedPdfCopy {
            staged,
            destination,
            document,
        })
    }

    pub fn prepare_save_as(&self, path: &Path) -> io::Result<PreparedPdfCopy> {
        require_pdf_extension(path)?;
        self.stage_pdf(path)
    }

    pub fn save_as(&mut self, path: &Path) -> io::Result<()> {
        *self = self.prepare_save_as(path)?.publish()?;
        Ok(())
    }

    pub fn save(&mut self) -> io::Result<()> {
        if !self.has_changes() {
            return Ok(());
        }
        #[cfg(any(windows, target_os = "linux"))]
        require_pdf_extension(&self.path)?;
        let prepared = self.stage_pdf(&self.path)?;
        let mut original = open_regular(&prepared.destination)?;
        let permissions = original.metadata()?.permissions();
        if digest(&mut original)? != self.source_digest {
            return Err(io::Error::other(crate::i18n::tr(
                "原件已在外部更改，请另存为副本",
            )));
        }
        drop(original);
        fs::set_permissions(&prepared.staged, permissions)?;
        prepared.staged.persist(&prepared.destination)?;
        *self = prepared.document;
        Ok(())
    }
}

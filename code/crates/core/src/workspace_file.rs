use crate::{Document, WordDocument, Workbook};
use std::{io, path::Path};

pub enum WorkspaceFile {
    Markdown(Document),
    #[cfg(any(windows, target_os = "macos"))]
    Pdf(crate::PdfDocument),
    Word(Box<WordDocument>),
    Excel(Box<Workbook>),
}

impl WorkspaceFile {
    /// Create a new file of the format selected by its extension. Existing paths are preserved.
    pub fn create(path: &Path) -> io::Result<()> {
        let path = std::path::absolute(path)?;
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
        {
            Document::create_word(&path)
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
        {
            Workbook::create(&path)
        } else if crate::is_markdown(&path) {
            Document::create(&path).map(|_| ())
        } else {
            Err(io::Error::other("请选择 Markdown、DOCX 或 XLSX 扩展名"))
        }
    }
    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        Self::open_checked(path, &|| Ok(()), None)
    }
    /// Read the package and prepare the sheet the grid will display, on the caller's worker.
    pub fn open_for_editing(
        path: &Path,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<(Self, String)> {
        let (mut file, text) = Self::open_checked(path, check, None)?;
        if let Self::Excel(book) = &mut file {
            book.prepare_sheet(book.initial_sheet(None), check)?;
        }
        check()?;
        Ok((file, text))
    }

    pub(crate) fn open_checked(
        path: &Path,
        check: &dyn Fn() -> io::Result<()>,
        snapshot_directory: Option<&Path>,
    ) -> io::Result<(Self, String)> {
        check()?;
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("docx"))
        {
            return Ok((
                Self::Word(Box::new(WordDocument::open_checked(
                    path,
                    check,
                    snapshot_directory,
                )?)),
                String::new(),
            ));
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
        {
            return Ok((
                Self::Excel(Box::new(Workbook::open_checked(
                    path,
                    check,
                    snapshot_directory,
                )?)),
                String::new(),
            ));
        }
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            #[cfg(any(windows, target_os = "macos"))]
            return Ok((
                Self::Pdf(crate::PdfDocument::open_checked(
                    path,
                    check,
                    snapshot_directory,
                )?),
                String::new(),
            ));
            #[cfg(not(any(windows, target_os = "macos")))]
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "此平台的 PDF 阅读尚未接入",
            ));
        }
        if !crate::is_markdown(path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "DocOne 暂不支持此文件格式",
            ));
        }
        let (doc, text) = Document::open(path)?;
        Ok((Self::Markdown(doc), text))
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Markdown(doc) => doc.path(),
            Self::Word(doc) => doc.path(),
            Self::Excel(doc) => doc.path(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Pdf(doc) => doc.path(),
        }
    }

    pub fn save(&mut self, markdown: &str) -> io::Result<()> {
        match self {
            Self::Markdown(doc) => doc.save(markdown),
            Self::Word(doc) => doc.save(),
            Self::Excel(doc) => doc.save(),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Pdf(doc) => doc.save(),
        }
    }

    pub fn save_as(&mut self, target: &Path, markdown: &str) -> io::Result<()> {
        match self {
            Self::Markdown(doc) => {
                *doc = doc.save_as(target, markdown)?;
                Ok(())
            }
            Self::Word(doc) => doc.save_as(target),
            Self::Excel(doc) => doc.save_as(target),
            #[cfg(any(windows, target_os = "macos"))]
            Self::Pdf(doc) => doc.save_as(target),
        }
    }
}

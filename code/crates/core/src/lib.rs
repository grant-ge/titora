mod amount;
pub use amount::{AmountCheck, AmountEvidence, check_amounts};
#[cfg(any(
    windows,
    target_os = "linux",
    all(target_os = "macos", feature = "cairo-print-validation")
))]
mod cairo_tags;
mod external;
pub use external::{DiskContent, DiskReport, DiskWatch};
pub mod batch;
mod word_markdown;
pub use word_markdown::{
    MarkdownExportOptions, MarkdownListMode, MarkdownTableMode, PreparedMarkdown,
    WordMarkdownExport,
};
mod markdown_word;
pub use markdown_word::{WordExportOptions, WordPaper, WordSpacing};
mod file_snapshot;
pub mod folder_search;
mod office;
mod pagination;
#[cfg(target_os = "macos")]
mod pdf;
#[cfg(target_os = "macos")]
pub use pdf::{PdfDocument, PdfField, PdfHit, PdfMatches, PdfRaster, ocr_worker_main};
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_objects;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_plan;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod print_pdf;
#[cfg(target_os = "macos")]
mod quartz_subset;
#[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
mod quartz_tags;
#[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
mod quartz_text_font;
#[cfg(target_os = "macos")]
mod quartz_type1;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub use print_pdf::{MarkdownPrintRevision, PrintJob, WordPrintRevision};
mod text_runs;
mod word;
pub use word::{
    RevisionKind, WordCell, WordDifference, WordDocument, WordEmphasis, WordFindIndex, WordMatch,
    WordMatches, WordParagraph, WordParagraphAppearance, WordPictureFile, WordPictureKey,
    WordPictureSource, WordReplacement, WordReviewSource, WordRevision,
};
mod document;
pub mod ebook;
pub mod formats;
pub mod plugins;
mod presentation;
mod recent;
pub mod table_preview;
pub use recent::RecentFiles;
mod recovery;
mod search;
mod session;
mod tree;
mod tree_actions;
#[cfg(windows)]
mod windows_shell;
pub use tree_actions::TreeTarget;
#[cfg(not(windows))]
pub use tree_actions::open_default;
#[cfg(windows)]
pub use windows_shell::{open_default, reveal_in_explorer};

pub use document::{
    Document, TEXT_PREVIEW_EXTENSIONS, is_markdown, is_plain_text, is_text_preview,
};
pub use recovery::{Draft, DraftInfo, DraftInventory, DraftStore};
pub use search::{FileIndex, IndexUsage, SearchResults};
pub use session::{
    GridBookmark, PdfViewPosition, RestoredTab, RestoredTabs, SavedFolder, SavedTab, Session,
    TextBookmark,
};
pub use tree::{Entry, Tree};

mod workspace_file;
pub use workspace_file::WorkspaceFile;

mod word_image;
mod word_story;
mod word_style;
pub use word_style::Alignment as WordAlignment;
mod workbook;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub use workbook::print::{
    SheetOrientation, SheetPrintArea, SheetPrintOptions, SheetPrintRevision, SheetPrintScope,
    SheetScaling,
};
pub use workbook::{
    CellDisplay, CellRange, CellValue, CsvDelimiter, CsvExport, CsvPreview, CsvScope,
    CsvVisibility, FillRequest, FormulaFill, FrozenPane, SheetInfo, SheetVisibility, TableFilter,
    TextFilter, TextFilterOptions, VisibleAxis, Workbook,
};
pub mod i18n;
pub mod preferences;

mod markdown_preview;
pub use markdown_preview::PreviewImages;

mod markdown_outline;
mod markdown_references;
pub use markdown_outline::{MarkdownHeading, MarkdownOutline};
pub use markdown_references::MarkdownReferenceIssue;

#[cfg(any(windows, target_os = "linux"))]
mod windows_pdf;
#[cfg(target_os = "linux")]
pub use windows_pdf::PdfField;
#[cfg(any(windows, target_os = "linux"))]
pub use windows_pdf::{PdfDocument, PdfRaster};

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_save;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub use pdf_save::PreparedPdfCopy;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_text_export;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub use pdf_text_export::PreparedPdfText;
#[cfg(any(
    windows,
    target_os = "linux",
    all(test, target_os = "macos", feature = "pdfium-validation")
))]
mod pdfium_text;
#[cfg(any(windows, target_os = "linux"))]
pub use pdfium_text::{PdfHit, PdfMatches};

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[derive(Debug, PartialEq, Eq)]
pub struct PdfBookmark {
    pub title: String,
    pub depth: usize,
    pub page: Option<usize>,
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) fn check_pdf_render(cancel: &std::sync::atomic::AtomicBool) -> std::io::Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            crate::i18n::tr("页面绘制已取消"),
        ))
    } else {
        Ok(())
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_marks;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub use pdf_marks::{PagePoint, PdfAnnotation};

mod markdown_cell;
pub use markdown_cell::MarkdownCell;
mod markdown_task;
pub use markdown_task::MarkdownTask;

mod markdown_format;
pub use markdown_format::{FormatEdit, InlineFormat};

mod markdown_link;
pub use markdown_link::MarkdownLink;

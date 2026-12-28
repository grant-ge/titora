//! Built-in format contributions shared by the workspace and installer generators.
use std::path::Path;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Adapter {
    Markdown,
    Plain,
    Source,
    Word,
    Workbook,
    Pdf,
    Presentation,
    Ebook,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum View {
    Default,
    WebPage,
    StyleSheet,
    CommaTable,
    TabTable,
    Slides,
}

pub struct Format {
    pub id: &'static str,
    pub extensions: &'static [&'static str],
    pub(crate) adapter: Adapter,
    pub view: View,
}

impl Format {
    fn available(&self) -> bool {
        self.adapter != Adapter::Pdf || cfg!(any(windows, target_os = "macos", target_os = "linux"))
    }
    pub fn is_ebook(&self) -> bool {
        self.adapter == Adapter::Ebook
    }
    pub fn background(&self) -> bool {
        matches!(
            self.adapter,
            Adapter::Word
                | Adapter::Workbook
                | Adapter::Pdf
                | Adapter::Presentation
                | Adapter::Ebook
        ) || matches!(self.view, View::CommaTable | View::TabTable)
    }
}

include!(concat!(env!("OUT_DIR"), "/formats.rs"));

pub fn resolve(path: &Path) -> Option<&'static Format> {
    registered(path).filter(|f| f.available())
}

pub(crate) fn registered(path: &Path) -> Option<&'static Format> {
    if path
        .file_name()?
        .to_str()?
        .to_ascii_lowercase()
        .ends_with(".fb2.zip")
    {
        return FORMATS.iter().find(|f| f.id == "titora.fictionbook");
    }
    let ext = path.extension()?.to_str()?;
    FORMATS
        .iter()
        .find(|f| f.extensions.iter().any(|s| ext.eq_ignore_ascii_case(s)))
}

pub(crate) fn has_adapter(path: &Path, adapter: Adapter) -> bool {
    resolve(path).is_some_and(|f| f.adapter == adapter)
}

pub fn supported(path: &Path) -> bool {
    resolve(path).is_some() || crate::plugins::available(path)
}
pub fn background(path: &Path) -> bool {
    resolve(path).is_none_or(Format::background)
}
pub fn open_extensions() -> Vec<String> {
    FORMATS
        .iter()
        .filter(|f| f.available())
        .flat_map(|f| f.extensions.iter().map(|e| e.to_string()))
        .chain(crate::plugins::extensions())
        .collect()
}

pub enum Projection {
    PagedText(crate::document::PagedText),
    Table(crate::table_preview::TablePreview),
    Slides(Slides),
    Book(std::sync::Arc<crate::ebook::Book>),
}

pub struct Slides {
    pub pages: Vec<String>,
    pub snapshot: std::sync::Arc<tempfile::NamedTempFile>,
}

/// Independent view state for one pane. Older sessions use the default projection.
#[derive(Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ViewPosition {
    pub source: bool,
    pub page: usize,
}

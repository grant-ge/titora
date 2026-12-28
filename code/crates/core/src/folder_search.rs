//! Searches one document at a time. Locations use the same coordinates as the editors.
mod control;
mod markdown_cache;
use crate::{WordFindIndex, Workbook, WorkspaceFile, is_markdown};
pub(crate) use control::Monitor;
pub use control::{SearchControl, SearchProgress};
pub(crate) use markdown_cache::{CacheSession, MarkdownCache};
use std::{
    collections::BTreeMap,
    io,
    ops::Range,
    path::{Path, PathBuf},
};

pub(crate) fn supported(path: &Path) -> bool {
    crate::formats::supported(path)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    Recognized {
        page: usize,
        index: usize,
        session: u64,
    },
    TextPage {
        page: usize,
    },
    Markdown {
        line: usize,
        range: Range<usize>,
    },
    Text {
        line: usize,
        range: Range<usize>,
    },
    Word {
        paragraph: usize,
        range: Range<usize>,
    },
    Excel {
        sheet: String,
        address: String,
    },
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    Pdf {
        page: usize,
        source_page: usize,
        digest: [u8; 32],
    },
}

impl Location {
    pub fn label(&self) -> String {
        match self {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Recognized { page, .. } => {
                crate::ui_format!("识别文字 · 第 {page} 页", "OCR · Page {page}")
            }
            Self::TextPage { page } => crate::ui_format!("第 {} 页", "Page {}", page + 1),
            Self::Markdown { line, .. } | Self::Text { line, .. } => {
                crate::ui_format!("第 {line} 行", "Line {line}")
            }
            Self::Word { paragraph, .. } => {
                crate::ui_format!("第 {} 段", "Paragraph {}", paragraph + 1)
            }
            Self::Excel { sheet, address } => format!("{sheet} · {address}"),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Pdf { page, .. } => crate::ui_format!("第 {page} 页", "Page {page}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub relative: PathBuf,
    pub location: Location,
    pub snippet: String,
}

#[derive(Default)]
pub struct Matches {
    pub hits: Vec<Hit>,
    pub truncated: bool,
    pub skipped: usize,
    pub pages_without_text: usize,
    pub markdown_bytes_read: u64,
    pub markdown_files_filtered: usize,
}

/// The viewer owns the recognized text. A folder picker may borrow it only
/// while that exact session remains alive and readable.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub struct OcrIndex {
    id: u64,
    lines: Vec<(usize, std::sync::Arc<str>)>,
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
impl OcrIndex {
    pub fn new(lines: Vec<(usize, std::sync::Arc<str>)>) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            lines,
        }
    }
    pub fn id(&self) -> u64 {
        self.id
    }
}
pub enum SearchDocument {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    RecognizedPdf(crate::PdfDocument, std::sync::Weak<OcrIndex>),
    Pages(std::sync::Arc<crate::formats::Projection>),
    Markdown(std::sync::LazyLock<String, Box<dyn FnOnce() -> String + Send>>),
    Text(std::sync::LazyLock<String, Box<dyn FnOnce() -> String + Send>>),
    Word(WordFindIndex),
    Excel(Box<Workbook>),
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    Pdf(crate::PdfDocument),
}

impl SearchDocument {
    pub fn snapshot(
        file: &WorkspaceFile,
        source: impl FnOnce() -> String + Send + 'static,
    ) -> Self {
        if let WorkspaceFile::Text(doc) | WorkspaceFile::Markdown(doc) = file
            && let Some(model) = doc.projection()
            && matches!(model.as_ref(), crate::formats::Projection::PagedText(_))
        {
            return Self::Pages(model.clone());
        }
        match file {
            WorkspaceFile::Markdown(_) => {
                Self::Markdown(std::sync::LazyLock::new(Box::new(source)))
            }
            WorkspaceFile::Text(_) => Self::Text(std::sync::LazyLock::new(Box::new(source))),
            WorkspaceFile::Word(doc) => Self::Word(doc.find_index()),
            WorkspaceFile::Excel(book) => Self::Excel(Box::new(book.export_snapshot())),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            WorkspaceFile::Pdf(doc) => Self::Pdf(doc.clone()),
        }
    }
    fn open(path: &Path, monitor: &dyn Monitor) -> io::Result<Self> {
        let directory = if crate::is_plain_text(path) || crate::is_text_preview(path) {
            None
        } else {
            monitor.scratch_directory()?
        };
        let (file, text) = WorkspaceFile::open_checked(
            path,
            &|| check_search(monitor),
            directory.as_ref().map(|dir| dir.path()),
        )?;
        Ok(match file {
            file @ (WorkspaceFile::Markdown(_) | WorkspaceFile::Text(_)) => {
                Self::snapshot(&file, move || text)
            }
            WorkspaceFile::Word(doc) => Self::Word(doc.find_index()),
            WorkspaceFile::Excel(book) => Self::Excel(book),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            WorkspaceFile::Pdf(doc) => Self::Pdf(doc),
        })
    }
}

struct Query<'a> {
    needle: &'a str,
    limit: usize,
    monitor: &'a dyn Monitor,
    found: Matches,
}

fn check_search(monitor: &dyn Monitor) -> io::Result<()> {
    if monitor.checkpoint() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("搜索已取消"),
        ));
    }
    Ok(())
}

impl Query<'_> {
    fn check(&self) -> io::Result<()> {
        check_search(self.monitor)
    }
    fn record(&mut self, path: &Path, location: Location, snippet: String) {
        if self.found.hits.len() == self.limit {
            self.found.truncated = true;
        } else {
            self.found.hits.push(Hit {
                relative: path.into(),
                location,
                snippet,
            });
        }
    }

    fn text(&mut self, path: &Path, text: &str, location: impl FnOnce(Range<usize>) -> Location) {
        if let Some(start) = text.find(self.needle) {
            let left = &text[..start];
            let from = left.char_indices().rev().nth(23).map_or(0, |(i, _)| i);
            let snippet = text[from..]
                .chars()
                .take(100)
                .map(|c| if c.is_whitespace() { ' ' } else { c })
                .collect();
            self.record(path, location(start..start + self.needle.len()), snippet);
        }
    }

    fn markdown_file(&mut self, path: &Path, relative: &Path) -> io::Result<()> {
        use std::io::{BufRead, Read};
        let file = crate::external::open_regular(path)?;
        if file.metadata()?.len() > crate::document::MARKDOWN_EDIT_LIMIT {
            return self.document(relative, &mut SearchDocument::open(path, self.monitor)?);
        }
        let cache = self.monitor.markdown_cache();
        let stamp = cache
            .and_then(|_| crate::external::Stamp::read(&file).ok())
            .filter(crate::external::Stamp::reusable_for_search);
        let possible = stamp
            .as_ref()
            .and_then(|version| cache?.possible(version, self.needle));
        if possible == Some(false) {
            self.found.markdown_files_filtered += 1;
            return Ok(());
        }
        let mut summary =
            (stamp.is_some() && possible.is_none()).then(markdown_cache::Summary::default);
        let mut reader = io::BufReader::new(file);
        let mut bytes = Vec::new();
        let mut crlf = None;
        let mut offset = 0;
        let mut number = 0;
        loop {
            bytes.clear();
            loop {
                self.check()?;
                let read = reader
                    .by_ref()
                    .take(64 * 1024)
                    .read_until(b'\n', &mut bytes)?;
                if bytes.len() as u64 > crate::document::MARKDOWN_EDIT_LIMIT {
                    return Err(io::Error::other("Text changed during search"));
                }
                if read < 64 * 1024 || bytes.ends_with(b"\n") {
                    break;
                }
            }
            self.found.markdown_bytes_read += bytes.len() as u64;
            if bytes.is_empty() {
                if let (Some(cache), Some(version), Some(summary)) = (cache, stamp, summary)
                    && crate::external::Stamp::read(reader.get_ref()).as_ref().ok()
                        == Some(&version)
                {
                    cache.remember(version, summary);
                }
                return Ok(());
            }
            let line = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
            number += 1;
            let body = if let Some(body) = line.strip_suffix('\n') {
                let current = body.ends_with('\r');
                if crlf
                    .replace(current)
                    .is_some_and(|before| before != current)
                {
                    return Err(io::Error::other(crate::i18n::tr("文件使用混合换行")));
                }
                body.strip_suffix('\r').unwrap_or(body)
            } else {
                line
            };
            let body = if number == 1 {
                body.strip_prefix('\u{feff}').unwrap_or(body)
            } else {
                body
            };
            if body.contains(['\0', '\r']) {
                return Err(io::Error::other(crate::i18n::tr("无法编辑的文本格式")));
            }
            if let Some(summary) = &mut summary {
                summary.add_line(body.as_bytes());
            }
            if !self.found.truncated {
                self.text(relative, body, |r| Location::Markdown {
                    line: number,
                    range: offset + r.start..offset + r.end,
                });
            }
            offset += body.len() + 1;
        }
    }

    fn document(&mut self, path: &Path, file: &mut SearchDocument) -> io::Result<()> {
        let plain = matches!(file, SearchDocument::Text(_));
        match file {
            SearchDocument::Pages(model) => {
                let crate::formats::Projection::PagedText(source) = model.as_ref() else {
                    return Err(io::Error::other("Expected paged text"));
                };
                let mut window = String::new();
                let mut offset = 0u64;
                for page in 0..source.count() {
                    self.check()?;
                    let carry = window.len();
                    let next = source.page(page)?;
                    window.push_str(&next);
                    self.text(path, &window, |range| Location::TextPage {
                        page: crate::document::PagedText::page_for_byte(
                            offset - carry as u64 + range.start as u64,
                        ),
                    });
                    if self.found.truncated {
                        break;
                    }
                    offset += next.len() as u64;
                    let mut start = window.len().saturating_sub(self.needle.len() - 1);
                    while !window.is_char_boundary(start) {
                        start += 1;
                    }
                    window.drain(..start);
                }
            }
            SearchDocument::Markdown(text) | SearchDocument::Text(text) => {
                let mut offset = 0;
                for (i, line) in text.split('\n').enumerate() {
                    self.check()?;
                    self.text(path, line, |r| {
                        let range = offset + r.start..offset + r.end;
                        let line = i + 1;
                        if plain {
                            Location::Text { line, range }
                        } else {
                            Location::Markdown { line, range }
                        }
                    });
                    if self.found.truncated {
                        break;
                    }
                    offset += line.len() + 1;
                }
            }
            SearchDocument::Word(doc) => {
                for (paragraph, text) in doc.texts().enumerate() {
                    self.check()?;
                    self.text(path, text, |range| Location::Word { paragraph, range });
                    if self.found.truncated {
                        break;
                    }
                }
            }
            SearchDocument::Excel(book) => {
                for sheet in 0..book.sheets().len() {
                    self.check()?;
                    if book.sheets()[sheet].hidden {
                        continue;
                    }
                    let name = book.sheets()[sheet].name.clone();
                    let monitor = self.monitor;
                    book.visit_search_cells(
                        sheet,
                        || check_search(monitor),
                        |address, display| {
                            self.text(path, &display.text, |_| Location::Excel {
                                sheet: name.clone(),
                                address,
                            });
                            !self.found.truncated
                        },
                    )?;
                    if self.found.truncated {
                        break;
                    }
                }
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            SearchDocument::Pdf(doc) => {
                self.pdf(path, doc)?;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            SearchDocument::RecognizedPdf(doc, session) => {
                let before = self.found.hits.len();
                self.pdf(path, doc)?;
                if !self.found.truncated
                    && doc.allows_text_export()
                    && let Some(cache) = session.upgrade()
                {
                    let mut seen = self.found.hits[before..]
                        .iter()
                        .filter_map(|hit| match hit.location {
                            Location::Pdf { page, .. } => Some(page),
                            _ => None,
                        })
                        .collect::<std::collections::BTreeSet<_>>();
                    for (index, (page, text)) in cache.lines.iter().enumerate() {
                        self.check()?;
                        if self.found.truncated || std::sync::Arc::strong_count(&cache) == 1 {
                            break;
                        }
                        if *page == 0
                            || *page > doc.page_count()
                            || seen.contains(page)
                            || !text.contains(self.needle)
                        {
                            continue;
                        }
                        seen.insert(*page);
                        self.text(path, text, |_| Location::Recognized {
                            page: *page,
                            index,
                            session: cache.id,
                        });
                    }
                }
            }
        }
        Ok(())
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn pdf(&mut self, path: &Path, doc: &crate::PdfDocument) -> io::Result<()> {
        let found = doc.search_pages(
            self.needle,
            self.limit - self.found.hits.len() + 1,
            true,
            self.monitor,
        )?;
        self.found.pages_without_text += found.pages_without_text;
        for hit in found.hits {
            self.record(
                path,
                Location::Pdf {
                    page: hit.page,
                    source_page: doc.source_page(hit.page)?,
                    digest: doc.source_digest,
                },
                self.needle.into(),
            );
            if self.found.truncated {
                break;
            }
        }
        self.found.truncated |= found.truncated;
        Ok(())
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
impl crate::PdfDocument {
    pub fn resolve_search_page(&self, digest: &[u8; 32], source: usize) -> Option<usize> {
        if digest != &self.source_digest {
            return None;
        }
        self.display_page(source)
    }
}

/// Paths come from one completed directory index. Open revisions take precedence over disk.
pub fn search(
    root: &Path,
    paths: &[PathBuf],
    open: &mut BTreeMap<PathBuf, SearchDocument>,
    needle: &str,
    limit: usize,
    cancelled: impl Fn() -> bool,
) -> io::Result<Matches> {
    run(root, paths, open, needle, limit, &cancelled)
}

pub fn search_controlled(
    root: &Path,
    paths: &[PathBuf],
    open: &mut BTreeMap<PathBuf, SearchDocument>,
    needle: &str,
    limit: usize,
    control: &SearchControl,
) -> io::Result<Matches> {
    run(root, paths, open, needle, limit, control)
}

fn run(
    root: &Path,
    paths: &[PathBuf],
    open: &mut BTreeMap<PathBuf, SearchDocument>,
    needle: &str,
    limit: usize,
    monitor: &dyn Monitor,
) -> io::Result<Matches> {
    let needle = needle.trim();
    if needle.is_empty() || limit == 0 || limit == usize::MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            crate::i18n::tr("请输入搜索文字并指定结果上限"),
        ));
    }
    let root = root.canonicalize()?;
    let mut query = Query {
        needle,
        limit,
        monitor,
        found: Matches::default(),
    };
    let mut visited = 0;
    for (i, relative) in paths.iter().enumerate() {
        monitor.position(i, paths.len(), Some(relative));
        visited = i + 1;
        query.check()?;
        if !supported(relative) {
            continue;
        }
        let path = root.join(relative);
        // The catalog may have been built before a directory or file was replaced by a link.
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
            || !path.canonicalize().is_ok_and(|p| p == path)
            || !path.is_file()
        {
            query.found.skipped += 1;
            continue;
        }
        let prior = query.found.hits.len();
        let result = match open.get_mut(&path) {
            Some(file) => query.document(relative, file),
            None if is_markdown(&path) => query.markdown_file(&path, relative),
            None => SearchDocument::open(&path, monitor)
                .and_then(|mut file| query.document(relative, &mut file)),
        };
        if let Err(e) = result {
            if e.kind() == io::ErrorKind::Interrupted {
                return Err(e);
            }
            query.found.hits.truncate(prior);
            query.found.truncated = false;
            query.found.skipped += 1;
        }
        if query.found.truncated {
            break;
        }
    }
    monitor.position(visited, paths.len(), None);
    query.check()?;
    Ok(query.found)
}

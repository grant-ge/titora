//! Discover local inputs and freeze their output names before converting anything.
mod convert;
use crate::is_markdown;
pub use convert::{BatchRevision, Conversion, FormatReview};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::TempPath;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    MarkdownWord,
    MarkdownPdf,
    WordMarkdown,
    WordPdf,
    SheetCsv,
    SheetPdf,
    PdfText,
}
impl Route {
    pub fn choices(path: &Path) -> &'static [Self] {
        use Route::*;
        let ext = |s: &str| path.extension().is_some_and(|v| v.eq_ignore_ascii_case(s));
        if is_markdown(path) {
            if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
                &[MarkdownWord, MarkdownPdf]
            } else {
                &[MarkdownWord]
            }
        } else if ext("docx") {
            if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
                &[WordMarkdown, WordPdf]
            } else {
                &[WordMarkdown]
            }
        } else if ext("xlsx") {
            if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
                &[SheetCsv, SheetPdf]
            } else {
                &[SheetCsv]
            }
        } else if ext("pdf") && cfg!(any(windows, target_os = "macos", target_os = "linux")) {
            &[PdfText]
        } else {
            &[]
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::MarkdownWord => "docx",
            Self::WordMarkdown => "md",
            Self::SheetCsv => "csv",
            Self::PdfText => "txt",
            _ => "pdf",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Collision {
    #[default]
    Rename,
    Skip,
    Replace,
}
#[derive(Clone)]
pub struct Request {
    pub source: PathBuf,
    pub route: Route,
    pub collision: Collision,
    pub enabled: bool,
}
impl Request {
    pub fn new(source: PathBuf) -> Option<Self> {
        Some(Self {
            route: *Route::choices(&source).first()?,
            source,
            collision: Collision::Rename,
            enabled: true,
        })
    }
}
pub struct Inventory {
    pub inputs: Vec<Request>,
    pub issues: Vec<String>,
}
fn cancelled() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        crate::i18n::tr("批量转换已取消"),
    )
}
fn check(cancel: &dyn Fn() -> bool) -> io::Result<()> {
    if cancel() { Err(cancelled()) } else { Ok(()) }
}
impl Inventory {
    /// Walk real directories only. A separate destination inside the input is excluded.
    pub fn scan(
        root: &Path,
        destination: Option<&Path>,
        cancel: impl Fn() -> bool,
    ) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let exclude = destination
            .map(Path::canonicalize)
            .transpose()?
            .filter(|p| p != &root);
        let mut pending = vec![root];
        let mut result = Self {
            inputs: vec![],
            issues: vec![],
        };
        while let Some(path) = pending.pop() {
            check(&cancel)?;
            let read = match fs::read_dir(&path) {
                Ok(r) => r,
                Err(e) => {
                    result.issues.push(format!("{}：{e}", path.display()));
                    continue;
                }
            };
            for entry in read {
                check(&cancel)?;
                let entry = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        result.issues.push(format!("{}：{e}", path.display()));
                        continue;
                    }
                };
                let p = entry.path();
                let ty = match entry.file_type() {
                    Ok(t) => t,
                    Err(e) => {
                        result.issues.push(format!("{}：{e}", p.display()));
                        continue;
                    }
                };
                if ty.is_dir() && exclude.as_ref() != Some(&p) {
                    pending.push(p);
                } else if ty.is_file()
                    && let Some(req) = Request::new(p)
                {
                    result.inputs.push(req);
                }
            }
        }
        result.inputs.sort_by(|a, b| a.source.cmp(&b.source));
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct FileVersion {
    digest: [u8; 32],
    #[cfg(unix)]
    identity: (u64, u64),
}
#[cfg(unix)]
fn identity(m: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino())
}
impl FileVersion {
    fn read(file: &mut fs::File, cancel: &dyn Fn() -> bool) -> io::Result<Self> {
        let digest = crate::file_snapshot::copy_and_hash(&mut *file, io::sink(), || check(cancel))?;
        Ok(Self {
            digest,
            #[cfg(unix)]
            identity: identity(&file.metadata()?),
        })
    }
}

#[derive(Clone)]
pub struct Entry {
    source: PathBuf,
    route: Route,
    target: PathBuf,
    media: Option<PathBuf>,
    pub note: String,
    pub skipped: bool,
    existing: Option<FileVersion>,
}
impl Entry {
    pub fn source(&self) -> &Path {
        &self.source
    }
    pub fn target(&self) -> &Path {
        &self.target
    }
    pub fn route(&self) -> Route {
        self.route
    }
    pub fn media(&self) -> Option<&Path> {
        self.media.as_deref()
    }
    pub fn replaces(&self) -> bool {
        self.existing.is_some()
    }
    fn commit(&self, file: TempPath, cancel: &dyn Fn() -> bool) -> io::Result<()> {
        check(cancel)?;
        let parent = self
            .target
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?;
        if parent.canonicalize()? != parent {
            return Err(io::Error::other(crate::i18n::tr(
                "输出目录位置已变化，请重新预览",
            )));
        }
        if let Some(expected) = &self.existing {
            if !fs::symlink_metadata(&self.target)?.is_file() {
                return Err(io::Error::other(crate::i18n::tr(
                    "目标类型已变化，请重新预览",
                )));
            }
            let mut current = fs::File::open(&self.target)?;
            current.try_lock().map_err(|e| {
                io::Error::other(crate::ui_format!(
                    "目标文件正在使用：{e}",
                    "Destination file is in use: {e}"
                ))
            })?;
            if &FileVersion::read(&mut current, cancel)? != expected {
                return Err(io::Error::other(crate::i18n::tr(
                    "目标自预览后已变化，请重新预览",
                )));
            }
            #[cfg(unix)]
            if identity(&fs::symlink_metadata(&self.target)?) != expected.identity {
                return Err(io::Error::other(crate::i18n::tr(
                    "目标已被替换，请重新预览",
                )));
            }
            check(cancel)?;
            file.persist(&self.target)?;
        } else {
            file.persist_noclobber(&self.target)?;
        }
        Ok(())
    }
}
fn numbered(path: &Path, n: usize) -> PathBuf {
    if n == 1 {
        return path.into();
    }
    let mut name = OsString::from(path.file_stem().unwrap_or_default());
    name.push(format!(" ({n})"));
    if let Some(ext) = path.extension() {
        name.push(".");
        name.push(ext);
    }
    path.with_file_name(name)
}
// A plan is portable across the usual case-insensitive macOS and Windows volumes.
fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}
fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
/// Assign destinations in preview order. Protected paths include tabs outside the source directory.
pub fn preview(
    inputs: &[Request],
    destination: Option<&Path>,
    protected: &[PathBuf],
    cancel: impl Fn() -> bool,
) -> io::Result<Vec<Entry>> {
    let destination = destination.map(Path::canonicalize).transpose()?;
    if destination.as_ref().is_some_and(|p| !p.is_dir()) {
        return Err(io::Error::other(crate::i18n::tr("输出位置必须是目录")));
    }
    let mut used: HashSet<_> = inputs
        .iter()
        .map(|r| key(&r.source))
        .chain(protected.iter().map(|p| key(p)))
        .collect();
    #[cfg(unix)]
    let mut protected_files = HashSet::new();
    #[cfg(unix)]
    if inputs
        .iter()
        .any(|r| r.enabled && r.collision == Collision::Replace)
    {
        for path in inputs.iter().map(|r| &r.source).chain(protected.iter()) {
            check(&cancel)?;
            if let Some(info) = metadata(path)? {
                protected_files.insert(identity(&info));
            }
        }
    }
    let mut entries = Vec::with_capacity(inputs.len());
    for input in inputs {
        check(&cancel)?;
        let parent = destination
            .as_deref()
            .or(input.source.parent())
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?;
        let base = parent
            .join(
                input
                    .source
                    .file_name()
                    .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少文件名")))?,
            )
            .with_extension(input.route.extension());
        let mut entry = Entry {
            source: input.source.clone(),
            route: input.route,
            target: base.clone(),
            media: None,
            note: String::new(),
            existing: None,
            skipped: !input.enabled,
        };
        if !input.enabled {
            entry.note = crate::i18n::tr("未选择").into();
        } else if !Route::choices(&input.source).contains(&input.route) {
            entry.skipped = true;
            entry.note = crate::i18n::tr("当前平台不支持此转换").into();
        } else {
            for n in 1.. {
                check(&cancel)?;
                let path = numbered(&base, n);
                let reserved = used.contains(&key(&path));
                let info = metadata(&path)?;
                #[cfg(unix)]
                let reserved = reserved
                    || info
                        .as_ref()
                        .is_some_and(|m| protected_files.contains(&identity(m)));
                if reserved || info.is_some() {
                    match input.collision {
                        Collision::Rename => continue,
                        Collision::Skip => {
                            entry.skipped = true;
                            entry.note = crate::i18n::tr("跳过同名目标").into();
                            break;
                        }
                        Collision::Replace
                            if reserved || !info.as_ref().is_some_and(fs::Metadata::is_file) =>
                        {
                            entry.skipped = true;
                            entry.note = crate::i18n::tr(
                                "目标是输入文件、已打开文档、队列目标或非普通文件，无法覆盖",
                            )
                            .into();
                            break;
                        }
                        Collision::Replace => {
                            entry.existing =
                                Some(FileVersion::read(&mut fs::File::open(&path)?, &cancel)?);
                            entry.note = crate::i18n::tr("覆盖已有文件").into();
                        }
                    }
                }
                if n > 1 {
                    entry.note = crate::i18n::tr("重名，另取文件名").into();
                }
                used.insert(key(&path));
                if input.route == Route::WordMarkdown {
                    let base_media = path.with_extension("media");
                    for i in 1.. {
                        check(&cancel)?;
                        let media = numbered(&base_media, i);
                        if !used.contains(&key(&media)) && metadata(&media)?.is_none() {
                            used.insert(key(&media));
                            entry.media = Some(media);
                            break;
                        }
                    }
                }
                entry.target = path;
                break;
            }
        }
        entries.push(entry);
    }
    Ok(entries)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Progress {
    Started,
    Written(String),
    Skipped(String),
    Failed(String),
    Cancelled,
}
/// Process one file at a time. Only the current converter holds decoded data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewChoice {
    Skip,
    Publish,
    IncludeComments,
    WrapText,
    VisibleCsv,
}

pub fn execute(
    entries: &[Entry],
    revisions: std::collections::HashMap<PathBuf, io::Result<BatchRevision>>,
    cancel: impl Fn() -> bool,
    report: impl FnMut(usize, Progress),
    mut confirm: impl FnMut(&Entry, &str) -> bool,
) {
    execute_with_review(entries, revisions, cancel, report, |entry, review| {
        if confirm(entry, &review.notes) {
            ReviewChoice::Publish
        } else {
            ReviewChoice::Skip
        }
    });
}

pub fn execute_with_review(
    entries: &[Entry],
    mut revisions: std::collections::HashMap<PathBuf, io::Result<BatchRevision>>,
    cancel: impl Fn() -> bool,
    mut report: impl FnMut(usize, Progress),
    mut confirm: impl FnMut(&Entry, &FormatReview) -> ReviewChoice,
) {
    for (i, entry) in entries.iter().enumerate() {
        if entry.skipped {
            report(i, Progress::Skipped(entry.note.clone()));
            continue;
        }
        if cancel() {
            report(i, Progress::Cancelled);
            continue;
        }
        report(i, Progress::Started);
        let result = revisions
            .remove(entry.source())
            .transpose()
            .and_then(|r| entry.convert(r, &cancel));
        let state = match result {
            Ok(Conversion::Written(note)) => Ok(Progress::Written(note)),
            Ok(Conversion::Review(review)) => {
                if cancel() {
                    Err(cancelled())
                } else {
                    match confirm(entry, &review) {
                        ReviewChoice::Publish => review.publish(&cancel).map(Progress::Written),
                        choice @ (ReviewChoice::IncludeComments
                        | ReviewChoice::WrapText
                        | ReviewChoice::VisibleCsv) => review
                            .publish_alternate(choice, &cancel)
                            .map(Progress::Written),
                        ReviewChoice::Skip if cancel() => Err(cancelled()),
                        ReviewChoice::Skip => Ok(Progress::Skipped(crate::ui_format!(
                            "已跳过：{}",
                            "Skipped: {}",
                            review.notes
                        ))),
                    }
                }
            }
            Err(e) => Err(e),
        };
        report(
            i,
            state.unwrap_or_else(|e| {
                if e.kind() == io::ErrorKind::Interrupted {
                    Progress::Cancelled
                } else {
                    Progress::Failed(e.to_string())
                }
            }),
        );
    }
}

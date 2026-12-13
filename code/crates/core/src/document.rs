use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub fn is_markdown(path: &Path) -> bool {
    crate::formats::has_adapter(path, crate::formats::Adapter::Markdown)
}

pub fn is_plain_text(path: &Path) -> bool {
    crate::formats::has_adapter(path, crate::formats::Adapter::Plain)
}

pub use crate::formats::TEXT_PREVIEW_EXTENSIONS;

pub fn is_text_preview(path: &Path) -> bool {
    crate::formats::has_adapter(path, crate::formats::Adapter::Source)
}

pub(crate) const MARKDOWN_EDIT_LIMIT: u64 = 32 << 20;
const TEXT_LIMIT: usize = 8 * 1024 * 1024;

/// Keep only one small window of a large UTF-8 document in each viewer.
pub struct PagedText {
    file: std::sync::Mutex<fs::File>,
    pub(crate) stamp: crate::external::Stamp,
    length: u64,
}
impl PagedText {
    const WINDOW: u64 = 16 * 1024;
    pub(crate) fn page_for_byte(offset: u64) -> usize {
        (offset / Self::WINDOW) as usize
    }
    pub fn count(&self) -> usize {
        self.length.div_ceil(Self::WINDOW) as usize
    }

    pub fn page(&self, index: usize) -> io::Result<String> {
        use std::io::{Seek, SeekFrom};
        if index >= self.count() {
            return Err(io::Error::other("Page out of range"));
        }
        let mut file = self
            .file
            .lock()
            .map_err(|_| io::Error::other("File lock unavailable"))?;
        let changed = || {
            io::Error::other(crate::ui_format!(
                "文件已变化，请重新打开",
                "File changed. Reopen it to continue."
            ))
        };
        if crate::external::Stamp::read(&file)? != self.stamp {
            return Err(changed());
        }
        let offset = index as u64 * Self::WINDOW;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = vec![0; (self.length - offset).min(Self::WINDOW + 3) as usize];
        file.read_exact(&mut bytes)?;
        if crate::external::Stamp::read(&file)? != self.stamp {
            return Err(changed());
        }
        let mut begin = 0;
        if offset != 0 {
            while begin < 3 && bytes.get(begin).is_some_and(|b| b & 0xc0 == 0x80) {
                begin += 1;
            }
        }
        let mut end = bytes.len().min(Self::WINDOW as usize);
        while end < bytes.len() && bytes[end] & 0xc0 == 0x80 {
            end += 1;
        }
        let text = std::str::from_utf8(&bytes[begin..end]).map_err(crate::office::invalid)?;
        if text.contains('\0') {
            return Err(crate::office::invalid("Binary content"));
        }
        Ok(text.to_owned())
    }
}
fn check_size(bytes: u64) -> io::Result<()> {
    if bytes > TEXT_LIMIT as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            crate::ui_format!("文本文件超过 8 MiB", "Text file exceeds 8 MiB"),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum TextKind {
    #[default]
    Markdown,
    Plain,
    Preview,
    Presentation,
    #[serde(alias = "Epub")]
    Ebook,
    Plugin,
    UnregisteredText,
    Deferred,
}

impl TextKind {
    fn is_read_only(self) -> bool {
        !matches!(self, Self::Plain | Self::Markdown)
    }

    pub(crate) fn for_path(path: &Path) -> io::Result<Self> {
        if is_markdown(path) {
            Ok(Self::Markdown)
        } else if is_plain_text(path) {
            Ok(Self::Plain)
        } else if crate::formats::has_adapter(path, crate::formats::Adapter::Presentation) {
            Ok(Self::Presentation)
        } else if crate::formats::has_adapter(path, crate::formats::Adapter::Ebook) {
            Ok(Self::Ebook)
        } else if crate::plugins::known(path) {
            Ok(Self::Plugin)
        } else if is_text_preview(path) {
            Ok(Self::Preview)
        } else if crate::formats::registered(path).is_none() {
            Ok(Self::UnregisteredText)
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                crate::i18n::tr("Titora 暂不支持此文件格式"),
            ))
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Document {
    pub(crate) path: PathBuf,
    pub(crate) digest: [u8; 32],
    #[serde(default)]
    pub(crate) kind: TextKind,
    #[serde(skip)]
    pub(crate) projection: Option<std::sync::Arc<crate::formats::Projection>>,
    #[serde(skip)]
    pub plugin_view: Option<crate::plugins::PluginView>,
    bom: bool,
    crlf: bool,
}

impl Document {
    /// Start editing a new, empty UTF-8 document at the chosen location.
    pub fn create(target: &Path) -> io::Result<Self> {
        let kind = TextKind::for_path(target)?;
        if kind.is_read_only() {
            return Err(read_only_preview());
        }
        let path = destination(target, kind)?;
        fs::File::create_new(&path)?;
        Ok(Self {
            path,
            kind,
            digest: Sha256::digest([]).into(),
            projection: None,
            plugin_view: None,
            bom: false,
            crlf: cfg!(windows),
        })
    }

    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        let kind = TextKind::for_path(path)?;
        if matches!(
            kind,
            TextKind::Presentation | TextKind::Ebook | TextKind::Plugin
        ) {
            return Err(read_only_preview());
        }
        let path = path.canonicalize()?;
        if TextKind::for_path(&path).ok() != Some(kind) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                crate::ui_format!(
                    "链接目标的文件格式不匹配",
                    "The linked file has a different format"
                ),
            ));
        }
        let file = crate::external::open_regular(&path)?;
        let length = file.metadata()?.len();
        if (kind == TextKind::Markdown && length > MARKDOWN_EDIT_LIMIT)
            || (kind == TextKind::Plain && length > TEXT_LIMIT as u64)
        {
            let model = PagedText {
                stamp: crate::external::Stamp::read(&file)?,
                file: file.into(),
                length,
            };
            let first = model.page(0)?;
            return Ok((
                Self {
                    path,
                    digest: Sha256::digest(first.as_bytes()).into(),
                    kind: TextKind::Preview,
                    projection: Some(std::sync::Arc::new(crate::formats::Projection::PagedText(
                        model,
                    ))),
                    plugin_view: None,
                    bom: false,
                    crlf: false,
                },
                first,
            ));
        }
        let limit = if kind == TextKind::Markdown {
            MARKDOWN_EDIT_LIMIT
        } else {
            check_size(length)?;
            TEXT_LIMIT as u64
        };
        let mut bytes = Vec::with_capacity(length as usize + 1);
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::Error::other(crate::ui_format!(
                "读取时文件变大，请重开",
                "File grew while opening. Reopen it."
            )));
        }
        let digest = Sha256::digest(&bytes).into();
        let mut text = if kind == TextKind::UnregisteredText {
            decode_unregistered_text(&bytes)?.into_owned()
        } else {
            String::from_utf8(bytes)
                .map_err(|_| io::Error::other(crate::i18n::tr("文件不是 UTF-8 编码")))?
        };
        let bom = text.starts_with('\u{feff}');
        if bom {
            text.drain(..3);
        }
        let crlf = text.contains("\r\n");
        let editable = !matches!(kind, TextKind::Preview | TextKind::UnregisteredText);
        if text.contains('\0')
            || (editable
                && text.contains('\r')
                && (!crlf
                    || text.matches('\r').count() != text.matches("\r\n").count()
                    || text.matches('\n').count() != text.matches("\r\n").count()))
        {
            return Err(io::Error::other(crate::i18n::tr(
                "此版本暂不编辑含二进制字符、旧式或混合换行的文件",
            )));
        }
        if crlf {
            if editable {
                text.retain(|c| c != '\r');
            } else {
                text = text.replace("\r\n", "\n");
            }
        }
        let projection = crate::formats::resolve(&path).and_then(|f| {
            let delimiter = match f.view {
                crate::formats::View::CommaTable => ',',
                crate::formats::View::TabTable => '\t',
                _ => return None,
            };
            Some(std::sync::Arc::new(crate::formats::Projection::Table(
                crate::table_preview::TablePreview::parse(&text, delimiter),
            )))
        });
        Ok((
            Self {
                projection,
                path,
                digest,
                kind,
                plugin_view: None,
                bom,
                crlf,
            },
            text,
        ))
    }

    pub(crate) fn plugin(
        path: PathBuf,
        digest: [u8; 32],
        label: crate::plugins::PluginView,
    ) -> Self {
        Self {
            path,
            digest,
            kind: TextKind::Plugin,
            projection: None,
            plugin_view: Some(label),
            bom: false,
            crlf: false,
        }
    }

    pub(crate) fn deferred(path: PathBuf) -> Self {
        Self {
            path,
            digest: [0; 32],
            kind: TextKind::Deferred,
            projection: None,
            plugin_view: None,
            bom: false,
            crlf: false,
        }
    }
    pub fn is_deferred(&self) -> bool {
        self.kind == TextKind::Deferred
    }
    pub fn projection(&self) -> Option<&std::sync::Arc<crate::formats::Projection>> {
        self.projection.as_ref()
    }

    pub fn is_unregistered_text(&self) -> bool {
        self.kind == TextKind::UnregisteredText
    }

    pub fn is_read_only(&self) -> bool {
        self.kind.is_read_only()
    }

    pub(crate) fn ebook(path: PathBuf, digest: [u8; 32], book: crate::ebook::Book) -> Self {
        Self {
            path,
            digest,
            kind: TextKind::Ebook,
            projection: Some(std::sync::Arc::new(crate::formats::Projection::Book(
                std::sync::Arc::new(book),
            ))),
            plugin_view: None,
            bom: false,
            crlf: false,
        }
    }

    pub(crate) fn presentation(
        path: PathBuf,
        digest: [u8; 32],
        slides: crate::formats::Slides,
    ) -> Self {
        Self {
            path,
            digest,
            kind: TextKind::Presentation,
            projection: Some(std::sync::Arc::new(crate::formats::Projection::Slides(
                slides,
            ))),
            plugin_view: None,
            bom: false,
            crlf: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn require_markdown(&self) -> io::Result<()> {
        if self.kind != TextKind::Markdown {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                crate::i18n::tr("请使用 Markdown 扩展名"),
            ));
        }
        Ok(())
    }

    pub(crate) fn require_editable(&self) -> io::Result<()> {
        if self.is_read_only() {
            return Err(read_only_preview());
        }
        Ok(())
    }

    fn stage(&self, path: &Path, text: &str) -> io::Result<(NamedTempFile, [u8; 32])> {
        self.require_editable()?;
        if matches!(self.kind, TextKind::Plain | TextKind::Markdown) {
            if text.contains(['\0', '\r']) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    crate::i18n::tr("无法编辑的文本格式"),
                ));
            }
            let extra = if self.crlf {
                text.matches('\n').count()
            } else {
                0
            };
            let bytes = (text.len() + extra + usize::from(self.bom) * 3) as u64;
            if self.kind == TextKind::Plain {
                check_size(bytes)?;
            } else if bytes > MARKDOWN_EDIT_LIMIT && path == self.path {
                return Err(io::Error::other(crate::ui_format!(
                    "Markdown 写出后超过 32 MiB，请另存副本。副本将以只读分页模式打开",
                    "Markdown exceeds 32 MiB. Save a copy instead. It will reopen in read-only pages."
                )));
            }
        }
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少目标目录")))?;
        let mut file = NamedTempFile::new_in(parent)?;
        let mut hash = Sha256::new();
        let mut writer = io::BufWriter::with_capacity(64 * 1024, &mut file);
        let mut write = |bytes: &[u8]| -> io::Result<()> {
            writer.write_all(bytes)?;
            hash.update(bytes);
            Ok(())
        };
        if self.bom {
            write(b"\xef\xbb\xbf")?;
        }
        if self.crlf {
            for part in text.split_inclusive('\n') {
                if let Some(line) = part.strip_suffix('\n') {
                    write(line.as_bytes())?;
                    write(b"\r\n")?;
                } else {
                    write(part.as_bytes())?;
                }
            }
        } else {
            write(text.as_bytes())?;
        }
        writer.flush()?;
        drop(writer);
        Ok((file, hash.finalize().into()))
    }

    pub fn save(&mut self, text: &str) -> io::Result<()> {
        self.prepare_save(text)?.commit(self)
    }

    pub fn prepare_save(&self, text: &str) -> io::Result<PreparedSave> {
        let (file, next) = self.stage(&self.path, text)?;
        let permissions = fs::metadata(&self.path)?.permissions();
        if permissions.readonly() {
            return Err(io::Error::other(crate::i18n::tr("文件为只读，请另存副本")));
        }
        file.as_file().set_permissions(permissions)?;
        file.as_file().sync_all()?;
        let mut disk = crate::external::open_regular(&self.path)?;
        let stamp = crate::external::Stamp::read(&disk)?;
        if crate::file_snapshot::digest(&mut disk)? != self.digest
            || crate::external::Stamp::read(&disk)? != stamp
        {
            return Err(io::Error::other(crate::i18n::tr(
                "磁盘文件已被修改，请另存副本",
            )));
        }
        Ok(PreparedSave {
            file,
            next,
            stamp,
            path: self.path.clone(),
            baseline: self.digest,
        })
    }

    /// Create a new file without overwriting a concurrent or pre-existing destination.
    pub fn save_as(&self, target: &Path, text: &str) -> io::Result<Self> {
        self.prepare_copy(target, text)?.publish()
    }
    pub fn prepare_copy(&self, target: &Path, text: &str) -> io::Result<PreparedCopy> {
        self.require_editable()?;
        let path = destination(target, self.kind)?;
        let (file, digest) = self.stage(&path, text)?;
        file.as_file().sync_all()?;
        Ok(PreparedCopy {
            file,
            document: Self {
                path,
                digest,
                ..self.clone()
            },
        })
    }
}
pub struct PreparedCopy {
    file: NamedTempFile,
    document: Document,
}
impl PreparedCopy {
    pub fn publish(self) -> io::Result<Document> {
        self.file.persist_noclobber(&self.document.path)?;
        Ok(self.document)
    }
}

pub struct PreparedSave {
    file: NamedTempFile,
    next: [u8; 32],
    baseline: [u8; 32],
    stamp: crate::external::Stamp,
    path: PathBuf,
}
impl PreparedSave {
    pub fn commit(self, doc: &mut Document) -> io::Result<()> {
        self.commit_recoverable(doc, None)
    }
    pub fn commit_recoverable(self, doc: &mut Document, slot: Option<&Path>) -> io::Result<()> {
        if let Some(slot) = slot {
            crate::DraftStore::record_save(slot, &self.path, self.next)?;
        }
        let result = self.publish(doc);
        if result.is_err()
            && let Some(slot) = slot
        {
            let _ = fs::remove_file(slot.with_extension("saving"));
        }
        result
    }
    fn publish(self, doc: &mut Document) -> io::Result<()> {
        if doc.path != self.path
            || doc.digest != self.baseline
            || crate::external::Stamp::read(&crate::external::open_regular(&self.path)?)?
                != self.stamp
        {
            return Err(io::Error::other(crate::i18n::tr(
                "磁盘文件已被修改，请另存副本",
            )));
        }
        self.file.persist(&self.path)?;
        doc.digest = self.next;
        Ok(())
    }
}

/// Only used after format dispatch. Decode strictly, including the tail of the file.
fn decode_unregistered_text(bytes: &[u8]) -> io::Result<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    let unsupported = || {
        io::Error::new(
            io::ErrorKind::Unsupported,
            crate::ui_format!(
                "无法按文本预览：文件可能是二进制文件，或使用了未识别的编码",
                "Cannot preview as text: the file may be binary or use an unrecognized encoding"
            ),
        )
    };
    let text: Cow<'_, str> = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff])
    {
        let little = bytes[0] == 0xff;
        let pairs = bytes[2..].chunks_exact(2);
        if !pairs.remainder().is_empty() {
            return Err(unsupported());
        }
        let units = pairs.map(|b| {
            if little {
                u16::from_le_bytes([b[0], b[1]])
            } else {
                u16::from_be_bytes([b[0], b[1]])
            }
        });
        Cow::Owned(
            char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .map_err(|_| unsupported())?,
        )
    } else {
        Cow::Borrowed(std::str::from_utf8(bytes).map_err(|_| unsupported())?)
    };
    if text.starts_with("%PDF-")
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c'))
    {
        return Err(unsupported());
    }
    Ok(text)
}

fn read_only_preview() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        crate::ui_format!("原文预览为只读", "Source preview is read-only"),
    )
}

fn destination(target: &Path, kind: TextKind) -> io::Result<PathBuf> {
    if kind.is_read_only() {
        return Err(read_only_preview());
    }
    if TextKind::for_path(target)? != kind {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            crate::ui_format!("请选择相同的文件格式", "Choose the same file format"),
        ));
    }
    let target = std::path::absolute(target)?;
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少目标目录")))?;
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少文件名")))?;
    Ok(parent.canonicalize()?.join(name))
}

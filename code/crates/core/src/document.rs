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

const TEXT_LIMIT: usize = 8 * 1024 * 1024;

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
        let mut bytes = Vec::new();
        if kind == TextKind::Markdown {
            let mut file = file;
            file.read_to_end(&mut bytes)?;
        } else {
            check_size(file.metadata()?.len())?;
            let mut reader = file.take(TEXT_LIMIT as u64 + 1);
            reader.read_to_end(&mut bytes)?;
            check_size(bytes.len() as u64)?;
        }
        let digest = Sha256::digest(&bytes).into();
        let raw = if kind == TextKind::UnregisteredText {
            decode_unregistered_text(&bytes)?
        } else {
            std::borrow::Cow::Borrowed(
                std::str::from_utf8(&bytes)
                    .map_err(|_| io::Error::other(crate::i18n::tr("文件不是 UTF-8 编码")))?,
            )
        };
        let content = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let crlf = content.contains("\r\n");
        let text = content.replace("\r\n", "\n");
        if text.contains('\0')
            || (!matches!(kind, TextKind::Preview | TextKind::UnregisteredText)
                && (text.contains('\r')
                    || (crlf && content.matches('\n').count() != content.matches("\r\n").count())))
        {
            return Err(io::Error::other(crate::i18n::tr(
                "此版本暂不编辑含二进制字符、旧式或混合换行的文件",
            )));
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
                bom: raw.len() != content.len(),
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
        if self.kind == TextKind::Plain {
            check_size(text.len() as u64)?;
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
            check_size((text.len() + extra + usize::from(self.bom) * 3) as u64)?;
        }
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少目标目录")))?;
        let mut file = NamedTempFile::new_in(parent)?;
        let mut hash = Sha256::new();
        let mut write = |bytes: &[u8]| -> io::Result<()> {
            file.write_all(bytes)?;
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
        Ok((file, hash.finalize().into()))
    }

    pub fn save(&mut self, text: &str) -> io::Result<()> {
        let (file, next) = self.stage(&self.path, text)?;
        let permissions = fs::metadata(&self.path)?.permissions();
        if permissions.readonly() {
            return Err(io::Error::other(crate::i18n::tr("文件为只读，请另存副本")));
        }
        file.as_file().set_permissions(permissions)?;
        file.as_file().sync_all()?;
        let mut disk = crate::external::open_regular(&self.path)?;
        if crate::file_snapshot::digest(&mut disk)? != self.digest {
            return Err(io::Error::other(crate::i18n::tr(
                "磁盘文件已被修改，请另存副本",
            )));
        }
        drop(disk);
        file.persist(&self.path)?;
        self.digest = next;
        Ok(())
    }

    /// Create a new file without overwriting a concurrent or pre-existing destination.
    pub fn save_as(&self, target: &Path, text: &str) -> io::Result<Self> {
        self.require_editable()?;
        let path = destination(target, self.kind)?;
        let (file, digest) = self.stage(&path, text)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(&path)?;
        Ok(Self {
            path,
            digest,
            ..self.clone()
        })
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

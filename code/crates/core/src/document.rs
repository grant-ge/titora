use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["md", "markdown", "mdown"]
                .iter()
                .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        })
}

pub fn is_plain_text(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
}

/// Lowercase extensions (without dots) for the read-only UTF-8 source viewer.
pub const TEXT_PREVIEW_EXTENSIONS: &[&str] = &[
    "json", "jsonl", "ndjson", "yaml", "yml", "toml", "csv", "tsv", "log", "xml", "html", "htm",
    "css",
];

pub fn is_text_preview(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        TEXT_PREVIEW_EXTENSIONS
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
    })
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
}

impl TextKind {
    pub(crate) fn for_path(path: &Path) -> io::Result<Self> {
        if is_markdown(path) {
            Ok(Self::Markdown)
        } else if is_plain_text(path) {
            Ok(Self::Plain)
        } else if is_text_preview(path) {
            Ok(Self::Preview)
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
    bom: bool,
    crlf: bool,
}

impl Document {
    /// Start editing a new, empty UTF-8 document at the chosen location.
    pub fn create(target: &Path) -> io::Result<Self> {
        let kind = TextKind::for_path(target)?;
        let path = destination(target, kind)?;
        fs::File::create_new(&path)?;
        Ok(Self {
            path,
            kind,
            digest: Sha256::digest([]).into(),
            bom: false,
            crlf: cfg!(windows),
        })
    }

    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        let kind = TextKind::for_path(path)?;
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
        let raw = std::str::from_utf8(&bytes)
            .map_err(|_| io::Error::other(crate::i18n::tr("文件不是 UTF-8 编码")))?;
        let content = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let crlf = content.contains("\r\n");
        let text = content.replace("\r\n", "\n");
        if text.contains('\0')
            || (kind != TextKind::Preview
                && (text.contains('\r')
                    || (crlf && content.matches('\n').count() != content.matches("\r\n").count())))
        {
            return Err(io::Error::other(crate::i18n::tr(
                "此版本暂不编辑含二进制字符、旧式或混合换行的文件",
            )));
        }
        Ok((
            Self {
                path,
                digest,
                kind,
                bom: raw.len() != content.len(),
                crlf,
            },
            text,
        ))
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
        if self.kind == TextKind::Preview {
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

fn read_only_preview() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        crate::ui_format!("原文预览为只读", "Source preview is read-only"),
    )
}

fn destination(target: &Path, kind: TextKind) -> io::Result<PathBuf> {
    if kind == TextKind::Preview {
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

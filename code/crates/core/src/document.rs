use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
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

#[derive(Clone, Serialize, Deserialize)]
pub struct Document {
    pub(crate) path: PathBuf,
    pub(crate) digest: [u8; 32],
    bom: bool,
    crlf: bool,
}

impl Document {
    /// Start editing a new, empty UTF-8 document at the chosen location.
    pub fn create(target: &Path) -> io::Result<Self> {
        let path = markdown_destination(target)?;
        fs::File::create_new(&path)?;
        Ok(Self {
            path,
            digest: Sha256::digest([]).into(),
            bom: false,
            crlf: cfg!(windows),
        })
    }

    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        if !is_markdown(path) {
            return Err(io::Error::other("当前迭代可编辑 Markdown 文件"));
        }
        let path = path.canonicalize()?;
        if !path.is_file() {
            return Err(io::Error::other("请选择普通文件"));
        }
        let bytes = fs::read(&path)?;
        let digest = Sha256::digest(&bytes).into();
        let raw =
            std::str::from_utf8(&bytes).map_err(|_| io::Error::other("文件不是 UTF-8 编码"))?;
        let content = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let crlf = content.contains("\r\n");
        let text = content.replace("\r\n", "\n");
        if text.contains('\0')
            || text.contains('\r')
            || (crlf && content.matches('\n').count() != content.matches("\r\n").count())
        {
            return Err(io::Error::other(
                "此版本暂不编辑含二进制字符、旧式或混合换行的文件",
            ));
        }
        Ok((
            Self {
                path,
                digest,
                bom: raw.len() != content.len(),
                crlf,
            },
            text,
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn stage(&self, path: &Path, text: &str) -> io::Result<(NamedTempFile, [u8; 32])> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("缺少目标目录"))?;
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
            return Err(io::Error::other("文件为只读，请另存副本"));
        }
        file.as_file().set_permissions(permissions)?;
        file.as_file().sync_all()?;
        let mut disk = crate::external::open_regular(&self.path)?;
        if crate::file_snapshot::digest(&mut disk)? != self.digest {
            return Err(io::Error::other("磁盘文件已被修改，请另存副本"));
        }
        drop(disk);
        file.persist(&self.path)?;
        self.digest = next;
        Ok(())
    }

    /// Create a new file without overwriting a concurrent or pre-existing destination.
    pub fn save_as(&self, target: &Path, text: &str) -> io::Result<Self> {
        let path = markdown_destination(target)?;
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

fn markdown_destination(target: &Path) -> io::Result<PathBuf> {
    if !is_markdown(target) {
        return Err(io::Error::other("请使用 Markdown 扩展名"));
    }
    let target = std::path::absolute(target)?;
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("缺少目标目录"))?;
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("缺少文件名"))?;
    Ok(parent.canonicalize()?.join(name))
}

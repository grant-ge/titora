//! Compare a tab's immutable save baseline with a live file and follow verified renames.
use crate::{WorkspaceFile, file_snapshot::digest, is_markdown};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[cfg(unix)]
type FileIdentity = (u64, u64);
#[cfg(windows)]
type FileIdentity = [u32; 3];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskContent {
    Current,
    Modified,
    Missing,
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskReport {
    original: PathBuf,
    baseline: [u8; 32],
    identity: Option<FileIdentity>,
    pub location: PathBuf,
    pub content: DiskContent,
}
impl DiskReport {
    pub fn moved(&self) -> bool {
        self.original != self.location
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Stamp {
    length: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    identity: FileIdentity,
    #[cfg(windows)]
    changed: i64,
}
impl Stamp {
    pub(crate) fn reusable_for_search(&self) -> bool {
        // Large files keep the streaming reader. Skip caching when a filesystem reports
        // an unspecified identity or a whole-second change time.
        #[cfg(unix)]
        let precise = self.identity.1 != 0 && self.changed.1 != 0;
        #[cfg(windows)]
        let precise = self.identity[1..] != [0, 0] && self.changed % 10_000_000 != 0;
        precise && self.length <= 8 * 1024 * 1024
    }

    pub(crate) fn read(file: &File) -> io::Result<Self> {
        let m = file.metadata()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        let (identity, changed) = platform::version(file)?;
        Ok(Self {
            length: m.len(),
            modified: m.modified()?,
            #[cfg(unix)]
            identity: (m.dev(), m.ino()),
            #[cfg(unix)]
            changed: (m.ctime(), m.ctime_nsec()),
            #[cfg(windows)]
            identity,
            #[cfg(windows)]
            changed,
        })
    }
}
pub(crate) fn open_regular(path: &Path) -> io::Result<File> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::other(crate::i18n::tr("原路径已不是普通文件")));
    }
    File::open(path)
}
pub(crate) struct DirectoryHandle(File);
impl DirectoryHandle {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options
                .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS);
        }
        options.open(path).map(Self)
    }
    pub fn location(&self) -> Option<PathBuf> {
        platform::location(&self.0)
    }
    pub fn still_at(&self, path: &Path) -> bool {
        Self::open(path)
            .and_then(|other| Ok(Stamp::read(&other.0)?.identity == Stamp::read(&self.0)?.identity))
            .unwrap_or(false)
    }
}
/// Only open tabs retain a handle. Polling reads bytes on first check or a metadata change.
pub struct DiskWatch {
    path: PathBuf,
    baseline: [u8; 32],
    file: Option<File>,
    last: Option<(Stamp, bool)>,
    preview_stamp: Option<Stamp>,
    located: PathBuf,
}
impl WorkspaceFile {
    fn baseline(&self) -> [u8; 32] {
        match self {
            Self::Markdown(d) | Self::Text(d) => d.digest,
            Self::Word(d) => d.package.digests().1,
            Self::Excel(d) => d.package.digests().1,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Pdf(d) => d.source_digest,
        }
    }
    pub fn watch_disk(&self) -> DiskWatch {
        DiskWatch {
            path: self.path().into(),
            baseline: self.baseline(),
            file: if matches!(self, Self::Text(doc) if doc.is_deferred()) {
                None
            } else {
                open_regular(self.path()).ok()
            },
            last: None,
            preview_stamp: match self {
                Self::Text(d) => d.projection().and_then(|p| match p.as_ref() {
                    crate::formats::Projection::PagedText(model) => Some(model.stamp.clone()),
                    _ => None,
                }),
                _ => None,
            },
            located: self.path().into(),
        }
    }
    /// Keep the editor and original save fingerprint when the same retained file moved.
    pub fn follow_move(&mut self, report: &DiskReport) -> io::Result<()> {
        if !report.moved()
            || self.path() != report.original
            || self.baseline() != report.baseline
            || !matches!(report.content, DiskContent::Current | DiskContent::Modified)
        {
            return Err(io::Error::other(crate::i18n::tr("移动记录已过期")));
        }
        self.relocate(&report.location, report.identity)
    }
    /// Adopt a completed workspace command immediately, retaining the original save fingerprint.
    pub fn follow_workspace_move(
        &mut self,
        watch: &DiskWatch,
        destination: &Path,
    ) -> io::Result<()> {
        if self.path() != watch.path || self.baseline() != watch.baseline {
            return Err(io::Error::other(crate::i18n::tr(
                "标签已切换到其他文件版本",
            )));
        }
        let file = watch
            .file
            .as_ref()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少原文件句柄")))?;
        self.relocate(destination, Some(Stamp::read(file)?.identity))
    }
    fn relocate(&mut self, destination: &Path, identity: Option<FileIdentity>) -> io::Result<()> {
        let path = destination.to_owned();
        let id = Stamp::read(&open_regular(&path)?)?.identity;
        if Some(id) != identity
            || open_regular(self.path())
                .and_then(|file| Stamp::read(&file))
                .is_ok_and(|s| s.identity != id)
        {
            return Err(io::Error::other(crate::i18n::tr(
                "文件位置再次变化，请等待目录刷新",
            )));
        }
        let ext = |x: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(x));
        match self {
            Self::Markdown(d) if is_markdown(&path) => d.path = path,
            Self::Text(d)
                if crate::document::TextKind::for_path(&path).ok() == Some(d.kind)
                    && (d.kind != crate::document::TextKind::Plugin
                        || d.path()
                            .extension()
                            .zip(path.extension())
                            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)))
                    && crate::formats::resolve(&path).map(|f| f.view)
                        == crate::formats::resolve(d.path()).map(|f| f.view) =>
            {
                d.path = path
            }
            Self::Word(d) if ext("docx") => d.package.path = path,
            Self::Excel(d) if ext("xlsx") => d.package.path = path,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::Pdf(d) if ext("pdf") => d.path = path,
            _ => {
                return Err(io::Error::other(crate::i18n::tr(
                    "文件扩展名已更改，可另存本地副本",
                )));
            }
        }
        Ok(())
    }
}
impl DiskWatch {
    pub fn poll(&mut self) -> DiskReport {
        let result = self.inspect();
        // A retained handle is useful for renames. Release a deleted file so that the OS
        // can reclaim its storage and, on Windows, allow its name to be reused.
        if result.is_err() && self.file.as_ref().is_some_and(unlinked) {
            self.file = None;
            self.last = None;
        }
        let content = match result {
            Ok(true) => DiskContent::Current,
            Ok(false) => DiskContent::Modified,
            Err(e) if e.kind() == io::ErrorKind::NotFound => DiskContent::Missing,
            Err(e) => DiskContent::Unavailable(e.to_string()),
        };
        DiskReport {
            original: self.path.clone(),
            baseline: self.baseline,
            identity: self.last.as_ref().map(|(s, _)| s.identity),
            location: self.located.clone(),
            content,
        }
    }
    fn inspect(&mut self) -> io::Result<bool> {
        // Prefer the named file on atomic replacement, even if an editor keeps the old inode as a backup.
        let (mut path, mut file) = match open_regular(&self.located) {
            Ok(f) => (self.located.clone(), f),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let Some(old) = &self.file else { return Err(e) };
                let Some(candidate) = platform::location(old) else {
                    return Err(e);
                };
                let Ok(f) = open_regular(&candidate) else {
                    return Err(e);
                };
                if Stamp::read(&f)?.identity != Stamp::read(old)?.identity {
                    return Err(e);
                }
                (candidate, f)
            }
            Err(e) => return Err(e),
        };
        let stamp = Stamp::read(&file)?;
        // A case-only rename on a case-insensitive volume keeps the old spelling openable.
        if let Some(old) = &self.file
            && Stamp::read(old)?.identity == stamp.identity
            && let Some(actual) = platform::location(old)
            && actual != path
            && actual.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase()
        {
            path = actual;
        }
        let current = if let Some((last, same)) = &self.last
            && last == &stamp
        {
            *same
        } else {
            let same = match &self.preview_stamp {
                Some(initial) => *initial == stamp,
                None => digest(&mut file)? == self.baseline,
            };
            if Stamp::read(&file)? != stamp {
                return Err(io::Error::other(crate::i18n::tr(
                    "磁盘文件正在写入，等待下一次检查",
                )));
            }
            same
        };
        self.file = Some(file);
        self.located = path;
        self.last = Some((stamp, current));
        Ok(current)
    }
}

#[cfg(unix)]
fn unlinked(f: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    f.metadata().is_ok_and(|m| m.nlink() == 0)
}
#[cfg(windows)]
fn unlinked(f: &File) -> bool {
    platform::unlinked(f)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        ffi::OsString,
        os::{fd::AsRawFd, unix::ffi::OsStringExt},
    };
    unsafe extern "C" {
        fn titora_handle_path(fd: i32, buf: *mut u8, len: usize) -> usize;
    }
    pub fn location(f: &File) -> Option<PathBuf> {
        let mut buf = vec![0u8; 1024];
        let n = unsafe { titora_handle_path(f.as_raw_fd(), buf.as_mut_ptr(), buf.len()) };
        if n == 0 {
            return None;
        }
        buf.truncate(n);
        Some(OsString::from_vec(buf).into())
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::OsString,
        os::windows::{ffi::OsStringExt, io::AsRawHandle},
        ptr::from_mut,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_NAME_NORMALIZED, FILE_STANDARD_INFO,
        FileBasicInfo, FileStandardInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        GetFinalPathNameByHandleW,
    };

    pub fn location(f: &File) -> Option<PathBuf> {
        let mut buf = vec![0; 512];
        loop {
            let n = unsafe {
                GetFinalPathNameByHandleW(
                    f.as_raw_handle(),
                    buf.as_mut_ptr(),
                    buf.len().try_into().ok()?,
                    FILE_NAME_NORMALIZED,
                )
            } as usize;
            if n == 0 {
                return None;
            }
            if n < buf.len() {
                return Some(OsString::from_wide(&buf[..n]).into());
            }
            // An undersized buffer returns the required size including the terminator.
            buf.resize(n.checked_add(1)?, 0);
        }
    }
    pub fn unlinked(f: &File) -> bool {
        let mut info = FILE_STANDARD_INFO::default();
        let ok = unsafe {
            GetFileInformationByHandleEx(
                f.as_raw_handle(),
                FileStandardInfo,
                from_mut(&mut info).cast(),
                size_of::<FILE_STANDARD_INFO>() as u32,
            )
        };
        ok != 0 && info.DeletePending
    }
    pub fn version(f: &File) -> io::Result<([u32; 3], i64)> {
        let mut id = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut id) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut basic = FILE_BASIC_INFO::default();
        if unsafe {
            GetFileInformationByHandleEx(
                f.as_raw_handle(),
                FileBasicInfo,
                from_mut(&mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok((
            [id.dwVolumeSerialNumber, id.nFileIndexHigh, id.nFileIndexLow],
            basic.ChangeTime,
        ))
    }
}
#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::*;
    use std::os::fd::AsRawFd;
    pub fn location(f: &File) -> Option<PathBuf> {
        fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())).ok()
    }
}

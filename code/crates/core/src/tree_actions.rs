//! Filesystem commands bound to the entry selected when a workspace menu opened.
use crate::{Document, Tree, external::DirectoryHandle};
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

pub struct TreeTarget {
    root: PathBuf,
    path: PathBuf,
    selected: DirectoryHandle,
    parent: DirectoryHandle,
    directory: bool,
}

#[cfg(not(windows))]
pub fn open_default(path: &Path) -> io::Result<()> {
    let launcher = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let output = std::process::Command::new(launcher).arg(path).output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(crate::ui_format!(
            "系统打开失败（{}） {}",
            "System open failed ({}) {}",
            output.status,
            error.trim()
        )));
    }
    Ok(())
}

impl Tree {
    pub fn target(&self, path: &Path) -> io::Result<TreeTarget> {
        if !path.starts_with(&self.root) || path.canonicalize()? != path {
            return Err(io::Error::other(crate::i18n::tr(
                "请选择工作区中的普通文件或文件夹",
            )));
        }
        let meta = fs::symlink_metadata(path)?;
        if !(meta.is_dir() || meta.is_file()) {
            return Err(io::Error::other(crate::i18n::tr("此条目不支持目录操作")));
        }
        let parent = if path == self.root {
            path
        } else {
            path.parent().unwrap()
        };
        Ok(TreeTarget {
            root: self.root.clone(),
            path: path.into(),
            selected: DirectoryHandle::open(path)?,
            parent: DirectoryHandle::open(parent)?,
            directory: meta.is_dir(),
        })
    }
}

impl TreeTarget {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn is_root(&self) -> bool {
        self.path == self.root
    }
    pub fn is_directory(&self) -> bool {
        self.directory
    }
    pub fn open_with_default_app(&self) -> io::Result<()> {
        self.validate()?;
        if self.directory {
            return Err(io::Error::other(crate::i18n::tr("请选择文件")));
        }
        crate::open_default(&self.path)
    }
    pub fn container(&self) -> &Path {
        if self.directory {
            &self.path
        } else {
            self.path.parent().unwrap()
        }
    }
    pub fn validate(&self) -> io::Result<()> {
        let parent = if self.is_root() {
            &self.path
        } else {
            self.path.parent().unwrap()
        };
        if self.path.canonicalize()? != self.path
            || !self.selected.still_at(&self.path)
            || !self.parent.still_at(parent)
        {
            return Err(io::Error::other(crate::i18n::tr(
                "所选条目已变化，请重新选择",
            )));
        }
        Ok(())
    }
    fn mutable_entry(&self) -> io::Result<()> {
        if self.is_root() {
            return Err(io::Error::other(crate::i18n::tr(
                "工作区根目录不能执行此操作",
            )));
        }
        self.validate()
    }
    fn new_path(&self, name: &str) -> io::Result<PathBuf> {
        self.validate()?;
        validate_name(name)?;
        Ok(self.container().join(name))
    }
    pub fn create_markdown(&self, name: &str) -> io::Result<Document> {
        let path = self.new_path(name)?;
        if !crate::is_markdown(&path) {
            return Err(io::Error::other(crate::i18n::tr("请使用 Markdown 扩展名")));
        }
        Document::create(&path)
    }
    pub fn create_plain_text(&self, name: &str) -> io::Result<Document> {
        let path = self.new_path(name)?;
        if !crate::is_plain_text(&path) {
            return Err(io::Error::other(crate::ui_format!(
                "请使用 .txt 扩展名",
                "Use a .txt extension"
            )));
        }
        Document::create(&path)
    }
    pub fn create_workbook(&self, name: &str) -> io::Result<PathBuf> {
        let path = self.new_path(name)?;
        crate::Workbook::create(&path)?;
        Ok(path)
    }
    pub fn create_word(&self, name: &str) -> io::Result<PathBuf> {
        let path = self.new_path(name)?;
        Document::create_word(&path)?;
        Ok(path)
    }
    pub fn create_directory(&self, name: &str) -> io::Result<PathBuf> {
        let path = self.new_path(name)?;
        fs::create_dir(&path)?;
        Ok(path)
    }
    pub fn rename(&self, name: &str) -> io::Result<PathBuf> {
        self.mutable_entry()?;
        validate_name(name)?;
        self.relocate(self.path.with_file_name(name))
    }
    pub fn move_into(&self, directory: &Path) -> io::Result<PathBuf> {
        self.mutable_entry()?;
        let directory = directory.canonicalize()?;
        if !directory.starts_with(&self.root) || !directory.is_dir() {
            return Err(io::Error::other(crate::i18n::tr(
                "请选择当前工作区中的目标文件夹",
            )));
        }
        if self.directory && directory.starts_with(&self.path) {
            return Err(io::Error::other(crate::i18n::tr(
                "不能把文件夹移入自身或其子目录",
            )));
        }
        self.relocate(directory.join(self.path.file_name().unwrap()))
    }
    fn relocate(&self, destination: PathBuf) -> io::Result<PathBuf> {
        if destination.as_os_str() != self.path.as_os_str() {
            rename_exclusive(&self.path, &destination)?;
        }
        Ok(destination)
    }
    pub fn trash_if_confirmed(&self, confirm: impl FnOnce(&Path) -> bool) -> io::Result<bool> {
        self.mutable_entry()?;
        if !confirm(&self.path) {
            return Ok(false);
        }
        self.mutable_entry()?;
        #[cfg(windows)]
        crate::windows_shell::recycle(self)?;
        #[cfg(not(windows))]
        platform_trash(&self.path)?;
        Ok(true)
    }
}

fn validate_name(name: &str) -> io::Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if Path::new(name).file_name() != Some(OsStr::new(name))
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        || reserved
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            crate::i18n::tr("请输入有效的单个文件名"),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn titora_rename_exclusive(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
        ) -> i32;
    }
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    if unsafe { titora_rename_exclusive(from.as_ptr(), to.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let (from, to) = (wide(from), wide(to));
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // An existence check followed by rename would race another workspace writer.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", target_env = "gnu")
)))]
fn rename_exclusive(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        crate::i18n::tr("此平台尚未接入安全移动"),
    ))
}

#[cfg(target_os = "macos")]
fn platform_trash(path: &Path) -> io::Result<()> {
    use std::{
        ffi::{CStr, CString, c_char},
        os::unix::ffi::OsStrExt,
    };
    unsafe extern "C" {
        fn titora_trash(path: *const c_char, error: *mut c_char, capacity: usize) -> i32;
    }
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut message = [0; 1024];
    if unsafe { titora_trash(path.as_ptr(), message.as_mut_ptr(), message.len()) } == 0 {
        return Err(io::Error::other(
            unsafe { CStr::from_ptr(message.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn platform_trash(path: &Path) -> io::Result<()> {
    // GIO reports unsupported volumes. Never fall back to permanent deletion.
    let output = std::process::Command::new("/usr/bin/gio")
        .args(["trash", "--"])
        .arg(path)
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn platform_trash(_: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        crate::i18n::tr("当前平台的回收站尚未接入"),
    ))
}

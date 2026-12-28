// zed-async-tar 0.5 uses only set(). Its xattr 0.2 dependency still
// references libc::ENOATTR, which libc no longer defines on Linux.
#[cfg(unix)]
pub use xattr_current::set;

//! Read a packed bitmap when GPUI does not recognize a Windows clipboard format.
use std::{ffi::c_void, io, ptr};

const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(owner: *mut c_void) -> i32;
    fn GetClipboardData(format: u32) -> *mut c_void;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn CloseClipboard() -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(handle: *mut c_void) -> *const u8;
    fn GlobalUnlock(handle: *mut c_void) -> i32;
    fn GlobalSize(handle: *mut c_void) -> usize;
}

pub(super) fn read() -> io::Result<Option<Vec<u8>>> {
    // The OS owns the handle. Copy while the clipboard is open and the memory locked.
    unsafe {
        if IsClipboardFormatAvailable(CF_DIBV5) == 0 && IsClipboardFormatAvailable(CF_DIB) == 0 {
            return Ok(None);
        }
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let Some(format) = [CF_DIBV5, CF_DIB]
                .into_iter()
                .find(|f| IsClipboardFormatAvailable(*f) != 0)
            else {
                return Ok(None);
            };
            let handle = GetClipboardData(format);
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let size = GlobalSize(handle);
            if size == 0 || size > isize::MAX as usize {
                return Err(io::Error::other(crate::tr("剪贴板位图长度无效")));
            }
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(size).map_err(io::Error::other)?;
            let data = GlobalLock(handle);
            if data.is_null() {
                return Err(io::Error::last_os_error());
            }
            bytes.extend_from_slice(std::slice::from_raw_parts(data, size));
            GlobalUnlock(handle);
            Ok(Some(bytes))
        })();
        CloseClipboard();
        result
    }
}

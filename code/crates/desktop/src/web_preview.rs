#![cfg(target_os = "macos")]

use std::{ffi::CString, io, os::unix::ffi::OsStrExt, path::Path};

unsafe extern "C" {
    fn titora_show_web_preview(path: *const std::ffi::c_char, english: bool) -> i32;
}

/// Opens a nonmodal preview. Call on the AppKit main thread.
pub(crate) fn show(path: &Path, english: bool) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // AppKit copies the path during the call. The window owns its subsequent loads.
    let error = unsafe { titora_show_web_preview(path.as_ptr(), english) };
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error))
    }
}

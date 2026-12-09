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

unsafe extern "C" {
    fn titora_show_slides(
        path: *const std::ffi::c_char,
        title: *const std::ffi::c_char,
        lease: *mut std::ffi::c_void,
        release: extern "C" fn(*mut std::ffi::c_void),
    ) -> i32;
}

pub(crate) fn show_slides(
    snapshot: std::sync::Arc<tempfile::NamedTempFile>,
    title: &str,
) -> io::Result<()> {
    extern "C" fn release(ptr: *mut std::ffi::c_void) {
        unsafe {
            drop(std::sync::Arc::from_raw(
                ptr.cast::<tempfile::NamedTempFile>(),
            ));
        }
    }
    let path = CString::new(snapshot.path().as_os_str().as_bytes())?;
    let title = CString::new(title)?;
    let lease = std::sync::Arc::into_raw(snapshot).cast_mut().cast();
    let error = unsafe { titora_show_slides(path.as_ptr(), title.as_ptr(), lease, release) };
    if error == 0 {
        Ok(())
    } else {
        release(lease);
        Err(io::Error::from_raw_os_error(error))
    }
}

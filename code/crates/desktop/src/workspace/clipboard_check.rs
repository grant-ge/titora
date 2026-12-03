// Only the explicit keyboard acceptance command uses this guard. Leave another
// application's pasteboard contents alone, including image and file-list formats.
#[cfg(target_os = "macos")]
mod platform {
    use objc2::{class, msg_send, runtime::AnyObject};
    fn board() -> *mut AnyObject {
        unsafe { msg_send![class!(NSPasteboard), generalPasteboard] }
    }
    pub fn empty() -> bool {
        unsafe {
            let types: *mut AnyObject = msg_send![board(), types];
            let count: usize = msg_send![types, count];
            count == 0
        }
    }
    pub fn revision() -> i64 {
        unsafe { msg_send![board(), changeCount] }
    }
    pub fn clear_if_owned(revision_id: i64) {
        if revision() == revision_id {
            unsafe {
                let _: isize = msg_send![board(), clearContents];
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CountClipboardFormats() -> i32;
        fn GetClipboardSequenceNumber() -> u32;
        fn OpenClipboard(owner: *mut std::ffi::c_void) -> i32;
        fn EmptyClipboard() -> i32;
        fn CloseClipboard() -> i32;
    }
    pub fn empty() -> bool {
        unsafe { CountClipboardFormats() == 0 }
    }
    pub fn revision() -> i64 {
        unsafe { GetClipboardSequenceNumber().into() }
    }
    pub fn clear_if_owned(revision_id: i64) {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                if revision() == revision_id {
                    EmptyClipboard();
                }
                CloseClipboard();
            }
        }
    }
}

pub(super) use platform::{clear_if_owned, empty, revision};

//! One input page per process. The recognizer never gets the source PDF path.
use super::*;
use std::io::{Read, Write};

unsafe extern "C" {
    fn titora_recognize_page(data: *const u8, len: usize) -> *const c_void;
}

pub fn ocr_worker_main() -> io::Result<()> {
    let mut png = Vec::new();
    std::io::stdin()
        .take((16 << 20) + 1)
        .read_to_end(&mut png)?;
    if png.len() > 16 << 20 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: synchronous call, no escaping borrow. take_bytes releases +1 CFData.
    let reply = take_bytes(unsafe { titora_recognize_page(png.as_ptr(), png.len()) })?;
    io::stdout().lock().write_all(&reply)
}

//! Measure a frozen Word revision through the same print job used by desktop preview.
use std::io;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn main() -> io::Result<()> {
    use serde_json::json;
    use std::{
        cell::Cell,
        fs,
        path::Path,
        time::{Duration, Instant},
    };
    use titora_core::WordDocument;

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, directory, tail @ ..] = args.as_slice() else {
        return Err(io::Error::other(
            "用法: word_print SOURCE NEW_DIR [CANCEL_AFTER_MS]",
        ));
    };
    let delay = match tail {
        [] => None,
        [value] => Some(Duration::from_millis(
            value
                .to_str()
                .unwrap_or("")
                .parse()
                .map_err(io::Error::other)?,
        )),
        _ => return Err(io::Error::other("只接受一个取消时限")),
    };
    let directory = Path::new(directory);
    fs::create_dir(directory)?;
    let output = directory.join("合同.pdf");
    let start = Instant::now();
    let doc = WordDocument::open(Path::new(source))?;
    let job = doc.body_pdf_range_export()?;
    let open_ms = start.elapsed().as_millis();
    let mut cancel_lag_ms = None;
    let mut longest_poll_gap_ms = None;
    if let Some(delay) = delay {
        let start = Instant::now();
        let last_poll = Cell::new(Duration::ZERO);
        let longest = Cell::new(Duration::ZERO);
        let result = job(&output, None, &|| {
            let now = start.elapsed();
            longest.set(longest.get().max(now - last_poll.replace(now)));
            now >= delay
        });
        if !matches!(result, Err(ref err) if err.kind() == io::ErrorKind::Interrupted) {
            return Err(io::Error::other(format!("未按预期取消排印: {result:?}")));
        }
        cancel_lag_ms = Some(start.elapsed().saturating_sub(delay).as_millis());
        longest_poll_gap_ms = Some(longest.get().as_millis());
        if fs::read_dir(directory)?.next().transpose()?.is_some() {
            return Err(io::Error::other("取消后留下了文件"));
        }
    }
    let start = Instant::now();
    let pages = job(&output, None, &|| false)?;
    println!(
        "{}",
        json!({
            "open_ms": open_ms, "cancel_after_ms": delay.map(|d| d.as_millis()),
            "cancel_lag_ms": cancel_lag_ms, "longest_poll_gap_ms": longest_poll_gap_ms,
            "export_ms": start.elapsed().as_millis(), "pages": pages, "pdf_bytes": fs::metadata(output)?.len()
        })
    );
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn main() -> io::Result<()> {
    Err(io::Error::other("需要 macOS 或 Windows 原生排印后端"))
}

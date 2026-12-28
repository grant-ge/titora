//! Measure a wrapped worksheet using the desktop preview's frozen revision.
use std::io;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn main() -> io::Result<()> {
    use std::{path::Path, time::Instant};
    use titora_core::{SheetPrintOptions, Workbook};

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, output, pages @ ..] = args.as_slice() else {
        return Err(io::Error::other(
            "用法: sheet_print SOURCE.xlsx OUTPUT.pdf [FIRST LAST]",
        ));
    };
    let range = match pages {
        [] => None,
        [first, last] => {
            let page = |value: &std::ffi::OsStr| {
                value
                    .to_str()
                    .unwrap_or("")
                    .parse::<usize>()
                    .map_err(io::Error::other)
            };
            Some(page(first)?..=page(last)?)
        }
        _ => return Err(io::Error::other("页码范围需要起止页")),
    };
    let start = Instant::now();
    let revision = Workbook::open(Path::new(source))?.sheet_print_revision(0);
    let options = SheetPrintOptions {
        wrap_text: true,
        ..Default::default()
    };
    let (pages, scope) = revision.write(options, Path::new(output), range, &|| false)?;
    println!(
        "{}",
        serde_json::json!({"pages":pages,"elapsed_ms":start.elapsed().as_millis(),
                                      "scope":scope.description})
    );
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn main() -> io::Result<()> {
    Err(io::Error::other("需要 macOS 或 Windows 原生排印后端"))
}

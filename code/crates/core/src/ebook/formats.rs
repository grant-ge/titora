//! Other book containers feed the same paragraph or fixed-page reader.
use super::*;
use base64::Engine;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::{NamedTempFile, TempDir};

pub(super) fn read(
    path: &Path,
    snapshot: NamedTempFile,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Book> {
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "epub" | "kepub" => read_epub(path, snapshot.reopen()?, check),
        "fb2" => fictionbook(
            path,
            limited(snapshot.reopen()?, EXPANDED_LIMIT, check)?,
            check,
        ),
        "fbz" | "zip" => {
            let mut archive = ZipArchive::new(snapshot.reopen()?)?;
            let name = archive
                .file_names()
                .find(|s| s.to_ascii_lowercase().ends_with(".fb2"))
                .ok_or_else(|| invalid("Missing FictionBook document"))?
                .to_owned();
            let data = limited(archive.by_name(&name)?, EXPANDED_LIMIT, check)?;
            fictionbook(path, data, check)
        }
        "cbz" => comic(path, snapshot),
        "cbr" | "cb7" => {
            let temp = TempDir::new()?;
            let output = temp.path().join("pages.zip");
            let tar = if cfg!(windows) {
                std::env::var_os("SystemRoot")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
                    .join("System32/tar.exe")
            } else {
                "/usr/bin/bsdtar".into()
            };
            let mut command = Command::new(&tar);
            command
                .args(["-cf"])
                .arg(&output)
                .args(["--format", "zip", "--options", "zip:compression=store"])
                .arg(format!("@{}", snapshot.path().display()));
            run_job(&mut command, temp.path(), &output, false, check)?;
            let mut pages = NamedTempFile::new()?;
            io::copy(&mut File::open(&output)?, pages.as_file_mut())?;
            comic(path, pages)
        }
        "djvu" | "djv" => djvu(path, snapshot, check),
        #[cfg(any(windows, target_os = "macos"))]
        "azw4" => print_replica(path, snapshot, check),
        _ => {
            let temp = TempDir::new()?;
            let source = temp.path().join(format!("book.{ext}"));
            let output = temp.path().join("book.epub");
            let _source = snapshot.persist(&source)?;
            let exe = calibre().ok_or_else(|| {
                unsupported(
                    "阅读此 Kindle 格式需要 calibre。安装后重新打开原书即可。",
                    "Install calibre, then reopen this Kindle book.",
                )
            })?;
            let mut command = Command::new(exe);
            command.env("CALIBRE_CONFIG_DIRECTORY", temp.path().join("config"));
            command.arg(&source).arg(&output).args([
                "--output-profile",
                "tablet",
                "--no-default-epub-cover",
            ]);
            run_job(&mut command, temp.path(), &output, false, check)?;
            read_epub(path, File::open(output)?, check)
        }
    }
}
fn calibre() -> Option<PathBuf> {
    let mut candidates = vec![];
    if let Some(p) = std::env::var_os("TITORA_EBOOK_CONVERT") {
        candidates.push(p.into());
    }
    #[cfg(target_os = "macos")]
    {
        let rel = "calibre.app/Contents/MacOS/ebook-convert";
        if let Ok(exe) = std::env::current_exe()
            && let Some(contents) = exe.parent().and_then(Path::parent)
        {
            candidates.push(contents.join("Helpers").join(rel));
            if let Some(folder) = contents.parent().and_then(Path::parent) {
                candidates.push(folder.join(rel));
            }
        }
        candidates.push(Path::new("/Applications").join(rel));
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(Path::new(&home).join("Applications").join(rel));
        }
    }
    #[cfg(windows)]
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(var) {
            candidates.push(Path::new(&dir).join("Calibre2/ebook-convert.exe"));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(
            std::env::split_paths(&path)
                .filter(|d| d.is_absolute())
                .map(|d| {
                    d.join(if cfg!(windows) {
                        "ebook-convert.exe"
                    } else {
                        "ebook-convert"
                    })
                }),
        );
    }
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
}
fn limited(r: impl Read, max: usize, check: &dyn Fn() -> io::Result<()>) -> io::Result<Vec<u8>> {
    let data = crate::office::read_part_checked(r.take(max as u64 + 1), check)?;
    if data.len() > max {
        Err(limit())
    } else {
        Ok(data)
    }
}
// Do not follow links out of the private conversion folder.
fn check_work_directory(root: &Path) -> io::Result<()> {
    let mut directories = vec![root.to_owned()];
    let mut total = 0u64;
    let mut count = 0;
    while let Some(dir) = directories.pop() {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            count += 1;
            if kind.is_dir() {
                directories.push(entry.path());
            } else if kind.is_file() {
                match entry.metadata() {
                    Ok(meta) => total = total.saturating_add(meta.len()),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e),
                }
            }
            if total > 1536 << 20 || count > 32768 {
                return Err(limit());
            }
        }
    }
    Ok(())
}
fn terminate_conversion(child: &mut std::process::Child, exited: bool) {
    #[cfg(not(windows))]
    let _ = exited;
    #[cfg(unix)]
    // This process created a new group with the child as its leader.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    if !exited {
        let _ = Command::new(
            std::path::PathBuf::from(
                std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
            )
            .join("System32/taskkill.exe"),
        )
        .args(["/PID", &child.id().to_string(), "/T", "/F"])
        .output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_job(
    command: &mut Command,
    dir: &Path,
    output: &Path,
    capture_stdout: bool,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    check()?;
    static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _slot = loop {
        match SLOT.try_lock() {
            Ok(slot) => break slot,
            Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                check()?;
                std::thread::sleep(Duration::from_millis(35));
            }
        }
    };
    let tmp = dir.join("scratch");
    fs::create_dir(&tmp)?;
    command
        .env("TMPDIR", &tmp)
        .env("TEMP", &tmp)
        .env("TMP", &tmp);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let log = tempfile::tempfile()?;
    let mut child = command
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(if capture_stdout {
            File::create(output)?
        } else {
            log.try_clone()?
        })
        .stderr(Stdio::from(log.try_clone()?))
        .spawn()?;
    let start = Instant::now();
    let mut audit = start;
    loop {
        let status = match child.try_wait() {
            Ok(status) => status,
            Err(e) => {
                terminate_conversion(&mut child, false);
                return Err(e);
            }
        };
        if let Err(e) = check().and_then(|_| {
            if audit.elapsed() >= Duration::from_secs(1) || status.is_some() {
                check_work_directory(dir)?;
                audit = Instant::now();
            }
            if start.elapsed() > Duration::from_secs(180)
                || output.metadata().is_ok_and(|m| m.len() > 512 << 20)
                || log.metadata()?.len() > 4 << 20
            {
                Err(limit())
            } else {
                Ok(())
            }
        }) {
            terminate_conversion(&mut child, status.is_some());
            return Err(e);
        }
        if let Some(status) = status {
            if status.success() {
                return Ok(());
            }
            use std::io::Seek;
            let mut log = log;
            log.rewind()?;
            let mut message = String::new();
            let _ = log.take(4 << 20).read_to_string(&mut message);
            if message.to_ascii_lowercase().contains("drm") {
                return Err(unsupported(
                    "此电子书受 DRM 保护",
                    "This book is protected by DRM",
                ));
            }
            let detail = message
                .lines()
                .rev()
                .find(|s| !s.trim().is_empty())
                .unwrap_or("")
                .chars()
                .take(200)
                .collect::<String>();
            return Err(invalid(crate::ui_format!(
                "无法读取电子书：{detail}",
                "Could not read book: {detail}"
            )));
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}
fn fictionbook(
    path: &Path,
    bytes: Vec<u8>,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Book> {
    let declaration = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    let declared = declaration
        .split_once("?>")
        .and_then(|(header, _)| header.split_once("encoding"))
        .and_then(|(_, v)| v.trim_start().strip_prefix('='))
        .and_then(|v| v.trim_start().split(['\'', '"']).nth(1))
        .and_then(|name| encoding_rs::Encoding::for_label(name.as_bytes()));
    let encoding = encoding_rs::Encoding::for_bom(&bytes)
        .map(|(enc, _)| enc)
        .or(declared)
        .unwrap_or(encoding_rs::UTF_8);
    let (xml, _, errors) = encoding.decode(&bytes);
    if errors {
        return Err(invalid("Invalid FictionBook text encoding"));
    }
    let tree = parse(&xml)?;
    if tag(tree.root_element()) != "FictionBook" {
        return Err(invalid("Expected FictionBook document"));
    }
    let mut book = Book::empty(path);
    if let Some(title) = tree
        .descendants()
        .find(|n| tag(*n) == "book-title")
        .map(content)
        .filter(|s| !s.is_empty())
    {
        book.title = title;
    }
    for body in tree.root_element().children().filter(|n| tag(*n) == "body") {
        for n in body.descendants().filter(Node::is_element) {
            check()?;
            let row = book.rows.len();
            if row > 200_000 {
                return Err(limit());
            }
            if let Some(id) = n.attribute("id") {
                book.anchors.insert(format!("#{id}"), row);
            }
            match tag(n) {
                "title" => {
                    let title = content(n);
                    if !title.is_empty() {
                        book.depths.insert(
                            row,
                            n.ancestors()
                                .filter(|a| tag(*a) == "section")
                                .count()
                                .saturating_sub(1),
                        );
                        book.contents.push((title.clone(), row));
                        book.rows.push(Paragraph {
                            text: title,
                            heading: true,
                            ..Default::default()
                        });
                    }
                }
                "p" | "v" | "subtitle" | "text-author"
                    if !n.ancestors().any(|a| tag(a) == "title") =>
                {
                    let text = content(n);
                    if !text.is_empty() {
                        let links = n
                            .descendants()
                            .filter(|a| tag(*a) == "a")
                            .filter_map(|a| {
                                Some((
                                    content(a),
                                    a.attribute(("http://www.w3.org/1999/xlink", "href"))?
                                        .to_owned(),
                                ))
                            })
                            .collect();
                        book.rows.push(Paragraph {
                            text,
                            links,
                            ..Default::default()
                        });
                    }
                }
                "image" => {
                    if let Some(id) = n
                        .attribute(("http://www.w3.org/1999/xlink", "href"))
                        .and_then(|s| s.strip_prefix('#'))
                    {
                        book.rows.push(Paragraph {
                            image: Some(id.to_string()),
                            text: n.attribute("alt").unwrap_or("").into(),
                            ..Default::default()
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let used: HashSet<_> = book.rows.iter().filter_map(|p| p.image.as_ref()).collect();
    for n in tree
        .root_element()
        .children()
        .filter(|n| tag(*n) == "binary")
    {
        check()?;
        if let Some(id) = n.attribute("id")
            && used.iter().any(|v| v.as_str() == id)
            && let Some(encoded) = n.text()
        {
            let trimmed: Vec<_> = encoded
                .bytes()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            if trimmed.len() <= PART_LIMIT * 2
                && let Ok(data) = base64::engine::general_purpose::STANDARD.decode(trimmed)
                && safe_picture(&data)
            {
                book.pictures.insert(id.into(), Arc::new(data));
            }
        }
    }
    if book.contents.is_empty() {
        book.contents.push((book.title.clone(), 0));
    }
    Ok(book)
}

pub(super) enum Pages {
    #[cfg(any(windows, target_os = "macos"))]
    Pdf(crate::PdfDocument),
    Archive {
        file: NamedTempFile,
        names: Vec<String>,
    },
    Djvu {
        file: NamedTempFile,
        decoder: PathBuf,
    },
}
impl Pages {
    pub(super) fn image(
        &self,
        index: usize,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Vec<u8>> {
        let data = match self {
            #[cfg(target_os = "macos")]
            Self::Pdf(pdf) => return Ok(pdf.render(index + 1, 1800, None)?.png),
            #[cfg(windows)]
            Self::Pdf(pdf) => return Ok(pdf.render(index + 1, 1800)?.png),
            Self::Archive { file, names } => {
                let name = names.get(index).ok_or_else(limit)?;
                let mut archive = ZipArchive::new(file.reopen()?)?;
                limited(archive.by_name(name)?, 32 << 20, check)?
            }
            Self::Djvu { file, decoder } => {
                let dir = TempDir::new()?;
                let out = dir.path().join("page.ppm");
                let mut command = Command::new(decoder);
                command
                    .arg("-format=ppm")
                    .arg("-size=1800x2400")
                    .arg(format!("-page={}", index + 1))
                    .arg(file.path())
                    .arg(&out);
                run_job(&mut command, dir.path(), &out, false, check)?;
                limited(File::open(out)?, 32 << 20, check)?
            }
        };
        let reader = image::ImageReader::new(std::io::Cursor::new(&data)).with_guessed_format()?;
        let format = reader
            .format()
            .ok_or_else(|| invalid("Unknown comic page image"))?;
        let (w, h) = reader.into_dimensions().map_err(invalid)?;
        if u64::from(w) * u64::from(h) > 32_000_000 {
            return Err(limit());
        }
        if matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png) {
            return Ok(data);
        }
        let image = image::load_from_memory_with_format(&data, format).map_err(invalid)?;
        let mut out = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut out, image::ImageFormat::Png)
            .map_err(invalid)?;
        Ok(out.into_inner())
    }
}
fn comic(path: &Path, file: NamedTempFile) -> io::Result<Book> {
    let archive = ZipArchive::new(file.reopen()?)?;
    if archive.len() > 16_384 {
        return Err(limit());
    }
    let mut names: Vec<_> = archive
        .file_names()
        .filter(|n| !n.split('/').any(|p| p.starts_with('.') || p == "__MACOSX"))
        .filter(|n| {
            Path::new(n)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tiff" | "tif"
                    )
                })
        })
        .map(str::to_owned)
        .collect();
    names.sort_by_cached_key(|s| {
        let mut key = String::new();
        let mut chars = s
            .to_lowercase()
            .chars()
            .collect::<Vec<_>>()
            .into_iter()
            .peekable();
        while let Some(c) = chars.next() {
            if !c.is_ascii_digit() {
                key.push(c);
                continue;
            }
            let mut n = c.to_string();
            while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                n.push(chars.next().unwrap());
            }
            let digits = n.trim_start_matches('0');
            key.push_str(&format!("{:08}{}", digits.len(), digits));
        }
        key
    });
    let count = names.len();
    fixed(path, Pages::Archive { file, names }, count)
}
#[cfg(any(windows, target_os = "macos"))]
impl Book {
    pub fn from_pdf(document: crate::PdfDocument) -> io::Result<Self> {
        let path = document.path().to_owned();
        let fingerprint = crate::file_snapshot::hex_digest(&document.source_digest);
        let count = document.page_count();
        let mut book = fixed(&path, Pages::Pdf(document), count)?;
        book.fingerprint = fingerprint;
        Ok(book)
    }
}
fn fixed(path: &Path, pages: Pages, count: usize) -> io::Result<Book> {
    if count == 0 || count > 16_384 {
        return Err(invalid("Invalid page count"));
    }
    let mut book = Book::empty(path);
    for i in 0..count {
        let label = crate::ui_format!("第 {} 页", "Page {}", i + 1);
        book.contents.push((label.clone(), i));
        book.rows.push(Paragraph {
            text: label,
            ..Default::default()
        });
    }
    book.pages = Some(pages);
    Ok(book)
}
fn djvu(path: &Path, file: NamedTempFile, check: &dyn Fn() -> io::Result<()>) -> io::Result<Book> {
    let dir = TempDir::new()?;
    let search = |name: &str| -> io::Result<PathBuf> {
        let exe = if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.into()
        };
        let paths = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = vec![
            PathBuf::from("/opt/homebrew/bin"),
            "/usr/local/bin".into(),
            "/usr/bin".into(),
        ];
        #[cfg(target_os = "macos")]
        if let Ok(exe) = std::env::current_exe()
            && let Some(contents) = exe.parent().and_then(Path::parent)
        {
            dirs.insert(0, contents.join("Helpers/DjVuLibre/bin"));
            if let Some(folder) = contents.parent().and_then(Path::parent) {
                dirs.push(folder.join("DjVuLibre/bin"));
            }
        }
        if let Some(v) = std::env::var_os("TITORA_DJVU_BIN") {
            dirs.insert(0, v.into());
        }
        if let Some(p) = std::env::var_os("ProgramFiles") {
            dirs.push(Path::new(&p).join("DjVuLibre"));
        }
        dirs.extend(std::env::split_paths(&paths).filter(|p| p.is_absolute()));
        dirs.into_iter()
            .map(|d| d.join(&exe))
            .find(|p| p.is_file())
            .ok_or_else(|| {
                unsupported(
                    "阅读 DjVu 需要安装 DjVuLibre",
                    "Install DjVuLibre to open DjVu scans",
                )
            })
    };
    let decoder = search("ddjvu")?;
    let info = search("djvused")?;
    let output = dir.path().join("count.txt");
    let mut command = Command::new(info);
    command.args(["-e", "n"]).arg(file.path());
    run_job(&mut command, dir.path(), &output, true, check)?;
    let count = fs::read_to_string(&output)?
        .trim()
        .parse()
        .map_err(invalid)?;
    fixed(path, Pages::Djvu { file, decoder }, count)
}

/// Print Replica stores the original PDF inside an unencrypted Mobipocket database.
#[cfg(any(windows, target_os = "macos"))]
fn print_replica(
    path: &Path,
    snapshot: NamedTempFile,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Book> {
    use std::io::{Seek, SeekFrom};
    let mut source = snapshot.reopen()?;
    let mut header = [0u8; 86];
    source.read_exact(&mut header)?;
    let count = u16::from_be_bytes([header[76], header[77]]);
    let first = u64::from(u32::from_be_bytes(header[78..82].try_into().unwrap()));
    if &header[60..68] != b"BOOKMOBI" || count < 2 || first < 78 + 8 * u64::from(count) {
        return Err(invalid("Invalid Print Replica container"));
    }
    source.seek(SeekFrom::Start(first + 12))?;
    let mut encryption = [0u8; 2];
    source.read_exact(&mut encryption)?;
    if encryption != [0, 0] {
        return Err(unsupported(
            "此电子书受 DRM 保护",
            "This book is protected by DRM",
        ));
    }
    let mut buffer = vec![0u8; 65536 + 4];
    let mut overlap = 0;
    let mut offset = source.stream_position()?;
    let mut start = None;
    let mut end = None;
    loop {
        check()?;
        let n = source.read(&mut buffer[overlap..])?;
        if n == 0 {
            break;
        }
        let len = overlap + n;
        let bytes = &buffer[..len];
        if start.is_none() {
            start = bytes
                .windows(5)
                .position(|b| b == b"%PDF-")
                .map(|i| offset + i as u64);
        }
        if let Some(at) = bytes.windows(5).rposition(|b| b == b"%%EOF") {
            end = Some(offset + at as u64 + 5);
        }
        overlap = len.min(4);
        buffer.copy_within(len - overlap..len, 0);
        offset += (len - overlap) as u64;
    }
    let (start, end) = start
        .zip(end)
        .filter(|(a, b)| a < b)
        .ok_or_else(|| invalid("Print Replica PDF not found"))?;
    source.seek(SeekFrom::Start(start))?;
    let mut embedded = tempfile::Builder::new().suffix(".pdf").tempfile()?;
    crate::file_snapshot::copy_and_hash(source.take(end - start), &mut embedded, check)?;
    let pdf = crate::PdfDocument::open_checked(embedded.path(), check, None)?;
    let count = pdf.page_count();
    fixed(path, Pages::Pdf(pdf), count)
}

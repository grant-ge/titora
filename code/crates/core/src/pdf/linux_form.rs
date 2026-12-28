//! Use a short-lived process for Poppler. Its only writable document is a
//! private staged copy. Verify the copy with both Poppler and PDFium.
use super::*;
use std::{
    io::{Read, Seek, Write},
    process::{Command, Stdio},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

fn run(
    src: &Path,
    mode: &str,
    params: &[&std::ffi::OsStr],
    input: &[u8],
    cancel: &impl Fn() -> bool,
) -> io::Result<Vec<u8>> {
    check(cancel)?;
    let mut data = tempfile::tempfile()?;
    data.write_all(input)?;
    data.rewind()?;
    let mut out = tempfile::tempfile()?;
    let mut cmd = Command::new("/usr/bin/python3");
    cmd.current_dir("/")
        .args(["-I", "-c", include_str!("../native/linux_form.py")])
        .arg(src)
        .arg(mode);
    if mode != "render" {
        cmd.arg("/usr/lib/titora/pypdf.whl");
    }
    let mut child = cmd
        .args(params)
        .stdin(data)
        .stdout(out.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(unsupported());
            }
            break;
        }
        if cancel() || start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            check(cancel)?;
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    check(cancel)?;
    let limit = if mode == "render" { 72 << 20 } else { 2 << 20 };
    if out.metadata()?.len() > limit {
        return Err(unsupported());
    }
    out.rewind()?;
    let mut bytes = vec![];
    out.read_to_end(&mut bytes)?;
    Ok(bytes)
}
fn fields(path: &Path, cancel: &impl Fn() -> bool) -> io::Result<Vec<PdfField>> {
    Ok(serde_json::from_slice(&run(
        path,
        "scan",
        &[],
        &[],
        cancel,
    )?)?)
}
impl PdfDocument {
    fn form_source(&self) -> io::Result<Arc<TempPath>> {
        if self.has_changes() {
            self.form_preview()
        } else {
            Ok(self.snapshot.clone())
        }
    }
    pub(in crate::windows_pdf) fn render_widgets(
        &self,
        page: usize,
        edge: usize,
        has_text: bool,
        cancel: &AtomicBool,
    ) -> io::Result<PdfRaster> {
        let src = self.form_source()?;
        let png = run(
            &src,
            "render",
            &[page.to_string().as_ref(), edge.to_string().as_ref()],
            &[],
            &|| cancel.load(Ordering::Relaxed),
        )?;
        if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(unsupported());
        }
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap()) as usize;
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap()) as usize;
        Ok(PdfRaster {
            png,
            width,
            height,
            has_text,
        })
    }
    pub fn form_fields(&self, cancel: impl Fn() -> bool) -> io::Result<Vec<PdfField>> {
        check(&cancel)?;
        if !self.annotatable || !self.copyable || self.pages > 500 {
            return Err(unsupported());
        }
        let src = self.form_source()?;
        fields(&src, &cancel)
    }
    pub fn export_filled_form(
        &self,
        path: &Path,
        updates: &[PdfField],
        cancel: impl Fn() -> bool,
    ) -> io::Result<()> {
        check(&cancel)?;
        if updates.len() > 64
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
        {
            return Err(unsupported());
        }
        validate(updates)?;
        let mut original = self.form_fields(&cancel)?;
        for (field, target) in original.iter_mut().zip(updates) {
            if !field.locked {
                field.value.clone_from(&target.value);
            }
        }
        if original != updates {
            return Err(unsupported());
        }
        let path = std::path::absolute(path)?;
        let staged =
            NamedTempFile::new_in(path.parent().ok_or_else(unsupported)?)?.into_temp_path();
        let src = self.form_source()?;
        let input = serde_json::to_vec(&updates.iter().map(|f| &f.value).collect::<Vec<_>>())?;
        run(&src, "fill", &[staged.as_os_str()], &input, &cancel)?;
        let before = TextDocument::open(&src)?;
        let after = TextDocument::open(&staged)?;
        before.verify_saved(&after)?;
        if before.outline()? != after.outline()? || fields(&staged, &cancel)? != updates {
            return Err(io::Error::other(crate::i18n::tr(
                "表单重开校验未通过，未生成副本",
            )));
        }
        for page in 1..=self.pages {
            check(&cancel)?;
            if before.marks(page)? != after.marks(page)? {
                return Err(unsupported());
            }
        }
        File::open(&staged)?.sync_all()?;
        check(&cancel)?;
        staged.persist_noclobber(path)?;
        Ok(())
    }
}

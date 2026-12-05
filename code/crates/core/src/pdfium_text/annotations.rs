//! Store new mark geometry in unrotated PDF page coordinates so moves and rotations
//! never change which text or part of a scanned page an annotation describes.
use super::*;
use crate::{PagePoint, PdfAnnotation};
use serde::{Deserialize, Serialize};
use std::ffi::c_char;

const NOTE: c_int = 1;
const HIGHLIGHT: c_int = 9;
const POPUP: c_int = 16;
const WIDGET: c_int = 20;
const LOCKED_FLAGS: c_int = 64 | 128 | 512;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum MarkEdit {
    Note { rect: Bounds, text: String },
    Highlight { regions: Vec<Bounds>, text: String },
    Update { index: usize, text: String },
    Remove { index: usize },
}

#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    fn FPDF_DeviceToPage(
        page: Raw,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        rotate: c_int,
        dx: c_int,
        dy: c_int,
        px: *mut f64,
        py: *mut f64,
    ) -> c_int;
    fn FPDFText_GetCharIndexAtPos(text: Raw, x: f64, y: f64, xtol: f64, ytol: f64) -> c_int;
    fn FPDFPage_GetAnnotIndex(page: Raw, annot: Raw) -> c_int;
    fn FPDFPage_CreateAnnot(page: Raw, subtype: c_int) -> Raw;
    fn FPDFAnnot_GetLinkedAnnot(annot: Raw, key: *const c_char) -> Raw;
    fn FPDFAnnot_GetFlags(annot: Raw) -> c_int;
    fn FPDFAnnot_SetFlags(annot: Raw, flags: c_int) -> c_int;
    fn FPDFAnnot_GetStringValue(
        annot: Raw,
        key: *const c_char,
        target: *mut u16,
        bytes: c_ulong,
    ) -> c_ulong;
    fn FPDFAnnot_SetStringValue(annot: Raw, key: *const c_char, value: *const u16) -> c_int;
    fn FPDFAnnot_SetRect(annot: Raw, rect: *const Bounds) -> c_int;
    fn FPDFAnnot_SetColor(annot: Raw, which: c_int, r: u32, g: u32, b: u32, a: u32) -> c_int;
    fn FPDFAnnot_AppendAttachmentPoints(annot: Raw, quad: *const [f32; 8]) -> c_int;
    fn FPDFBitmap_CreateEx(
        width: c_int,
        height: c_int,
        format: c_int,
        data: Raw,
        stride: c_int,
    ) -> Raw;
    fn FPDFBitmap_Destroy(bitmap: Raw);
    fn FPDF_RenderPageBitmap(
        bitmap: Raw,
        page: Raw,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        rotate: c_int,
        flags: c_int,
    );
}

fn checked(ok: c_int) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::other(crate::i18n::tr("PDF 批注处理失败")))
    } else {
        Ok(())
    }
}
fn coordinate(page: Raw, point: PagePoint) -> io::Result<(f64, f64)> {
    point.validate()?;
    let (mut x, mut y) = (0., 0.);
    checked(unsafe {
        FPDF_DeviceToPage(
            page,
            0,
            0,
            100000,
            100000,
            0,
            (point.x * 100000.).round() as c_int,
            (point.y * 100000.).round() as c_int,
            &mut x,
            &mut y,
        )
    })?;
    Ok((x, y))
}
impl Bounds {
    fn visible(&self) -> bool {
        [self.left, self.right, self.top, self.bottom]
            .into_iter()
            .all(f32::is_finite)
            && self.left < self.right
            && self.bottom < self.top
    }
    fn crop(page: Raw) -> io::Result<Self> {
        let mut rect = Self::default();
        checked(unsafe { FPDF_GetPageBoundingBox(page, &mut rect) })?;
        if !rect.visible() {
            return Err(io::Error::other(crate::i18n::tr("无效的 PDF 裁切框")));
        }
        Ok(rect)
    }
    fn clip(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            right: self.right.min(other.right),
            bottom: self.bottom.max(other.bottom),
            top: self.top.min(other.top),
        }
    }
}

fn visit_marks(
    page: Raw,
    mut visit: impl FnMut(c_int, &Handle, c_int) -> io::Result<bool>,
) -> io::Result<()> {
    let count = unsafe { FPDFPage_GetAnnotCount(page) };
    if count < 0 {
        return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 批注")));
    }
    for i in 0..count {
        let a = Handle::new(unsafe { FPDFPage_GetAnnot(page, i) }, FPDFPage_CloseAnnot)?;
        let subtype = unsafe { FPDFAnnot_GetSubtype(a.raw()) };
        if matches!(subtype, NOTE | HIGHLIGHT) && !visit(i, &a, subtype)? {
            break;
        }
    }
    Ok(())
}
fn contents(annotation: Raw) -> io::Result<String> {
    let key = c"Contents".as_ptr();
    let bytes = unsafe { FPDFAnnot_GetStringValue(annotation, key, ptr::null_mut(), 0) };
    if bytes % 2 != 0 {
        return Err(io::Error::other(crate::i18n::tr("无效的 PDF 批注内容")));
    }
    let len = bytes as usize / 2;
    let mut result = Vec::new();
    result.try_reserve_exact(len).map_err(io::Error::other)?;
    result.resize(len, 0u16);
    if bytes > 0
        && unsafe { FPDFAnnot_GetStringValue(annotation, key, result.as_mut_ptr(), bytes) } != bytes
    {
        return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 批注内容")));
    }
    if result.last() == Some(&0) {
        result.pop();
    }
    Ok(String::from_utf16_lossy(&result))
}
fn set_contents(a: Raw, text: &str) -> io::Result<()> {
    if text.contains('\0') {
        return Err(io::Error::other(crate::i18n::tr("批注不能包含空字符")));
    }
    let wide: Vec<_> = text.encode_utf16().chain(Some(0)).collect();
    checked(unsafe { FPDFAnnot_SetStringValue(a, c"Contents".as_ptr(), wide.as_ptr()) })
}

impl MarkEdit {
    pub(crate) fn highlight(hit: PdfHit, text: &str) -> Self {
        Self::Highlight {
            regions: hit.regions,
            text: text.into(),
        }
    }
    pub(super) fn apply(&self, page: Raw) -> io::Result<()> {
        match self {
            Self::Note { rect, text } => {
                if !rect.visible() || text.trim().is_empty() {
                    return Err(io::Error::other(crate::i18n::tr(
                        "请输入备注内容并选择有效位置",
                    )));
                }
                let a = Handle::new(
                    unsafe { FPDFPage_CreateAnnot(page, NOTE) },
                    FPDFPage_CloseAnnot,
                )?;
                checked(unsafe { FPDFAnnot_SetRect(a.raw(), rect) })?;
                checked(unsafe { FPDFAnnot_SetColor(a.raw(), 0, 255, 210, 38, 255) })?;
                checked(unsafe { FPDFAnnot_SetFlags(a.raw(), 4) })?;
                set_contents(a.raw(), text)
            }
            Self::Highlight { regions, text } => {
                let crop = Bounds::crop(page)?;
                let clipped: Vec<_> = regions
                    .iter()
                    .copied()
                    .filter(Bounds::visible)
                    .map(|r| r.clip(crop))
                    .filter(Bounds::visible)
                    .collect();
                let mut bounds = *clipped
                    .first()
                    .ok_or_else(|| io::Error::other(crate::i18n::tr("所选范围没有可高亮文字")))?;
                let a = Handle::new(
                    unsafe { FPDFPage_CreateAnnot(page, HIGHLIGHT) },
                    FPDFPage_CloseAnnot,
                )?;
                for r in clipped {
                    bounds.left = bounds.left.min(r.left);
                    bounds.right = bounds.right.max(r.right);
                    bounds.top = bounds.top.max(r.top);
                    bounds.bottom = bounds.bottom.min(r.bottom);
                    let quad = [
                        r.left, r.top, r.right, r.top, r.left, r.bottom, r.right, r.bottom,
                    ];
                    checked(unsafe { FPDFAnnot_AppendAttachmentPoints(a.raw(), &quad) })?;
                }
                checked(unsafe { FPDFAnnot_SetRect(a.raw(), &bounds) })?;
                checked(unsafe { FPDFAnnot_SetColor(a.raw(), 0, 255, 209, 31, 153) })?;
                checked(unsafe { FPDFAnnot_SetFlags(a.raw(), 4) })?;
                set_contents(a.raw(), text)
            }
            Self::Update { index, .. } | Self::Remove { index } => {
                let mut remaining = *index;
                let mut matched = false;
                visit_marks(page, |mut i, a, _| {
                    if remaining > 0 {
                        remaining -= 1;
                        return Ok(true);
                    }
                    if unsafe { FPDFAnnot_GetFlags(a.raw()) } & LOCKED_FLAGS != 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            crate::i18n::tr("批注已锁定"),
                        ));
                    }
                    if let Self::Update { text, .. } = self {
                        set_contents(a.raw(), text)?;
                    } else {
                        let popup = unsafe { FPDFAnnot_GetLinkedAnnot(a.raw(), c"Popup".as_ptr()) };
                        if !popup.is_null() {
                            let popup = Handle::new(popup, FPDFPage_CloseAnnot)?;
                            let k = unsafe { FPDFPage_GetAnnotIndex(page, popup.raw()) };
                            if k >= 0
                                && k != i
                                && unsafe { FPDFAnnot_GetSubtype(popup.raw()) } == POPUP
                            {
                                checked(unsafe { FPDFPage_RemoveAnnot(page, k) })?;
                                if k < i {
                                    i -= 1;
                                }
                            }
                        }
                        checked(unsafe { FPDFPage_RemoveAnnot(page, i) })?;
                    }
                    matched = true;
                    Ok(false)
                })?;
                if !matched {
                    return Err(io::Error::other(crate::i18n::tr("找不到该批注")));
                }
                Ok(())
            }
        }
    }
}

impl TextDocument {
    pub(crate) fn review_objects(&self, page: usize) -> io::Result<(bool, bool)> {
        self.read_page(page, |p| {
            let count = unsafe { FPDFPage_GetAnnotCount(p) };
            if count < 0 {
                return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 批注")));
            }
            let (mut marks, mut widgets) = (false, false);
            for i in 0..count {
                let a = Handle::new(unsafe { FPDFPage_GetAnnot(p, i) }, FPDFPage_CloseAnnot)?;
                match unsafe { FPDFAnnot_GetSubtype(a.raw()) } {
                    NOTE | HIGHLIGHT => marks = true,
                    WIDGET => widgets = true,
                    _ => {}
                }
                if marks && widgets {
                    break;
                }
            }
            Ok((marks, widgets))
        })
    }
    pub(crate) fn marks(&self, page: usize) -> io::Result<Vec<PdfAnnotation>> {
        self.read_page(page, |p| {
            let mut marks = vec![];
            visit_marks(p, |_, a, kind| {
                marks.push(PdfAnnotation {
                    highlight: kind == HIGHLIGHT,
                    contents: contents(a.raw())?,
                    locked: unsafe { FPDFAnnot_GetFlags(a.raw()) } & LOCKED_FLAGS != 0,
                });
                Ok(true)
            })?;
            Ok(marks)
        })
    }
    pub(crate) fn note(&self, page: usize, point: PagePoint, text: &str) -> io::Result<MarkEdit> {
        self.read_page(page, |p| {
            let crop = Bounds::crop(p)?;
            let side = 20f32
                .min(crop.right - crop.left)
                .min(crop.top - crop.bottom);
            let (x, y) = coordinate(p, point)?;
            let left = (x as f32 - side / 2.).clamp(crop.left, (crop.right - side).max(crop.left));
            let bottom =
                (y as f32 - side / 2.).clamp(crop.bottom, (crop.top - side).max(crop.bottom));
            Ok(MarkEdit::Note {
                rect: Bounds {
                    left,
                    bottom,
                    right: left + side,
                    top: bottom + side,
                },
                text: text.into(),
            })
        })
    }
    pub(crate) fn select_text(
        &self,
        page: usize,
        from: PagePoint,
        to: PagePoint,
    ) -> io::Result<PdfHit> {
        self.with_page(page, |p, t| {
            let index = |point| -> io::Result<c_int> {
                let (x, y) = coordinate(p, point)?;
                let i = unsafe { FPDFText_GetCharIndexAtPos(t, x, y, 4., 4.) };
                if i < 0 {
                    return Err(io::Error::other(crate::i18n::tr(
                        "请在文字上开始和结束拖选",
                    )));
                }
                Ok(i)
            };
            let (a, b) = (index(from)?, index(to)?);
            Self::text_hit(page, p, t, a.min(b), a.abs_diff(b) as c_int + 1)
        })
    }
    pub(crate) fn preview(&self, page: usize, edge: usize) -> io::Result<(Vec<u8>, usize, usize)> {
        if !(1..=4096).contains(&edge) {
            return Err(io::Error::other(crate::i18n::tr("渲染尺寸超出范围")));
        }
        let (data, w, h) = self.read_page(page, |p| {
            let (width, height) = unsafe { (FPDF_GetPageWidthF(p), FPDF_GetPageHeightF(p)) };
            if !(width.is_finite() && height.is_finite() && width > 0. && height > 0.) {
                return Err(io::Error::other(crate::i18n::tr("无效的页面尺寸")));
            }
            let scale = |d: f32| (d / width.max(height) * edge as f32).round().max(1.) as usize;
            let (w, h) = (scale(width), scale(height));
            let stride = (w * 3 + 3) & !3;
            let mut data = vec![255u8; stride * h];
            let bitmap = Handle::new(
                unsafe {
                    FPDFBitmap_CreateEx(
                        w as c_int,
                        h as c_int,
                        2,
                        data.as_mut_ptr().cast(),
                        stride as c_int,
                    )
                },
                FPDFBitmap_Destroy,
            )?;
            // BGR plus FPDF_REVERSE_BYTE_ORDER produces RGB scanlines for the PNG encoder.
            unsafe {
                FPDF_RenderPageBitmap(
                    bitmap.raw(),
                    p,
                    0,
                    0,
                    w as c_int,
                    h as c_int,
                    0,
                    0x01 | 0x10,
                )
            };
            drop(bitmap);
            if stride != w * 3 {
                for row in 1..h {
                    data.copy_within(row * stride..row * stride + w * 3, row * w * 3);
                }
                data.truncate(w * h * 3);
            }
            Ok((data, w, h))
        })?;
        let mut png = vec![];
        let mut encoder = png::Encoder::new(&mut png, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Fast);
        encoder.write_header()?.write_image_data(&data)?;
        Ok((png, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::super::page_edits::PageEdits;
    use super::*;
    use std::fs;

    const SOURCE: &[u8] = include_bytes!("../../tests/fixtures/reader.pdf");

    #[test]
    fn review_marks_follow_their_pages_through_selection_replay_save_and_removal() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("审阅稿.pdf");
        fs::write(&source, SOURCE)?;
        let mut reader = TextDocument::open(&source)?;
        let hit = reader.search("215.00", 1, || false)?.hits.remove(0);
        let [x, y, w, h] = hit.rectangles[0];
        let point = |fraction: f32| PagePoint {
            x: (x + w * 0.5).into(),
            y: (y + h * fraction).into(),
        };
        let dragged = reader.select_text(2, point(0.96), point(0.04))?;
        assert_eq!(dragged.regions, hit.regions);
        assert!(reader.select_text(3, point(0.04), point(0.96)).is_err());
        let mut journal = PageEdits::default();
        journal.mark(2, 3, MarkEdit::highlight(dragged, "待复核"))?;
        journal.rotate(2, 3, false)?;
        journal.move_page(2, 1, 3)?;
        journal.mark(
            3,
            3,
            reader.note(3, PagePoint { x: 0.25, y: 0.6 }, "扫描附件备注")?,
        )?;
        journal.mark(
            2,
            3,
            MarkEdit::Update {
                index: 0,
                text: "金额已核对".into(),
            },
        )?;
        assert!(journal.touched_marks(2));
        let history = serde_json::to_vec(journal.history.as_ref())?;
        let mut recovered = PageEdits::restore(serde_json::from_slice(&history)?, 3)?;
        assert_eq!(recovered.undo(3), Some(1));
        reader.apply_pages(&recovered)?;
        assert_eq!(reader.marks(1)?[0].contents, "待复核");
        let mut preview = TextDocument::open(&source)?;
        preview.apply_display_page(2, 3, &journal)?;
        assert_eq!(preview.marks(2)?[0].contents, "金额已核对");
        let mut edited = TextDocument::open(&source)?;
        edited.apply_pages(&journal)?;
        let copy = dir.path().join("审阅完成.pdf");
        edited.write_copy(&mut File::create_new(&copy)?)?;
        let mut saved = TextDocument::open(&copy)?;
        assert_eq!(saved.marks(1)?, preview.marks(2)?);
        assert_eq!(saved.marks(3)?[0].contents, "扫描附件备注");
        assert!(saved.marks(2)?.is_empty());
        #[cfg(target_os = "macos")]
        {
            let independent = crate::PdfDocument::open(&copy)?;
            assert_eq!(independent.annotations(1)?, saved.marks(1)?);
            assert_eq!(independent.annotations(3)?, saved.marks(3)?);
        }
        saved.apply_mark(3, &MarkEdit::Remove { index: 0 })?;
        assert!(saved.marks(3)?.is_empty());
        assert!(saved.apply_mark(3, &MarkEdit::Remove { index: 0 }).is_err());
        assert!(
            saved
                .apply_mark(
                    1,
                    &MarkEdit::Update {
                        index: 0,
                        text: "bad\0text".into()
                    }
                )
                .is_err()
        );
        assert_eq!(saved.marks(1)?[0].contents, "金额已核对");
        saved.read_page(1, |p| {
            visit_marks(p, |_, a, _| {
                checked(unsafe { FPDFAnnot_SetFlags(a.raw(), 128) })?;
                Ok(false)
            })
        })?;
        assert!(saved.marks(1)?[0].locked);
        assert_eq!(
            saved
                .apply_mark(1, &MarkEdit::Remove { index: 0 })
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(source)?, SOURCE);
        Ok(())
    }

    #[test]
    fn form_pages_keep_the_field_tree_after_adding_a_review_note() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("审批表.pdf");
        fs::write(
            &source,
            include_bytes!("../../tests/fixtures/review-form.pdf"),
        )?;
        let mut reader = TextDocument::open(&source)?;
        assert_eq!(reader.review_objects(1)?, (false, true));
        let note = reader.note(1, PagePoint { x: 0.8, y: 0.75 }, "待复核")?;
        reader.apply_mark(1, &note)?;
        let mut edits = PageEdits::default();
        edits.move_page(1, 2, 2)?;
        reader.apply_pages(&edits)?;
        let out = dir.path().join("批注.pdf");
        reader.write_copy(&mut File::create_new(&out)?)?;
        let copy = TextDocument::open(&out)?;
        assert_eq!(copy.review_objects(2)?, (true, true));
        assert_eq!(copy.review_objects(1)?, (false, false));
        assert_eq!(copy.marks(2)?[0].contents, "待复核");
        #[cfg(target_os = "macos")]
        {
            let output = std::process::Command::new("pdftotext")
                .args(["-f", "2", "-l", "2", "-layout"])
                .arg(&out)
                .arg("-")
                .output()?;
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("42,150.75")
            );
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "compares PDFium previews and exported marks with PDFKit, Poppler and Pillow"]
    fn review_marks_are_visible_at_the_selected_word_and_scan_position() -> io::Result<()> {
        use std::process::Command;
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("base.pdf");
        let output = root.join("annotated.pdf");
        fs::write(&src, SOURCE)?;
        let mut doc = TextDocument::open(&src)?;
        let external = crate::PdfDocument::open(&src)?;
        let reference = external.search("215.00", 1, || false)?.hits[0];
        fs::write(root.join("base.png"), external.render(2, 640, None)?.png)?;
        fs::write(
            root.join("selection.png"),
            external.render(2, 640, Some(reference))?.png,
        )?;
        fs::write(root.join("native-base.png"), doc.preview(2, 640)?.0)?;
        fs::write(root.join("native-scan-base.png"), doc.preview(3, 640)?.0)?;
        let hit = doc.search("215.00", 1, || false)?.hits.remove(0);
        let mark = MarkEdit::highlight(hit, "金额待核对");
        let note = doc.note(3, PagePoint { x: 0.25, y: 0.6 }, "扫描附件备注")?;
        doc.apply_mark(2, &mark)?;
        doc.apply_mark(3, &note)?;
        doc.write_copy(&mut File::create_new(&output)?)?;
        fs::write(root.join("native-edit.png"), doc.preview(2, 640)?.0)?;
        fs::write(root.join("native-scan-edit.png"), doc.preview(3, 640)?.0)?;
        fs::write(
            root.join("edit.png"),
            crate::PdfDocument::open(&output)?.render(2, 640, None)?.png,
        )?;
        for (name, path) in [("source", &src), ("output", &output)] {
            assert!(
                Command::new("pdftoppm")
                    .args(["-cropbox", "-r", "144", "-png", "-f", "2", "-l", "3"])
                    .arg(path)
                    .arg(root.join(name))
                    .status()?
                    .success()
            );
        }
        let script = concat!(
            include_str!("../../tests/fixtures/check_pdf_annotations.py"),
            r#"
native=difference(image("native-base.png"),image("native-edit.png"))
assert native and max(abs(a-b) for a,b in zip(target,native)) < 14,(target,native)
scan=image("native-scan-base.png")
native=difference(scan,image("native-scan-edit.png"))
assert native and native[0] <= scan.width*.25 <= native[2] and native[1] <= scan.height*.6 <= native[3], native
"#
        );
        let check = Command::new("python3")
            .args(["-c", script])
            .arg(root)
            .output()?;
        assert!(
            check.status.success(),
            "{}",
            String::from_utf8_lossy(&check.stderr)
        );
        Ok(())
    }
}

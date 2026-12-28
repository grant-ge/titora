//! The PDFium C API is process-global and not thread safe. Serialize native calls,
//! releasing the lock between pages so independent documents can make progress.
mod actual_text;
pub(crate) mod annotations;
mod assembly;
mod navigation;
mod outline;
pub(crate) mod page_edits;
mod structure;
use crate::pdf_text_export;
use std::{
    ffi::{c_int, c_ulong, c_void},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    ops::RangeInclusive,
    path::Path,
    ptr::{self, NonNull},
    sync::{Mutex, MutexGuard, Once},
};

type Raw = *mut c_void;
#[repr(C)]
struct Access {
    length: c_ulong,
    read: unsafe extern "C" fn(Raw, c_ulong, *mut u8, c_ulong) -> c_int,
    context: Raw,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    fn FPDF_InitLibrary();
    fn FPDF_CreateNewDocument() -> Raw;
    fn FPDF_ImportPagesByIndex(
        out: Raw,
        source: Raw,
        indices: *const c_int,
        count: c_ulong,
        to: c_int,
    ) -> c_int;
    fn FPDF_LoadCustomDocument(access: *mut Access, password: *const i8) -> Raw;
    fn FPDF_CloseDocument(doc: Raw);
    fn FPDF_GetDocUserPermissions(doc: Raw) -> c_ulong;
    fn FPDF_GetPageCount(doc: Raw) -> c_int;
    fn FPDF_LoadPage(doc: Raw, index: c_int) -> Raw;
    fn FPDF_ClosePage(page: Raw);
    fn FPDFPage_RemoveAnnot(page: Raw, index: c_int) -> c_int;
    fn FPDFPage_GetRotation(page: Raw) -> c_int;
    fn FPDFAnnot_GetSubtype(annot: Raw) -> c_int;
    fn FPDFPage_CloseAnnot(annot: Raw);
    fn FPDFPage_GetAnnot(page: Raw, i: c_int) -> Raw;
    fn FPDF_GetPageWidthF(page: Raw) -> f32;
    fn FPDF_GetPageHeightF(page: Raw) -> f32;
    fn FPDFPage_GetAnnotCount(page: Raw) -> c_int;
    fn FPDF_GetPageBoundingBox(page: Raw, bounds: *mut Bounds) -> c_int;
    fn FPDF_PageToDevice(
        page: Raw,
        x: c_int,
        y: c_int,
        w: c_int,
        h: c_int,
        rotate: c_int,
        px: f64,
        py: f64,
        dx: *mut c_int,
        dy: *mut c_int,
    ) -> c_int;
    fn FPDFText_LoadPage(page: Raw) -> Raw;
    fn FPDFText_ClosePage(text: Raw);
    fn FPDFText_CountChars(text: Raw) -> c_int;
    fn FPDFText_GetUnicode(text: Raw, index: c_int) -> u32;
    fn FPDFText_GetTextObject(text: Raw, index: c_int) -> Raw;
    fn FPDFText_GetCharOrigin(text: Raw, index: c_int, x: *mut f64, y: *mut f64) -> c_int;
    fn FPDFText_GetCharBox(
        text: Raw,
        index: c_int,
        left: *mut f64,
        right: *mut f64,
        bottom: *mut f64,
        top: *mut f64,
    ) -> c_int;
    fn FPDFText_GetBoundedText(
        text: Raw,
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
        target: *mut u16,
        capacity: c_int,
    ) -> c_int;
    fn FPDFText_FindStart(text: Raw, query: *const u16, flags: c_ulong, start: c_int) -> Raw;
    fn FPDFText_FindNext(find: Raw) -> c_int;
    fn FPDFText_GetSchResultIndex(find: Raw) -> c_int;
    fn FPDFText_GetSchCount(find: Raw) -> c_int;
    fn FPDFText_FindClose(find: Raw);
    fn FPDFText_CountRects(text: Raw, start: c_int, count: c_int) -> c_int;
    fn FPDFText_GetRect(
        text: Raw,
        index: c_int,
        left: *mut f64,
        top: *mut f64,
        right: *mut f64,
        bottom: *mut f64,
    ) -> c_int;
}

fn engine() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    static INIT: Once = Once::new();
    let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    INIT.call_once(|| unsafe { FPDF_InitLibrary() });
    lock
}

unsafe extern "C" fn read_at(ctx: Raw, offset: c_ulong, buf: *mut u8, size: c_ulong) -> c_int {
    if size == 0 {
        return 1;
    }
    if ctx.is_null() || buf.is_null() || size > isize::MAX as c_ulong {
        return 0;
    }
    // PDFium invokes callbacks under the engine lock. The boxed file lives through CloseDocument.
    let file = unsafe { &mut *ctx.cast::<File>() };
    let dest = unsafe { std::slice::from_raw_parts_mut(buf, size as usize) };
    #[cfg(windows)]
    let offset = u64::from(offset);
    i32::from(
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read_exact(dest))
            .is_ok(),
    )
}

struct Handle(NonNull<c_void>, unsafe extern "system" fn(Raw));
impl Handle {
    fn new(raw: Raw, close: unsafe extern "system" fn(Raw)) -> io::Result<Self> {
        Ok(Self(
            NonNull::new(raw)
                .ok_or_else(|| io::Error::other(crate::i18n::tr("无法载入 PDF 对象")))?,
            close,
        ))
    }
    fn raw(&self) -> Raw {
        self.0.as_ptr()
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { (self.1)(self.raw()) }
    }
}

pub(crate) struct TextDocument {
    raw: NonNull<c_void>,
    _source: Option<(Box<Access>, Box<File>)>,
    pub(crate) count: usize,
    pub(crate) copyable: bool,
}
impl Drop for TextDocument {
    fn drop(&mut self) {
        let _lock = engine();
        unsafe { FPDF_CloseDocument(self.raw.as_ptr()) };
    }
}

#[derive(Clone, Debug)]
pub struct PdfHit {
    pub page: usize,
    /// Left, top, width, height as fractions of the displayed, rotated crop box.
    pub rectangles: Vec<[f32; 4]>,
    regions: Vec<Bounds>,
}
pub struct PdfMatches {
    pub hits: Vec<PdfHit>,
    pub truncated: bool,
    pub pages_without_text: usize,
}

// PDFium sometimes reverses UTF-16 code units within a right-to-left glyph.
// Use the text object and glyph origin to distinguish a ligature from adjacent
// glyphs. Reversing the surrounding word would change valid Hebrew and Arabic.
#[derive(Clone)]
struct GlyphRepair {
    start: c_int,
    end: c_int,
    raw: Vec<u16>,
    logical: String,
}

fn glyph_origin(page: Raw, index: c_int) -> Option<(Raw, f64, f64)> {
    let (mut x, mut y) = (0., 0.);
    unsafe {
        let object = FPDFText_GetTextObject(page, index);
        (!object.is_null() && FPDFText_GetCharOrigin(page, index, &mut x, &mut y) != 0)
            .then_some((object, x, y))
    }
}

fn reversed_glyphs(
    page: Raw,
    count: c_int,
    crop: Option<Bounds>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Vec<GlyphRepair>> {
    let mut repairs = Vec::new();
    let mut i = 0;
    let mut next_check = 0;
    while i < count {
        if i >= next_check {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("PDF 文字读取已取消"),
                ));
            }
            next_check = i.saturating_add(512);
        }
        let value = unsafe { FPDFText_GetUnicode(page, i) };
        if (0xd800..=0xdbff).contains(&value)
            && i + 1 < count
            && (0xdc00..=0xdfff).contains(&unsafe { FPDFText_GetUnicode(page, i + 1) })
        {
            i += 2;
            continue;
        }
        if !(0xdc00..=0xdfff).contains(&value) {
            i += 1;
            continue;
        }
        let Some(origin) = glyph_origin(page, i) else {
            i += 1;
            continue;
        };
        let mut start = i;
        while start > 0 && glyph_origin(page, start - 1) == Some(origin) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < count && glyph_origin(page, end) == Some(origin) {
            end += 1;
        }
        i = end;
        if let Some(bounds) = crop {
            let (mut l, mut r, mut b, mut t) = (0., 0., 0., 0.);
            if unsafe { FPDFText_GetCharBox(page, start, &mut l, &mut r, &mut b, &mut t) } == 0
                || l > f64::from(bounds.right)
                || r < f64::from(bounds.left)
                || b > f64::from(bounds.top)
                || t < f64::from(bounds.bottom)
            {
                continue;
            }
        }
        let raw: Option<Vec<u16>> = (start..end)
            .map(|j| u16::try_from(unsafe { FPDFText_GetUnicode(page, j) }).ok())
            .collect();
        if let Some(raw) = raw
            && String::from_utf16(&raw).is_err()
        {
            let reversed = raw.iter().rev().copied().collect::<Vec<_>>();
            if let Ok(logical) = String::from_utf16(&reversed) {
                repairs.push(GlyphRepair {
                    start,
                    end,
                    raw,
                    logical,
                });
            }
        }
    }
    Ok(repairs)
}

fn first_invalid_unit(units: &[u16]) -> Option<usize> {
    let mut index = 0;
    for decoded in char::decode_utf16(units.iter().copied()) {
        match decoded {
            Ok(ch) => index += ch.len_utf16(),
            Err(_) => return Some(index),
        }
    }
    None
}

fn bounded_string(
    chars: &[u16],
    page: Raw,
    crop: Bounds,
    cancelled: &impl Fn() -> bool,
) -> io::Result<String> {
    if let Ok(s) = String::from_utf16(chars) {
        return Ok(s);
    }
    let count = unsafe { FPDFText_CountChars(page) };
    let repairs = reversed_glyphs(page, count, Some(crop), cancelled)?;
    // Retain PDFium's crop, line breaks and spaces. Replace only complete
    // malformed glyphs in the order they occur in that bounded extraction.
    let mut fixed = Vec::with_capacity(chars.len());
    let mut remaining = chars;
    let mut malformed = first_invalid_unit(remaining);
    for repair in repairs {
        let Some(bad) = malformed else { break };
        // Matching unanchored units could straddle two valid supplementary
        // characters earlier on this line (for example two adjacent thumbs).
        let prefix = first_invalid_unit(&repair.raw).expect("recorded malformed glyph");
        if let Some(at) = bad.checked_sub(prefix)
            && remaining[at..].starts_with(&repair.raw)
        {
            fixed.extend_from_slice(&remaining[..at]);
            fixed.extend(repair.logical.encode_utf16());
            remaining = &remaining[at + repair.raw.len()..];
            malformed = first_invalid_unit(remaining);
        }
    }
    fixed.extend_from_slice(remaining);
    String::from_utf16(&fixed).map_err(io::Error::other)
}

fn extract_bounded(p: Raw, t: Raw) -> io::Result<(Bounds, Vec<u16>)> {
    unsafe {
        let mut bounds = Bounds::default();
        if FPDF_GetPageBoundingBox(p, &mut bounds) == 0 {
            return Err(io::Error::other(crate::i18n::tr("无法读取页面裁切框")));
        }
        let get = |out, cap| {
            FPDFText_GetBoundedText(
                t,
                bounds.left.into(),
                bounds.top.into(),
                bounds.right.into(),
                bounds.bottom.into(),
                out,
                cap,
            )
        };
        let len = get(ptr::null_mut(), 0);
        if len < 0 {
            return Err(io::Error::other(crate::i18n::tr("无法读取页面文字")));
        }

        let mut chars = vec![0u16; len as usize];
        if get(chars.as_mut_ptr(), len) != len {
            return Err(io::Error::other(crate::i18n::tr("PDF 文字长度发生变化")));
        }
        Ok((bounds, chars))
    }
}

fn search_logical_text(
    page: Raw,
    count: c_int,
    query: &str,
    semantic: &[GlyphRepair],
    cancelled: &impl Fn() -> bool,
    mut hit: impl FnMut(c_int, c_int) -> io::Result<bool>,
) -> io::Result<()> {
    let mut repairs = actual_text::combined(page, count, semantic, cancelled)?
        .into_iter()
        .peekable();
    let mut text = String::new();
    let mut offsets: Vec<(usize, c_int, c_int)> = Vec::new();
    let mut i = 0;
    let mut next_check = 0i32;
    let mut append = |ch: char, start: c_int, end: c_int| {
        if ch.is_whitespace() && text.ends_with(' ') {
            offsets.last_mut().unwrap().2 = end;
        } else {
            offsets.push((text.len(), start, end));
            if ch.is_whitespace() {
                text.push(' ');
            } else {
                text.extend(ch.to_lowercase());
            }
        }
    };
    while i < count {
        if i >= next_check {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("PDF 搜索已取消"),
                ));
            }
            next_check = i.saturating_add(512);
        }
        let start = i;
        if let Some(repair) = repairs.next_if(|r| r.start == i) {
            i = repair.end;
            for ch in repair.logical.chars() {
                append(ch, start, i);
            }
            continue;
        }
        let mut value = unsafe { FPDFText_GetUnicode(page, i) };
        i += 1;
        if (0xd800..=0xdbff).contains(&value) && i < count {
            let low = unsafe { FPDFText_GetUnicode(page, i) };
            if (0xdc00..=0xdfff).contains(&low) {
                value = 0x10000 + ((value - 0xd800) << 10) + (low - 0xdc00);
                i += 1;
            }
        }
        append(
            char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER),
            start,
            i,
        );
    }
    offsets.push((text.len(), count, count));
    for (start, matched) in text.match_indices(query) {
        let end = start + matched.len();
        if let (Ok(a), Ok(b)) = (
            offsets.binary_search_by_key(&start, |v| v.0),
            offsets.binary_search_by_key(&end, |v| v.0),
        ) && !hit(offsets[a].1, offsets[b - 1].2 - offsets[a].1)?
        {
            break;
        }
    }
    Ok(())
}

impl TextDocument {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let mut file = Box::new(File::open(path)?);
        let length = file.metadata()?.len();
        // PDFium uses a 32-bit unsigned long for file offsets on Windows x64.
        #[cfg(windows)]
        let length = c_ulong::try_from(length)
            .map_err(|_| io::Error::other(crate::i18n::tr("PDF 超出文字引擎寻址范围")))?;
        let mut access = Box::new(Access {
            length,
            read: read_at,
            context: (&raw mut *file).cast(),
        });
        let _lock = engine();
        let raw = NonNull::new(unsafe { FPDF_LoadCustomDocument(&raw mut *access, ptr::null()) })
            .ok_or_else(|| {
            io::Error::other(crate::i18n::tr("无法读取 PDF 文字层或文档需要密码"))
        })?;
        let count = unsafe { FPDF_GetPageCount(raw.as_ptr()) }.max(0) as usize;
        let copyable = unsafe { FPDF_GetDocUserPermissions(raw.as_ptr()) } & 0x10 != 0;
        Ok(Self {
            raw,
            _source: Some((access, file)),
            count,
            copyable,
        })
    }
    fn read_page<T>(&self, page: usize, read: impl FnOnce(Raw) -> io::Result<T>) -> io::Result<T> {
        if !(1..=self.count).contains(&page) {
            return Err(io::Error::other(crate::i18n::tr("页码超出范围")));
        }
        let _lock = engine();
        let p = Handle::new(
            unsafe { FPDF_LoadPage(self.raw.as_ptr(), (page - 1) as c_int) },
            FPDF_ClosePage,
        )?;
        read(p.raw())
    }
    fn with_page<T>(
        &self,
        page: usize,
        read: impl FnOnce(Raw, Raw) -> io::Result<T>,
    ) -> io::Result<T> {
        self.read_page(page, |p| {
            let text = Handle::new(unsafe { FPDFText_LoadPage(p) }, FPDFText_ClosePage)?;
            read(p, text.raw())
        })
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn has_text(&self, page: usize) -> io::Result<bool> {
        self.with_page(page, |_, text| Ok(unsafe { FPDFText_CountChars(text) } > 0))
    }
    fn text_hit(page: usize, p: Raw, t: Raw, start: c_int, len: c_int) -> io::Result<PdfHit> {
        unsafe {
            let mut rectangles = vec![];
            let mut regions = vec![];
            let count = FPDFText_CountRects(t, start, len);
            if count < 0 {
                return Err(io::Error::other(crate::i18n::tr("无法定位选区文字")));
            }
            for i in 0..count {
                let (mut l, mut top, mut r, mut b) = (0., 0., 0., 0.);
                if FPDFText_GetRect(t, i, &mut l, &mut top, &mut r, &mut b) == 0 {
                    continue;
                }
                let point = |x, y| {
                    let (mut dx, mut dy) = (0, 0);
                    (FPDF_PageToDevice(p, 0, 0, 100000, 100000, 0, x, y, &mut dx, &mut dy) != 0)
                        .then_some((
                            dx.clamp(0, 100000) as f32 / 100000.,
                            dy.clamp(0, 100000) as f32 / 100000.,
                        ))
                };
                if let (Some((x, y)), Some((xx, yy))) = (point(l, top), point(r, b))
                    && x != xx
                    && y != yy
                {
                    regions.push(Bounds {
                        left: l as f32,
                        top: top as f32,
                        right: r as f32,
                        bottom: b as f32,
                    });
                    rectangles.push([x.min(xx), y.min(yy), (x - xx).abs(), (y - yy).abs()]);
                }
            }
            Ok(PdfHit {
                page,
                rectangles,
                regions,
            })
        }
    }
    pub(crate) fn search(
        &self,
        query: &str,
        limit: usize,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<PdfMatches> {
        self.search_pages(query, limit, false, &cancelled)
    }
    pub(crate) fn search_pages(
        &self,
        query: &str,
        limit: usize,
        first_per_page: bool,
        monitor: &dyn crate::folder_search::Monitor,
    ) -> io::Result<PdfMatches> {
        let query = query.trim();
        if query.is_empty() || query.contains('\0') || limit == 0 {
            return Err(io::Error::other(crate::i18n::tr(
                "请输入有效的搜索文字并指定结果数",
            )));
        }
        let supplementary = query.chars().any(|c| c.len_utf16() == 2);
        let normalized = {
            query
                .split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let query: Vec<_> = query.encode_utf16().chain(Some(0)).collect();
        let mut out = PdfMatches {
            hits: Vec::new(),
            truncated: false,
            pages_without_text: 0,
        };
        for page in 1..=self.count {
            if monitor.checkpoint() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("PDF 搜索已取消"),
                ));
            }
            let cancelled = || monitor.cancelled();
            self.with_logical_page(page, &cancelled, |p, t, semantic| unsafe {
                let count = FPDFText_CountChars(t);
                match count {
                    0 => {
                        out.pages_without_text += 1;
                        return Ok(());
                    }
                    n if n < 0 => {
                        return Err(io::Error::other(crate::i18n::tr("无法读取页面字符")));
                    }
                    _ => {}
                }
                let mut hit = |start, len| {
                    let found = Self::text_hit(page, p, t, start, len)?;
                    if found.rectangles.is_empty() {
                        return Ok(true);
                    }
                    if out.hits.len() == limit {
                        out.truncated = true;
                        return Ok(false);
                    }
                    out.hits.push(found);
                    Ok(!first_per_page)
                };
                if supplementary || !semantic.is_empty() {
                    return search_logical_text(t, count, &normalized, semantic, &cancelled, hit);
                }
                let find = Handle::new(
                    FPDFText_FindStart(t, query.as_ptr(), 0, 0),
                    FPDFText_FindClose,
                )?;
                while FPDFText_FindNext(find.raw()) != 0 {
                    if !hit(
                        FPDFText_GetSchResultIndex(find.raw()),
                        FPDFText_GetSchCount(find.raw()),
                    )? {
                        break;
                    }
                }
                Ok(())
            })?;
            if out.truncated {
                break;
            }
        }
        Ok(out)
    }

    #[cfg(test)]
    fn export(
        &self,
        pages: RangeInclusive<usize>,
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        self.prepare_export(pages, path, cancelled)?.publish()
    }

    pub(crate) fn prepare_export(
        &self,
        pages: RangeInclusive<usize>,
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<crate::PreparedPdfText> {
        pdf_text_export::prepare(self.count, self.copyable, pages, path, &cancelled, |page| {
            let logical = self.with_logical_page(page, &cancelled, |p, t, semantic| {
                let (bounds, chars) = extract_bounded(p, t)?;
                actual_text::bounded(&chars, t, bounds, semantic, &cancelled)
            })?;
            let text = match logical {
                Some(s) => s,
                None => self.with_page(page, |p, t| {
                    let (bounds, chars) = extract_bounded(p, t)?;
                    bounded_string(&chars, t, bounds, &cancelled)
                })?,
            };
            Ok(text.replace("\r\n", "\n"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs};
    use tempfile::tempdir;

    #[test]
    #[ignore = "requires the native printer, PDFium and color emoji fonts"]
    fn printed_color_clusters_can_be_found_and_highlighted() -> io::Result<()> {
        let dir = tempdir()?;
        let source = dir.path().join("合同.docx");
        fs::write(
            &source,
            include_bytes!("../tests/fixtures/shared-pictures.docx"),
        )?;
        let mut doc = crate::WordDocument::open(&source)?;
        doc.set_text(0, "Box📦📦后🏳️‍🌈👍🏽🇨🇳")?;
        let pdf = dir.path().join("合同.pdf");
        doc.export_body_pdf(&pdf)?;
        let reader = TextDocument::open(&pdf)?;
        for (query, count) in [("📦", 2), ("box📦", 1), ("后🏳️‍🌈", 1), ("👍🏽", 1), ("🇨🇳", 1)]
        {
            let result = reader.search(query, 10, || false)?;
            assert_eq!(result.hits.len(), count, "{query}");
            assert!(
                result
                    .hits
                    .iter()
                    .all(|h| h.page == 1 && !h.rectangles.is_empty())
            );
        }
        let limited = reader.search("📦", 1, || false)?;
        assert!(limited.truncated);
        assert_eq!(reader.search_pages("📦", 2, true, &|| false)?.hits.len(), 1);
        let text = dir.path().join("合同.txt");
        reader.export(1..=1, &text, || false)?;
        assert!(
            fs::read_to_string(text)?
                .split_whitespace()
                .collect::<String>()
                .contains("Box📦📦后🏳️‍🌈👍🏽🇨🇳")
        );
        Ok(())
    }

    #[test]
    fn marked_text_uses_one_replacement_per_occurrence_and_both_painted_glyphs() -> io::Result<()> {
        let dir = tempdir()?;
        let source = dir.path().join("标签.pdf");
        let original = include_bytes!("../tests/fixtures/marked-flags.pdf");
        fs::write(&source, original)?;
        let reader = TextDocument::open(&source)?;
        let flags = reader.search("🇨🇳", 4, || false)?.hits;
        assert_eq!(flags.len(), 2);
        for (hit, start) in flags.iter().zip([60., 130.]) {
            let left = hit
                .regions
                .iter()
                .map(|r| r.left)
                .fold(f32::INFINITY, f32::min);
            let right = hit
                .regions
                .iter()
                .map(|r| r.right)
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(
                (left - start).abs() < 2. && right > start + 15.,
                "{:?}",
                hit.regions
            );
        }
        assert_eq!(reader.search("🏳️‍🌈", 4, || false)?.hits.len(), 1);
        assert_eq!(reader.search("CN", 4, || false)?.hits.len(), 1);
        let output = dir.path().join("标签.txt");
        reader.export(1..=1, &output, || false)?;
        assert_eq!(
            fs::read_to_string(output)?
                .split_whitespace()
                .collect::<String>(),
            "first🇨🇳then🇨🇳last🏳️‍🌈CN"
        );
        assert_eq!(fs::read(source)?, original);
        Ok(())
    }

    #[test]
    #[ignore = "checks page-local structure IDs in a native export with independently positioned flags"]
    fn page_local_flags_keep_occurrence_counts_and_positions() -> io::Result<()> {
        let dir = tempdir()?;
        let source = dir.path().join("四页.docx");
        fs::write(
            &source,
            include_bytes!("../tests/fixtures/bidi-flags-paged.docx"),
        )?;
        let word = crate::WordDocument::open(&source)?;
        let pdf = dir.path().join("全本.pdf");
        assert_eq!(word.export_body_pdf(&pdf)?, 4);
        let reader = TextDocument::open(&pdf)?;
        for (query, pages) in [
            ("🇨🇳", vec![1, 2]),
            ("🇳🇨", vec![1, 2]),
            ("🏳️‍🌈", vec![2, 3, 3]),
        ] {
            let hits = reader.search(query, 8, || false)?.hits;
            assert_eq!(
                hits.iter().map(|h| h.page).collect::<Vec<_>>(),
                pages,
                "{query}"
            );
            assert!(hits.iter().all(|h| !h.regions.is_empty()));
            if query == "🏳️‍🌈" {
                assert_ne!(hits[1].rectangles, hits[2].rectangles);
            }
            for page in 1..=4 {
                let out = dir.path().join(format!("{query}-{page}.txt"));
                reader.export(page..=page, &out, || false)?;
                assert_eq!(
                    fs::read_to_string(out)?.matches(query).count(),
                    pages.iter().filter(|&&n| n == page).count()
                );
            }
        }
        assert_eq!(reader.search("4102", 2, || false)?.hits[0].page, 4);
        let selection = dir.path().join("节选.pdf");
        assert_eq!(
            word.body_pdf_range_export()?(&selection, Some(2..=3), &|| false)?,
            2
        );
        let reader = TextDocument::open(&selection)?;
        assert_eq!(
            reader
                .search("🏳️‍🌈", 8, || false)?
                .hits
                .iter()
                .map(|h| h.page)
                .collect::<Vec<_>>(),
            vec![1, 2, 2]
        );
        // A print selection can itself become a repeated attachment. Keep the
        // logical text and every physical rectangle through a second save.
        let combined = dir.path().join("重复节选.pdf");
        assert_eq!(
            reader.export_pages(2..=2, &[selection], &combined, || false)?,
            3
        );
        let merged = TextDocument::open(&combined)?;
        for q in ["🇨🇳", "🇳🇨", "🏳️‍🌈", "👍🏽", "plus"] {
            let source = reader.search(q, 12, || false)?.hits;
            let actual = merged.search(q, 12, || false)?.hits;
            for (page, original) in [2, 1, 2].into_iter().enumerate() {
                let boxes = |hits: &[PdfHit], number| {
                    hits.iter()
                        .filter(|h| h.page == number)
                        .map(|h| h.rectangles.clone())
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    boxes(&actual, page + 1),
                    boxes(&source, original),
                    "{q} p{}",
                    page + 1
                );
            }
        }
        Ok(())
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn split_and_duplicated_tagged_pages_have_independent_search_regions() -> io::Result<()> {
        let dir = tempdir()?;
        let input = dir.path().join("旧合同.pdf");
        fs::write(&input, include_bytes!("../tests/fixtures/tagged-flags.pdf"))?;
        let mut native = crate::PdfDocument::open(&input)?;
        native.move_page(3, 1)?;
        let output = dir.path().join("合并.pdf");
        native.export_pages(1..=2, std::slice::from_ref(&input), &output)?;
        let actual = TextDocument::open(&output)?;
        let source = TextDocument::open(&input)?;
        let order = [3, 1, 1, 2, 3, 4];
        for q in ["🇨🇳", "🇳🇨", "🏳️‍🌈", "👍🏽", "4102"] {
            let before = source.search(q, 20, || false)?.hits;
            let after = actual.search(q, 20, || false)?.hits;
            for (index, source_page) in order.iter().enumerate() {
                let expected: Vec<_> = before.iter().filter(|h| h.page == *source_page).collect();
                let found: Vec<_> = after.iter().filter(|h| h.page == index + 1).collect();
                assert_eq!(expected.len(), found.len(), "{q} p{}", index + 1);
                for (a, b) in expected.iter().zip(found) {
                    let x =
                        |h: &PdfHit| h.rectangles.iter().map(|r| r[0]).reduce(f32::min).unwrap();
                    assert!(
                        (x(a) - x(b)).abs() < 0.01,
                        "{q} page {}: {:?} {:?}",
                        index + 1,
                        a.rectangles,
                        b.rectangles
                    );
                }
            }
            let txt = dir.path().join(format!("{q}.txt"));
            actual.export(1..=6, &txt, || false)?;
            assert_eq!(
                fs::read_to_string(txt)?.matches(q).count(),
                after.len(),
                "{q}"
            );
        }
        Ok(())
    }

    #[test]
    fn cropped_marked_page_omits_the_invisible_duplicate_after_rotation() -> io::Result<()> {
        let dir = tempdir()?;
        let source = dir.path().join("裁切.pdf");
        fs::write(
            &source,
            include_bytes!("../tests/fixtures/marked-flags-cropped.pdf"),
        )?;
        let reader = TextDocument::open(&source)?;
        let matches = reader.search("🇨🇳", 1, || false)?;
        assert_eq!(matches.hits.len(), 1);
        assert!(!matches.truncated);
        let output = dir.path().join("裁切.txt");
        reader.export(1..=1, &output, || false)?;
        let text = fs::read_to_string(output)?;
        assert_eq!(text.matches("🇨🇳").count(), 1, "{text}");
        assert_eq!(text.matches("🏳️‍🌈").count(), 1, "{text}");
        Ok(())
    }

    #[test]
    fn older_rtl_color_ligature_exports_and_highlights_the_original_sequence() -> io::Result<()> {
        let dir = tempdir()?;
        let pdf = dir.path().join("legacy.pdf");
        fs::write(&pdf, include_bytes!("../tests/fixtures/rtl-ligature.pdf"))?;
        assert_rtl_emoji(&pdf, dir.path())
    }

    #[test]
    #[ignore = "requires the native printer, emoji fonts and PDFium"]
    fn exported_rtl_color_ligature_keeps_its_text_and_region() -> io::Result<()> {
        let dir = tempdir()?;
        let pdf = print_rtl_sample(dir.path(), "LTR 👍👍 / אב👍🏽גד")?;
        assert_rtl_emoji(&pdf, dir.path())?;
        let text = fs::read_to_string(dir.path().join("签字.txt"))?;
        assert!(
            text.split_whitespace().collect::<String>().contains("👍👍"),
            "{text}"
        );
        Ok(())
    }

    #[test]
    #[ignore = "compares PDFium reading order of regional indicators and a joined flag in mixed script"]
    fn extended_bidi_flags_keep_their_sequence_in_pdfium() -> io::Result<()> {
        let dir = tempdir()?;
        let pdf = print_rtl_sample(dir.path(), "LTR 👍👍 / אב👍🏽גד🇨🇳הו🏳️‍🌈זח")?;
        let reader = TextDocument::open(&pdf)?;
        let path = dir.path().join("文字.txt");
        reader.export(1..=1, &path, || false)?;
        let text = fs::read_to_string(path)?;
        for query in ["🇨🇳", "🏳️‍🌈"] {
            assert!(text.contains(query), "{query} in {text}");
            let hits = reader.search(query, 4, || false)?.hits;
            assert_eq!(hits.len(), 1, "{query}");
            assert!(!hits[0].rectangles.is_empty());
        }
        Ok(())
    }

    fn print_rtl_sample(dir: &Path, text: &str) -> io::Result<std::path::PathBuf> {
        let source = dir.join("合同.docx");
        fs::write(
            &source,
            include_bytes!("../tests/fixtures/shared-pictures.docx"),
        )?;
        let mut doc = crate::WordDocument::open(&source)?;
        doc.set_text(0, text)?;
        let pdf = dir.join("新.pdf");
        doc.export_body_pdf(&pdf)?;
        Ok(pdf)
    }

    fn assert_rtl_emoji(pdf: &Path, directory: &Path) -> io::Result<()> {
        let reader = TextDocument::open(pdf)?;
        let result = reader.search("👍🏽", 4, || false)?;
        assert_eq!(result.hits.len(), 1);
        assert!(
            result.hits[0]
                .rectangles
                .iter()
                .any(|r| r[2] > 0. && r[3] > 0.)
        );
        assert_eq!(reader.search_pages("👍🏽", 2, true, &|| false)?.hits.len(), 1);
        let txt = directory.join("签字.txt");
        reader.export(1..=1, &txt, || false)?;
        assert!(fs::read_to_string(txt)?.contains("👍🏽"));
        Ok(())
    }

    const SAMPLE: &[u8] = include_bytes!("../tests/fixtures/reader.pdf");
    const QUOTE: &[u8] = include_bytes!("../tests/fixtures/text-quote.pdf");
    const PROTECTED: &[u8] = include_bytes!("../tests/fixtures/text-no-copy.pdf");

    #[test]
    fn rotated_results_are_ordered_bounded_and_positioned() {
        let tmp = tempdir().unwrap();
        let p = tmp.path().join("客户 文件.pdf");
        fs::write(&p, SAMPLE).unwrap();
        let doc = TextDocument::open(&p).unwrap();
        let found = doc.search("tOtAl", 3, || false).unwrap();
        assert_eq!(
            found.hits.iter().map(|h| h.page).collect::<Vec<_>>(),
            [1, 2, 2]
        );
        assert_eq!(found.pages_without_text, 1);
        assert!(!found.truncated);
        assert!(doc.search("total", 2, || false).unwrap().truncated);
        for h in found.hits {
            assert_eq!(h.rectangles.len(), 1);
            let [x, y, w, height] = h.rectangles[0];
            assert!(x >= 0. && y >= 0. && x + w <= 1.001 && y + height <= 1.001);
            assert_eq!(
                w > height,
                h.page == 1,
                "unexpected orientation on page {}",
                h.page
            );
        }
        assert_eq!(
            doc.search("total", 3, || true).err().unwrap().kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "compares PDFium result rectangles to PDFKit highlights using Pillow"]
    fn rectangles_cover_the_same_visible_words_as_pdfkit() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("合同.pdf");
        fs::write(&path, SAMPLE).unwrap();
        let reader = TextDocument::open(&path).unwrap();
        let pdfkit = crate::PdfDocument::open(&path).unwrap();
        // The two engines can enumerate repeated words on a rotated page in different
        // orders. Compare the same unique word in each column of that page.
        for query in ["One", "215.00", "revised"] {
            let native = pdfkit.search(query, 4, || false).unwrap();
            let found = reader.search(query, 4, || false).unwrap();
            assert_eq!((native.hits.len(), found.hits.len()), (1, 1));
            let reference = native.hits[0];
            let hit = &found.hits[0];
            assert_eq!(hit.page, reference.page);
            let base = pdfkit.render(hit.page, 640, None).unwrap();
            let marked = pdfkit.render(hit.page, 640, Some(reference)).unwrap();
            let bounds = hit.rectangles[0];
            fs::write(folder.path().join("base.png"), base.png).unwrap();
            fs::write(folder.path().join("mark.png"), marked.png).unwrap();
            let result = std::process::Command::new("python3")
                .current_dir(folder.path())
                .args([
                    "-c",
                    r#"from PIL import Image, ImageChops
import sys
base=Image.open('base.png').convert('RGB')
mask=ImageChops.difference(base,Image.open('mark.png').convert('RGB'))
l,t,r,b=mask.getbbox()
x,y,w,h=map(float,sys.argv[1:])
W,H=base.size
a,c,X,Y=x*W,y*H,(x+w)*W,(y+h)*H
overlap=max(0,min(r,X)-max(l,a))*max(0,min(b,Y)-max(t,c))
assert overlap > .7*(X-a)*(Y-c) and overlap > .4*(r-l)*(b-t), ((l,t,r,b),(a,c,X,Y))
"#,
                ])
                .args(bounds.map(|n| n.to_string()))
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "page {}: {}",
                hit.page,
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }

    #[test]
    fn chinese_search_export_permissions_and_cancellation() {
        let tmp = tempdir().unwrap();
        let p = tmp.path().join("报价.pdf");
        fs::write(&p, QUOTE).unwrap();
        let out = tmp.path().join("合同.txt");
        let doc = TextDocument::open(&p).unwrap();
        assert!(doc.copyable);
        let hits = doc.search("合同", 10, || false).unwrap();
        assert_eq!(hits.hits.len(), 2);
        assert_eq!(hits.pages_without_text, 1);
        assert_eq!(doc.export(1..=2, &out, || false).unwrap(), 1);
        let text = fs::read_to_string(&out).unwrap();
        assert!(
            text.contains("合同 42 台") && text.contains("9,450.75") && text.ends_with("\n\x0c\n"),
            "{text:?}"
        );
        assert!(doc.export(1..=1, &out, || false).is_err());
        assert_eq!(fs::read_to_string(&out).unwrap(), text);
        fs::remove_file(&out).unwrap();
        assert!(doc.export(2..=2, &out, || false).is_err());
        assert!(!out.exists());
        let probes = Cell::new(0);
        assert_eq!(
            doc.export(1..=2, &out, || {
                probes.set(probes.get() + 1);
                probes.get() >= 3
            })
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
        assert!(!out.exists());
        let locked = tmp.path().join("限制复制.pdf");
        fs::write(&locked, PROTECTED).unwrap();
        let protected = TextDocument::open(&locked).unwrap();
        assert!(!protected.copyable);
        assert_eq!(
            protected.search("合同", 10, || false).unwrap().hits.len(),
            2
        );
        assert_eq!(
            protected.export(1..=1, &out, || false).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(!out.exists());
    }
}

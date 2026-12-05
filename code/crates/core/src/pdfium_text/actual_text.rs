//! PDFium can omit supplementary characters from inline /ActualText. Read
//! those inline scopes on a private copy. Structure-element replacements can
//! use the original page directly. Painted glyphs supply the native character
//! indices and selection geometry in both cases.
use super::structure::{
    FPDF_StructElement_CountChildren, FPDF_StructElement_GetActualText,
    FPDF_StructElement_GetChildAtIndex, FPDF_StructTree_Close, FPDF_StructTree_CountChildren,
    FPDF_StructTree_GetChildAtIndex, FPDF_StructTree_GetForPage,
};
use super::*;
use std::collections::{HashMap, HashSet};

#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    fn FPDF_StructElement_GetMarkedContentID(element: Raw) -> c_int;
    pub(super) fn FPDFPageObj_GetMarkedContentID(object: Raw) -> c_int;
    pub(super) fn FPDFPage_CountObjects(page: Raw) -> c_int;
    pub(super) fn FPDFPage_GetObject(page: Raw, index: c_int) -> Raw;
    pub(super) fn FPDFPageObj_GetType(object: Raw) -> c_int;
    fn FPDFPageObj_CountMarks(object: Raw) -> c_int;
    fn FPDFPageObj_GetMark(object: Raw, index: c_ulong) -> Raw;
    fn FPDFPageObjMark_GetParamBlobValue(
        mark: Raw,
        key: *const i8,
        buffer: *mut u8,
        capacity: c_ulong,
        len: *mut c_ulong,
    ) -> c_int;
    fn FPDFPageObjMark_RemoveParam(object: Raw, mark: Raw, key: *const i8) -> c_int;
}

fn check(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("PDF 文字读取已取消"),
        ))
    } else {
        Ok(())
    }
}

fn replacement(mark: Raw) -> Option<String> {
    let mut size = 0;
    let key = c"ActualText".as_ptr();
    if unsafe { FPDFPageObjMark_GetParamBlobValue(mark, key, ptr::null_mut(), 0, &mut size) } == 0
        || size < 4
    {
        return None;
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(size).ok()?).ok()?;
    bytes.resize(usize::try_from(size).ok()?, 0);
    let capacity = size;
    if unsafe {
        FPDFPageObjMark_GetParamBlobValue(mark, key, bytes.as_mut_ptr(), capacity, &mut size)
    } == 0
        || size != capacity
    {
        return None;
    }
    let text = if let Some(data) = bytes.strip_prefix(&[0xfe, 0xff]) {
        if data.len() % 2 != 0 {
            return None;
        }
        let units = data
            .chunks_exact(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]));
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .ok()?
    } else {
        std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf])?)
            .ok()?
            .to_owned()
    };
    text.chars().any(|ch| ch.len_utf16() == 2).then_some(text)
}

// Read the page-specific structure tree. Each replacement below must refer
// to a single marked content ID; a paragraph with several children cannot
// supply the text of each child independently.
fn structure(page: Raw, cancelled: &impl Fn() -> bool) -> io::Result<HashMap<c_int, String>> {
    let mut labels = HashMap::new();
    let raw = unsafe { FPDF_StructTree_GetForPage(page) };
    if raw.is_null() {
        return Ok(labels);
    }
    let tree = Handle::new(raw, FPDF_StructTree_Close)?;
    let mut pending = (0..unsafe { FPDF_StructTree_CountChildren(tree.raw()) })
        .map(|i| unsafe { FPDF_StructTree_GetChildAtIndex(tree.raw(), i) })
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    while let Some(el) = pending.pop() {
        check(cancelled)?;
        if el.is_null() || !seen.insert(el) {
            continue;
        }
        let id = unsafe { FPDF_StructElement_GetMarkedContentID(el) };
        if id >= 0 {
            let size = unsafe { FPDF_StructElement_GetActualText(el, ptr::null_mut(), 0) };
            if size >= 6 && size.is_multiple_of(2) {
                let mut buf = vec![0u16; (size / 2) as usize];
                if unsafe { FPDF_StructElement_GetActualText(el, buf.as_mut_ptr().cast(), size) }
                    == size
                    && buf.pop() == Some(0)
                    && let Ok(s) = String::from_utf16(&buf)
                    && s.chars().any(|ch| ch.len_utf16() == 2)
                {
                    labels.insert(id, s);
                }
            }
        } else {
            for i in 0..unsafe { FPDF_StructElement_CountChildren(el) } {
                pending.push(unsafe { FPDF_StructElement_GetChildAtIndex(el, i) });
            }
        }
    }
    Ok(labels)
}

struct Scope {
    inline: Option<(Raw, Raw)>,
    text: String,
}

#[derive(Default)]
struct Scopes {
    entries: Vec<Scope>,
    objects: HashMap<Raw, usize>,
}

impl Scopes {
    fn collect(
        page: Raw,
        labels: &mut Option<HashMap<c_int, String>>,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Self> {
        let mut scopes = Self::default();
        let mut known = HashMap::new();
        let mut by_id = HashMap::new();
        for i in 0..unsafe { FPDFPage_CountObjects(page) } {
            if i % 128 == 0 {
                check(cancelled)?;
            }
            let object = unsafe { FPDFPage_GetObject(page, i) };
            if object.is_null() || unsafe { FPDFPageObj_GetType(object) } != 1 {
                continue;
            }
            let count = unsafe { FPDFPageObj_CountMarks(object) };
            if count == 0 {
                continue;
            }
            for j in (0..count).rev() {
                let mark = unsafe { FPDFPageObj_GetMark(object, j as c_ulong) };
                if mark.is_null() {
                    continue;
                }
                let slot = known.entry(mark).or_insert_with(|| {
                    let text = replacement(mark)?;
                    let slot = scopes.entries.len();
                    scopes.entries.push(Scope {
                        inline: Some((object, mark)),
                        text,
                    });
                    Some(slot)
                });
                if let Some(slot) = slot {
                    scopes.objects.insert(object, *slot);
                    break;
                }
            }
            if !scopes.objects.contains_key(&object) {
                let id = unsafe { FPDFPageObj_GetMarkedContentID(object) };
                if id < 0 {
                    continue;
                }
                if labels.is_none() {
                    *labels = Some(structure(page, cancelled)?);
                }
                if let Some(logical) = labels.as_ref().and_then(|m| m.get(&id)) {
                    let slot = by_id.entry(id).or_insert_with(|| {
                        let slot = scopes.entries.len();
                        scopes.entries.push(Scope {
                            inline: None,
                            text: logical.clone(),
                        });
                        slot
                    });
                    scopes.objects.insert(object, *slot);
                }
            }
        }
        Ok(scopes)
    }

    fn remove_replacements(&self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        for scope in &self.entries {
            check(cancelled)?;
            if let Some((object, mark)) = scope.inline
                && unsafe { FPDFPageObjMark_RemoveParam(object, mark, c"ActualText".as_ptr()) } == 0
                && replacement(mark).is_some()
            {
                return Err(io::Error::other(crate::i18n::tr(
                    "无法读取替代文字对应的字形",
                )));
            }
        }
        Ok(())
    }

    fn ranges(
        self,
        text: Raw,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<Option<Vec<GlyphRepair>>> {
        let mut ranges = vec![None; self.entries.len()];
        let mut previous = None;
        for i in 0..unsafe { FPDFText_CountChars(text) } {
            if i % 512 == 0 {
                check(cancelled)?;
            }
            let object = unsafe { FPDFText_GetTextObject(text, i) };
            let slot = self.objects.get(&object).copied();
            if let Some(slot) = slot {
                let (start, _) = ranges[slot].unwrap_or((i, i));
                if start != i && previous != Some(slot) {
                    return Ok(None);
                }
                ranges[slot] = Some((start, i + 1));
            }
            // Keep inferred spaces between pieces of the same painted glyph.
            // A real unmarked character always ends the preceding scope.
            if !object.is_null() || unsafe { FPDFText_GetUnicode(text, i) } != 0x20 {
                previous = slot;
            }
        }
        let mut repairs = Vec::new();
        for (scope, range) in self.entries.into_iter().zip(ranges) {
            let Some((start, end)) = range else {
                return Ok(None);
            };
            let raw = (start..end)
                .map(|i| u16::try_from(unsafe { FPDFText_GetUnicode(text, i) }))
                .collect::<Result<Vec<_>, _>>();
            let Ok(raw) = raw else { return Ok(None) };
            repairs.push(GlyphRepair {
                start,
                end,
                raw,
                logical: scope.text,
            });
        }
        repairs.sort_by_key(|r| r.start);
        Ok(Some(repairs))
    }
}

impl TextDocument {
    pub(super) fn with_logical_page<T>(
        &self,
        number: usize,
        cancelled: &impl Fn() -> bool,
        read: impl FnOnce(Raw, Raw, &[GlyphRepair]) -> io::Result<T>,
    ) -> io::Result<T> {
        self.read_page(number, |original| {
            let mut labels = None;
            let scopes = Scopes::collect(original, &mut labels, cancelled)?;
            if scopes.entries.iter().any(|s| s.inline.is_some()) {
                let copy = Handle::new(unsafe { FPDF_CreateNewDocument() }, FPDF_CloseDocument)?;
                let index = (number - 1) as c_int;
                if unsafe { FPDF_ImportPagesByIndex(copy.raw(), self.raw.as_ptr(), &index, 1, 0) }
                    == 0
                {
                    return Err(io::Error::other(crate::i18n::tr(
                        "无法创建用于文字读取的页面副本",
                    )));
                }
                let page = Handle::new(unsafe { FPDF_LoadPage(copy.raw(), 0) }, FPDF_ClosePage)?;
                let scopes = Scopes::collect(page.raw(), &mut labels, cancelled)?;
                scopes.remove_replacements(cancelled)?;
                let text =
                    Handle::new(unsafe { FPDFText_LoadPage(page.raw()) }, FPDFText_ClosePage)?;
                if let Some(ranges) = scopes.ranges(text.raw(), cancelled)? {
                    return read(page.raw(), text.raw(), &ranges);
                }
            } else if !scopes.entries.is_empty() {
                let text = Handle::new(unsafe { FPDFText_LoadPage(original) }, FPDFText_ClosePage)?;
                let ranges = scopes.ranges(text.raw(), cancelled)?.unwrap_or_default();
                return read(original, text.raw(), &ranges);
            }
            let text = Handle::new(unsafe { FPDFText_LoadPage(original) }, FPDFText_ClosePage)?;
            read(original, text.raw(), &[])
        })
    }
}

pub(super) fn combined(
    text: Raw,
    count: c_int,
    semantic: &[GlyphRepair],
    cancelled: &impl Fn() -> bool,
) -> io::Result<Vec<GlyphRepair>> {
    let mut repairs = reversed_glyphs(text, count, None, cancelled)?;
    if semantic.is_empty() {
        return Ok(repairs);
    }
    repairs.retain(|glyph| {
        let index = semantic.partition_point(|s| s.end <= glyph.start);
        semantic.get(index).is_none_or(|s| s.start >= glyph.end)
    });
    repairs.extend_from_slice(semantic);
    repairs.sort_by_key(|r| r.start);
    Ok(repairs)
}

// Use ranges only when the native bounded extraction matches the indexed glyphs
// exactly. A crop, omitted control character, or partial scope must never cause a
// replacement to be applied to a similar-looking word elsewhere on the page.
pub(super) fn bounded(
    chars: &[u16],
    text: Raw,
    bounds: Bounds,
    semantic: &[GlyphRepair],
    cancelled: &impl Fn() -> bool,
) -> io::Result<Option<String>> {
    if semantic.is_empty() {
        return bounded_string(chars, text, bounds, cancelled).map(Some);
    }
    let count = unsafe { FPDFText_CountChars(text) };
    if count < 0 {
        return Err(io::Error::other(crate::i18n::tr("无法读取页面字符")));
    }
    let repairs = combined(text, count, semantic, cancelled)?;
    let whitespace = |u: u16| char::from_u32(u.into()).is_some_and(char::is_whitespace);
    // PDFium may omit off-page glyphs and add its own line separators in bounded
    // text. Match the entire visible sequence before using any native range.
    let mut offsets = Vec::with_capacity(count as usize);
    let mut offset = 0;
    for i in 0..count {
        if i % 512 == 0 {
            check(cancelled)?;
        }
        let Ok(unit) = u16::try_from(unsafe { FPDFText_GetUnicode(text, i) }) else {
            return Ok(None);
        };
        if whitespace(unit) {
            offsets.push(None);
            continue;
        }
        let (mut l, mut r, mut b, mut t) = (0., 0., 0., 0.);
        if unsafe { FPDFText_GetCharBox(text, i, &mut l, &mut r, &mut b, &mut t) } == 0
            || r < f64::from(bounds.left)
            || l > f64::from(bounds.right)
            || t < f64::from(bounds.bottom)
            || b > f64::from(bounds.top)
        {
            offsets.push(None);
            continue;
        }
        while chars.get(offset).is_some_and(|&u| whitespace(u)) {
            offset += 1;
        }
        if chars.get(offset) != Some(&unit) {
            return Ok(None);
        }
        offsets.push(Some(offset));
        offset += 1;
    }
    if !chars[offset..].iter().all(|&u| whitespace(u)) {
        return Ok(None);
    }
    let mut result = Vec::new();
    let mut at = 0;
    for repair in repairs {
        let mut matches = offsets[repair.start as usize..repair.end as usize]
            .iter()
            .zip(&repair.raw)
            .filter(|(_, u)| !whitespace(**u))
            .map(|(off, _)| *off);
        let Some(first) = matches.next() else {
            continue;
        };
        let mut last = first;
        for pos in matches {
            if first.is_some() != pos.is_some() {
                return Ok(None);
            }
            last = pos;
        }
        if let (Some(start), Some(end)) = (first, last) {
            result.extend_from_slice(&chars[at..start]);
            result.extend(repair.logical.encode_utf16());
            at = end + 1;
        }
    }
    result.extend_from_slice(&chars[at..]);
    String::from_utf16(&result)
        .map(Some)
        .map_err(io::Error::other)
}

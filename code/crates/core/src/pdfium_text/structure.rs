//! Page-local logical content survives PDFium's import in the drawing stream,
//! but the catalog's structure tree does not. Reconnect the imported MCIDs to
//! their roles and replacement text, following the source page's reading order.
use super::{Handle, Raw, c_int, c_ulong, c_void};
use crate::pdf_objects::{Objects, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io, ptr,
};

type GetText = unsafe extern "system" fn(Raw, *mut c_void, c_ulong) -> c_ulong;
#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    pub(super) fn FPDF_StructTree_GetForPage(page: Raw) -> Raw;
    pub(super) fn FPDF_StructTree_Close(tree: Raw);
    pub(super) fn FPDF_StructTree_CountChildren(tree: Raw) -> c_int;
    pub(super) fn FPDF_StructTree_GetChildAtIndex(tree: Raw, index: c_int) -> Raw;
    pub(super) fn FPDF_StructElement_CountChildren(el: Raw) -> c_int;
    pub(super) fn FPDF_StructElement_GetChildAtIndex(el: Raw, index: c_int) -> Raw;
    pub(super) fn FPDF_StructElement_GetActualText(
        el: Raw,
        buf: *mut c_void,
        len: c_ulong,
    ) -> c_ulong;
    fn FPDFFormObj_CountObjects(form: Raw) -> c_int;
    fn FPDFFormObj_GetObject(form: Raw, index: c_ulong) -> Raw;
    fn FPDF_StructElement_GetChildMarkedContentID(el: Raw, index: c_int) -> c_int;
    fn FPDF_StructElement_GetType(el: Raw, buf: *mut c_void, len: c_ulong) -> c_ulong;
    fn FPDF_StructElement_GetAltText(el: Raw, buf: *mut c_void, len: c_ulong) -> c_ulong;
    fn FPDF_StructElement_GetTitle(el: Raw, buf: *mut c_void, len: c_ulong) -> c_ulong;
    fn FPDF_StructElement_GetLang(el: Raw, buf: *mut c_void, len: c_ulong) -> c_ulong;
    fn FPDF_StructElement_GetExpansion(el: Raw, buf: *mut c_void, len: c_ulong) -> c_ulong;
}
#[derive(Debug, PartialEq)]
enum Kid {
    Mark(u32),
    Node(Element),
}
#[derive(Debug, PartialEq)]
pub(super) struct Element {
    role: String,
    fields: Vec<(&'static [u8], String)>,
    kids: Vec<Kid>,
}
fn text(el: Raw, get: GetText) -> Option<String> {
    let n = unsafe { get(el, ptr::null_mut(), 0) };
    if n < 4 || !n.is_multiple_of(2) || n > 2 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u16; (n / 2) as usize];
    if unsafe { get(el, buf.as_mut_ptr().cast(), n) } != n || buf.pop() != Some(0) {
        return None;
    }
    String::from_utf16(&buf).ok()
}
fn check(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("PDF 页面导出已取消"),
        ))
    } else {
        Ok(())
    }
}

pub(super) fn read(page: Raw, cancelled: &impl Fn() -> bool) -> io::Result<Vec<Element>> {
    let raw = unsafe { FPDF_StructTree_GetForPage(page) };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let tree = Handle::new(raw, FPDF_StructTree_Close)?;
    let mut visited = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut roots = Vec::new();
    for i in 0..unsafe { FPDF_StructTree_CountChildren(tree.raw()) } {
        check(cancelled)?;
        let el = unsafe { FPDF_StructTree_GetChildAtIndex(tree.raw(), i) };
        let projected = match read_element(el, 0, &mut visited, &mut ids, cancelled) {
            Err(err) if err.kind() == io::ErrorKind::InvalidData => return Ok(Vec::new()),
            other => other?,
        };
        if let (Some(node), _) = projected {
            // A single Document wrapper is written for the complete delivery.
            if node.role == "Document"
                && node.fields.is_empty()
                && node.kids.iter().all(|k| matches!(k, Kid::Node(_)))
            {
                roots.extend(node.kids.into_iter().filter_map(|k| match k {
                    Kid::Node(e) => Some(e),
                    _ => None,
                }));
            } else {
                roots.push(node);
            }
        }
    }
    // A pathological sparse ID space cannot be serialized as a compact parent
    // array without rewriting the source page's drawing stream.
    if ids
        .last()
        .is_some_and(|&max| u64::from(max) > ids.len() as u64 * 8 + 65536)
    {
        roots.clear();
    }
    if !roots.is_empty() && !page_marks_only(page, &ids, cancelled)? {
        roots.clear();
    }
    Ok(roots)
}

// Form XObjects have their own MCID namespace. A page parent array cannot
// describe a marked object inside a form with the same numeric ID.
fn page_marks_only(
    page: Raw,
    ids: &BTreeSet<u32>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<bool> {
    use super::actual_text::{
        FPDFPage_CountObjects, FPDFPage_GetObject, FPDFPageObj_GetMarkedContentID,
        FPDFPageObj_GetType,
    };
    let mut direct = BTreeSet::new();
    let mut forms = Vec::new();
    for i in 0..unsafe { FPDFPage_CountObjects(page) } {
        check(cancelled)?;
        let obj = unsafe { FPDFPage_GetObject(page, i) };
        if obj.is_null() {
            continue;
        }
        let id = unsafe { FPDFPageObj_GetMarkedContentID(obj) };
        if id >= 0 {
            direct.insert(id as u32);
        }
        if unsafe { FPDFPageObj_GetType(obj) } == 5 {
            forms.push(obj);
        }
    }
    if !ids.is_subset(&direct) {
        return Ok(false);
    }
    let mut seen = BTreeSet::new();
    while let Some(form) = forms.pop() {
        if !seen.insert(form) {
            continue;
        }
        for i in 0..unsafe { FPDFFormObj_CountObjects(form) } {
            check(cancelled)?;
            let obj = unsafe { FPDFFormObj_GetObject(form, i as c_ulong) };
            if obj.is_null() {
                continue;
            }
            let id = unsafe { FPDFPageObj_GetMarkedContentID(obj) };
            if id >= 0 && ids.contains(&(id as u32)) {
                return Ok(false);
            }
            if unsafe { FPDFPageObj_GetType(obj) } == 5 {
                forms.push(obj);
            }
        }
    }
    Ok(true)
}
fn read_element(
    el: Raw,
    depth: usize,
    seen: &mut BTreeSet<Raw>,
    ids: &mut BTreeSet<u32>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<(Option<Element>, bool)> {
    check(cancelled)?;
    if el.is_null() || depth >= 128 || !seen.insert(el) {
        return Ok((None, false));
    }
    let mut kids = Vec::new();
    let mut complete = true;
    for i in 0..unsafe { FPDF_StructElement_CountChildren(el) } {
        check(cancelled)?;
        let id = unsafe { FPDF_StructElement_GetChildMarkedContentID(el, i) };
        if id >= 0 {
            if !ids.insert(id as u32) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    crate::i18n::tr("页面结构重复引用同一个文字标记"),
                ));
            }
            kids.push(Kid::Mark(id as u32));
        } else {
            let child = unsafe { FPDF_StructElement_GetChildAtIndex(el, i) };
            let (node, whole) = read_element(child, depth + 1, seen, ids, cancelled)?;
            if let Some(node) = node {
                kids.push(Kid::Node(node));
            }
            complete &= whole;
        }
    }
    if kids.is_empty() {
        return Ok((None, false));
    }
    let role = text(el, FPDF_StructElement_GetType).unwrap_or_else(|| "Span".into());
    let mut fields = Vec::new();
    if let Some(lang) = text(el, FPDF_StructElement_GetLang) {
        fields.push((b"Lang".as_slice(), lang));
    }
    if complete {
        for (key, get) in [
            (
                b"ActualText".as_slice(),
                FPDF_StructElement_GetActualText as GetText,
            ),
            (b"Alt", FPDF_StructElement_GetAltText),
            (b"T", FPDF_StructElement_GetTitle),
            (b"E", FPDF_StructElement_GetExpansion),
        ] {
            if let Some(value) = text(el, get) {
                fields.push((key, value));
            }
        }
    }
    Ok((Some(Element { role, fields, kids }), complete))
}

fn name(s: &str) -> Value {
    use std::fmt::Write;
    let mut out = String::from("/");
    for b in s.bytes() {
        if (33..=126).contains(&b) && !b"#%()/<>[]{}".contains(&b) {
            out.push(char::from(b));
        } else {
            write!(out, "#{b:02X}").unwrap();
        }
    }
    Value::atom(out)
}
fn write_element(
    pdf: &mut Objects<'_>,
    el: &Element,
    parent: u32,
    page: u32,
    parents: &mut BTreeMap<u32, u32>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Value> {
    check(cancelled)?;
    let id = pdf.allocate()?;
    let mut dict = Value::dict();
    dict.set(b"Type", Value::atom("/StructElem"))?;
    dict.set(b"S", name(&el.role))?;
    dict.set(b"P", Value::Ref(parent))?;
    dict.set(b"Pg", Value::Ref(page))?;
    for (k, v) in &el.fields {
        dict.set(
            k,
            super::assembly::hex(
                [0xfeff]
                    .into_iter()
                    .chain(v.encode_utf16())
                    .flat_map(u16::to_be_bytes),
            ),
        )?;
    }
    let mut kids = Vec::new();
    for kid in &el.kids {
        kids.push(match kid {
            Kid::Node(node) => write_element(pdf, node, id, page, parents, cancelled)?,
            Kid::Mark(mark) => {
                parents.insert(*mark, id);
                Value::atom(mark.to_string())
            }
        });
    }
    let k = if kids.len() == 1 {
        kids.pop().unwrap()
    } else {
        Value::Array(kids)
    };
    dict.set(b"K", k)?;
    pdf.replace(id, dict);
    Ok(Value::Ref(id))
}
pub(super) fn write<'a>(
    pdf: &mut Objects<'_>,
    pages: impl Iterator<Item = (u32, &'a [Element])>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<()> {
    let root = pdf.allocate()?;
    let document = pdf.allocate()?;
    let mut sections = Vec::new();
    let mut nums = Vec::new();
    for (id, elements) in pages {
        check(cancelled)?;
        let mut page = pdf.read(id)?;
        if elements.is_empty() {
            page.remove(b"StructParents")?;
            pdf.replace(id, page);
            continue;
        }
        let mut parents = BTreeMap::new();
        for el in elements {
            sections.push(write_element(
                pdf,
                el,
                document,
                id,
                &mut parents,
                cancelled,
            )?);
        }
        let key = Value::atom((nums.len() / 2).to_string());
        page.set(b"StructParents", key.clone())?;
        pdf.replace(id, page);
        let mut inverse = Vec::new();
        for (mcid, node) in parents {
            inverse.resize(mcid as usize, Value::atom("null"));
            inverse.push(Value::Ref(node));
        }
        nums.push(key);
        nums.push(Value::Array(inverse));
    }
    let mut doc = Value::dict();
    doc.set(b"Type", Value::atom("/StructElem"))?;
    doc.set(b"S", Value::atom("/Document"))?;
    doc.set(b"P", Value::Ref(root))?;
    doc.set(b"K", Value::Array(sections))?;
    pdf.replace(document, doc);
    let mut tree = Value::dict();
    tree.set(b"Type", Value::atom("/StructTreeRoot"))?;
    tree.set(b"K", Value::Ref(document))?;
    tree.set(
        b"ParentTreeNextKey",
        Value::atom((nums.len() / 2).to_string()),
    )?;
    let par = pdf.allocate()?;
    let mut dict = Value::dict();
    dict.set(b"Nums", Value::Array(nums))?;
    pdf.replace(par, dict);
    tree.set(b"ParentTree", Value::Ref(par))?;
    pdf.replace(root, tree);
    let catalog = pdf.root()?;
    let mut cat = pdf.read(catalog)?;
    cat.set(b"StructTreeRoot", Value::Ref(root))?;
    let mut mark = Value::dict();
    mark.set(b"Marked", Value::atom("true"))?;
    cat.set(b"MarkInfo", mark)?;
    pdf.replace(catalog, cat);
    Ok(())
}

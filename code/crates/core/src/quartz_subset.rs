//! Quartz subsets DocOne's invisible fonts with only a Macintosh byte-to-glyph
//! table. PDFKit uses the embedded font when it subsets a page again. Supply
//! the Unicode-to-glyph table for exactly the glyphs certified by ToUnicode.
use crate::pdf_objects::{Objects, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

pub(crate) fn patches(
    pdf: &mut Objects<'_>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Vec<(u32, Vec<u8>)>> {
    let mut seen = BTreeSet::new();
    let mut result = BTreeMap::new();
    let mut resources_seen = BTreeSet::new();
    for id in pdf.pages(cancelled)? {
        let page = pdf.read(id)?;
        let Ok(resources) = page.get(b"Resources") else {
            continue;
        };
        if let Value::Ref(id) = resources
            && !resources_seen.insert(*id)
        {
            continue;
        }
        let resources = pdf.resolve(resources)?;
        let Ok(fonts) = resources.get(b"Font") else {
            continue;
        };
        let Value::Dict(fonts) = pdf.resolve(fonts)? else {
            continue;
        };
        for font in fonts.values() {
            let Ok(id) = font.reference() else { continue };
            if !seen.insert(id) {
                continue;
            }
            let font = pdf.read(id)?;
            let Ok(Value::Atom(name)) = font.get(b"BaseFont") else {
                continue;
            };
            let Some(block) = font_block(name) else {
                continue;
            };
            let desc = pdf.resolve(font.get(b"FontDescriptor")?)?;
            let file = desc.get(b"FontFile2")?.reference()?;
            let mapping = font.get(b"ToUnicode")?.reference()?;
            if let (Some(raw), Some(map)) = (pdf.small_stream(file)?, pdf.small_stream(mapping)?)
                && let Some(bytes) = unicode_subset(&raw, &map, block)
            {
                // Quartz makes a separate subset for every resource font.
                match result.entry(file) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(bytes);
                    }
                    std::collections::btree_map::Entry::Occupied(entry)
                        if entry.get() != &bytes =>
                    {
                        return Err(io::Error::other(crate::i18n::tr(
                            "同一嵌入字体的字符映射冲突",
                        )));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(result.into_iter().collect())
}
fn font_block(name: &[u8]) -> Option<u32> {
    let (prefix, name) = name.strip_prefix(b"/")?.split_at_checked(7)?;
    if prefix[6] != b'+' || !prefix[..6].iter().all(u8::is_ascii_uppercase) {
        return None;
    }
    let suffix = name
        .strip_prefix(b"TitoraText")
        .or_else(|| name.strip_prefix(b"DocOneText"))?;
    if suffix.len() != 4 {
        return None;
    }
    u32::from_str_radix(std::str::from_utf8(suffix).ok()?, 16).ok()
}

fn word(bytes: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(pos..pos + 2)?.try_into().ok()?,
    ))
}
fn dword(bytes: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(pos..pos + 4)?.try_into().ok()?,
    ))
}
fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut b = [0; 4];
        b[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(b))
    })
}
fn hex(s: &str) -> Option<u32> {
    let s = s.split_ascii_whitespace().collect::<String>();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(&s, 16).ok()
}

// The Quartz emitter writes one mapping per line, as bfchar or a linear bfrange.
fn codes(data: &[u8], block: u32) -> Option<BTreeMap<u16, u32>> {
    let mut map = BTreeMap::new();
    let mut fields = 0;
    for line in std::str::from_utf8(data).ok()?.lines().map(str::trim) {
        match line.split_ascii_whitespace().last() {
            Some("beginbfchar") => {
                fields = 2;
                continue;
            }
            Some("beginbfrange") => {
                fields = 3;
                continue;
            }
            Some("endbfchar" | "endbfrange") => {
                fields = 0;
                continue;
            }
            _ => {}
        }
        if fields == 0 {
            continue;
        }
        let mut rest = line;
        let mut values = [0; 3];
        for v in &mut values[..fields] {
            let (number, tail) = rest.trim_start().strip_prefix('<')?.split_once('>')?;
            *v = hex(number)?;
            rest = tail;
        }
        if !rest.trim().is_empty() {
            return None;
        }
        let first = u8::try_from(values[0]).ok()?;
        let last = if fields == 2 {
            first
        } else {
            u8::try_from(values[1]).ok()?
        };
        if last < first {
            return None;
        }
        let dest = values[fields - 1];
        for byte in first..=last {
            let code = dest.checked_add(u32::from(byte - first))?;
            let scalar = if code <= 0xffff {
                char::from_u32(code)?
            } else {
                char::decode_utf16([(code >> 16) as u16, code as u16])
                    .next()?
                    .ok()?
            } as u32;
            if scalar >> 8 != block || map.insert(u16::from(byte), scalar).is_some() {
                return None;
            }
        }
    }
    (!map.is_empty() && fields == 0).then_some(map)
}

fn unicode_subset(font: &[u8], mapping: &[u8], block: u32) -> Option<Vec<u8>> {
    if !matches!(font.get(..4)?, b"true" | b"\0\x01\0\0") {
        return None;
    }
    let mut cmap = None;
    let mut head = None;
    for index in 0..usize::from(word(font, 4)?) {
        let r = 12 + 16 * index;
        let start = dword(font, r + 8)? as usize;
        let end = start.checked_add(dword(font, r + 12)? as usize)?;
        let table = font.get(start..end)?;
        match font.get(r..r + 4)? {
            b"cmap" => cmap = Some((r, table)),
            b"head" if table.len() >= 12 => head = Some(start),
            _ => {}
        }
    }
    let (record, cmap) = cmap?;
    // Preserve the original Mac Roman format 6 subtable and its exact glyph IDs.
    // A font already containing a Unicode encoding needs no second copy.
    if word(cmap, 0)? != 0 || word(cmap, 2)? != 1 || word(cmap, 4)? != 1 || word(cmap, 6)? != 0 {
        return None;
    }
    let old = cmap.get(dword(cmap, 8)? as usize..)?;
    if word(old, 0)? != 6 {
        return None;
    }
    let old = old.get(..usize::from(word(old, 2)?))?;
    let first = word(old, 6)?;
    let count = word(old, 8)?;
    let codes = codes(mapping, block)?;
    let mut groups = BTreeMap::new();
    for (code, scalar) in codes {
        let offset = code.checked_sub(first)?;
        if offset >= count {
            return None;
        }
        let gid = word(old, 10 + 2 * usize::from(offset))?;
        if gid == 0 || groups.insert(scalar, gid).is_some() {
            return None;
        }
    }
    let mut table = Vec::new();
    let mut shorts = |values: &[u16]| {
        for v in values {
            table.extend(v.to_be_bytes());
        }
    };
    shorts(&[0, 2, 1, 0, 0, 20, 3, 10]);
    let unicode_offset = (20 + old.len()).next_multiple_of(4);
    table.extend((unicode_offset as u32).to_be_bytes());
    table.extend(old);
    table.resize(unicode_offset, 0);
    table.extend([0, 12, 0, 0]);
    for v in [16 + 12 * groups.len() as u32, 0, groups.len() as u32] {
        table.extend(v.to_be_bytes());
    }
    for (scalar, glyph) in groups {
        for v in [scalar, scalar, u32::from(glyph)] {
            table.extend(v.to_be_bytes());
        }
    }
    let mut out = font.to_vec();
    out[..4].copy_from_slice(b"\0\x01\0\0");
    out.resize(out.len().next_multiple_of(4), 0);
    let offset = u32::try_from(out.len()).ok()?;
    for (i, v) in [checksum(&table), offset, table.len() as u32]
        .into_iter()
        .enumerate()
    {
        out[record + 4 + i * 4..record + 8 + i * 4].copy_from_slice(&v.to_be_bytes());
    }
    out.extend(table);
    out.resize(out.len().next_multiple_of(4), 0);
    let adjustment = head? + 8;
    out[adjustment..adjustment + 4].fill(0);
    let sum = 0xb1b0afbau32.wrapping_sub(checksum(&out));
    out[adjustment..adjustment + 4].copy_from_slice(&sum.to_be_bytes());
    Some(out)
}

// Historic Quartz files can contain a classic incremental update for the tag
// tree. Collect patches first so ordinary documents never need another copy.
pub(crate) fn prepare_source(
    source: &tempfile::NamedTempFile,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Option<tempfile::NamedTempFile>> {
    let mut file = source.reopen()?;
    let patches = match Objects::open(&mut file).and_then(|mut pdf| patches(&mut pdf, cancelled)) {
        Ok(patches) => patches,
        // External PDF producers can repack the same fonts using object or xref
        // streams. Leave those formats to the system reader.
        Err(err) if err.kind() == io::ErrorKind::InvalidData => return Ok(None),
        Err(err) => return Err(err),
    };
    if patches.is_empty() {
        return Ok(None);
    }
    let check = || {
        if cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                crate::i18n::tr("PDF 导出已取消"),
            ))
        } else {
            Ok(())
        }
    };
    let mut copy = tempfile::NamedTempFile::new()?;
    crate::file_snapshot::copy_and_hash(source.reopen()?, copy.as_file_mut(), check)?;
    let mut pdf = Objects::open(copy.as_file_mut())?;
    for (id, bytes) in patches {
        check()?;
        pdf.replace_font_stream(id, &bytes)?;
    }
    pdf.finish(cancelled)?;
    Ok(Some(copy))
}

pub(crate) fn finish_copy(
    file: &mut std::fs::File,
    has_mapping_fonts: bool,
    type1: &crate::quartz_type1::Sources,
    cancelled: &impl Fn() -> bool,
) -> io::Result<()> {
    let mut pdf = Objects::open(file)?;
    if has_mapping_fonts {
        for (id, bytes) in patches(&mut pdf, cancelled)? {
            pdf.replace_font_stream(id, &bytes)?;
        }
        index_copy(&mut pdf, cancelled)?;
    }
    type1.repair(&mut pdf, cancelled)?;
    pdf.finish(cancelled)
}

// PDFKit retains ActualText and the content IDs when copying tagged pages, but
// may reserve a ParentTree object without emitting it. Rebuild the inverse
// mapping only when the complete native page-local structure is recognizable.
fn index_copy(pdf: &mut Objects<'_>, cancelled: &impl Fn() -> bool) -> io::Result<()> {
    let catalog = pdf.read(pdf.root()?)?;
    let Some(root) = catalog
        .get(b"StructTreeRoot")
        .ok()
        .and_then(|v| v.reference().ok())
    else {
        return Ok(());
    };
    let mut tree = pdf.read(root)?;
    if tree
        .get(b"ParentTree")
        .is_ok_and(|v| pdf.resolve(v).is_ok_and(|t| matches!(t, Value::Dict(_))))
    {
        return Ok(());
    }
    let mut pending = vec![(tree.get(b"K")?.clone(), None, None)];
    let mut seen = BTreeSet::new();
    let mut by_page = BTreeMap::<u32, BTreeMap<u32, u32>>::new();
    while let Some((item, parent, page)) = pending.pop() {
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                crate::i18n::tr("PDF 导出已取消"),
            ));
        }
        match item {
            Value::Ref(id) => {
                if !seen.insert(id) {
                    return Ok(());
                }
                let node = pdf.read(id)?;
                if !matches!(node.get(b"Type"),Ok(Value::Atom(t)) if t==b"/StructElem") {
                    return Ok(());
                }
                let page = node
                    .get(b"Pg")
                    .ok()
                    .map(Value::reference)
                    .transpose()?
                    .or(page);
                if let Ok(kids) = node.get(b"K") {
                    pending.push((kids.clone(), Some(id), page));
                }
            }
            Value::Array(items) => pending.extend(items.into_iter().map(|i| (i, parent, page))),
            Value::Atom(_) => {
                let (Some(id), Some(page), Ok(mcid)) = (parent, page, item.number()) else {
                    return Ok(());
                };
                if by_page.entry(page).or_default().insert(mcid, id).is_some() {
                    return Ok(());
                }
            }
            Value::Dict(_) => return Ok(()),
        }
    }
    if by_page.is_empty() {
        return Ok(());
    }
    let pages = pdf.pages(cancelled)?;
    let members: BTreeSet<_> = pages.iter().copied().collect();
    if by_page.iter().any(|(id, marks)| {
        !members.contains(id) || !marks.keys().copied().eq(0..marks.len() as u32)
    }) {
        return Ok(());
    }
    // PDFKit copies StructParents from each input, including duplicate
    // attachments. A parent-tree key must be unique in the assembled document.
    let next = pages.len();
    let mut nums = Vec::new();
    for (index, id) in pages.into_iter().enumerate() {
        let mut page = pdf.read(id)?;
        if let Some(marks) = by_page.remove(&id) {
            let key = Value::atom(index.to_string());
            page.set(b"StructParents", key.clone())?;
            nums.push(key);
            nums.push(Value::Array(marks.into_values().map(Value::Ref).collect()));
        } else if page.get(b"StructParents").is_ok() {
            page.remove(b"StructParents")?;
        } else {
            continue;
        }
        pdf.replace(id, page);
    }
    let mut dict = Value::dict();
    dict.set(b"Nums", Value::Array(nums))?;
    let id = pdf.allocate()?;
    pdf.replace(id, dict);
    tree.set(b"ParentTree", Value::Ref(id))?;
    tree.set(b"ParentTreeNextKey", Value::atom(next.to_string()))?;
    if tree.get(b"IDTree").is_ok_and(|v| pdf.resolve(v).is_err()) {
        tree.remove(b"IDTree")?;
    }
    pdf.replace(root, tree);
    Ok(())
}

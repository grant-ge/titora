//! PDFKit can preserve a Type 1 font's ToUnicode stream verbatim while
//! assigning new one-byte codes to its named glyphs. Match the actual input
//! page and the carried-over stream before rewriting the output font.
use crate::pdf_objects::{Objects, Value, tokens};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    io,
};

type UnicodeMap = BTreeMap<u8, Vec<u8>>;
#[derive(Deserialize)]
struct InputFont {
    name: String,
    cmap: String,
    codes: BTreeMap<u8, String>,
}
struct Glyphs {
    name: String,
    digest: [u8; 32],
    by_name: BTreeMap<String, Vec<u8>>,
}
pub(crate) struct Sources {
    fonts: Vec<Option<Glyphs>>,
    pages: BTreeMap<usize, Vec<usize>>,
}

fn base(name: &str) -> &str {
    if let Some((prefix, suffix)) = name.split_once('+')
        && prefix.len() == 6
        && prefix.bytes().all(|b| b.is_ascii_uppercase())
    {
        suffix
    } else {
        name
    }
}
impl Sources {
    pub(crate) fn from_json(bytes: &[u8]) -> io::Result<Self> {
        #[derive(Deserialize)]
        struct Source {
            fonts: Vec<InputFont>,
            pages: BTreeMap<usize, Vec<usize>>,
        }
        let Source { fonts, pages } = serde_json::from_slice(bytes)?;
        let fonts = fonts
            .into_iter()
            .map(|f| {
                let map = read_cmap(f.cmap.as_bytes())?;
                let mut by_name = BTreeMap::new();
                for (code, name) in f.codes {
                    if let Some(text) = map.get(&code)
                        && by_name
                            .insert(name, text.clone())
                            .is_some_and(|old| old != *text)
                    {
                        return None;
                    }
                }
                Some(Glyphs {
                    name: base(&f.name).into(),
                    digest: Sha256::digest(f.cmap.as_bytes()).into(),
                    by_name,
                })
            })
            .collect();
        Ok(Self { fonts, pages })
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.fonts.iter().all(Option::is_none)
    }
    pub(crate) fn repair(
        &self,
        pdf: &mut Objects<'_>,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        let mut uses = BTreeMap::<u32, BTreeSet<usize>>::new();
        for (n, id) in pdf.pages(cancelled)?.into_iter().enumerate() {
            let page = pdf.read(id)?;
            let Ok(res) = page.get(b"Resources") else {
                continue;
            };
            let resources = pdf.resolve(res)?;
            let Ok(fonts) = resources.get(b"Font") else {
                continue;
            };
            let Value::Dict(fonts) = pdf.resolve(fonts)? else {
                continue;
            };
            for f in fonts.values() {
                if let Ok(id) = f.reference() {
                    uses.entry(id).or_default().insert(n);
                }
            }
        }
        for (id, used_pages) in uses {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("PDF 导出已取消"),
                ));
            }
            let mut font = pdf.read(id)?;
            if !matches!(font.get(b"Subtype"),Ok(Value::Atom(t)) if t==b"/Type1") {
                continue;
            }
            let Some((name, names, first, last)) = output_encoding(pdf, &font)? else {
                continue;
            };
            let Ok(map_id) = font.get(b"ToUnicode").and_then(Value::reference) else {
                continue;
            };
            let Some(raw) = pdf.small_stream(map_id)? else {
                continue;
            };
            let digest: [u8; 32] = Sha256::digest(&raw).into();
            let Some(original) = read_cmap(&raw) else {
                continue;
            };
            let mut proposals = BTreeSet::new();
            for n in used_pages {
                let candidates = self
                    .pages
                    .get(&n)
                    .into_iter()
                    .flatten()
                    .filter_map(|i| self.fonts.get(*i)?.as_ref());
                let local: BTreeSet<_> = candidates
                    .filter(|g| g.name == base(&name) && g.digest == digest)
                    .filter_map(|g| {
                        (first..=last)
                            .map(|code| Some((code, g.by_name.get(names.get(&code)?)?.clone())))
                            .collect::<Option<UnicodeMap>>()
                    })
                    .collect();
                if local.len() != 1 {
                    proposals.clear();
                    break;
                }
                proposals.extend(local);
                if proposals.len() > 1 {
                    break;
                }
            }
            if proposals.len() != 1 {
                continue;
            }
            let mapped = proposals.pop_first().unwrap();
            if mapped.iter().all(|(k, v)| original.get(k) == Some(v)) {
                continue;
            }
            let new_id = pdf.allocate()?;
            pdf.write_stream(new_id, Value::dict(), &encode(&mapped))?;
            font.set(b"ToUnicode", Value::Ref(new_id))?;
            pdf.replace(id, font);
        }
        Ok(())
    }
}

fn pdf_name(v: &Value) -> Option<String> {
    let Value::Atom(raw) = v else { return None };
    let raw = raw.strip_prefix(b"/")?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'#' {
            out.push(
                u8::from_str_radix(std::str::from_utf8(raw.get(i + 1..i + 3)?).ok()?, 16).ok()?,
            );
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
type Encoding = (String, BTreeMap<u8, String>, u8, u8);
fn output_encoding(pdf: &mut Objects<'_>, font: &Value) -> io::Result<Option<Encoding>> {
    let Some(name) = font.get(b"BaseFont").ok().and_then(pdf_name) else {
        return Ok(None);
    };
    let code = |key: &[u8]| u8::try_from(font.get(key).ok()?.number().ok()?).ok();
    let (Some(first), Some(last), Ok(enc)) =
        (code(b"FirstChar"), code(b"LastChar"), font.get(b"Encoding"))
    else {
        return Ok(None);
    };
    if first > last {
        return Ok(None);
    }
    let enc = pdf.resolve(enc)?;
    let Ok(v) = enc.get(b"Differences") else {
        return Ok(None);
    };
    let Value::Array(diffs) = pdf.resolve(v)? else {
        return Ok(None);
    };
    let mut names = BTreeMap::new();
    let mut cursor = None;
    for op in diffs {
        if let Ok(n) = op.number() {
            cursor = u8::try_from(n).ok();
            continue;
        }
        let (Some(n), Some(s)) = (cursor, pdf_name(&op)) else {
            return Ok(None);
        };
        if names.insert(n, s).is_some() {
            return Ok(None);
        }
        cursor = n.checked_add(1);
    }
    Ok(Some((name, names, first, last)))
}
fn hex(v: &Value) -> Option<Vec<u8>> {
    let Value::Atom(b) = v else { return None };
    let bytes = b.strip_prefix(b"<")?.strip_suffix(b">")?;
    let digits = bytes
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect::<Vec<_>>();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}
fn byte(v: &Value) -> Option<u8> {
    let [b]: [u8; 1] = hex(v)?.try_into().ok()?;
    Some(b)
}
fn unicode(v: &Value) -> Option<Vec<u8>> {
    let b = hex(v)?;
    if b.is_empty() || !b.len().is_multiple_of(2) {
        return None;
    }
    char::decode_utf16(b.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])))
        .all(|c| c.is_ok())
        .then_some(b)
}
fn read_cmap(raw: &[u8]) -> Option<UnicodeMap> {
    let mut iter = tokens(raw);
    let mut map = BTreeMap::new();
    while let Some(token) = iter.next() {
        let Value::Atom(t) = token.ok()? else {
            continue;
        };
        let range = match t.as_slice() {
            b"beginbfchar" => false,
            b"beginbfrange" => true,
            b"usecmap" => return None,
            _ => continue,
        };
        loop {
            let item = iter.next()?.ok()?;
            if matches!(&item,Value::Atom(b) if b==if range{b"endbfrange".as_slice()}else{b"endbfchar".as_slice()})
            {
                break;
            }
            let first = byte(&item)?;
            let last = if range {
                byte(&iter.next()?.ok()?)?
            } else {
                first
            };
            let val = iter.next()?.ok()?;
            if last < first {
                return None;
            }
            let values = match val {
                Value::Array(items) if range && items.len() == usize::from(last - first) + 1 => {
                    items.iter().map(unicode).collect::<Option<Vec<_>>>()?
                }
                _ => {
                    let mut text = unicode(&val)?;
                    let mut values = Vec::new();
                    for n in first..=last {
                        values.push(text.clone());
                        if n < last {
                            let last_byte = text.last_mut()?;
                            *last_byte = last_byte.checked_add(1)?;
                        }
                    }
                    values
                }
            };
            for (code, text) in (first..=last).zip(values) {
                if map.insert(code, text).is_some() {
                    return None;
                }
            }
        }
    }
    (!map.is_empty()).then_some(map)
}

fn encode(map: &UnicodeMap) -> Vec<u8> {
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Titora-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
    );
    let entries = map.iter().collect::<Vec<_>>();
    for group in entries.chunks(100) {
        writeln!(out, "{} beginbfchar", group.len()).unwrap();
        for (code, bytes) in group {
            write!(out, "<{code:02X}> <").unwrap();
            for b in *bytes {
                write!(out, "{b:02X}").unwrap();
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out.into_bytes()
}

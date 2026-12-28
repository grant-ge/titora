//! Read and update only the metadata dictionaries of a fresh, unencrypted desktop
//! export. Images and fonts stay at their original offsets.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
};

#[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
mod cairo;

fn check(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("PDF 导出已取消"),
        ))
    } else {
        Ok(())
    }
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        crate::i18n::tr("无法读取导出 PDF 的对象目录"),
    )
}
#[derive(Clone, Debug)]
pub(crate) enum Value {
    Atom(Vec<u8>),
    Ref(u32),
    Array(Vec<Value>),
    Dict(BTreeMap<Vec<u8>, Value>),
}
impl Value {
    pub(crate) fn atom(s: impl AsRef<[u8]>) -> Self {
        Self::Atom(s.as_ref().into())
    }
    pub(crate) fn dict() -> Self {
        Self::Dict(BTreeMap::new())
    }
    pub(crate) fn get(&self, k: &[u8]) -> io::Result<&Self> {
        match self {
            Self::Dict(d) => d.get(k).ok_or_else(invalid),
            _ => Err(invalid()),
        }
    }
    pub(crate) fn set(&mut self, k: &[u8], v: Value) -> io::Result<()> {
        let Self::Dict(d) = self else {
            return Err(invalid());
        };
        d.insert(k.into(), v);
        Ok(())
    }
    pub(crate) fn remove(&mut self, k: &[u8]) -> io::Result<()> {
        let Self::Dict(d) = self else {
            return Err(invalid());
        };
        d.remove(k);
        Ok(())
    }
    pub(crate) fn reference(&self) -> io::Result<u32> {
        match self {
            Self::Ref(n) => Ok(*n),
            _ => Err(invalid()),
        }
    }
    pub(crate) fn number(&self) -> io::Result<u32> {
        match self {
            Self::Atom(v) => integer(v),
            _ => Err(invalid()),
        }
    }
    fn write(&self, w: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Atom(v) => w.write_all(v),
            Self::Ref(n) => write!(w, "{n} 0 R"),
            Self::Array(a) => {
                w.write_all(b"[")?;
                for v in a {
                    v.write(w)?;
                    w.write_all(b" ")?;
                }
                w.write_all(b"]")
            }
            Self::Dict(d) => {
                w.write_all(b"<<")?;
                for (k, v) in d {
                    w.write_all(b"/")?;
                    w.write_all(k)?;
                    w.write_all(b" ")?;
                    v.write(w)?;
                    w.write_all(b" ")?;
                }
                w.write_all(b">>")
            }
        }
    }
}
fn integer<T: std::str::FromStr>(bytes: &[u8]) -> io::Result<T> {
    std::str::from_utf8(bytes)
        .map_err(|_| invalid())?
        .parse()
        .map_err(|_| invalid())
}
fn space(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}
fn delim(c: u8) -> bool {
    space(c) || b"()<>[]{}/%".contains(&c)
}
#[derive(Clone, Copy)]
struct Parser<'a>(&'a [u8]);
impl<'a> Parser<'a> {
    fn skip(&mut self) {
        loop {
            while self.0.first().is_some_and(|&c| space(c)) {
                self.0 = &self.0[1..];
            }
            if self.0.first() != Some(&b'%') {
                break;
            }
            self.0 = &self.0[self
                .0
                .iter()
                .position(|c| matches!(c, b'\r' | b'\n'))
                .unwrap_or(self.0.len())..];
        }
    }
    fn take(&mut self, prefix: &[u8]) -> bool {
        self.skip();
        if let Some(rest) = self.0.strip_prefix(prefix) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn word(&mut self) -> io::Result<&'a [u8]> {
        self.skip();
        let end = self
            .0
            .iter()
            .position(|&c| delim(c))
            .unwrap_or(self.0.len());
        if end == 0 {
            return Err(invalid());
        }
        let (v, rest) = self.0.split_at(end);
        self.0 = rest;
        Ok(v)
    }
    fn value(&mut self, depth: usize) -> io::Result<Value> {
        if depth > 128 {
            return Err(invalid());
        }
        if self.take(b"<<") {
            let mut map = BTreeMap::new();
            while !self.take(b">>") {
                if !self.take(b"/") {
                    return Err(invalid());
                }
                let key = self.name();
                map.insert(key.to_vec(), self.value(depth + 1)?);
            }
            return Ok(Value::Dict(map));
        }
        if self.take(b"[") {
            let mut values = vec![];
            while !self.take(b"]") {
                values.push(self.value(depth + 1)?);
            }
            return Ok(Value::Array(values));
        }
        let src = self.0;
        let end = match src.first() {
            Some(b'(') => {
                let (mut i, mut nested) = (1, 1usize);
                while nested > 0 {
                    match src.get(i).ok_or_else(invalid)? {
                        b'\\' => i += 1,
                        b'(' => nested += 1,
                        b')' => nested -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                i
            }
            Some(b'<') => src.iter().position(|&c| c == b'>').ok_or_else(invalid)? + 1,
            Some(b'/') => {
                self.0 = &src[1..];
                self.name();
                src.len() - self.0.len()
            }
            _ => {
                let word = self.word()?;
                let mut next = *self;
                if let Ok(id) = integer(word)
                    && next.word().ok() == Some(&b"0"[..])
                    && next.word().ok() == Some(&b"R"[..])
                {
                    *self = next;
                    return Ok(Value::Ref(id));
                }
                return Ok(Value::atom(word));
            }
        };
        self.0 = src.get(end..).ok_or_else(invalid)?;
        Ok(Value::atom(&src[..end]))
    }
    fn name(&mut self) -> &'a [u8] {
        let n = self
            .0
            .iter()
            .position(|&c| delim(c))
            .unwrap_or(self.0.len());
        let (v, r) = self.0.split_at(n);
        self.0 = r;
        v
    }
}
type ObjectRanges = Vec<(u32, Option<(u64, u64)>)>;
#[cfg(target_os = "macos")]
pub(crate) fn tokens(data: &[u8]) -> impl Iterator<Item = io::Result<Value>> {
    let mut parser = Parser(data);
    std::iter::from_fn(move || {
        parser.skip();
        if parser.0.is_empty() {
            return None;
        }
        let value = parser.value(0);
        if value.is_err() {
            parser.0 = &[];
        }
        Some(value)
    })
}
pub(crate) struct Objects<'a> {
    #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
    packed: Option<cairo::Packed>,
    file: &'a mut File,
    ranges: BTreeMap<u32, (u64, u64)>,
    trailer: Value,
    xref: u64,
    free_head: u32,
    next: u32,
    changes: BTreeMap<u32, Value>,
    stream_offsets: BTreeMap<u32, u64>,
}
impl<'a> Objects<'a> {
    pub(crate) fn open(file: &'a mut File) -> io::Result<Self> {
        let xref = Self::last_xref(file)?;
        let mut ranges = BTreeMap::new();
        let mut known = std::collections::HashSet::new();
        let mut sections = std::collections::HashSet::new();
        let mut latest = None;
        let mut free_head = None;
        let mut offset = xref;
        loop {
            if !sections.insert(offset) {
                return Err(invalid());
            }
            let (trailer, entries, head) = Self::section(file, offset)?;
            free_head = free_head.or(head);
            if trailer.get(b"Encrypt").is_ok() || trailer.get(b"XRefStm").is_ok() {
                return Err(invalid());
            }
            let previous = trailer
                .get(b"Prev")
                .ok()
                .map(|v| match v {
                    Value::Atom(n) => integer::<u64>(n),
                    _ => Err(invalid()),
                })
                .transpose()?;
            if latest.is_none() {
                latest = Some(trailer);
            }
            for (id, range) in entries {
                if known.insert(id)
                    && let Some(r) = range
                {
                    ranges.insert(id, r);
                }
            }
            match previous {
                Some(prev) if prev < offset => offset = prev,
                Some(_) => return Err(invalid()),
                None => break,
            }
        }
        let trailer = latest.ok_or_else(invalid)?;
        let next = trailer.get(b"Size")?.number()?;
        Ok(Self {
            #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
            packed: None,
            file,
            ranges,
            free_head: free_head.unwrap_or(0),
            trailer,
            xref,
            next,
            changes: BTreeMap::new(),
            stream_offsets: BTreeMap::new(),
        })
    }
    fn last_xref(file: &mut File) -> io::Result<u64> {
        let size = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(size.saturating_sub(128)))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        let marker = b"startxref";
        let start = tail
            .windows(marker.len())
            .rposition(|w| w == marker)
            .ok_or_else(invalid)?;
        let xref = integer(Parser(&tail[start + marker.len()..]).word()?)?;
        if xref >= size {
            return Err(invalid());
        }
        Ok(xref)
    }
    /// Quartz sometimes reserves object numbers and leaves them marked in use at byte zero.
    /// Relink those slots in the fresh export without moving any existing PDF object.
    #[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
    pub(crate) fn repair_quartz_free_list(
        file: &mut File,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        let xref = Self::last_xref(file)?;
        file.seek(SeekFrom::Start(xref))?;
        let mut reader = BufReader::new(&mut *file);
        let mut header = String::new();
        reader.read_line(&mut header)?;
        if header.trim() != "xref" {
            return Ok(());
        }
        let mut position = xref + header.len() as u64;
        let mut zero = None;
        let mut vacant = Vec::new();
        loop {
            header.clear();
            if reader.read_line(&mut header)? == 0 {
                return Err(invalid());
            }
            position += header.len() as u64;
            if header.trim_start().starts_with("trailer") {
                break;
            }
            let mut parts = header.split_whitespace();
            let first: u32 = integer(parts.next().ok_or_else(invalid)?.as_bytes())?;
            let count: u32 = integer(parts.next().ok_or_else(invalid)?.as_bytes())?;
            for id in first..first.checked_add(count).ok_or_else(invalid)? {
                if id % 2048 == 0 {
                    check()?;
                }
                let mut row = [0u8; 20];
                reader.read_exact(&mut row)?;
                if id == 0 && &row[10..18] == b" 65535 f" {
                    zero = Some((position, integer::<u32>(&row[..10])?));
                } else if id != 0 && &row[..18] == b"0000000000 00000 n" {
                    vacant.push((id, position));
                }
                position += 20;
            }
        }
        if vacant.is_empty() {
            return Ok(());
        }
        let (zero, mut head) = zero.ok_or_else(invalid)?;
        for (id, offset) in vacant.into_iter().rev() {
            check()?;
            file.seek(SeekFrom::Start(offset))?;
            write!(file, "{head:010} 00000 f")?;
            head = id;
        }
        file.seek(SeekFrom::Start(zero))?;
        write!(file, "{head:010}")?;
        Ok(())
    }
    fn section(file: &mut File, xref: u64) -> io::Result<(Value, ObjectRanges, Option<u32>)> {
        file.seek(SeekFrom::Start(xref))?;
        let mut reader = BufReader::new(file);
        fn line(reader: &mut impl BufRead) -> io::Result<String> {
            let mut bytes = Vec::new();
            reader.take(256).read_until(b'\n', &mut bytes)?;
            if bytes.is_empty() || bytes.len() == 256 {
                return Err(invalid());
            }
            String::from_utf8(bytes).map_err(|_| invalid())
        }
        if line(&mut reader)?.trim() != "xref" {
            return Err(invalid());
        }
        let mut free_head = None;
        let mut starts = Vec::new();
        let mut ranges = Vec::new();
        loop {
            let header = line(&mut reader)?;
            if header.trim() == "trailer" {
                break;
            }
            let mut parts = header.split_whitespace();
            let first: u32 = integer(parts.next().ok_or_else(invalid)?.as_bytes())?;
            let count: u32 = integer(parts.next().ok_or_else(invalid)?.as_bytes())?;
            for id in first..first.checked_add(count).ok_or_else(invalid)? {
                let row = line(&mut reader)?;
                let mut entry = row.split_whitespace();
                let offset: u64 = integer(entry.next().ok_or_else(invalid)?.as_bytes())?;
                match (entry.next(), entry.next()) {
                    (Some("00000"), Some("n")) if offset > 0 && offset < xref => {
                        starts.push((offset, id))
                    }
                    (Some("00000"), Some("n")) if offset == 0 => ranges.push((id, None)),
                    (generation, Some("f")) => {
                        if id == 0 && generation == Some("65535") {
                            free_head = Some(u32::try_from(offset).map_err(|_| invalid())?);
                        }
                        ranges.push((id, None));
                    }
                    _ => return Err(invalid()),
                }
            }
        }
        let mut tail = Vec::new();
        loop {
            let mut row = Vec::new();
            if (&mut reader)
                .take(1_048_577 - tail.len() as u64)
                .read_until(b'\n', &mut row)?
                == 0
            {
                return Err(invalid());
            }
            if row.starts_with(b"startxref") {
                break;
            }
            tail.extend(row);
            if tail.len() > 1_048_576 {
                return Err(invalid());
            }
        }
        let trailer = Parser(&tail).value(0)?;
        starts.sort_unstable();
        starts.push((xref, 0));
        for pair in starts.windows(2) {
            let (start, id) = pair[0];
            ranges.push((id, Some((start, pair[1].0 - start))));
        }
        Ok((trailer, ranges, free_head))
    }
    pub(crate) fn root(&self) -> io::Result<u32> {
        self.trailer.get(b"Root")?.reference()
    }
    fn object_bytes(&mut self, id: u32) -> io::Result<Vec<u8>> {
        let &(start, len) = self.ranges.get(&id).ok_or_else(invalid)?;
        self.file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![];
        self.file.take(len).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    fn body(id: u32, bytes: &[u8]) -> io::Result<Parser<'_>> {
        let mut parser = Parser(bytes);
        if integer::<u32>(parser.word()?)? != id
            || parser.word()? != b"0"
            || parser.word()? != b"obj"
        {
            return Err(invalid());
        }
        Ok(parser)
    }
    pub(crate) fn read(&mut self, id: u32) -> io::Result<Value> {
        if let Some(v) = self.changes.get(&id) {
            return Ok(v.clone());
        }
        #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
        if let Some(&(container, index)) = self.packed.as_ref().and_then(|p| p.members.get(&id)) {
            return self.packed_value(container, index, id);
        }
        let bytes = self.object_bytes(id)?;
        let mut parser = Self::body(id, &bytes)?;
        let result = parser.value(0)?;
        if parser.word()? != b"endobj" {
            return Err(invalid());
        }
        Ok(result)
    }

    fn decoded_stream(&mut self, id: u32, limit: usize) -> io::Result<Option<(Value, Vec<u8>)>> {
        use flate2::read::ZlibDecoder;
        if self
            .ranges
            .get(&id)
            .is_none_or(|(_, len)| *len > limit as u64)
        {
            return Ok(None);
        }
        let bytes = self.object_bytes(id)?;
        let mut parser = Self::body(id, &bytes)?;
        let dict = parser.value(0)?;
        if parser.word()? != b"stream" {
            return Err(invalid());
        }
        let after = parser
            .0
            .strip_prefix(b"\r\n")
            .or_else(|| parser.0.strip_prefix(b"\n"))
            .ok_or_else(invalid)?;
        let len = self.resolve(dict.get(b"Length")?)?.number()? as usize;
        let raw = after.get(..len).ok_or_else(invalid)?;
        let data = match dict.get(b"Filter") {
            Ok(Value::Atom(f)) if f == b"/FlateDecode" => {
                let mut data = Vec::new();
                ZlibDecoder::new(raw)
                    .take((limit as u64).saturating_add(1))
                    .read_to_end(&mut data)?;
                if data.len() > limit {
                    return Ok(None);
                }
                data
            }
            Err(_) => raw.to_vec(),
            _ => return Ok(None),
        };
        Ok(Some((dict, data)))
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn small_stream(&mut self, id: u32) -> io::Result<Option<Vec<u8>>> {
        Ok(self
            .decoded_stream(id, 1024 * 1024)?
            .map(|(_, bytes)| bytes))
    }
    #[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
    pub(crate) fn update_stream(
        &mut self,
        id: u32,
        edit: impl FnOnce(&[u8]) -> io::Result<Option<Vec<u8>>>,
    ) -> io::Result<bool> {
        let Some((dict, data)) = self.decoded_stream(id, usize::MAX)? else {
            return Ok(false);
        };
        let Some(edited) = edit(&data)? else {
            return Ok(false);
        };
        self.write_stream(id, dict, &edited)?;
        Ok(true)
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn replace_font_stream(&mut self, id: u32, bytes: &[u8]) -> io::Result<()> {
        let mut dict = Value::dict();
        dict.set(b"Length1", Value::atom(bytes.len().to_string()))?;
        self.write_stream(id, dict, bytes)
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn write_stream(
        &mut self,
        id: u32,
        mut dict: Value,
        edited: &[u8],
    ) -> io::Result<()> {
        use flate2::{Compression, write::ZlibEncoder};
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(edited)?;
        let encoded = encoder.finish()?;
        dict.set(b"Length", Value::atom(encoded.len().to_string()))?;
        dict.set(b"Filter", Value::atom("/FlateDecode"))?;
        let offset = self.file.seek(SeekFrom::End(0))?;
        writeln!(self.file, "{id} 0 obj")?;
        dict.write(self.file)?;
        self.file.write_all(b"\nstream\n")?;
        self.file.write_all(&encoded)?;
        self.file.write_all(b"\nendstream\nendobj\n")?;
        self.stream_offsets.insert(id, offset);
        Ok(())
    }
    pub(crate) fn resolve(&mut self, v: &Value) -> io::Result<Value> {
        if let Value::Ref(n) = v {
            self.read(*n)
        } else {
            Ok(v.clone())
        }
    }
    pub(crate) fn replace(&mut self, id: u32, v: Value) {
        self.changes.insert(id, v);
    }
    pub(crate) fn allocate(&mut self) -> io::Result<u32> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or_else(invalid)?;
        Ok(id)
    }
    pub(crate) fn pages(&mut self, cancelled: &impl Fn() -> bool) -> io::Result<Vec<u32>> {
        let root = self.read(self.root()?)?;
        let mut pending = vec![root.get(b"Pages")?.reference()?];
        let mut pages = vec![];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            check(cancelled)?;
            if !seen.insert(id) {
                return Err(invalid());
            }
            let node = self.read(id)?;
            match node.get(b"Type")? {
                Value::Atom(t) if t == b"/Pages" => {
                    let Value::Array(kids) = self.resolve(node.get(b"Kids")?)? else {
                        return Err(invalid());
                    };
                    for kid in kids.iter().rev() {
                        pending.push(kid.reference()?);
                    }
                }
                Value::Atom(t) if t == b"/Page" => pages.push(id),
                _ => return Err(invalid()),
            }
        }
        Ok(pages)
    }
    pub(crate) fn finish(mut self, cancelled: &impl Fn() -> bool) -> io::Result<()> {
        if self.changes.is_empty() && self.stream_offsets.is_empty() {
            return Ok(());
        }
        self.file.seek(SeekFrom::End(0))?;
        let mut entries = self.stream_offsets;
        for (id, value) in self.changes {
            check(cancelled)?;
            entries.insert(id, self.file.stream_position()?);
            writeln!(self.file, "{id} 0 obj")?;
            value.write(self.file)?;
            self.file.write_all(b"\nendobj\n")?;
        }
        let offset = self.file.stream_position()?;
        #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
        if self.packed.is_some() {
            return cairo::finish(
                self.file,
                self.trailer,
                self.next,
                self.xref,
                entries,
                cancelled,
            );
        }
        writeln!(self.file, "xref\n0 1\n{:010} 65535 f ", self.free_head)?;
        let entries = entries.into_iter().collect::<Vec<_>>();
        for run in entries.chunk_by(|a, b| a.0.checked_add(1) == Some(b.0)) {
            writeln!(self.file, "{} {}", run[0].0, run.len())?;
            for &(_, pos) in run {
                if pos > 9_999_999_999 {
                    return Err(invalid());
                }
                writeln!(self.file, "{pos:010} 00000 n ")?;
            }
        }
        self.trailer
            .set(b"Size", Value::atom(self.next.to_string()))?;
        self.trailer
            .set(b"Prev", Value::atom(self.xref.to_string()))?;
        writeln!(self.file, "trailer")?;
        self.trailer.write(self.file)?;
        write!(self.file, "\nstartxref\n{offset}\n%%EOF\n")
    }
}

/// Preserve all native drawing instructions. Add marks around ordinary text
/// objects and renumber existing grapheme marks in the same page-local order.
#[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
pub(crate) fn mark_text(
    data: &[u8],
    ids: &BTreeMap<u32, u32>,
    order: &mut Vec<Option<u32>>,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Option<Vec<u8>>> {
    let mut p = Parser(data);
    let mut result = Vec::with_capacity(data.len());
    let mut seen = std::collections::HashSet::new();
    let mut copied = 0;
    let mut depth = 0usize;
    let mut plain = false;
    loop {
        check()?;
        p.skip();
        if p.0.is_empty() {
            break;
        }
        let start = data.len() - p.0.len();
        let mut value = p.value(0)?;
        let end = data.len() - p.0.len();
        if let Value::Atom(token) = &value {
            match token.as_slice() {
                // Never interpret arbitrary inline image bytes as PDF operators.
                b"BI" => return Ok(None),
                b"BMC" | b"BDC" => depth += 1,
                b"EMC" => depth = depth.checked_sub(1).ok_or_else(invalid)?,
                b"BT" if depth == 0 => {
                    result.extend_from_slice(&data[copied..start]);
                    write!(result, "/Span << /MCID {} >> BDC ", order.len())?;
                    order.push(None);
                    copied = start;
                    plain = true;
                }
                b"ET" if plain => {
                    result.extend_from_slice(&data[copied..end]);
                    result.extend_from_slice(b" EMC");
                    copied = end;
                    plain = false;
                }
                _ => {}
            }
        } else if let Ok(old) = value.get(b"MCID").and_then(Value::number) {
            let mut next = Parser(p.0);
            if next.word()? != b"BDC" {
                continue;
            }
            let Some(element) = ids.get(&old) else {
                return Ok(None);
            };
            if !seen.insert(old) {
                return Ok(None);
            }
            result.extend_from_slice(&data[copied..start]);
            value.set(b"MCID", Value::atom(order.len().to_string()))?;
            order.push(Some(*element));
            value.write(&mut result)?;
            copied = end;
        }
    }
    if seen.len() != ids.len() || depth != 0 || plain {
        return Ok(None);
    }
    result.extend_from_slice(&data[copied..]);
    Ok(Some(result))
}

#[cfg(all(test, target_os = "macos", not(feature = "cairo-print-validation")))]
mod tests {
    use super::*;

    #[test]
    fn local_tag_numbers_leave_pdf_strings_comments_and_inline_images_alone() -> io::Result<()> {
        let prefix = b"% /MCID 37\nBT [(/P << /MCID 37 >> BDC) <2f4d434944>] TJ ET\n";
        let data = [
            prefix.as_slice(),
            b"/P << /MCID 37 >> BDC BT (flag) Tj ET EMC",
        ]
        .concat();
        let ids = BTreeMap::from([(37, 71)]);
        let mut order = Vec::new();
        let output = mark_text(&data, &ids, &mut order, &|| Ok(()))?.unwrap();
        assert_eq!(order, [None, Some(71)]);
        assert_eq!(output, b"% /MCID 37\n/Span << /MCID 0 >> BDC BT [(/P << /MCID 37 >> BDC) <2f4d434944>] TJ ET EMC\n/P <</MCID 1 >> BDC BT (flag) Tj ET EMC");
        let with_image = [data.as_slice(), b" BI /W 1 /H 1 ID binary EI"].concat();
        assert!(mark_text(&with_image, &ids, &mut Vec::new(), &|| Ok(()))?.is_none());
        Ok(())
    }

    #[test]
    fn quartz_vacancies_extend_the_existing_free_list_and_survive_a_metadata_update() {
        let mut file = tempfile::tempfile().unwrap();
        let body = "%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n";
        let rows =
            "0000000003 65535 f \n0000000009 00000 n \n0000000000 00000 n \n0000000000 00001 f \n";
        let more = "0000000000 00000 n\r\n";
        let trailer = format!(
            "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            body.len()
        );
        let original = format!("{body}xref\n0 4\n{rows}5 1\n{more}{trailer}");
        let expected = original
            .replace("0000000003 65535 f", "0000000002 65535 f")
            .replacen("0000000000 00000 n", "0000000005 00000 f", 1)
            .replace("0000000000 00000 n", "0000000003 00000 f");
        file.write_all(original.as_bytes()).unwrap();
        for _ in 0..2 {
            Objects::repair_quartz_free_list(&mut file, &|| Ok(())).unwrap();
            file.rewind().unwrap();
            let mut actual = String::new();
            file.read_to_string(&mut actual).unwrap();
            assert_eq!(actual, expected);
        }

        let mut objects = Objects::open(&mut file).unwrap();
        let root = objects.root().unwrap();
        let mut catalog = objects.read(root).unwrap();
        catalog.set(b"Lang", Value::atom("(en)")).unwrap();
        objects.replace(root, catalog);
        objects.finish(&|| false).unwrap();

        let xref = Objects::last_xref(&mut file).unwrap();
        file.seek(SeekFrom::Start(xref)).unwrap();
        let mut update = String::new();
        file.read_to_string(&mut update).unwrap();
        assert!(update.starts_with("xref\n0 1\n0000000002 65535 f \n1 1\n"));
        assert!(update.contains(&format!("/Prev {}", body.len())));
        let mut reopened = Objects::open(&mut file).unwrap();
        assert!(reopened.read(root).unwrap().get(b"Lang").is_ok());
    }
}

//! Cairo 1.18 stores structure dictionaries in compressed object streams.
//! Only inspect the fresh printer output and inflate metadata on demand.
use super::*;
use flate2::read::ZlibDecoder;

pub(super) struct Packed {
    pub(super) members: BTreeMap<u32, (u32, usize)>,
    cache: Option<ObjectStream>,
}
struct ObjectStream {
    id: u32,
    data: Vec<u8>,
    members: Vec<(u32, usize)>,
}

impl Objects<'_> {
    pub(crate) fn open_cairo(file: &mut File) -> io::Result<Objects<'_>> {
        let xref = Self::last_xref(file)?;
        file.seek(SeekFrom::Start(xref))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.starts_with(b"xref") {
            return Objects::open(file);
        }
        let mut p = Parser(&bytes);
        let self_id: u32 = integer(p.word()?)?;
        let mut p = Self::body(self_id, &bytes)?;
        let trailer = p.value(0)?;
        if !matches!(trailer.get(b"Type")?, Value::Atom(v) if v == b"/XRef")
            || trailer.get(b"Prev").is_ok()
            || trailer.get(b"Index").is_ok()
            || trailer.get(b"DecodeParms").is_ok()
            || p.word()? != b"stream"
        {
            return Err(invalid());
        }
        let size = trailer.get(b"Size")?.number()?;
        let Value::Array(w) = trailer.get(b"W")? else {
            return Err(invalid());
        };
        let [a, b, c] = w.as_slice() else {
            return Err(invalid());
        };
        let widths = [
            a.number()? as usize,
            b.number()? as usize,
            c.number()? as usize,
        ];
        if widths.iter().any(|w| !(1..=8).contains(w)) {
            return Err(invalid());
        }
        let stride: usize = widths.iter().sum();
        let limit = (size as usize).checked_mul(stride).ok_or_else(invalid)?;
        let len = trailer.get(b"Length")?.number()? as usize;
        let stream =
            p.0.strip_prefix(b"\r\n")
                .or_else(|| p.0.strip_prefix(b"\n"))
                .and_then(|s| s.get(..len))
                .ok_or_else(invalid)?;
        let mut rows = Vec::new();
        match trailer.get(b"Filter") {
            Ok(Value::Atom(f)) if f == b"/FlateDecode" => {
                ZlibDecoder::new(stream)
                    .take(limit as u64 + 1)
                    .read_to_end(&mut rows)?;
            }
            Err(_) => rows.extend_from_slice(stream),
            _ => return Err(invalid()),
        }
        if rows.len() != limit {
            return Err(invalid());
        }
        let mut starts = Vec::new();
        let mut members = BTreeMap::new();
        let be = |s: &[u8]| s.iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
        for (id, row) in (0..size).zip(rows.chunks_exact(stride)) {
            let (kind, rest) = row.split_at(widths[0]);
            let (pos, attr) = rest.split_at(widths[1]);
            match (be(kind), be(pos), be(attr)) {
                (0, _, _) => {}
                (1, pos, 0) if pos < xref => starts.push((pos, id)),
                (1, pos, 0) if pos == xref && id == self_id => {}
                (2, container, index) => {
                    members.insert(
                        id,
                        (
                            u32::try_from(container).map_err(|_| invalid())?,
                            usize::try_from(index).map_err(|_| invalid())?,
                        ),
                    );
                }
                _ => return Err(invalid()),
            }
        }
        starts.sort_unstable();
        starts.push((xref, self_id));
        let ranges = starts
            .windows(2)
            .map(|r| (r[0].1, (r[0].0, r[1].0 - r[0].0)))
            .collect();
        Ok(Objects {
            free_head: 0,
            file,
            ranges,
            trailer,
            xref,
            next: size,
            changes: BTreeMap::new(),
            stream_offsets: BTreeMap::new(),
            packed: Some(Packed {
                members,
                cache: None,
            }),
        })
    }

    pub(super) fn packed_value(
        &mut self,
        container: u32,
        index: usize,
        id: u32,
    ) -> io::Result<Value> {
        let packed = self.packed.as_ref().ok_or_else(invalid)?;
        if packed.cache.as_ref().is_none_or(|c| c.id != container) {
            let (dict, data) = self
                .decoded_stream(container, 256 * 1024 * 1024)?
                .ok_or_else(invalid)?;
            if !matches!(dict.get(b"Type")?, Value::Atom(v) if v == b"/ObjStm") {
                return Err(invalid());
            }
            let first = dict.get(b"First")?.number()? as usize;
            let mut header = Parser(data.get(..first).ok_or_else(invalid)?);
            let mut members = Vec::new();
            for _ in 0..dict.get(b"N")?.number()? {
                let member = integer(header.word()?)?;
                let offset = first
                    .checked_add(integer(header.word()?)?)
                    .ok_or_else(invalid)?;
                if offset >= data.len() || members.last().is_some_and(|&(_, start)| start >= offset)
                {
                    return Err(invalid());
                }
                members.push((member, offset));
            }
            self.packed.as_mut().ok_or_else(invalid)?.cache = Some(ObjectStream {
                id: container,
                data,
                members,
            });
        }
        let cache = self
            .packed
            .as_ref()
            .and_then(|p| p.cache.as_ref())
            .ok_or_else(invalid)?;
        let &(member, start) = cache.members.get(index).ok_or_else(invalid)?;
        if member != id {
            return Err(invalid());
        }
        let end = cache
            .members
            .get(index + 1)
            .map_or(cache.data.len(), |(_, at)| *at);
        Parser(&cache.data[start..end]).value(0)
    }
}

pub(super) fn finish(
    file: &mut File,
    mut trailer: Value,
    id: u32,
    previous: u64,
    mut entries: BTreeMap<u32, u64>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<()> {
    let offset = file.stream_position()?;
    entries.insert(id, offset);
    entries.insert(0, 0);
    let mut data = Vec::new();
    let mut index = Vec::new();
    let rows: Vec<_> = entries.into_iter().collect();
    for run in rows.chunk_by(|a, b| a.0.checked_add(1) == Some(b.0)) {
        index.push(Value::atom(run[0].0.to_string()));
        index.push(Value::atom(run.len().to_string()));
        for &(number, position) in run {
            check(cancelled)?;
            data.push(u8::from(number != 0));
            data.extend_from_slice(&position.to_be_bytes());
            data.extend_from_slice(&(if number == 0 { u16::MAX } else { 0 }).to_be_bytes());
        }
    }
    trailer.remove(b"Filter")?;
    trailer.set(b"Length", Value::atom(data.len().to_string()))?;
    trailer.set(
        b"Size",
        Value::atom(id.checked_add(1).ok_or_else(invalid)?.to_string()),
    )?;
    trailer.set(b"Prev", Value::atom(previous.to_string()))?;
    trailer.set(b"Index", Value::Array(index))?;
    trailer.set(
        b"W",
        Value::Array([1, 8, 2].map(|n| Value::atom(n.to_string())).to_vec()),
    )?;
    writeln!(file, "{id} 0 obj")?;
    trailer.write(file)?;
    file.write_all(b"\nstream\n")?;
    file.write_all(&data)?;
    write!(file, "\nendstream\nendobj\nstartxref\n{offset}\n%%EOF\n")
}

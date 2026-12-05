//! Match the logical UTF-8 of each compound color glyph with the marked
//! content painted by Cairo. The page parent tree lists marks in paint order.
use crate::pdf_objects::{Objects, Value};
use std::{collections::BTreeMap, ffi::c_void, fmt::Write, fs::File, io};

#[derive(Default)]
pub(crate) struct Labels {
    pub(crate) page: usize,
    pages: BTreeMap<usize, Vec<Vec<u8>>>,
}

pub(crate) extern "C" fn record(context: *mut c_void, text: *const u8, length: usize) {
    // The Pango run borrows validated Rust text, and callbacks end before the
    // page renderer returns. Copy the cluster before Pango releases the run.
    unsafe {
        let labels = &mut *context.cast::<Labels>();
        let cluster = std::slice::from_raw_parts(text, length);
        labels
            .pages
            .entry(labels.page)
            .or_default()
            .push(cluster.to_vec());
    }
}

fn inconsistent() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        crate::i18n::tr("PDF 字形与页内结构不一致"),
    )
}

impl Labels {
    pub(crate) fn apply(
        self,
        file: &mut File,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        if self.pages.is_empty() {
            return Ok(());
        }
        let mut pdf = Objects::open_cairo(file)?;
        let cancelled = || check().is_err();
        let pages = pdf.pages(&cancelled)?;
        let root = pdf.root()?;
        let mut catalog = pdf.read(root)?;
        let tree = pdf.resolve(catalog.get(b"StructTreeRoot")?)?;
        let parents = pdf.resolve(tree.get(b"ParentTree")?)?;
        // Cairo writes a single PDF number tree leaf, with entries for both
        // marked pages and link annotations. Only follow requested page keys.
        let Value::Array(nums) = pdf.resolve(parents.get(b"Nums")?)? else {
            return Err(inconsistent());
        };
        if nums.len() % 2 != 0 {
            return Err(inconsistent());
        }
        let keys = nums
            .chunks_exact(2)
            .map(|p| Ok((p[0].number()?, &p[1])))
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        for (ordinal, labels) in self.pages {
            check()?;
            let page_id = *pages.get(ordinal - 1).ok_or_else(inconsistent)?;
            let page = pdf.read(page_id)?;
            let key = page.get(b"StructParents")?.number()?;
            let Value::Array(marks) = pdf.resolve(keys.get(&key).ok_or_else(inconsistent)?)? else {
                return Err(inconsistent());
            };
            let mut labels = labels.into_iter();
            for (mcid, mark) in marks.iter().enumerate() {
                check()?;
                let id = mark.reference()?;
                let mut el = pdf.read(id)?;
                if !matches!(el.get(b"S")?, Value::Atom(s) if s == b"/Span") {
                    continue;
                }
                if el.get(b"Pg")?.reference()? != page_id
                    || el.get(b"K")?.number()? as usize != mcid
                {
                    return Err(inconsistent());
                }
                let mut text = String::from("<FEFF");
                let cluster = labels.next().ok_or_else(inconsistent)?;
                for unit in std::str::from_utf8(&cluster)
                    .map_err(|_| inconsistent())?
                    .encode_utf16()
                {
                    write!(text, "{unit:04X}").unwrap();
                }
                text.push('>');
                el.set(b"ActualText", Value::atom(text))?;
                pdf.replace(id, el);
            }
            if labels.next().is_some() {
                return Err(inconsistent());
            }
        }
        let mut info = Value::dict();
        info.set(b"Marked", Value::atom("true"))?;
        catalog.set(b"MarkInfo", info)?;
        pdf.replace(root, catalog);
        pdf.finish(&cancelled)
    }
}

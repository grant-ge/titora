//! Quartz reserves a structure tree for tagged glyphs but does not write the
//! page-to-element index. Complete that index and include ordinary text objects
//! in reading order so structure-aware readers also see the rest of the page.
use crate::pdf_objects::{Objects, Value, mark_text};
use std::{collections::BTreeMap, fs::File, io};

fn element(role: &str, parent: u32, page: u32, kids: Value) -> io::Result<Value> {
    let mut e = Value::dict();
    e.set(b"Type", Value::atom("/StructElem"))?;
    e.set(b"S", Value::atom(role))?;
    e.set(b"P", Value::Ref(parent))?;
    e.set(b"Pg", Value::Ref(page))?;
    e.set(b"K", kids)?;
    Ok(e)
}

pub(crate) fn index(
    file: &mut File,
    tagged: bool,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            crate::i18n::tr("无法建立排印文字标记索引"),
        )
    };
    let mut pdf = Objects::open(file)?;
    let cancelled = || check().is_err();
    for (id, font) in crate::quartz_subset::patches(&mut pdf, &cancelled)? {
        check()?;
        pdf.replace_font_stream(id, &font)?;
    }
    if !tagged {
        return pdf.finish(&cancelled);
    }
    let tree_id = pdf.read(pdf.root()?)?.get(b"StructTreeRoot")?.reference()?;
    let mut tree = pdf.read(tree_id)?;
    let document_id = tree.get(b"K")?.reference()?;
    let mut document = pdf.read(document_id)?;
    let children = document.get(b"K")?.clone();
    let children = match children {
        Value::Array(items) => items,
        one => vec![one],
    };
    let mut originals = BTreeMap::<u32, BTreeMap<u32, u32>>::new();
    for child in children {
        check()?;
        let id = child.reference()?;
        let span = pdf.read(id)?;
        let page = span.get(b"Pg")?.reference()?;
        let mcid = span.get(b"K")?.number()?;
        if originals
            .entry(page)
            .or_default()
            .insert(mcid, id)
            .is_some()
        {
            return Err(invalid());
        }
    }
    let mut numbers = Vec::new();
    let mut sections = Vec::new();
    for id in pdf.pages(&cancelled)? {
        check()?;
        let mut page = pdf.read(id)?;
        let spans = originals.remove(&id).unwrap_or_default();
        let mut order = Vec::new();
        let compact = if let Ok(contents) = page.get(b"Contents").and_then(Value::reference) {
            pdf.update_stream(contents, |bytes| {
                mark_text(bytes, &spans, &mut order, check)
            })?
        } else {
            false
        };
        if !compact {
            // An unfamiliar Quartz content encoding may still use the original
            // sparse IDs. In this case leave all original operators untouched.
            order.clear();
            for (mcid, span) in spans {
                order.resize(mcid as usize, None);
                order.push(Some(span));
            }
        }
        if order.is_empty() {
            continue;
        }
        let section = pdf.allocate()?;
        let mut children = Vec::new();
        let mut parents = Vec::new();
        let mut first = 0;
        while first < order.len() {
            check()?;
            if let Some(span_id) = order[first] {
                let mut span = pdf.read(span_id)?;
                span.set(b"P", Value::Ref(section))?;
                span.set(b"K", Value::atom(first.to_string()))?;
                pdf.replace(span_id, span);
                parents.push(Value::Ref(span_id));
                children.push(Value::Ref(span_id));
                first += 1;
            } else {
                let end = first
                    + order[first..]
                        .iter()
                        .take_while(|slot| slot.is_none())
                        .count();
                if compact {
                    let para = pdf.allocate()?;
                    let ids = (first..end).map(|n| Value::atom(n.to_string())).collect();
                    pdf.replace(para, element("/P", section, id, Value::Array(ids))?);
                    children.push(Value::Ref(para));
                    parents.resize(end, Value::Ref(para));
                } else {
                    parents.resize(end, Value::atom("null"));
                }
                first = end;
            }
        }
        pdf.replace(
            section,
            element("/Sect", document_id, id, Value::Array(children))?,
        );
        let key = Value::atom(sections.len().to_string());
        page.set(b"StructParents", key.clone())?;
        pdf.replace(id, page);
        sections.push(Value::Ref(section));
        numbers.push(key);
        numbers.push(Value::Array(parents));
    }
    if !originals.is_empty() {
        return Err(invalid());
    }
    let next = sections.len();
    document.set(b"K", Value::Array(sections))?;
    pdf.replace(document_id, document);
    let parent = pdf.allocate()?;
    let mut parents = Value::dict();
    parents.set(b"Nums", Value::Array(numbers))?;
    pdf.replace(parent, parents);
    tree.set(b"ParentTree", Value::Ref(parent))?;
    tree.set(b"ParentTreeNextKey", Value::atom(next.to_string()))?;
    // Quartz reserves an IDTree reference, but this exporter assigns no IDs.
    tree.remove(b"IDTree")?;
    pdf.replace(tree_id, tree);
    pdf.finish(&cancelled)
}

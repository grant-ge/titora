//! Byte ranges for ordinary table rows and generation of an empty formatted row.
use super::*;
use quick_xml::events::{BytesEnd, BytesStart};
use quick_xml::{Reader, Writer};

#[derive(Clone)]
pub(super) struct TableRow {
    pub xml: Range<usize>,
    pub paragraphs: Range<usize>,
}

pub(super) struct Table {
    pub xml: Range<usize>,
    pub paragraphs: Range<usize>,
    pub row_count: usize,
    pub plain: bool,
}

#[derive(Default)]
pub(super) struct RowIndex {
    pub tables: BTreeMap<usize, Table>,
    pub rows: BTreeMap<(usize, usize), TableRow>,
    current: Option<((usize, usize), TableRow)>,
}

impl RowIndex {
    pub fn start(
        &mut self,
        stack: &[Vec<u8>],
        tag: &[u8],
        offset: usize,
        paragraph: usize,
        cell: Option<WordCell>,
        empty: bool,
    ) {
        if let Some(c) = cell {
            if tag == b"tbl" && !empty && stack.len() == 2 && stack[1] == b"body" {
                self.tables.insert(
                    c.table,
                    Table {
                        xml: offset..offset,
                        paragraphs: paragraph..paragraph,
                        row_count: 0,
                        plain: true,
                    },
                );
            } else if let Some(table) = self.tables.get_mut(&c.table)
                && stack.get(2).is_some_and(|t| t == b"tbl")
                && stack.get(3).is_none_or(|t| t != b"tr")
            {
                if stack.len() == 3 && tag == b"tr" {
                    table.row_count += 1;
                } else {
                    // Only drop a whole table when its surrounding properties contain
                    // no bookmarks, tracked changes, range endpoints or unknown content.
                    table.plain &= matches!(
                        tag,
                        b"tblPr"
                            | b"tblGrid"
                            | b"gridCol"
                            | b"tblW"
                            | b"tblStyle"
                            | b"tblLook"
                            | b"tblLayout"
                            | b"tblInd"
                            | b"jc"
                            | b"tblBorders"
                            | b"tblCellMar"
                            | b"tblCellSpacing"
                            | b"shd"
                            | b"top"
                            | b"bottom"
                            | b"left"
                            | b"right"
                            | b"start"
                            | b"end"
                            | b"insideH"
                            | b"insideV"
                            | b"tblStyleRowBandSize"
                            | b"tblStyleColBandSize"
                            | b"tblCaption"
                            | b"tblDescription"
                    );
                }
            }
        }
        if tag == b"tr" && !empty && stack.len() == 3 && stack[1] == b"body" && stack[2] == b"tbl" {
            if let Some(c) = cell {
                self.current = Some((
                    (c.table, c.row),
                    TableRow {
                        xml: offset..offset,
                        paragraphs: paragraph..paragraph,
                    },
                ));
            }
        } else if self.current.is_some() && !ordinary_row_element(tag) {
            self.current = None;
        }
    }
    pub fn finish(&mut self, end: usize, paragraphs: &[WordParagraph]) {
        if let Some((key, mut row)) = self.current.take() {
            row.xml.end = end;
            row.paragraphs.end = paragraphs.len();
            let cells = &paragraphs[row.paragraphs.clone()];
            if !cells.is_empty() && cells.iter().all(|p| p.plain && !p.properties.protected) {
                self.rows.insert(key, row);
            }
        }
    }
}

// An unfamiliar structural element may represent a merge, field, revision,
// bookmark, picture or content control. Keep it on its original row.
fn ordinary_row_element(tag: &[u8]) -> bool {
    matches!(
        tag,
        b"tc"
            | b"p"
            | b"r"
            | b"t"
            | b"trPr"
            | b"tcPr"
            | b"pPr"
            | b"rPr"
            | b"tblHeader"
            | b"cantSplit"
            | b"trHeight"
            | b"jc"
            | b"tcW"
            | b"vAlign"
            | b"tcMar"
            | b"tcBorders"
            | b"top"
            | b"bottom"
            | b"left"
            | b"right"
            | b"start"
            | b"end"
            | b"insideH"
            | b"insideV"
            | b"tl2br"
            | b"tr2bl"
            | b"shd"
            | b"noWrap"
            | b"tcFitText"
            | b"textDirection"
            | b"cnfStyle"
            | b"pStyle"
            | b"rStyle"
            | b"keepNext"
            | b"keepLines"
            | b"spacing"
            | b"ind"
            | b"contextualSpacing"
            | b"widowControl"
            | b"tabs"
            | b"tab"
            | b"numPr"
            | b"ilvl"
            | b"numId"
            | b"pBdr"
            | b"between"
            | b"bar"
            | b"b"
            | b"bCs"
            | b"i"
            | b"iCs"
            | b"color"
            | b"sz"
            | b"szCs"
            | b"rFonts"
            | b"lang"
            | b"u"
            | b"strike"
            | b"dstrike"
            | b"caps"
            | b"smallCaps"
            | b"highlight"
            | b"vertAlign"
            | b"kern"
            | b"position"
            | b"noProof"
            | b"snapToGrid"
    )
}

fn child_name(element: &str, local: &str) -> String {
    element
        .rsplit_once(':')
        .map_or_else(|| local.into(), |(prefix, _)| format!("{prefix}:{local}"))
}

fn empty_text(out: &mut Writer<Vec<u8>>, run: &str) -> io::Result<()> {
    let text = child_name(run, "t");
    out.write_event(Event::Start(BytesStart::new(&text)))?;
    out.write_event(Event::End(BytesEnd::new(&text)))
}

pub(super) fn blank_row(xml: &str) -> io::Result<String> {
    let mut input = Reader::from_str(xml);
    input.config_mut().expand_empty_elements = true;
    let mut out = Writer::new(Vec::new());
    let mut has_run = false;
    loop {
        match input.read_event().map_err(invalid)? {
            Event::Start(e) => {
                let tag = e.local_name();
                let local = tag.as_ref();
                // Keep the formatting of the first run for new text, omit the
                // source values and avoid turning a new detail into a repeat header.
                if local == b"t" || local == b"tblHeader" || local == b"r" && has_run {
                    input.read_to_end(e.name()).map_err(invalid)?;
                    continue;
                }
                if local == b"p" {
                    has_run = false;
                }
                if local == b"r" {
                    has_run = true;
                }
                if matches!(local, b"tr" | b"tc" | b"p" | b"r") {
                    let name = e.name();
                    let mut clean =
                        BytesStart::new(std::str::from_utf8(name.as_ref()).map_err(invalid)?);
                    // Namespace bindings may be local to the original row or run.
                    // Other structural attributes include paragraph and revision IDs.
                    for attr in e.attributes() {
                        let attr = attr.map_err(invalid)?;
                        if attr.key.as_ref() == b"xmlns" || attr.key.as_ref().starts_with(b"xmlns:")
                        {
                            clean.push_attribute(attr);
                        }
                    }
                    out.write_event(Event::Start(clean))?;
                } else {
                    out.write_event(Event::Start(e))?;
                }
            }
            Event::End(e) => {
                let name = std::str::from_utf8(e.as_ref()).map_err(invalid)?;
                match e.local_name().as_ref() {
                    b"r" => empty_text(&mut out, name)?,
                    b"p" if !has_run => {
                        let run = child_name(name, "r");
                        out.write_event(Event::Start(BytesStart::new(&run)))?;
                        empty_text(&mut out, &run)?;
                        out.write_event(Event::End(BytesEnd::new(&run)))?;
                    }
                    _ => {}
                }
                out.write_event(Event::End(e))?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    String::from_utf8(out.into_inner()).map_err(invalid)
}

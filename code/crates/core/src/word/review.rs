//! On-demand, read-only review of run-level insertions and deletions. No
//! additional index or extracted text is kept while the panel is closed.
use super::*;
const MAX_ITEMS: usize = 20_000;
const MAX_TEXT: usize = 8 << 20;

pub struct WordReviewSource {
    xml: Arc<str>,
    paragraphs: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionKind {
    Insert,
    Delete,
}
#[derive(Debug)]
pub struct WordRevision {
    pub paragraph: usize,
    pub kind: RevisionKind,
    pub author: String,
    pub id: String,
    pub text: String,
}

impl WordDocument {
    pub fn review_source(&self) -> WordReviewSource {
        WordReviewSource {
            xml: self.xml.clone(),
            paragraphs: self.paragraphs.iter().map(|p| p.span.start).collect(),
        }
    }
}
impl WordReviewSource {
    pub fn revisions(self, cancelled: impl Fn() -> bool) -> io::Result<Vec<WordRevision>> {
        let mut reader = NsReader::from_str(&self.xml);
        let mut depth = 0usize;
        let mut paragraph = None;
        let mut current: Option<(usize, WordRevision)> = None;
        let mut result = Vec::new();
        let mut total = 0usize;
        let limit = || invalid(crate::i18n::tr("修订内容过多，请缩小文档后再审阅"));
        loop {
            if cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let start = reader.buffer_position() as usize;
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            let is_word = word(&ns);
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let local = e.local_name();
                    let tag = if is_word { local.as_ref() } else { b"?" };
                    if tag == b"p"
                        && !empty
                        && let Ok(i) = self.paragraphs.binary_search(&start)
                    {
                        paragraph = Some((depth, i));
                    }
                    if matches!(tag, b"ins" | b"del")
                        && let Some((p, i)) = paragraph
                        && depth == p + 1
                    {
                        let item = WordRevision {
                            paragraph: i,
                            kind: if tag == b"ins" {
                                RevisionKind::Insert
                            } else {
                                RevisionKind::Delete
                            },
                            author: attribute(&reader, &e, b"author")?.unwrap_or_default(),
                            id: attribute(&reader, &e, b"id")?.unwrap_or_default(),
                            text: String::new(),
                        };
                        total += item.author.len() + item.id.len();
                        if result.len() >= MAX_ITEMS || total > MAX_TEXT {
                            return Err(limit());
                        }
                        if empty {
                            result.push(item);
                        } else {
                            current = Some((depth, item));
                        }
                    } else if let Some((d, item)) = &mut current
                        && depth == *d + 2
                    {
                        match tag {
                            b"delText" | b"t" if !empty => {
                                let text = reader.read_text(e.name()).map_err(invalid)?;
                                if text.len() > MAX_TEXT - total {
                                    return Err(limit());
                                }
                                let text = unescape(&text).map_err(invalid)?;
                                total += text.len();
                                item.text.push_str(&text);
                                continue;
                            }
                            b"tab" | b"br" | b"cr" => {
                                total += 1;
                                if total > MAX_TEXT {
                                    return Err(limit());
                                }
                                item.text.push(if tag == b"tab" { '\t' } else { '\n' });
                            }
                            _ => {}
                        }
                    }
                    if !empty {
                        depth += 1;
                    }
                }
                Event::End(_) => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or_else(|| invalid(crate::i18n::tr("正文 XML 不完整")))?;
                    if current.as_ref().is_some_and(|(d, _)| *d == depth) {
                        result.push(current.take().unwrap().1);
                    }
                    if paragraph.is_some_and(|(d, _)| d == depth) {
                        paragraph = None;
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(result)
    }
}

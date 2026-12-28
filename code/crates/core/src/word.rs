//! Edit body and table paragraphs while retaining the original WordprocessingML.
mod clauses;
mod compare;
pub use compare::WordDifference;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) mod comments;
mod find;
mod inline;
pub use inline::WordEmphasis;
pub(crate) mod footnotes;
mod pictures;
mod properties;
pub use pictures::{WordPictureFile, WordPictureKey, WordPictureSource};
mod review;
pub use review::{RevisionKind, WordReviewSource, WordRevision};
mod rows;
use crate::office::{Package, attr, invalid, ns_is};
use crate::pagination::{Paragraph, PrintSection};
use crate::word_image::{EmbeddedPicture, read_inline};
use crate::word_markdown::structure::{Lists, Styles as ListStyles};
use crate::word_style::Alignment;
use crate::word_style::{Font, ParagraphFormat, Styles, attribute};
pub use find::{WordFindIndex, WordMatch, WordMatches, WordReplacement};
use properties::ParagraphProperties;
use quick_xml::{
    NsReader,
    escape::{partial_escape, unescape},
    events::Event,
    name::ResolveResult,
};
use std::sync::Arc;
use std::{collections::BTreeMap, io, ops::Range, path::Path};

const CONTENT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
pub(crate) fn word(ns: &ResolveResult<'_>) -> bool {
    ns_is(
        ns,
        b"http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    ) || ns_is(ns, b"http://purl.oclc.org/ooxml/wordprocessingml/main")
}

enum TextSite {
    Existing(Range<usize>),
    BesideDrawing { run_prefix: Range<usize> },
}

struct TextNode {
    site: TextSite,
    inner: Range<usize>,
    text: String,
    space: Option<String>,
    offset: usize,
    font: Font,
    style: Option<String>,
}

impl TextNode {
    // A zero-width XML insertion point inside the drawing's existing text run.
    fn at_drawing(
        run_prefix: Range<usize>,
        xml: usize,
        offset: usize,
        font: Font,
        style: Option<String>,
    ) -> Self {
        Self {
            site: TextSite::BesideDrawing { run_prefix },
            inner: xml..xml,
            text: String::new(),
            space: None,
            offset,
            font,
            style,
        }
    }

    fn is_insertion(&self) -> bool {
        matches!(self.site, TextSite::BesideDrawing { .. })
    }
}

/// Position in the logical table (one-based rows and cells).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WordCell {
    pub table: usize,
    pub row: usize,
    pub column: usize,
}

pub struct WordParagraph {
    span: Range<usize>,
    clause: clauses::ClauseFormat,
    pub cell: Option<WordCell>,
    style: Option<String>,
    format: ParagraphFormat,
    properties: ParagraphProperties,
    strict: bool,
    inline_break: bool,
    pub(crate) page_breaks: Vec<usize>,
    pub(crate) footnotes: Vec<footnotes::Reference>,
    pub(crate) images: BTreeMap<usize, EmbeddedPicture>,
    original: Arc<String>,
    nodes: Vec<TextNode>,
    plain: bool,
}

impl WordParagraph {
    pub fn page_breaks(&self) -> &[usize] {
        &self.page_breaks
    }
    pub fn editable(&self) -> bool {
        self.plain
            && !self.inline_break
            && !self.nodes.is_empty()
            && (self.images.is_empty() || !self.nodes.iter().any(|n| n.text.contains('\u{fffc}')))
    }
}

#[derive(Clone, Copy, Default)]
pub struct WordParagraphAppearance {
    pub alignment: Alignment,
    pub points: Option<f64>,
    pub bold: bool,
    pub italic: bool,
}

pub struct WordDocument {
    pictures: pictures::Pictures,
    identity: Arc<()>,
    clauses: clauses::ClauseEdits,
    rows: rows::RowIndex,
    list_definitions: Option<(Lists, ListStyles)>,
    text_version: u64,
    pub(crate) package: Package,
    pub(crate) styles: Styles,
    pub(crate) even_odd: bool,
    keep_soft_break_short: bool,
    read_only: Option<&'static str>,
    xml: std::sync::Arc<str>,
    paragraphs: Vec<WordParagraph>,
    pub(crate) sections: Vec<PrintSection>,
    pub(crate) grids: BTreeMap<usize, Vec<f64>>,
    pub(crate) print_issue: Option<String>,
    pub(crate) text_changes: TextChanges,
    pub(crate) has_comments: bool,
    inline: BTreeMap<usize, Vec<inline::Operation>>,
    edits: BTreeMap<usize, WordEdit>,
    alignments: BTreeMap<usize, Option<Alignment>>,
    style_edits: BTreeMap<usize, Option<String>>,
}

// Legacy drafts store the whole paragraph as a JSON string.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum WordEdit {
    Text(String),
    Runs { text: String, runs: Vec<String> },
}
impl WordEdit {
    fn text(&self) -> &str {
        match self {
            Self::Text(s) | Self::Runs { text: s, .. } => s,
        }
    }
    fn runs(&self) -> Option<&[String]> {
        match self {
            Self::Runs { runs, .. } => Some(runs),
            Self::Text(_) => None,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct WordDraft {
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    inserted: std::collections::BTreeSet<usize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    clause_slots: BTreeMap<usize, clauses::ClauseSlot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inserted_rows: Vec<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    deleted_rows: std::collections::BTreeSet<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    empty_tables: std::collections::BTreeSet<usize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    picture_assets: BTreeMap<usize, String>,
    path: std::path::PathBuf,
    baseline: [u8; 32],
    snapshot: [u8; 32],
    // Older clients require "edits". Omit it for V1 so a downgrade cannot
    // silently restore the text while dropping decisions and formatting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    edits: Option<BTreeMap<usize, WordEdit>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inline_v1: Option<inline::Draft>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    alignments: BTreeMap<usize, Option<Alignment>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    style_edits: BTreeMap<usize, Option<String>>,
}

impl WordDocument {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_checked(path, &|| Ok(()), None)
    }

    pub(crate) fn open_checked(
        path: &Path,
        check: &dyn Fn() -> io::Result<()>,
        snapshot_directory: Option<&Path>,
    ) -> io::Result<Self> {
        let (package, xml) = Package::open_checked(path, CONTENT, check, snapshot_directory)?;
        Self::parse_revision(package, xml.into(), false, false, check)
    }

    pub(crate) fn parse_revision(
        package: Package,
        xml: Arc<str>,
        final_text: bool,
        printing: bool,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Self> {
        let styles = package
            .related_xml(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
                "http://purl.oclc.org/ooxml/officeDocument/relationships/styles",
            )
            .and_then(|xml| xml.as_deref().map(Styles::parse).transpose());
        let settings = package.related_xml(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/settings",
        )?;
        let layout = settings
            .as_deref()
            .map(crate::word_story::layout_settings)
            .transpose()?
            .unwrap_or_default();
        let read_only = settings
            .as_deref()
            .map(edit_restriction)
            .transpose()?
            .flatten();
        let ParsedBody {
            paragraphs,
            rows,
            sections,
            grids,
            mut print_issue,
            has_comments,
            text_changes,
        } = paragraphs(&xml, final_text, printing, check)?;
        let styles = match styles {
            Ok(styles) => styles.unwrap_or_default(),
            Err(err) => {
                print_issue.get_or_insert_with(|| {
                    crate::ui_format!(
                        "无法读取排印样式：{err}",
                        "Could not read print styles: {err}"
                    )
                });
                Styles::default()
            }
        };
        let list_definitions = Lists::load(&package)
            .ok()
            .filter(|l| !l.is_empty())
            .and_then(|l| Some((l, ListStyles::load(&package).ok()?)));
        let mut doc = Self {
            pictures: Default::default(),
            list_definitions,
            clauses: Default::default(),
            identity: Arc::new(()),
            text_version: 0,
            package,
            styles,
            even_odd: layout.even_odd,
            keep_soft_break_short: layout.keep_soft_break_short,
            read_only,
            xml,
            paragraphs,
            rows,
            sections,
            grids,
            print_issue,
            has_comments,
            text_changes,
            inline: Default::default(),
            edits: BTreeMap::new(),
            alignments: BTreeMap::new(),
            style_edits: BTreeMap::new(),
        };
        doc.refresh_list_labels();
        Ok(doc)
    }
    pub(crate) fn checkpoint(&self) -> WordDraft {
        let (snapshot, baseline) = self.package.digests();
        WordDraft {
            picture_assets: self.pictures.digests(),
            inserted: Default::default(),
            clause_slots: self.clauses.slots.clone(),
            inserted_rows: self.clauses.row_anchors.clone(),
            deleted_rows: self.clauses.deleted_rows.clone(),
            empty_tables: self.clauses.empty_tables.clone(),
            path: self.path().into(),
            baseline,
            snapshot,
            edits: self.inline.is_empty().then(|| self.edits.clone()),
            inline_v1: (!self.inline.is_empty()).then(|| inline::Draft {
                edits: self.edits.clone(),
                operations: self.inline.clone(),
            }),
            alignments: self.alignments.clone(),
            style_edits: self.style_edits.clone(),
        }
    }
    pub(crate) fn copy_snapshot(&self, output: &mut impl std::io::Write) -> io::Result<()> {
        self.package.copy_snapshot(output)
    }
    pub(crate) fn from_checkpoint(base: &Path, draft: WordDraft) -> io::Result<Self> {
        let mut doc = Self::open(base)?;
        doc.package
            .restore_identity(draft.path, draft.baseline, draft.snapshot)?;
        doc.restore_table_rows(draft.inserted_rows, draft.deleted_rows, draft.empty_tables)?;
        doc.restore_clauses(draft.inserted, draft.clause_slots)?;
        doc.restore_pictures(base, draft.picture_assets)?;
        let edits = match (draft.edits, draft.inline_v1) {
            (Some(edits), None) => edits,
            (None, Some(v1)) => {
                doc.restore_inline(v1.operations)?;
                v1.edits
            }
            _ => return Err(invalid(crate::i18n::tr("恢复草稿的段落文字与格式不一致"))),
        };
        for (index, mut edit) in edits {
            doc.set_text(index, edit.text())?;
            if let WordEdit::Runs { text, runs } = &mut edit {
                let p = &doc.paragraphs[index];
                // Older drafts only stored runs with physical text elements.
                if runs.len() != p.nodes.len()
                    && runs.len() == p.nodes.iter().filter(|n| !n.is_insertion()).count()
                {
                    let mut old = std::mem::take(runs).into_iter();
                    *runs = p
                        .nodes
                        .iter()
                        .map(|n| {
                            if n.is_insertion() {
                                String::new()
                            } else {
                                old.next().unwrap()
                            }
                        })
                        .collect();
                }
                if runs.len() != p.nodes.len()
                    || (!p.images.is_empty() && runs.iter().any(|r| r.contains('\u{fffc}')))
                    || find::assemble(p, runs) != *text
                {
                    return Err(invalid(crate::i18n::tr("恢复草稿的段落文字与格式不一致")));
                }
                doc.edits.insert(index, edit);
            }
        }
        for (i, alignment) in draft.alignments {
            doc.set_alignment(i, alignment)?;
        }
        for (i, style) in draft.style_edits {
            doc.set_paragraph_style(i, style.as_deref())?;
        }
        Ok(doc)
    }

    pub fn justify_soft_breaks(&self) -> bool {
        !self.keep_soft_break_short
    }
    pub fn read_only_reason(&self) -> Option<&str> {
        self.read_only
    }
    pub fn path(&self) -> &Path {
        self.package.path()
    }
    pub fn paragraphs(&self) -> &[WordParagraph] {
        &self.paragraphs
    }
    pub fn text(&self, index: usize) -> Option<&str> {
        self.edits
            .get(&index)
            .map(WordEdit::text)
            .or_else(|| self.paragraphs.get(index).map(|p| p.original.as_str()))
    }
    pub(crate) fn print_paragraph(&self, index: usize) -> io::Result<Paragraph<'_>> {
        let p = &self.paragraphs[index];
        let base = self.effective_format(index)?;
        let edits = self
            .edits
            .get(&index)
            .map(|edit| values(p, edit))
            .transpose()?;
        let mut offset = 0;
        let mut runs = Vec::new();
        let mut original_offset = 0;
        for (i, node) in p.nodes.iter().enumerate() {
            let (start, len) = match &edits {
                Some(values) => (offset + (node.offset - original_offset), values[i].len()),
                None => (node.offset, node.text.len()),
            };
            if start > offset {
                runs.push((offset..start, base.font));
            }
            original_offset = node.offset + node.text.len();
            offset = start + len;
            if len > 0 {
                runs.push((
                    start..offset,
                    self.styles
                        .run(base.font, node.style.as_deref(), node.font)?,
                ));
            }
        }
        let end = self.text(index).unwrap().len();
        if offset < end {
            runs.push((offset..end, base.font));
        }
        Ok(Paragraph {
            list_label: p.list_label(),
            text: self.text(index).unwrap(),
            runs,
            images: if edits.is_some() && !p.images.is_empty() {
                self.text(index)
                    .unwrap()
                    .match_indices('\u{fffc}')
                    .map(|(i, _)| i)
                    .zip(p.images.values().map(|p| &p.image))
                    .collect()
            } else {
                p.images.iter().map(|(&i, pic)| (i, &pic.image)).collect()
            },
            base: base.font,
            format: base.paragraph,
            justify_soft_breaks: self.justify_soft_breaks(),
        })
    }
    pub fn set_text(&mut self, index: usize, text: &str) -> io::Result<()> {
        if let Some(reason) = self.read_only {
            return Err(io::Error::other(reason));
        }
        let p = self
            .paragraphs
            .get(index)
            .ok_or_else(|| invalid(crate::i18n::tr("段落不存在")))?;
        if !p.editable() {
            return Err(invalid(crate::i18n::tr("此段落包含当前无法可靠修改的结构")));
        }
        if text
            .chars()
            .any(|c| c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}'))
        {
            return Err(invalid(crate::i18n::tr(
                "一次编辑仅支持单个段落中的普通文字",
            )));
        }
        if self.text(index) == Some(text) {
            return Ok(());
        }
        let edit = if let Some(previous) = self.edits.get(&index).and_then(WordEdit::runs) {
            let runs = updated_nodes(p, text, Some(previous))?;
            WordEdit::Runs {
                text: text.into(),
                runs,
            }
        } else {
            if !p.images.is_empty() {
                updated_nodes(p, text, None)?;
            }
            WordEdit::Text(text.into())
        };
        if text == p.original.as_str()
            && edit
                .runs()
                .is_none_or(|runs| runs.iter().zip(&p.nodes).all(|(s, n)| *s == n.text))
        {
            self.edits.remove(&index);
        } else {
            self.edits.insert(index, edit);
        }
        self.text_version += 1;
        Ok(())
    }
    pub fn save(&mut self) -> io::Result<()> {
        if let Some(reason) = self.read_only {
            return Err(io::Error::other(reason));
        }
        let target = self.path().to_owned();
        self.write(&target, true)
    }
    pub fn save_as(&mut self, path: &Path) -> io::Result<()> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("docx"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .docx 扩展名")));
        }
        let absolute = std::path::absolute(path)?;
        let target = absolute
            .parent()
            .ok_or_else(|| invalid(crate::i18n::tr("缺少目标目录")))?
            .canonicalize()?
            .join(
                absolute
                    .file_name()
                    .ok_or_else(|| invalid(crate::i18n::tr("缺少文件名")))?,
            );
        self.write(&target, false)
    }
    fn write(&mut self, path: &Path, replace: bool) -> io::Result<()> {
        let revision = self.body_revision()?;
        self.package.write(path, revision.xml().as_bytes(), replace)
    }
    pub(crate) fn body_revision(&self) -> io::Result<WordBodyRevision> {
        let mut changes = Vec::new();
        for (&i, updated) in &self.edits {
            patches(&self.paragraphs[i], updated, &self.xml, &mut changes)?;
        }
        if !self.alignments.is_empty() || !self.style_edits.is_empty() {
            let modified: std::collections::BTreeSet<_> = self
                .style_edits
                .keys()
                .chain(self.alignments.keys())
                .collect();
            for &i in modified {
                let p = &self.paragraphs[i];
                p.properties.patches(
                    &self.xml,
                    p.strict,
                    self.style_edits.get(&i).map(|s| s.as_deref()),
                    self.alignments.get(&i).copied(),
                    &mut changes,
                )?;
            }
        }
        self.patch_picture_references(&mut changes);
        changes.sort_by_key(|(r, _)| (r.start, r.end));
        Ok(WordBodyRevision {
            original: self.xml.clone(),
            changes,
        })
    }
}
pub(crate) struct WordBodyRevision {
    original: std::sync::Arc<str>,
    changes: Vec<(Range<usize>, String)>,
}
impl WordBodyRevision {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(crate) fn into_shared_xml(self) -> std::sync::Arc<str> {
        if self.changes.is_empty() {
            self.original
        } else {
            self.xml().into()
        }
    }
    pub(crate) fn xml(&self) -> std::borrow::Cow<'_, str> {
        if self.changes.is_empty() {
            return std::borrow::Cow::Borrowed(&self.original);
        }
        let mut out = String::with_capacity(self.original.len());
        let mut last = 0;
        for (span, text) in &self.changes {
            out.push_str(&self.original[last..span.start]);
            out.push_str(text);
            last = span.end;
        }
        out.push_str(&self.original[last..]);
        out.into()
    }
}

fn edit_restriction(xml: &str) -> io::Result<Option<&'static str>> {
    let mut reader = NsReader::from_str(xml);
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let in_word = word(&ns);
        match event {
            Event::Empty(e) | Event::Start(e) if in_word => {
                let (attribute, default, reason) = match e.local_name().as_ref() {
                    b"documentProtection" => (
                        b"enforcement".as_slice(),
                        false,
                        crate::i18n::tr("此文档启用了编辑保护"),
                    ),
                    b"trackRevisions" => (
                        b"val".as_slice(),
                        true,
                        crate::i18n::tr("此文档要求记录修订，当前以只读方式打开"),
                    ),
                    _ => continue,
                };
                let mut enabled = default;
                for a in e.attributes() {
                    let a = a.map_err(invalid)?;
                    let (ns, key) = reader.resolver().resolve_attribute(a.key);
                    if word(&ns) && key.as_ref() == attribute {
                        let value = a.unescape_value().map_err(invalid)?;
                        enabled = !matches!(value.as_ref(), "0" | "false" | "off");
                    }
                }
                if enabled {
                    return Ok(Some(reason));
                }
            }
            Event::Eof => return Ok(None),
            _ => {}
        }
    }
}

// Keep unchanged characters in their original runs even for disjoint edits.
// New text inherits the formatting at the start of each changed span.
fn values<'a>(p: &WordParagraph, edit: &'a WordEdit) -> io::Result<std::borrow::Cow<'a, [String]>> {
    match edit.runs() {
        Some(runs) => Ok(std::borrow::Cow::Borrowed(runs)),
        None => Ok(std::borrow::Cow::Owned(updated_nodes(
            p,
            edit.text(),
            None,
        )?)),
    }
}

fn updated_nodes(
    p: &WordParagraph,
    new: &str,
    previous: Option<&[String]>,
) -> io::Result<Vec<String>> {
    let mut pieces = if p.images.is_empty() {
        None
    } else {
        Some(new.split('\u{fffc}'))
    };
    let mut start = 0;
    let mut nodes = p.nodes.as_slice();
    let mut output = Vec::with_capacity(nodes.len());
    for &end in p.images.keys().chain(std::iter::once(&p.original.len())) {
        let piece = pieces
            .as_mut()
            .map_or(Some(new), |p| p.next())
            .ok_or_else(|| invalid(crate::i18n::tr("请保留行内图片占位符")))?;
        let n = nodes.partition_point(|node| node.offset <= end);
        if n == 0 && !piece.is_empty() {
            return Err(invalid(crate::i18n::tr("该图片旁缺少可编辑的文字段")));
        }
        if n != 0 {
            let first = output.len();
            if let Some(runs) = previous {
                let segment = &runs[first..first + n];
                output.extend(crate::text_runs::edit_runs(
                    segment.iter().map(String::as_str),
                    &segment.concat(),
                    piece,
                ));
            } else {
                output.extend(crate::text_runs::edit_runs(
                    nodes[..n].iter().map(|node| node.text.as_str()),
                    &p.original[start..end],
                    piece,
                ));
            }
        }
        nodes = &nodes[n..];
        start = end + '\u{fffc}'.len_utf8();
    }
    if pieces.is_some_and(|mut p| p.next().is_some()) {
        return Err(invalid(crate::i18n::tr("图片占位符数量与原件不符")));
    }
    Ok(output)
}

fn patches(
    p: &WordParagraph,
    edit: &WordEdit,
    xml: &str,
    out: &mut Vec<(Range<usize>, String)>,
) -> io::Result<()> {
    for (node, value) in p.nodes.iter().zip(values(p, edit)?.iter()) {
        if value == &node.text {
            continue;
        }
        let opening_range = match &node.site {
            TextSite::Existing(range) => range,
            TextSite::BesideDrawing { run_prefix } => {
                out.push(pictures::insert_text_run(
                    xml,
                    run_prefix,
                    node.inner.start,
                    value,
                )?);
                continue;
            }
        };
        if (value.starts_with(' ') || value.ends_with(' '))
            && node.space.as_deref() != Some("preserve")
        {
            let opening = &xml[opening_range.clone()];
            let rewritten = if node.space.is_none() {
                format!("{} xml:space=\"preserve\">", &opening[..opening.len() - 1])
            } else {
                let mut parser = quick_xml::Reader::from_str(opening);
                let Event::Start(tag) = parser.read_event().map_err(invalid)? else {
                    return Err(invalid(crate::i18n::tr("文字起始标签无效")));
                };
                let mut replacement = tag.to_owned();
                replacement.clear_attributes();
                for attr in tag.attributes() {
                    let attr = attr.map_err(invalid)?;
                    if attr.key.as_ref() != b"xml:space" {
                        let name = std::str::from_utf8(attr.key.as_ref()).map_err(invalid)?;
                        let value = attr.unescape_value().map_err(invalid)?;
                        replacement.push_attribute((name, value.as_ref()));
                    }
                }
                replacement.push_attribute(("xml:space", "preserve"));
                format!("<{}>", std::str::from_utf8(&replacement).map_err(invalid)?)
            };
            out.push((opening_range.clone(), rewritten));
        }
        out.push((node.inner.clone(), partial_escape(value).into_owned()));
    }
    Ok(())
}

#[derive(Default, Clone, Copy)]
pub(crate) struct TextChanges {
    pub(crate) insertions: usize,
    pub(crate) deletions: usize,
}

struct ParsedBody {
    has_comments: bool,
    text_changes: TextChanges,
    rows: rows::RowIndex,
    paragraphs: Vec<WordParagraph>,
    sections: Vec<PrintSection>,
    grids: BTreeMap<usize, Vec<f64>>,
    print_issue: Option<String>,
}

fn print_location(
    cell: Option<&WordCell>,
    finished_paragraphs: usize,
    in_paragraph: bool,
) -> String {
    match cell {
        Some(cell) if cell.column > 0 => crate::ui_format!(
            "表 {} 第 {} 行第 {} 个单元格",
            "Table {}, row {}, cell {}",
            cell.table,
            cell.row,
            cell.column
        ),
        Some(cell) if cell.row > 0 => {
            crate::ui_format!("表 {} 第 {} 行", "Table {}, row {}", cell.table, cell.row)
        }
        Some(cell) => crate::ui_format!("表 {}", "Table {}", cell.table),
        None if in_paragraph => {
            crate::ui_format!("正文第 {} 段", "Body paragraph {}", finished_paragraphs + 1)
        }
        None if finished_paragraphs == 0 => crate::i18n::tr("正文开头").into(),
        None => crate::ui_format!(
            "正文第 {finished_paragraphs} 段之后",
            "After paragraph {finished_paragraphs}"
        ),
    }
}

fn unsupported_print_object(
    tag: &[u8],
    local: &[u8],
    ns: &ResolveResult<'_>,
) -> Option<&'static str> {
    Some(match tag {
        b"pict" => crate::i18n::tr("旧式图形（VML）"),
        b"object" => crate::i18n::tr("嵌入对象（OLE）"),
        b"footnoteReference" => crate::i18n::tr("脚注引用"),
        b"endnoteReference" => crate::i18n::tr("尾注引用"),
        b"altChunk" => crate::i18n::tr("外部格式内容块"),
        b"fldChar" | b"fldSimple" => crate::i18n::tr("正文域"),
        b"sym" => crate::i18n::tr("符号字体字符"),
        b"moveFrom" | b"moveTo" => crate::i18n::tr("移动修订"),
        b"ins" => crate::i18n::tr("插入修订"),
        b"del" => crate::i18n::tr("删除修订"),
        b"pPrChange" | b"rPrChange" | b"sectPrChange" | b"tcPrChange" | b"trPrChange"
        | b"tblPrChange" | b"tblGridChange" | b"tblPrExChange" => crate::i18n::tr("格式修订"),
        b"cellIns" | b"cellDel" | b"cellMerge" => crate::i18n::tr("表格单元格修订"),
        b"vanish" => crate::i18n::tr("隐藏文字"),
        b"gridBefore" | b"gridAfter" => crate::i18n::tr("表格行首或行尾的省略单元格"),
        b"gridSpan" | b"hMerge" => crate::i18n::tr("横向合并单元格"),
        b"vMerge" => crate::i18n::tr("纵向合并单元格"),
        _ if local == b"oMath"
            && (ns_is(
                ns,
                b"http://schemas.openxmlformats.org/officeDocument/2006/math",
            ) || ns_is(ns, b"http://purl.oclc.org/ooxml/officeDocument/math")) =>
        {
            crate::i18n::tr("数学公式")
        }
        _ if local == b"AlternateContent"
            && ns_is(
                ns,
                b"http://schemas.openxmlformats.org/markup-compatibility/2006",
            ) =>
        {
            crate::i18n::tr("兼容性替代内容")
        }
        _ => return None,
    })
}

fn paragraphs(
    xml: &str,
    final_text: bool,
    printing: bool,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<ParsedBody> {
    let mut reader = NsReader::from_str(xml);
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut paras = Vec::new();
    let mut active: Option<(usize, WordParagraph)> = None;
    let mut text_start = None;
    let mut run_prefix = 0..0;
    let mut reading_run_properties = false;
    let mut run_font = Font::default();
    let mut run_style = None;
    let mut body = false;
    let mut sections = Vec::new();
    let mut grids: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    let mut section: Option<(usize, PrintSection)> = None;
    let mut print_issue = None;
    let mut has_comments = false;
    let mut text_changes = TextChanges::default();
    let mut field_depth = 0usize;
    let mut rows = rows::RowIndex::default();
    let mut tables = Vec::<WordCell>::new();
    let mut table_count = 0;
    let mut drawing_ordinal = 0;
    let mut note_number = 0usize;
    let mut next_check = 0;
    loop {
        let start = reader.buffer_position() as usize;
        if start >= next_check {
            check()?;
            next_check = start.saturating_add(64 * 1024);
        }
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let is_word = word(&ns);
        let strict = ns_is(&ns, b"http://purl.oclc.org/ooxml/wordprocessingml/main");
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let tag = if is_word { local.as_ref() } else { b"?" };
                has_comments |= tag == b"commentReference";
                let object = unsupported_print_object(tag, local.as_ref(), &ns);
                let end = reader.buffer_position() as usize;
                // A revision on a paragraph mark or table row changes structure. Only
                // a run-level revision directly in a paragraph can use this projection.
                let inline_change = matches!(tag, b"ins" | b"del")
                    && active
                        .as_ref()
                        .is_some_and(|(depth, _)| *depth + 1 == stack.len())
                    && stack.last().is_some_and(|parent| parent == b"p");
                if inline_change {
                    if tag == b"del" {
                        text_changes.deletions += 1;
                        if final_text {
                            if !empty {
                                reader.read_to_end(e.name()).map_err(invalid)?;
                            }
                            continue;
                        }
                    } else {
                        text_changes.insertions += 1;
                    }
                }
                if stack.is_empty() && tag != b"document" {
                    return Err(invalid(crate::i18n::tr("正文缺少 Word 文档根元素")));
                }
                if tag == b"body" && stack.len() == 1 {
                    body = true;
                }
                match tag {
                    b"tbl" if !empty => {
                        table_count += 1;
                        tables.push(WordCell {
                            table: table_count,
                            row: 0,
                            column: 0,
                        });
                    }
                    b"tr" if let Some(cell) = tables.last_mut() => {
                        cell.row += 1;
                        cell.column = 0;
                    }
                    b"tc" if let Some(cell) = tables.last_mut() => {
                        cell.column += 1;
                    }
                    _ => {}
                }
                rows.start(
                    &stack,
                    tag,
                    start,
                    paras.len(),
                    tables.last().copied(),
                    empty,
                );
                let word_value = |k: &[u8]| attribute(&reader, &e, k);
                let parent = stack.last().map(Vec::as_slice);
                if tag == b"gridCol"
                    && parent == Some(b"tblGrid")
                    && let Some(cell) = tables.last()
                {
                    let width = word_value(b"w")?
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or_default();
                    grids
                        .entry(cell.table)
                        .or_default()
                        .push(f64::from(width) / 20.);
                }
                if tag == b"sectPr"
                    && (parent == Some(b"body")
                        || parent == Some(b"pPr") && stack.len() == 4 && tables.is_empty())
                {
                    let end = paras.len() + usize::from(active.is_some());
                    section = Some((
                        stack.len(),
                        PrintSection {
                            end,
                            ..Default::default()
                        },
                    ));
                    if empty {
                        sections.push(section.take().unwrap().1);
                    }
                }
                let print_note = printing
                    && tag == b"footnoteReference"
                    && empty
                    && active.is_some()
                    && parent == Some(b"r")
                    && word_value(b"customMarkFollows")?
                        .is_none_or(|v| matches!(v.as_str(), "false" | "off" | "0"));
                let nested_table = tag == b"tbl" && !empty && tables.len() > 1;
                if print_issue.is_none() {
                    let object = match tag {
                        _ if print_note || final_text && inline_change => None,
                        b"tbl" if nested_table => Some(crate::i18n::tr("嵌套表格")),
                        b"vanish"
                            if matches!(
                                word_value(b"val")?.as_deref(),
                                Some("0" | "off" | "false")
                            ) =>
                        {
                            None
                        }
                        b"gridSpan"
                            if word_value(b"val")?.and_then(|v| v.parse::<u32>().ok())
                                == Some(1) =>
                        {
                            None
                        }
                        b"gridBefore" | b"gridAfter"
                            if word_value(b"val")?.and_then(|v| v.parse::<u32>().ok())
                                == Some(0) =>
                        {
                            None
                        }
                        _ => object,
                    };
                    if let Some(object) = object {
                        let cell = if nested_table {
                            tables.get(tables.len() - 2)
                        } else {
                            tables.last()
                        };
                        let location = print_location(cell, paras.len(), active.is_some());
                        print_issue = Some(crate::ui_format!(
                            "{location}含{object}，暂不支持排印",
                            "Cannot print {object} at {location}"
                        ));
                    }
                }
                if let Some((depth, setup)) = &mut section
                    && stack.len() == *depth + 1
                    && parent == Some(b"sectPr")
                    && let Err(err) = setup
                        .stories
                        .property(tag, &reader, &e)
                        .and_then(|_| setup.setup.property(tag, &word_value))
                {
                    print_issue.get_or_insert_with(|| {
                        crate::ui_format!(
                            "第 {} 节页面设置：{err}",
                            "Section {} page setup: {err}",
                            sections.len() + 1
                        )
                    });
                }
                if tag == b"drawing" {
                    let in_paragraph = active.is_some();
                    let location = || print_location(tables.last(), paras.len(), in_paragraph);
                    let picture = if empty {
                        Err(crate::i18n::tr("图片内容为空"))
                    } else {
                        read_inline(&mut reader, drawing_ordinal)?
                    };
                    drawing_ordinal += 1;
                    if let Some((depth, p)) = &mut active {
                        p.plain &=
                            picture.is_ok() && stack.len() == *depth + 2 && parent == Some(b"r");
                        if parent == Some(b"r") {
                            match picture {
                                Ok(image) => {
                                    let offset = p.original.len();
                                    if p.nodes
                                        .last()
                                        .is_none_or(|n| n.offset + n.text.len() != offset)
                                    {
                                        p.nodes.push(TextNode::at_drawing(
                                            run_prefix.clone(),
                                            start,
                                            offset,
                                            run_font,
                                            run_style.clone(),
                                        ));
                                    }
                                    p.images.insert(offset, image);
                                    p.nodes.push(TextNode::at_drawing(
                                        run_prefix.clone(),
                                        reader.buffer_position() as usize,
                                        offset + '\u{fffc}'.len_utf8(),
                                        run_font,
                                        run_style.clone(),
                                    ));
                                }
                                Err(err) => {
                                    print_issue.get_or_insert_with(|| {
                                        crate::ui_format!(
                                            "{}的图片：{err}",
                                            "Image at {}: {err}",
                                            location()
                                        )
                                    });
                                }
                            }
                            Arc::make_mut(&mut p.original).push('\u{fffc}');
                        } else {
                            print_issue.get_or_insert_with(|| {
                                crate::ui_format!(
                                    "{}的图片位置暂不支持排印",
                                    "Image position at {} is unsupported for printing",
                                    location()
                                )
                            });
                        }
                    } else {
                        print_issue.get_or_insert_with(|| {
                            crate::ui_format!(
                                "{}的段落外图片暂不支持排印",
                                "Cannot print image outside a paragraph at {}",
                                location()
                            )
                        });
                    }
                    continue;
                }
                let ordinary = matches!(stack.last().map(Vec::as_slice), Some(b"body" | b"tc"))
                    && stack.iter().all(|s| {
                        matches!(s.as_slice(), b"document" | b"body" | b"tbl" | b"tr" | b"tc")
                    });
                if tag == b"p" && active.is_none() && stack.iter().any(|s| s == b"body") {
                    active = Some((
                        stack.len(),
                        WordParagraph {
                            span: start..end,
                            clause: Default::default(),
                            cell: tables.last().copied().filter(|cell| cell.column > 0),
                            style: None,
                            format: ParagraphFormat::default(),
                            properties: ParagraphProperties::new(start..end),
                            strict,
                            inline_break: false,
                            page_breaks: Vec::new(),
                            footnotes: Vec::new(),
                            images: BTreeMap::new(),
                            original: Arc::default(),
                            nodes: vec![],
                            plain: ordinary && field_depth == 0,
                        },
                    ));
                }
                if tag == b"fldChar" {
                    for a in e.attributes() {
                        let a = a.map_err(invalid)?;
                        let (ns, key) = reader.resolver().resolve_attribute(a.key);
                        if word(&ns) && key.as_ref() == b"fldCharType" {
                            match a.value.as_ref() {
                                b"begin" => field_depth += 1,
                                b"end" => field_depth = field_depth.saturating_sub(1),
                                _ => {}
                            }
                        }
                    }
                }
                if let Some((depth, p)) = &mut active {
                    let inserted_run =
                        final_text && stack.get(*depth + 1).is_some_and(|name| name == b"ins");
                    let relative = stack.len() - *depth - usize::from(inserted_run);
                    let in_props = stack[*depth..]
                        .iter()
                        .any(|s| matches!(s.as_slice(), b"rPr" | b"pPr"));
                    if tag == b"rPr"
                        && parent == Some(b"r")
                        && xml[run_prefix.end..start].trim().is_empty()
                    {
                        if empty {
                            run_prefix.end = end;
                        } else {
                            reading_run_properties = true;
                        }
                    }
                    if tag == b"r" {
                        run_prefix = start..end;
                        reading_run_properties = false;
                        run_font = Font::default();
                        run_style = None;
                    }
                    p.clause
                        .observe(relative, parent, tag, &e, &reader, empty)?;
                    if relative == 1 && tag == b"pPr" {
                        p.properties.container(start..end);
                    }
                    if matches!(tag, b"pPrChange" | b"rPrChange" | b"bidi") && in_props {
                        p.properties.protected = true;
                    }
                    if relative == 2 && parent == Some(b"pPr") {
                        p.properties.property(tag, &e, &reader, start..end)?;
                        if tag == b"pStyle" {
                            p.style = word_value(b"val")?;
                        }
                        p.format.property(tag, &word_value)?;
                    }
                    if parent == Some(b"rPr")
                        && stack.iter().rev().nth(1).map(Vec::as_slice) == Some(b"r")
                    {
                        if tag == b"rStyle" {
                            run_style = word_value(b"val")?;
                        }
                        run_font.property(tag, &word_value)?;
                    }
                    let simple = in_props
                        || relative == 0
                        || relative == 1 && matches!(tag, b"pPr" | b"r")
                        || relative == 1
                            && empty
                            && matches!(tag, b"bookmarkStart" | b"bookmarkEnd")
                        || relative == 2 && matches!(tag, b"rPr" | b"t");
                    let line_break = relative == 2
                        && parent == Some(b"r")
                        && matches!(tag, b"br" | b"cr")
                        && empty;
                    p.inline_break |= line_break;
                    p.plain &= simple || line_break;
                    if !in_props && !stack.iter().any(|s| s == b"del") {
                        match tag {
                            b"t" if !empty => {
                                text_start = Some((start..end, attr(&e, b"xml:space")?))
                            }
                            b"footnoteReference" if print_note => {
                                let id = word_value(b"id")?
                                    .ok_or_else(|| invalid(crate::i18n::tr("脚注引用缺少编号")))?
                                    .parse::<i64>()
                                    .map_err(invalid)?;
                                note_number += 1;
                                p.footnotes.push(footnotes::Reference {
                                    offset: p.original.len(),
                                    id,
                                    number: note_number,
                                });
                                Arc::make_mut(&mut p.original)
                                    .push_str(&footnotes::superscript(note_number));
                            }
                            b"tab" => Arc::make_mut(&mut p.original).push('\t'),
                            b"br" | b"cr" => {
                                if tag == b"br" && word_value(b"type")?.as_deref() == Some("page") {
                                    p.page_breaks.push(p.original.len());
                                }
                                Arc::make_mut(&mut p.original).push('\n');
                            }
                            _ => {}
                        }
                    }
                    if empty && relative == 0 {
                        paras.push(active.take().unwrap().1);
                    }
                }
                if !empty {
                    stack.push(tag.to_vec());
                }
            }
            Event::End(_) => {
                let end = reader.buffer_position() as usize;
                let tag = stack
                    .pop()
                    .ok_or_else(|| invalid(crate::i18n::tr("XML 标签不匹配")))?;
                if tag == b"sectPr"
                    && section
                        .as_ref()
                        .is_some_and(|(depth, _)| *depth == stack.len())
                {
                    sections.push(section.take().unwrap().1);
                }
                if tag == b"tr" && stack.len() == 3 {
                    rows.finish(end, &paras);
                }
                if tag == b"tbl" {
                    if stack.len() == 2
                        && let Some(cell) = tables.last()
                        && let Some(table) = rows.tables.get_mut(&cell.table)
                    {
                        table.xml.end = end;
                        table.paragraphs.end = paras.len();
                    }
                    tables.pop();
                }
                if let Some((depth, p)) = &mut active {
                    if tag == b"rPr"
                        && reading_run_properties
                        && stack.last().is_some_and(|s| s == b"r")
                    {
                        reading_run_properties = false;
                        run_prefix.end = end;
                    }
                    if tag == b"pPr" && stack.len() == *depth + 1 {
                        p.properties.before_jc.get_or_insert(start);
                    }
                    if stack.len() == *depth + 2 && stack.last().is_some_and(|s| s == b"pPr") {
                        p.properties.close(&tag, start..end, xml);
                    }
                    if tag == b"t"
                        && let Some((opening, space)) = text_start.take()
                    {
                        let inner = opening.end..start;
                        let value = &xml[inner.clone()];
                        if value.contains('<') {
                            p.plain = false;
                        }
                        let text = unescape(value).map_err(invalid)?.into_owned();
                        let offset = p.original.len();
                        Arc::make_mut(&mut p.original).push_str(&text);
                        if p.nodes
                            .last()
                            .is_some_and(|n| n.is_insertion() && n.offset == offset)
                        {
                            p.nodes.pop();
                        }
                        p.nodes.push(TextNode {
                            offset,
                            font: run_font,
                            style: run_style.clone(),
                            site: TextSite::Existing(opening),
                            inner,
                            text,
                            space,
                        });
                    }
                    if tag == b"numPr"
                        && stack.len() == *depth + 2
                        && stack.last().is_some_and(|s| s == b"pPr")
                    {
                        p.clause.end_numbering();
                    }
                    if stack.len() == *depth {
                        p.span.end = end;
                        if !p.images.is_empty() && !p.editable() {
                            p.nodes.retain(|n| !n.is_insertion());
                        }
                        paras.push(active.take().unwrap().1);
                    }
                }
            }
            Event::DocType(_) => {
                return Err(invalid(crate::i18n::tr("不支持带 DTD 的 Office XML")));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !body || !stack.is_empty() {
        return Err(invalid(crate::i18n::tr("正文 XML 不完整")));
    }
    if sections.last().is_none_or(|s| s.end < paras.len()) {
        sections.push(PrintSection {
            end: paras.len(),
            ..Default::default()
        });
    }
    Ok(ParsedBody {
        has_comments,
        text_changes,
        rows,
        paragraphs: paras,
        sections,
        grids,
        print_issue,
    })
}

//! Per-occurrence DrawingML replacements. Layout and the original OPC parts stay intact.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Read, Write},
};
use tempfile::NamedTempFile;
use zip::ZipArchive;

const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

/// Use a sibling text run so independent Word readers see the text as well as
/// the drawing. Split a run only when the anchor lies between its children.
pub(super) fn insert_text_run(
    xml: &str,
    prefix: &Range<usize>,
    site: usize,
    value: &str,
) -> io::Result<(Range<usize>, String)> {
    let opening = &xml[prefix.clone()];
    let run = opening
        .strip_prefix('<')
        .and_then(|s| s.split(|ch: char| ch.is_whitespace() || ch == '>').next())
        .ok_or_else(|| invalid(crate::i18n::tr("图片所属的文字段无效")))?;
    let close = format!("</{run}>");
    let text_tag = run
        .rsplit_once(':')
        .map_or_else(|| "t".to_string(), |(ns, _)| format!("{ns}:t"));
    let value = partial_escape(value);
    let text = format!(r#"{opening}<{text_tag} xml:space="preserve">{value}</{text_tag}>{close}"#);
    if xml[prefix.end..site].trim().is_empty() {
        return Ok((prefix.start..prefix.start, text));
    }
    let after = xml[site..].trim_start();
    if after.starts_with(&close) {
        let pos = xml.len() - after.len() + close.len();
        return Ok((pos..pos, text));
    }
    Ok((site..site, format!("{close}{text}{opening}")))
}

#[derive(Clone)]
pub struct WordPictureFile {
    bytes: Arc<[u8]>,
    digest: String,
    ext: &'static str,
}

impl WordPictureFile {
    /// Fully decode before changing a document. The compressed original is used on export.
    pub fn open(path: &Path) -> io::Result<Self> {
        if !path.metadata()?.is_file() {
            return Err(invalid(crate::i18n::tr("图片必须是本地文件")));
        }
        let bytes = fs::read(path)?;
        let reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
        let ext = match reader.format() {
            Some(image::ImageFormat::Png) => "png",
            Some(image::ImageFormat::Jpeg) => "jpeg",
            _ => return Err(invalid(crate::i18n::tr("请选择 PNG 或 JPEG 图片"))),
        };
        reader.decode().map_err(invalid)?;
        Ok(Self {
            digest: crate::file_snapshot::hex_digest(&Sha256::digest(&bytes).into()),
            bytes: bytes.into(),
            ext,
        })
    }
}

#[derive(Default)]
pub(super) struct Pictures {
    // Supported structural edits never copy or remove a drawing. Its ordinal
    // therefore survives edits to preceding paragraphs, rows and text runs.
    files: BTreeMap<usize, WordPictureFile>,
    ids: BTreeMap<usize, String>,
    revision: u64,
}
impl Pictures {
    pub(super) fn digests(&self) -> BTreeMap<usize, String> {
        self.files
            .iter()
            .map(|(i, f)| (*i, f.digest.clone()))
            .collect()
    }
}

pub(super) struct PictureChange {
    pub paragraph: usize,
    ordinal: usize,
    file: Option<WordPictureFile>,
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub enum WordPictureKey {
    Original([u8; 32], String),
    Replacement(String),
}

#[derive(Clone)]
enum PictureContent {
    Original(Package, String),
    Replacement(WordPictureFile),
}

#[derive(Clone)]
pub struct WordPictureSource(PictureContent);

impl WordPictureSource {
    pub fn key(&self) -> WordPictureKey {
        match &self.0 {
            PictureContent::Original(pkg, id) => {
                WordPictureKey::Original(pkg.digests().0, id.clone())
            }
            PictureContent::Replacement(file) => WordPictureKey::Replacement(file.digest.clone()),
        }
    }

    pub fn read(&self, max_bytes: u64) -> io::Result<Arc<[u8]>> {
        match &self.0 {
            PictureContent::Replacement(file) => {
                if file.bytes.len() as u64 > max_bytes {
                    return Err(invalid(crate::i18n::tr("图片超过预览读取预算")));
                }
                Ok(file.bytes.clone())
            }
            PictureContent::Original(pkg, id) => {
                let mut archive = ZipArchive::new(pkg.open_snapshot()?)?;
                let parts =
                    pkg.part_targets(&mut archive, &BTreeMap::from([(id.as_str(), "image")]))?;
                let part = archive.by_name(&parts[id])?;
                if part.size() > max_bytes {
                    return Err(invalid(crate::i18n::tr("图片超过预览读取预算")));
                }
                let mut bytes = Vec::new();
                part.take(max_bytes.saturating_add(1))
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > max_bytes {
                    return Err(invalid(crate::i18n::tr("图片超过预览读取预算")));
                }
                Ok(bytes.into())
            }
        }
    }
}

impl WordParagraph {
    /// Byte positions in the displayed text. Literal object characters and protected drawings
    /// can coexist with supported pictures in an unedited paragraph.
    pub fn inline_picture_offsets(&self, text: &str) -> Vec<usize> {
        if text == self.original.as_str() {
            return self.images.keys().copied().collect();
        }
        let markers: Vec<_> = text.match_indices('\u{fffc}').map(|(i, _)| i).collect();
        if self.editable() && markers.len() == self.images.len() {
            markers
        } else {
            vec![]
        }
    }
    pub fn inline_picture_count(&self) -> usize {
        self.images.len()
    }
    pub fn inline_picture(&self, n: usize) -> Option<(&str, f64, f64)> {
        let p = self.images.values().nth(n)?;
        Some((&p.label, p.image.width, p.image.height))
    }
}

impl WordDocument {
    pub fn picture_revision(&self) -> u64 {
        self.pictures.revision
    }

    fn picture_at(&self, paragraph: usize, n: usize) -> io::Result<(usize, &EmbeddedPicture)> {
        let pic = self
            .paragraphs
            .get(paragraph)
            .and_then(|p| p.images.values().nth(n))
            .ok_or_else(|| invalid(crate::i18n::tr("未找到所选的行内图片")))?;
        Ok((pic.ordinal, pic))
    }
    fn source_picture(&self, pic: &EmbeddedPicture) -> io::Result<Vec<u8>> {
        let id = pic.image.id.as_str();
        let parts = self.package.targets(&BTreeMap::from([(id, "image")]))?;
        let mut archive = ZipArchive::new(self.package.open_snapshot()?)?;
        let mut bytes = Vec::new();
        archive.by_name(&parts[id])?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    /// Capture the media version independently of subsequent edits or a file rename.
    pub fn inline_picture_source(
        &self,
        paragraph: usize,
        n: usize,
    ) -> io::Result<WordPictureSource> {
        let (ordinal, pic) = self.picture_at(paragraph, n)?;
        Ok(if let Some(file) = self.pictures.files.get(&ordinal) {
            WordPictureSource(PictureContent::Replacement(file.clone()))
        } else {
            WordPictureSource(PictureContent::Original(
                self.package.clone(),
                pic.image.id.clone(),
            ))
        })
    }

    pub fn inline_picture_loader(
        &self,
        paragraph: usize,
        n: usize,
    ) -> io::Result<impl FnOnce() -> io::Result<Arc<[u8]>> + Send + 'static> {
        let source = self.inline_picture_source(paragraph, n)?;
        Ok(move || source.read(u64::MAX))
    }

    pub fn replace_inline_picture(
        &mut self,
        paragraph: usize,
        n: usize,
        file: WordPictureFile,
    ) -> io::Result<bool> {
        if !self.can_style(paragraph) {
            return Err(invalid(crate::i18n::tr("此段落含保护或修订，无法替换图片")));
        }
        let (ordinal, pic) = self.picture_at(paragraph, n)?;
        let current = self.pictures.files.get(&ordinal);
        if current.is_some_and(|f| f.digest == file.digest) {
            return Ok(false);
        }
        let original = self.source_picture(pic)?;
        let file = (original.as_slice() != file.bytes.as_ref()).then_some(file);
        if file.is_none() && current.is_none() {
            return Ok(false);
        }
        self.commit_picture(PictureChange {
            paragraph,
            ordinal,
            file,
        })?;
        Ok(true)
    }

    pub(super) fn apply_picture(
        &mut self,
        s: &PictureChange,
    ) -> io::Result<(usize, PictureChange)> {
        let mut next = self.pictures.files.clone();
        let prev = match &s.file {
            Some(f) => next.insert(s.ordinal, f.clone()),
            None => next.remove(&s.ordinal),
        };
        self.install_pictures(next)?;
        Ok((
            s.paragraph,
            PictureChange {
                paragraph: s.paragraph,
                ordinal: s.ordinal,
                file: prev,
            },
        ))
    }

    fn install_pictures(&mut self, files: BTreeMap<usize, WordPictureFile>) -> io::Result<()> {
        let mut ids = BTreeMap::new();
        let mut overlay = BTreeMap::new();
        if !files.is_empty() {
            let rel_name = self.package.relationships_name();
            let mut rels = self.package.read_xml(&rel_name)?;
            let mut types = self.package.read_xml("[Content_Types].xml")?;
            let (at_rel, mut used_ids) =
                insertion_point(&rels, RELS, b"Relationships", b"Relationship", b"Id")?;
            let (at_type, existing_types) =
                insertion_point(&types, TYPES, b"Types", b"Override", b"PartName")?;
            let archive = ZipArchive::new(self.package.open_snapshot()?)?;
            let mut names: BTreeSet<_> = archive
                .file_names()
                .map(str::to_ascii_lowercase)
                .chain(
                    existing_types
                        .iter()
                        .map(|n| n.trim_start_matches('/').to_ascii_lowercase()),
                )
                .collect();
            let dir = self
                .package
                .main_name()
                .rsplit_once('/')
                .map_or("", |(dir, _)| dir);
            let mut rel_entries = String::new();
            let mut type_entries = String::new();
            let mut media = BTreeMap::new();
            let mut references = BTreeMap::new();
            for (p, pic) in self
                .paragraphs
                .iter()
                .flat_map(|p| p.images.values().map(move |pic| (p, pic)))
            {
                let ordinal = pic.ordinal;
                let Some(file) = files.get(&ordinal) else {
                    continue;
                };
                let target = media.entry(&file.digest).or_insert_with(|| {
                    let (target, part) = media_names(dir, file, &mut names);
                    let escaped = quick_xml::escape::escape(&part);
                    let mime = file.ext;
                    type_entries.push_str(&format!(
                        r#"<Override xmlns="{TYPES}" PartName="/{escaped}" ContentType="image/{mime}"/>"#
                    ));
                    overlay.insert(part, file.bytes.clone());
                    target
                });
                let id = references.entry((&file.digest, p.strict)).or_insert_with(|| {
                    let mut n = ordinal + 1;
                    let id = loop {
                        let candidate = format!("rIdTitoraPicture{n}");
                        if used_ids.insert(candidate.clone()) {
                            break candidate;
                        }
                        n += 1;
                    };
                    let ns = if p.strict {
                        "http://purl.oclc.org/ooxml/officeDocument/relationships"
                    } else {
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                    };
                    rel_entries.push_str(&format!(
                        r#"<Relationship xmlns="{RELS}" Id="{id}" Type="{ns}/image" Target="{target}"/>"#
                    ));
                    id
                });
                ids.insert(ordinal, id.clone());
            }
            if ids.len() != files.len() {
                return Err(invalid(crate::i18n::tr("图片草稿位置超出正文")));
            }
            rels.insert_str(at_rel, &rel_entries);
            types.insert_str(at_type, &type_entries);
            overlay.insert(rel_name, rels.into_bytes().into());
            overlay.insert("[Content_Types].xml".into(), types.into_bytes().into());
        }
        self.package.overlay = Arc::new(overlay);
        self.pictures = Pictures {
            files,
            ids,
            revision: self.pictures.revision.wrapping_add(1),
        };
        Ok(())
    }
    pub(super) fn patch_picture_references(&self, edits: &mut Vec<(Range<usize>, String)>) {
        if self.pictures.ids.is_empty() {
            return;
        }
        for pic in self.paragraphs.iter().flat_map(|p| p.images.values()) {
            if let Some(id) = self.pictures.ids.get(&pic.ordinal) {
                edits.push((pic.embed.clone(), id.clone()));
            }
        }
    }
    pub(crate) fn checkpoint_pictures(&self, slot: &Path) -> io::Result<()> {
        for file in self.pictures.files.values() {
            let path = slot.with_extension(format!("wordimage-{}", file.digest));
            if !path.try_exists()? {
                let mut tmp = NamedTempFile::new_in(
                    slot.parent()
                        .ok_or_else(|| invalid(crate::i18n::tr("缺少草稿目录")))?,
                )?;
                tmp.write_all(&file.bytes)?;
                tmp.as_file().sync_all()?;
                if let Err(e) = tmp.persist_noclobber(&path)
                    && e.error.kind() != io::ErrorKind::AlreadyExists
                {
                    return Err(e.error);
                }
            }
        }
        Ok(())
    }
    pub(super) fn restore_pictures(
        &mut self,
        base: &Path,
        assets: BTreeMap<usize, String>,
    ) -> io::Result<()> {
        if assets.is_empty() {
            return Ok(());
        }
        let mut files = BTreeMap::new();
        let mut cache = BTreeMap::<String, WordPictureFile>::new();
        let mut positions = self
            .paragraphs
            .iter()
            .enumerate()
            .flat_map(|(i, p)| p.images.values().map(move |pic| (i, pic)));
        for (ordinal, hash) in assets {
            if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(invalid(crate::i18n::tr("图片草稿标识无效")));
            }
            let (i, _) = positions
                .find(|(_, pic)| pic.ordinal == ordinal)
                .ok_or_else(|| invalid(crate::i18n::tr("图片草稿位置无效")))?;
            if !self.can_style(i) {
                return Err(invalid(crate::i18n::tr("草稿包含受保护图片")));
            }
            if !cache.contains_key(&hash) {
                let file =
                    WordPictureFile::open(&base.with_extension(format!("wordimage-{hash}")))?;
                if file.digest != hash {
                    return Err(invalid(crate::i18n::tr("恢复图片与草稿摘要不符")));
                }
                cache.insert(hash.clone(), file);
            }
            files.insert(ordinal, cache[&hash].clone());
        }
        self.install_pictures(files)
    }
}

fn media_names(dir: &str, file: &WordPictureFile, used: &mut BTreeSet<String>) -> (String, String) {
    let stem = format!("media/titora-{}", file.digest);
    let mut index = 0;
    loop {
        let suffix = if index == 0 {
            String::new()
        } else {
            format!("-{index}")
        };
        let target = format!("{stem}{suffix}.{}", file.ext);
        let part = if dir.is_empty() {
            target.clone()
        } else {
            format!("{dir}/{target}")
        };
        if used.insert(part.to_ascii_lowercase()) {
            return (target, part);
        }
        index += 1;
    }
}

// Keep comments, extension nodes and prefixes in OPC metadata byte-for-byte.
// New children declare their own namespace, including for prefixed roots.
fn insertion_point(
    xml: &str,
    namespace: &str,
    root: &[u8],
    child: &[u8],
    key: &[u8],
) -> io::Result<(usize, BTreeSet<String>)> {
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0;
    let mut values = BTreeSet::new();
    loop {
        let at = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        let start = matches!(event, Event::Start(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if depth == 0
                    && (!ns_is(&ns, namespace.as_bytes()) || e.local_name().as_ref() != root)
                {
                    return Err(invalid(crate::i18n::tr("Office 部件清单根元素无效")));
                }
                if depth == 1
                    && ns_is(&ns, namespace.as_bytes())
                    && e.local_name().as_ref() == child
                    && let Some(value) = attr(&e, key)?
                {
                    values.insert(value);
                }
                if start {
                    depth += 1;
                }
            }
            Event::End(_) if depth == 1 => return Ok((at, values)),
            Event::End(_) if depth > 1 => depth -= 1,
            Event::End(_) => return Err(invalid(crate::i18n::tr("Office 部件清单结束标签无效"))),
            Event::Eof | Event::DocType(_) => {
                return Err(invalid(crate::i18n::tr("Office 部件清单不完整")));
            }
            _ => {}
        }
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
impl WordDocument {
    // On this print-only revision, replace each relationship ID with its ZIP member.
    // Word assigns IDs independently in each part, even when two images share a page.
    pub(crate) fn resolve_print_pictures(
        &mut self,
        archive: &mut ZipArchive<std::fs::File>,
        appendix: Option<&super::comments::Appendix>,
    ) -> io::Result<()> {
        let in_comment =
            |pic: &EmbeddedPicture| appendix.is_some_and(|a| a.span.contains(&pic.embed.start));
        let mut needed = [BTreeMap::new(), BTreeMap::new()];
        for pic in self.paragraphs.iter().flat_map(|p| p.images.values()) {
            needed[usize::from(in_comment(pic))].insert(pic.image.id.as_str(), "image");
        }
        let mut paths = [BTreeMap::new(), BTreeMap::new()];
        for (i, ids) in needed.into_iter().enumerate() {
            if ids.is_empty() {
                continue;
            }
            let owner = if i == 1 {
                &appendix.expect("comment range already matched").source
            } else {
                self.package.main_name()
            };
            paths[i] = self
                .package
                .part_targets_from(owner, archive, &ids)
                .map_err(|err| {
                    if i == 1 {
                        invalid(crate::ui_format!(
                            "无法读取批注图片关系：{err}",
                            "Could not read comment image relationship: {err}"
                        ))
                    } else {
                        err
                    }
                })?;
        }
        for pic in self
            .paragraphs
            .iter_mut()
            .flat_map(|p| p.images.values_mut())
        {
            pic.image.id = paths[usize::from(in_comment(pic))][&pic.image.id].clone();
        }
        Ok(())
    }
}

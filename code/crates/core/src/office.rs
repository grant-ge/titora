//! OPC package access. Only the edited XML part is recompressed.
use crate::file_snapshot::digest;
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, btree_map::Entry},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
use tempfile::NamedTempFile;
use zip::{ZipArchive, ZipWriter};

pub(crate) fn invalid(msg: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

pub(crate) fn attr(element: &BytesStart<'_>, key: &[u8]) -> io::Result<Option<String>> {
    element
        .try_get_attribute(key)
        .map_err(invalid)?
        .map(|value| {
            value
                .unescape_value()
                .map(|s| s.into_owned())
                .map_err(invalid)
        })
        .transpose()
}

pub(crate) fn ns_is(ns: &ResolveResult<'_>, uri: &[u8]) -> bool {
    matches!(ns,ResolveResult::Bound(name) if name.as_ref()==uri)
}

fn xml(archive: &mut ZipArchive<File>, name: &str) -> io::Result<String> {
    xml_checked(archive, name, &|| Ok(()))
}

fn xml_checked(
    archive: &mut ZipArchive<File>,
    path: &str,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<String> {
    const XML_LIMIT: u64 = 128 << 20;
    let entry = archive.by_name(path)?;
    if entry.size() > XML_LIMIT {
        return Err(invalid("Office XML exceeds 128 MiB"));
    }
    let bytes = read_part_checked(entry.take(XML_LIMIT + 1), check)?;
    if bytes.len() as u64 > XML_LIMIT {
        return Err(invalid("Office XML exceeds 128 MiB"));
    }
    String::from_utf8(bytes).map_err(invalid)
}

pub(crate) fn read_part_checked(
    mut entry: impl Read,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        check()?;
        match entry.read(&mut chunk) {
            Ok(0) => break,
            Ok(len) => {
                if bytes.len() + len > 256 << 20 {
                    return Err(invalid("Document part exceeds 256 MiB"));
                }
                bytes.extend_from_slice(&chunk[..len]);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(bytes)
}

pub(crate) fn main_part(rels: &str, editing: bool) -> io::Result<String> {
    let mut reader = NsReader::from_str(rels);
    let mut found = None;
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        match event {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == b"Relationship"
                    && ns_is(
                        &ns,
                        b"http://schemas.openxmlformats.org/package/2006/relationships",
                    ) =>
            {
                let kind = attr(&e, b"Type")?.unwrap_or_default();
                if editing
                    && kind
                        == "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin"
                {
                    return Err(invalid(crate::i18n::tr("修改将使数字签名失效")));
                }
                if !matches!(
                    kind.as_str(),
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
                        | "http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument"
                ) {
                    continue;
                }
                if attr(&e, b"TargetMode")?.is_some_and(|mode| mode != "Internal")
                    || found.is_some()
                {
                    return Err(invalid(crate::i18n::tr("正文部件关系无效")));
                }
                let target = attr(&e, b"Target")?
                    .ok_or_else(|| invalid(crate::i18n::tr("正文部件缺少路径")))?;
                let name = target.strip_prefix('/').unwrap_or(&target);
                if name.contains(['\\', '#', '?'])
                    || name.split('/').any(|part| matches!(part, "" | "." | ".."))
                {
                    return Err(invalid(crate::i18n::tr("不支持的正文部件路径")));
                }
                found = Some(name.to_owned());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    found.ok_or_else(|| invalid(crate::i18n::tr("未找到 Office 正文部件")))
}

pub(crate) fn related_path(e: &BytesStart<'_>, directory: &str) -> io::Result<String> {
    if attr(e, b"TargetMode")?.is_some_and(|m| m != "Internal") {
        return Err(invalid(crate::i18n::tr("不支持外部关联部件")));
    }
    let raw = attr(e, b"Target")?.ok_or_else(|| invalid(crate::i18n::tr("关联部件缺少路径")))?;
    if raw.contains(['#', '?', '\\']) {
        return Err(invalid(crate::i18n::tr("不支持的关联部件路径")));
    }
    let mut segments = Vec::new();
    if !raw.starts_with('/') && !directory.is_empty() {
        segments.extend(directory.split('/'));
    }
    for step in raw.trim_start_matches('/').split('/') {
        match step {
            "." => {}
            ".." => {
                segments
                    .pop()
                    .ok_or_else(|| invalid(crate::i18n::tr("关联部件超出包根目录")))?;
            }
            "" => return Err(invalid(crate::i18n::tr("关联部件路径无效"))),
            name => segments.push(name),
        }
    }
    Ok(segments.join("/"))
}

pub(crate) fn check_type(xml: &str, main: &str, expected: &str) -> io::Result<()> {
    let name = format!("/{main}");
    let extension = main
        .rsplit('/')
        .next()
        .and_then(|part| part.rsplit_once('.'))
        .map(|(_, ext)| ext);
    let mut default_matches = false;
    let mut reader = NsReader::from_str(xml);
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
        match event {
            Event::Empty(e) | Event::Start(e)
                if ns_is(
                    &ns,
                    b"http://schemas.openxmlformats.org/package/2006/content-types",
                ) =>
            {
                match e.local_name().as_ref() {
                    b"Override" if attr(&e, b"PartName")?.as_deref() == Some(&name) => {
                        default_matches = attr(&e, b"ContentType")?.as_deref() == Some(expected);
                        break;
                    }
                    b"Default"
                        if attr(&e, b"Extension")?.zip(extension).is_some_and(
                            |(candidate, ext)| candidate.eq_ignore_ascii_case(ext),
                        ) =>
                    {
                        default_matches = attr(&e, b"ContentType")?.as_deref() == Some(expected);
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if default_matches {
        Ok(())
    } else {
        Err(invalid(crate::i18n::tr("文件类型与正文部件不符")))
    }
}

#[derive(Clone)]
pub(crate) struct Package {
    pub(crate) path: PathBuf,
    baseline: [u8; 32],
    snapshot_digest: [u8; 32],
    snapshot: std::sync::Arc<NamedTempFile>,
    main: String,
    // Immutable additions/overrides, shared by captured exports. The recovery
    // base remains the byte-for-byte original archive.
    pub(crate) overlay: std::sync::Arc<BTreeMap<String, std::sync::Arc<[u8]>>>,
}

impl Package {
    pub(crate) fn open_checked(
        path: &Path,
        content_type: &str,
        check: &dyn Fn() -> io::Result<()>,
        snapshot_directory: Option<&Path>,
    ) -> io::Result<(Self, String)> {
        let path = path.canonicalize()?;
        const ARCHIVE_LIMIT: u64 = 1 << 30;
        let source = crate::external::open_regular(&path)?;
        if source.metadata()?.len() > ARCHIVE_LIMIT {
            return Err(invalid("Office archive exceeds 1 GiB"));
        }
        let (snapshot, baseline) = crate::file_snapshot::capture_with_check(
            source.take(ARCHIVE_LIMIT + 1),
            check,
            snapshot_directory,
        )?;
        if snapshot.as_file().metadata()?.len() > ARCHIVE_LIMIT {
            return Err(invalid("Office archive exceeds 1 GiB"));
        }
        let mut archive = ZipArchive::new(snapshot.reopen()?)?;
        if archive.len() > 65_536 {
            return Err(invalid("Too many Office package parts"));
        }
        let mut total = 0u64;
        for i in 0..archive.len() {
            check()?;
            let part = archive.by_index_raw(i)?;
            total = total.saturating_add(part.size());
            if part.size() > 256 << 20 || total > 2 << 30 {
                return Err(invalid("Office package exceeds the expansion budget"));
            }
        }
        if archive
            .file_names()
            .any(|name| name.to_ascii_lowercase().starts_with("_xmlsignatures/"))
        {
            return Err(invalid(crate::i18n::tr(
                "修改将使数字签名失效，此版本暂不编辑已签名文件",
            )));
        }
        let main = main_part(&xml(&mut archive, "_rels/.rels")?, true)?;
        check_type(
            &xml(&mut archive, "[Content_Types].xml")?,
            &main,
            content_type,
        )?;
        let body = xml_checked(&mut archive, &main, check)?;
        Ok((
            Self {
                path,
                baseline,
                snapshot_digest: baseline,
                overlay: Default::default(),
                snapshot: snapshot.into(),
                main,
            },
            body,
        ))
    }

    pub(crate) fn related_xml(
        &self,
        transitional: &str,
        strict: &str,
    ) -> io::Result<Option<String>> {
        Ok(self
            .named_related_xml(transitional, strict)?
            .map(|(_, xml)| xml))
    }
    pub(crate) fn named_related_xml(
        &self,
        transitional: &str,
        strict: &str,
    ) -> io::Result<Option<(String, String)>> {
        self.named_related_xml_checked(transitional, strict, &|| Ok(()))
    }
    pub(crate) fn named_related_xml_checked(
        &self,
        transitional: &str,
        strict: &str,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Option<(String, String)>> {
        let mut archive = ZipArchive::new(self.snapshot.reopen()?)?;
        let mut target = None;
        self.visit_relationships(&mut archive, |e, dir| {
            if attr(e, b"Type")?.is_some_and(|k| k == transitional || k == strict) {
                if target.is_some() {
                    return Err(invalid(crate::i18n::tr("关联部件关系重复")));
                }
                target = Some(related_path(e, dir)?);
            }
            Ok(())
        })?;
        target
            .map(|name| Ok((name.clone(), xml_checked(&mut archive, &name, check)?)))
            .transpose()
    }

    pub(crate) fn load_parts<T>(
        &self,
        ids: &BTreeMap<&str, &str>,
        check: &dyn Fn() -> io::Result<()>,
        decode: impl Fn(&str, &[u8]) -> io::Result<T>,
    ) -> io::Result<BTreeMap<String, Rc<T>>> {
        let mut loaded = BTreeMap::new();
        if ids.is_empty() {
            return Ok(loaded);
        }
        let mut archive = ZipArchive::new(self.snapshot.reopen()?)?;
        let targets = self.part_targets(&mut archive, ids)?;
        let mut cache: BTreeMap<(String, &str), Rc<T>> = BTreeMap::new();
        for (id, path) in targets {
            let image = match cache.entry((path, ids[id.as_str()])) {
                Entry::Occupied(existing) => existing.get().clone(),
                Entry::Vacant(slot) => {
                    let bytes =
                        read_part_checked(self.open_part(&mut archive, &slot.key().0)?, check)?;
                    check()?;
                    let part = decode(slot.key().1, &bytes)?;
                    slot.insert(Rc::new(part)).clone()
                }
            };
            loaded.insert(id, image);
        }
        Ok(loaded)
    }

    pub(crate) fn part_targets(
        &self,
        archive: &mut ZipArchive<File>,
        ids: &BTreeMap<&str, &str>,
    ) -> io::Result<BTreeMap<String, String>> {
        self.part_targets_from(&self.main, archive, ids)
    }

    pub(crate) fn part_targets_from(
        &self,
        owner: &str,
        archive: &mut ZipArchive<File>,
        ids: &BTreeMap<&str, &str>,
    ) -> io::Result<BTreeMap<String, String>> {
        let mut targets = BTreeMap::new();
        self.visit_part_relationships(owner, archive, |e, dir| {
            let Some(id) = attr(e, b"Id")?.filter(|v| ids.contains_key(v.as_str())) else {
                return Ok(());
            };
            let expected = ids[id.as_str()];
            let kind = attr(e, b"Type")?.unwrap_or_default();
            if kind
                .strip_prefix(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/",
                )
                .or_else(|| {
                    kind.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/")
                })
                != Some(expected)
            {
                return Err(invalid(crate::i18n::tr("关联部件类型错误")));
            }
            if targets.insert(id, related_path(e, dir)?).is_some() {
                return Err(invalid(crate::i18n::tr("关联部件标识重复")));
            }
            Ok(())
        })?;
        if targets.len() != ids.len() {
            return Err(invalid(crate::i18n::tr("未找到文档引用的部件")));
        }
        Ok(targets)
    }

    pub(crate) fn targets(
        &self,
        ids: &BTreeMap<&str, &str>,
    ) -> io::Result<BTreeMap<String, String>> {
        self.part_targets(&mut ZipArchive::new(self.snapshot.reopen()?)?, ids)
    }
    pub(crate) fn open_part<'a>(
        &self,
        archive: &'a mut ZipArchive<File>,
        name: &str,
    ) -> io::Result<Box<dyn Read + 'a>> {
        if let Some(bytes) = self.overlay.get(name) {
            Ok(Box::new(io::Cursor::new(bytes.clone())))
        } else {
            Ok(Box::new(archive.by_name(name)?))
        }
    }
    pub(crate) fn read_xml(&self, path: &str) -> io::Result<String> {
        xml(&mut ZipArchive::new(self.snapshot.reopen()?)?, path)
    }
    pub(crate) fn read_xml_checked(
        &self,
        path: &str,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<String> {
        let mut archive = ZipArchive::new(self.snapshot.reopen()?)?;
        xml_checked(&mut archive, path, check)
    }
    pub(crate) fn main_name(&self) -> &str {
        &self.main
    }

    pub(crate) fn visit_relationships(
        &self,
        archive: &mut ZipArchive<File>,
        visit: impl FnMut(&BytesStart<'_>, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        self.visit_part_relationships(&self.main, archive, visit)
    }

    fn visit_part_relationships(
        &self,
        owner: &str,
        archive: &mut ZipArchive<File>,
        mut visit: impl FnMut(&BytesStart<'_>, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        let directory = owner.rsplit_once('/').map_or("", |(dir, _)| dir);
        let rels = Self::relationships_for(owner);
        if archive.index_for_name(&rels).is_none() {
            return Ok(());
        }
        let data = if let Some(bytes) = self.overlay.get(&rels) {
            Cow::Borrowed(std::str::from_utf8(bytes).map_err(invalid)?)
        } else {
            Cow::Owned(xml(archive, &rels)?)
        };
        let mut reader = NsReader::from_str(&data);
        loop {
            let (ns, event) = reader.read_resolved_event().map_err(invalid)?;
            match event {
                Event::Empty(e) | Event::Start(e)
                    if e.local_name().as_ref() == b"Relationship"
                        && ns_is(
                            &ns,
                            b"http://schemas.openxmlformats.org/package/2006/relationships",
                        ) =>
                {
                    visit(&e, directory)?;
                }
                Event::Eof => return Ok(()),
                _ => {}
            }
        }
    }

    pub(crate) fn relationships_name(&self) -> String {
        Self::relationships_for(&self.main)
    }

    fn relationships_for(owner: &str) -> String {
        let (directory, filename) = owner.rsplit_once('/').unwrap_or(("", owner));
        if directory.is_empty() {
            format!("_rels/{filename}.rels")
        } else {
            format!("{directory}/_rels/{filename}.rels")
        }
    }

    pub(crate) fn open_snapshot(&self) -> io::Result<File> {
        self.snapshot.reopen()
    }

    pub(crate) fn copy_snapshot(&self, writer: &mut impl Write) -> io::Result<()> {
        io::copy(&mut self.snapshot.reopen()?, writer)?;
        Ok(())
    }

    pub(crate) fn digests(&self) -> ([u8; 32], [u8; 32]) {
        (self.snapshot_digest, self.baseline)
    }

    pub(crate) fn restore_identity(
        &mut self,
        path: PathBuf,
        baseline: [u8; 32],
        expected: [u8; 32],
    ) -> io::Result<()> {
        if self.snapshot_digest != expected {
            return Err(invalid(crate::i18n::tr("恢复副本内容与草稿不匹配")));
        }
        self.path = path;
        self.baseline = baseline;
        Ok(())
    }

    pub(crate) fn follow_identity(&mut self, source: &Self) {
        self.path.clone_from(&source.path);
        self.baseline = source.baseline;
    }

    pub(crate) fn snapshot_size(&self) -> usize {
        self.snapshot
            .as_file()
            .metadata()
            .map(|m| m.len() as usize)
            .unwrap_or(32 * 1024 * 1024)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn write(&mut self, target: &Path, body: &[u8], replace: bool) -> io::Result<()> {
        let main = self.main.clone();
        self.write_parts(target, replace, None, |name, _| {
            Ok((name == main).then_some(Cow::Borrowed(body)))
        })
    }
    pub(crate) fn write_parts<'a>(
        &mut self,
        target: &Path,
        replace: bool,
        omitted: Option<&str>,
        mut transform: impl FnMut(&str, &mut ZipArchive<File>) -> io::Result<Option<Cow<'a, [u8]>>>,
    ) -> io::Result<()> {
        let mut input = ZipArchive::new(self.snapshot.reopen()?)?;
        let mut staged = NamedTempFile::new_in(
            target
                .parent()
                .ok_or_else(|| invalid(crate::i18n::tr("缺少目标目录")))?,
        )?;
        {
            let mut output = ZipWriter::new(staged.as_file_mut());
            output.set_raw_comment(input.comment().into());
            for i in 0..input.len() {
                let name = input.by_index_raw(i)?.name().to_owned();
                if omitted == Some(&name) {
                    continue;
                }
                let changed = transform(&name, &mut input)?;
                let part = input.by_index_raw(i)?;
                if let Some(bytes) = changed {
                    output.start_file(name, part.options())?;
                    output.write_all(&bytes)?;
                } else if let Some(bytes) = self.overlay.get(&name) {
                    output.start_file(name, part.options())?;
                    output.write_all(bytes)?;
                } else {
                    output.raw_copy_file(part)?;
                }
            }
            for (name, bytes) in self
                .overlay
                .iter()
                .filter(|(name, _)| input.index_for_name(name).is_none())
            {
                output.start_file(name, zip::write::SimpleFileOptions::default())?;
                output.write_all(bytes)?;
            }
            output.finish()?;
        }
        drop(input);
        if replace {
            let permissions = fs::metadata(target)?.permissions();
            if permissions.readonly() {
                return Err(io::Error::other(crate::i18n::tr("文件为只读")));
            }
            staged.as_file().set_permissions(permissions)?;
        }
        staged.as_file().sync_all()?;
        let next = digest(staged.as_file_mut())?;
        if replace {
            if digest(&mut crate::external::open_regular(target)?)? != self.baseline {
                return Err(io::Error::other(crate::i18n::tr("保存期间原件已更改")));
            }
            staged.persist(target)?;
        } else {
            staged.persist_noclobber(target)?;
        }
        self.baseline = next;
        self.path = target.to_owned();
        Ok(())
    }
}

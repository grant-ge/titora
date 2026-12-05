//! Convert an immutable revision of a Word package to Markdown and local media.
mod notices;
mod render;
pub(crate) mod structure;
pub(crate) mod xml;
use crate::{
    WordDocument, is_markdown,
    office::{Package, attr, invalid, related_path},
    word::WordBodyRevision,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use url::Url;
use zip::ZipArchive;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum MarkdownListMode {
    #[default]
    Preserve,
    Bullets,
}
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum MarkdownTableMode {
    #[default]
    Pipe,
    Rows,
}
#[derive(Clone, Default)]
pub struct MarkdownExportOptions {
    /// Parent directory for a new <output stem>.media folder; defaults to the output directory.
    pub media_parent: Option<PathBuf>,
    pub lists: MarkdownListMode,
    pub tables: MarkdownTableMode,
}
pub struct WordMarkdownExport {
    package: Package,
    revision: WordBodyRevision,
}
impl WordDocument {
    pub fn markdown_export(&self) -> io::Result<WordMarkdownExport> {
        Ok(WordMarkdownExport {
            package: self.package.clone(),
            revision: self.body_revision()?,
        })
    }
}
pub struct PreparedMarkdown {
    file: NamedTempFile,
    target: PathBuf,
    media: PathBuf,
    assets: Vec<(String, NamedTempFile)>,
    warnings: BTreeMap<&'static str, Vec<notices::Locations>>,
}
impl PreparedMarkdown {
    pub fn warnings(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.warnings.keys().copied()
    }
    /// Every affected location in the captured revision, grouped by the conversion's effect.
    pub fn review_notes(&self) -> String {
        use std::fmt::Write;
        let mut notes = String::new();
        for (message, locations) in &self.warnings {
            if !notes.is_empty() {
                notes.push('\n');
            }
            notes.push_str(message);
            notes.push_str(" · ");
            for (i, location) in locations.iter().enumerate() {
                if i != 0 {
                    notes.push('、');
                }
                write!(notes, "{location}").expect("writing a String");
            }
        }
        notes
    }
    pub fn media_directory(&self) -> Option<&Path> {
        (!self.assets.is_empty()).then_some(&self.media)
    }
    /// Publish the Markdown last, after every referenced file has reached its final name.
    pub fn publish(self, cancelled: impl Fn() -> bool) -> io::Result<()> {
        self.publish_with(cancelled, |tmp, path| {
            tmp.persist_noclobber(path)?;
            Ok(())
        })
    }
    pub(crate) fn publish_with(
        self,
        cancelled: impl Fn() -> bool,
        publish: impl FnOnce(NamedTempFile, &Path) -> io::Result<()>,
    ) -> io::Result<()> {
        let check = || check_cancel(&cancelled);
        check()?;
        if self.assets.is_empty() {
            return publish(self.file, &self.target);
        }
        fs::create_dir(&self.media).map_err(|e| {
            io::Error::new(
                e.kind(),
                crate::ui_format!(
                    "无法创建图片目录 {}：{e}",
                    "Could not create image folder {}: {e}",
                    self.media.display()
                ),
            )
        })?;
        let mut created = Vec::new();
        let result = (|| -> io::Result<()> {
            for (name, file) in self.assets {
                check()?;
                let path = self.media.join(name);
                file.persist_noclobber(&path)?;
                created.push(path);
            }
            check()?;
            publish(self.file, &self.target)
        })();
        if result.is_err() {
            for file in created {
                let _ = fs::remove_file(file);
            }
            let _ = fs::remove_dir(&self.media);
        }
        result
    }
}
fn check_cancel(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("Markdown 导出已取消"),
        ))
    } else {
        Ok(())
    }
}
struct Rel {
    kind: String,
    target: String,
    external: bool,
}
#[derive(Clone)]
struct ExportedImage {
    link: String,
    pixels: Option<(u32, u32)>,
}

impl ExportedImage {
    fn matches_extent(&self, cx: u64, cy: u64) -> bool {
        // Word uses 914400 EMUs per inch; Markdown readers use 96 CSS pixels per inch.
        self.pixels.is_some_and(|(w, h)| {
            cx.abs_diff(u64::from(w) * 9525) < 4763 && cy.abs_diff(u64::from(h) * 9525) < 4763
        })
    }
}
struct Media<'a> {
    package: &'a Package,
    archive: ZipArchive<File>,
    rels: HashMap<String, Rel>,
    paths: HashMap<String, ExportedImage>,
    target: Url,
    source: Url,
    output: &'a mut PreparedMarkdown,
    check: &'a dyn Fn() -> io::Result<()>,
}
impl Media<'_> {
    fn image(&mut self, id: &str) -> io::Result<ExportedImage> {
        let rel = self
            .rels
            .get(id)
            .filter(|r| r.kind == "image")
            .ok_or_else(|| invalid(crate::i18n::tr("未找到图片关系")))?;
        if rel.external {
            return Err(invalid(crate::i18n::tr(
                "外部链接图片未嵌入 Word，请先嵌入后导出",
            )));
        }
        if let Some(url) = self.paths.get(&rel.target) {
            return Ok(url.clone());
        }
        let mut src = BufReader::new(self.package.open_part(&mut self.archive, &rel.target)?);
        let sig = src.fill_buf()?;
        let ext = if sig.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if sig.starts_with(&[255, 216, 255]) {
            "jpg"
        } else if sig.starts_with(b"GIF87a") || sig.starts_with(b"GIF89a") {
            "gif"
        } else {
            return Err(invalid(crate::ui_format!(
                "无法导出图片格式：{}",
                "Cannot export image format: {}",
                rel.target
            )));
        };
        let name = format!("image-{}.{}", self.paths.len() + 1, ext);
        let path = self.output.media.join(&name);
        let url =
            Url::from_file_path(path).map_err(|_| invalid(crate::i18n::tr("图片路径无效")))?;
        let link = self
            .target
            .make_relative(&url)
            .unwrap_or_else(|| url.to_string());
        let mut file = NamedTempFile::new_in(
            self.output
                .media
                .parent()
                .ok_or_else(|| invalid(crate::i18n::tr("图片目录无效")))?,
        )?;
        let mut buf = [0; 64 * 1024];
        loop {
            (self.check)()?;
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
        }
        file.as_file().sync_all()?;
        let pixels = image::ImageReader::new(BufReader::new(file.reopen()?))
            .with_guessed_format()?
            .into_dimensions()
            .ok();
        let asset = ExportedImage { link, pixels };
        self.output.assets.push((name, file));
        self.paths.insert(rel.target.clone(), asset.clone());
        Ok(asset)
    }
    fn link(&self, id: &str) -> io::Result<String> {
        let rel = self
            .rels
            .get(id)
            .filter(|r| r.kind == "hyperlink" && r.external)
            .ok_or_else(|| invalid(crate::i18n::tr("无法解析 Word 超链接关系")))?;
        let link = self.source.join(&rel.target).map_err(invalid)?;
        Ok(if link.scheme() == "file" {
            self.target
                .make_relative(&link)
                .unwrap_or_else(|| link.into())
        } else {
            link.into()
        })
    }
}
impl WordMarkdownExport {
    pub fn prepare(
        &self,
        path: &Path,
        options: &MarkdownExportOptions,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<PreparedMarkdown> {
        self.prepare_at(path, options, None, false, cancelled)
    }
    pub(crate) fn prepare_at(
        &self,
        path: &Path,
        options: &MarkdownExportOptions,
        media_path: Option<&Path>,
        replace: bool,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<PreparedMarkdown> {
        let check = || check_cancel(&cancelled);
        check()?;
        if !is_markdown(path) {
            return Err(invalid(crate::i18n::tr("请选择 Markdown 扩展名")));
        }
        let path = std::path::absolute(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| invalid(crate::i18n::tr("缺少输出目录")))?
            .canonicalize()?;
        let target = parent.join(
            path.file_name()
                .ok_or_else(|| invalid(crate::i18n::tr("缺少文件名")))?,
        );
        if !replace && target.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                crate::i18n::tr("Markdown 目标文件已存在"),
            ));
        }
        let mut folder = path.file_stem().unwrap_or_default().to_owned();
        folder.push(".media");
        let media = options
            .media_parent
            .as_deref()
            .unwrap_or(&parent)
            .canonicalize()?
            .join(folder);
        let media = media_path.map(Path::to_owned).unwrap_or(media);
        let mut output = PreparedMarkdown {
            file: NamedTempFile::new_in(&parent)?,
            target: target.clone(),
            media,
            assets: vec![],
            warnings: Default::default(),
        };
        let mut archive = ZipArchive::new(self.package.open_snapshot()?)?;
        let mut rels = HashMap::new();
        self.package.visit_relationships(&mut archive, |e, dir| {
            let ty = attr(e, b"Type")?.unwrap_or_default();
            let kind = ty
                .strip_prefix(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/",
                )
                .or_else(|| {
                    ty.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/")
                });
            if let Some(kind @ ("image" | "hyperlink")) = kind {
                let external = attr(e, b"TargetMode")?.as_deref() == Some("External");
                let target = if external {
                    attr(e, b"Target")?.ok_or_else(|| invalid(crate::i18n::tr("关系缺少目标")))?
                } else {
                    related_path(e, dir)?
                };
                let id = attr(e, b"Id")?.ok_or_else(|| invalid(crate::i18n::tr("关系缺少编号")))?;
                if rels
                    .insert(
                        id,
                        Rel {
                            kind: kind.into(),
                            target,
                            external,
                        },
                    )
                    .is_some()
                {
                    return Err(invalid(crate::i18n::tr("Word 部件关系标识重复")));
                }
            }
            Ok(())
        })?;
        let source = Url::from_file_path(self.package.path())
            .map_err(|_| invalid(crate::i18n::tr("Word 路径无效")))?;
        let target = Url::from_file_path(target)
            .map_err(|_| invalid(crate::i18n::tr("Markdown 路径无效")))?;
        let xml = self.revision.xml();
        let styles = structure::Styles::load(&self.package)?;
        let anchors = render::anchors(&xml, &styles, &check)?;
        let lists = structure::Lists::load(&self.package)?;
        let media = Media {
            package: &self.package,
            archive,
            rels,
            paths: HashMap::new(),
            target,
            source,
            output: &mut output,
            check: &check,
        };
        render::write(&xml, &styles, lists, anchors, options, media, &check)?;
        if !output.assets.is_empty() && output.media.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                crate::ui_format!(
                    "图片目录已存在：{}",
                    "Image folder already exists: {}",
                    output.media.display()
                ),
            ));
        }
        output.file.as_file().sync_all()?;
        check()?;
        Ok(output)
    }
}

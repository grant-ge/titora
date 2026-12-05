//! Export the open Markdown revision as an editable WordprocessingML package.
pub(crate) mod media;
mod package;
pub(crate) mod parser;
mod writer;
use crate::Document;
use package::{HEAD, R, RELS};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufWriter, Read, Seek, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use url::Url;
use zip::{ZipWriter, write::SimpleFileOptions};
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum WordPaper {
    #[default]
    A4,
    Letter,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum WordSpacing {
    #[default]
    Standard,
    Compact,
}
#[derive(Clone, Copy)]
pub struct WordExportOptions {
    pub paper: WordPaper,
    pub margin_mm: u16,
    pub spacing: WordSpacing,
}
impl Default for WordExportOptions {
    fn default() -> Self {
        Self {
            paper: WordPaper::A4,
            margin_mm: 22,
            spacing: WordSpacing::Standard,
        }
    }
}
impl WordExportOptions {
    pub(crate) fn dimensions(self) -> io::Result<(u32, u32, u32)> {
        let (w, h) = match self.paper {
            WordPaper::A4 => (11906, 16838),
            WordPaper::Letter => (12240, 15840),
        };
        let margin = (u32::from(self.margin_mm) * 14400 + 127) / 254;
        if margin * 2 + 1440 > w {
            return Err(io::Error::other(crate::i18n::tr(
                "所选页边距未留下足够的正文宽度",
            )));
        }
        Ok((w, h, margin))
    }
}
pub(crate) fn validate_text(text: &str) -> io::Result<()> {
    if text.chars().any(|ch| {
        matches!(ch, '\u{fffe}' | '\u{ffff}') || (ch < ' ' && !matches!(ch, '\t' | '\r' | '\n'))
    }) {
        return Err(io::Error::other(crate::i18n::tr(
            "正文含无法写入 Word 的控制字符",
        )));
    }
    Ok(())
}
fn zip_entry(zip: &mut ZipWriter<&mut File>, name: &str, bytes: &[u8]) -> io::Result<()> {
    zip.start_file(name, SimpleFileOptions::default())?;
    zip.write_all(bytes)
}
impl Document {
    pub fn export_docx(
        &self,
        text: &str,
        path: &Path,
        options: WordExportOptions,
    ) -> io::Result<()> {
        self.export_docx_cancellable(text, path, options, || false)
    }
    pub fn export_docx_cancellable(
        &self,
        text: &str,
        path: &Path,
        options: WordExportOptions,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<()> {
        self.write_docx_revision(text, path, path, options, cancelled)
    }
    pub(crate) fn write_docx_revision(
        &self,
        text: &str,
        path: &Path,
        logical_path: &Path,
        options: WordExportOptions,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<()> {
        self.require_markdown()?;
        Self::write_docx_at(self.path(), text, path, logical_path, options, cancelled)
    }
    pub(crate) fn create_word(path: &Path) -> io::Result<()> {
        Self::write_docx_at(path, "", path, path, WordExportOptions::default(), || false)
    }
    fn write_docx_at(
        source: &Path,
        text: &str,
        path: &Path,
        logical_path: &Path,
        options: WordExportOptions,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<()> {
        let check = || {
            if cancelled() {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("Word 导出已取消"),
                ))
            } else {
                Ok(())
            }
        };
        check()?;
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
        {
            return Err(io::Error::other(crate::i18n::tr("请使用 .docx 扩展名")));
        }
        validate_text(text)?;
        let (width, height, margin) = options.dimensions()?;
        let path = std::path::absolute(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?;
        let target_url = crate::markdown_references::output_file_url(logical_path)?;
        let source_url = Url::from_file_path(source)
            .map_err(|_| io::Error::other(crate::i18n::tr("Markdown 路径无效")))?;
        let root = parser::Tree::parse(text)?;
        let mut output = NamedTempFile::new_in(parent)?;
        {
            let zip = ZipWriter::new(output.as_file_mut());
            let mut job = writer::Writer {
                body: BufWriter::new(tempfile::tempfile()?),
                zip,
                check: &check,
                rels: format!(
                    r#"{HEAD}<Relationships xmlns="{RELS}"><Relationship Id="styles" Type="{R}/styles" Target="styles.xml"/><Relationship Id="numbering" Type="{R}/numbering" Target="numbering.xml"/>"#
                ),
                images: HashMap::new(),
                lists: vec![],
                bookmarks: HashMap::new(),
                wanted: vec![],
                source_url,
                target_url,
                next_id: 0,
                drawing_id: 0,
                content_width: width - 2 * margin,
                content_height: height - 2 * margin,
            };
            write!(
                job.body,
                r#"{HEAD}<w:document xmlns:w="{}" xmlns:r="{R}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#,
                package::W
            )?;
            if text.is_empty() {
                job.body.write_all(b"<w:p><w:r><w:t></w:t></w:r></w:p>")?;
            }
            for node in root.root().children() {
                job.block(node, writer::Context::default(), 0)?;
            }
            for anchor in &job.wanted {
                if !job.bookmarks.contains_key(anchor) {
                    return Err(io::Error::other(crate::ui_format!(
                        "找不到 Markdown 标题链接：#{anchor}",
                        "Markdown heading link not found: #{anchor}"
                    )));
                }
            }
            write!(
                job.body,
                r#"<w:sectPr><w:pgSz w:w="{width}" w:h="{height}"/><w:pgMar w:top="{margin}" w:right="{margin}" w:bottom="{margin}" w:left="{margin}" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr></w:body></w:document>"#
            )?;
            job.body.flush()?;
            let body = job.body.get_mut();
            body.rewind()?;
            job.zip
                .start_file("word/document.xml", SimpleFileOptions::default())?;
            copy_checked(body, &mut job.zip, &check)?;
            job.rels.push_str("</Relationships>");
            zip_entry(
                &mut job.zip,
                "word/_rels/document.xml.rels",
                job.rels.as_bytes(),
            )?;
            zip_entry(
                &mut job.zip,
                "word/styles.xml",
                package::styles(options).as_bytes(),
            )?;
            zip_entry(
                &mut job.zip,
                "word/numbering.xml",
                package::numbering(&job.lists).as_bytes(),
            )?;
            zip_entry(
                &mut job.zip,
                "[Content_Types].xml",
                package::TYPES.as_bytes(),
            )?;
            zip_entry(&mut job.zip,"_rels/.rels",format!(r#"<Relationships xmlns="{RELS}"><Relationship Id="body" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).as_bytes())?;
            job.zip.finish()?.sync_all()?;
        }
        check()?;
        output.persist_noclobber(path)?;
        Ok(())
    }
}

fn copy_checked(
    mut src: impl Read,
    mut dest: impl Write,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut buf = [0; 64 * 1024];
    loop {
        check()?;
        let count = src.read(&mut buf)?;
        if count == 0 {
            return Ok(());
        }
        dest.write_all(&buf[..count])?;
    }
}

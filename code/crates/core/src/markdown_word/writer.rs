use super::{
    media::{Picture, drawing},
    package::{Numbering, R},
    parser::Node,
};
use percent_encoding::percent_decode_str;
use quick_xml::escape::escape;
use std::{
    collections::HashMap,
    fmt::Write as _,
    fs::File,
    io::{self, BufWriter, Write},
    path::PathBuf,
};
use url::Url;
use zip::{ZipWriter, write::SimpleFileOptions};
pub(super) struct Writer<'a> {
    pub body: BufWriter<File>,
    pub check: &'a dyn Fn() -> io::Result<()>,
    pub zip: ZipWriter<&'a mut File>,
    pub rels: String,
    pub lists: Vec<Numbering>,
    pub images: HashMap<PathBuf, (String, u32, u32)>,
    pub bookmarks: HashMap<String, usize>,
    pub wanted: Vec<String>,
    pub source_url: Url,
    pub target_url: Url,
    pub next_id: usize,
    pub drawing_id: usize,
    pub content_width: u32,
    pub content_height: u32,
}
#[derive(Clone, Copy, Default)]
pub(super) struct Context {
    level: usize,
    quote: u32,
    list: Option<usize>,
    task: Option<bool>,
}
#[derive(Clone, Copy, Default)]
struct Font {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
}
fn mark_name(slug: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(slug.as_bytes());
    let mut name = String::from("Titora_");
    for b in &hash[..12] {
        write!(name, "{b:02x}").unwrap();
    }
    name
}
fn check_depth(depth: usize) -> io::Result<()> {
    if depth > 128 {
        Err(io::Error::other(crate::i18n::tr(
            "Markdown 嵌套超过 128 层",
        )))
    } else {
        Ok(())
    }
}
impl Writer<'_> {
    fn relationship(&mut self, kind: &str, target: &str, external: bool) -> String {
        self.next_id += 1;
        let id = format!("rId{}", self.next_id);
        let mode = if external {
            r#" TargetMode="External""#
        } else {
            ""
        };
        write!(
            self.rels,
            r#"<Relationship Id="{id}" Type="{R}/{kind}" Target="{}"{mode}/>"#,
            escape(target)
        )
        .unwrap();
        id
    }
    fn start_p(
        &mut self,
        ctx: Context,
        style: Option<&str>,
        align: Option<&str>,
    ) -> io::Result<()> {
        self.body.write_all(b"<w:p><w:pPr>")?;
        if let Some(s) = style {
            write!(self.body, r#"<w:pStyle w:val="{s}"/>"#)?;
        }
        if let Some(id) = ctx.list {
            write!(
                self.body,
                r#"<w:numPr><w:ilvl w:val="{}"/><w:numId w:val="{id}"/></w:numPr>"#,
                ctx.level - 1
            )?;
        }
        let indent = ctx.quote * 360 + ctx.level as u32 * 420;
        if indent > 0 && (ctx.list.is_none() || ctx.quote > 0) {
            write!(self.body, r#"<w:ind w:left="{indent}"/>"#)?;
        }
        if let Some(a) = align {
            write!(self.body, r#"<w:jc w:val="{a}"/>"#)?;
        }
        self.body.write_all(b"</w:pPr>")?;
        if let Some(checked) = ctx.task {
            self.run(if checked { "☑ " } else { "☐ " }, Font::default())?;
        }
        Ok(())
    }
    fn run(&mut self, text: &str, font: Font) -> io::Result<()> {
        super::validate_text(text)?;
        self.body.write_all(b"<w:r><w:rPr>")?;
        if font.code {
            self.body
                .write_all(br#"<w:rStyle w:val="VerbatimChar"/>"#)?;
        } else if font.link {
            self.body.write_all(br#"<w:rStyle w:val="Hyperlink"/>"#)?;
        }
        if font.bold {
            self.body.write_all(b"<w:b/>")?;
        }
        if font.italic {
            self.body.write_all(b"<w:i/>")?;
        }
        if font.strike {
            self.body.write_all(b"<w:strike/>")?;
        }
        self.body.write_all(b"</w:rPr>")?;
        for (line_idx, line) in text.split('\n').enumerate() {
            if line_idx != 0 {
                self.body.write_all(b"<w:br/>")?;
            }
            for (i, part) in line.split('\t').enumerate() {
                if i != 0 {
                    self.body.write_all(b"<w:tab/>")?;
                }
                write!(
                    self.body,
                    r#"<w:t xml:space="preserve">{}</w:t>"#,
                    escape(part)
                )?;
            }
        }
        self.body.write_all(b"</w:r>")
    }
    pub fn block(&mut self, node: Node<'_>, ctx: Context, depth: usize) -> io::Result<()> {
        (self.check)()?;
        check_depth(depth)?;
        match node.kind() {
            "paragraph" | "heading" => {
                let style =
                    (node.kind() == "heading").then(|| format!("Heading{}", node.heading()));
                self.start_p(
                    ctx,
                    style.as_deref().or((ctx.quote > 0).then_some("BlockText")),
                    None,
                )?;
                let bookmark = if style.is_some() {
                    Some(self.start_bookmark(node)?)
                } else {
                    None
                };
                self.inlines(node, Font::default(), depth + 1)?;
                if let Some(id) = bookmark {
                    write!(self.body, r#"<w:bookmarkEnd w:id="{id}"/>"#)?;
                }
                self.body.write_all(b"</w:p>")
            }
            "code_block" => {
                self.start_p(ctx, Some("SourceCode"), None)?;
                self.run(
                    node.text().strip_suffix('\n').unwrap_or(node.text()),
                    Font {
                        code: true,
                        ..Default::default()
                    },
                )?;
                self.body.write_all(b"</w:p>")
            }
            "block_quote" => {
                let mut quoted = Context {
                    quote: ctx.quote + 1,
                    ..ctx
                };
                for child in node.children() {
                    self.block(child, quoted, depth + 1)?;
                    quoted.list = None;
                    quoted.task = None;
                }
                Ok(())
            }
            "list" => self.list(node, ctx, depth),
            "table" => self.table(node, depth),
            "thematic_break" => {
                let border=br#"<w:p><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="4" w:color="B8BCC0"/></w:pBdr></w:pPr></w:p>"#;
                self.body.write_all(border)
            }
            kind => Err(io::Error::other(crate::ui_format!(
                "第 {} 行暂不支持导出 {kind}",
                "Cannot export {kind} on line {}",
                node.line()
            ))),
        }
    }
    fn start_bookmark(&mut self, node: Node<'_>) -> io::Result<usize> {
        let id = self.bookmarks.len();
        let slug = crate::markdown_outline::unique_slug(node.heading_slug(), &mut self.bookmarks);
        let name = mark_name(&slug);
        write!(
            self.body,
            r#"<w:bookmarkStart w:id="{id}" w:name="{name}"/>"#
        )?;
        Ok(id)
    }
    fn list(&mut self, node: Node<'_>, ctx: Context, depth: usize) -> io::Result<()> {
        if ctx.level >= 9 {
            return Err(io::Error::other(crate::i18n::tr(
                "Word 编号最多支持九层嵌套",
            )));
        }
        self.lists.push(Numbering {
            level: ctx.level,
            start: if node.ordered() { node.start() } else { 1 },
            ordered: node.ordered(),
            task: node.children().all(|n| n.kind() == "tasklist"),
        });
        let id = self.lists.len();
        for item in node.children() {
            let mut item_ctx = Context {
                level: ctx.level + 1,
                list: Some(id),
                task: (item.kind() == "tasklist").then(|| item.checked()),
                ..ctx
            };
            let mut children = item.children().peekable();
            // Word places the item marker on a paragraph even when the item starts with a table.
            if children.peek().is_none_or(|n| {
                !matches!(
                    n.kind(),
                    "heading" | "paragraph" | "code_block" | "block_quote"
                )
            }) {
                self.start_p(item_ctx, None, None)?;
                self.body.write_all(b"</w:p>")?;
                item_ctx.list = None;
                item_ctx.task = None;
            }
            for child in children {
                self.block(child, item_ctx, depth + 1)?;
                item_ctx.list = None;
                item_ctx.task = None;
            }
        }
        Ok(())
    }
    fn inlines(&mut self, parent: Node<'_>, font: Font, depth: usize) -> io::Result<()> {
        (self.check)()?;
        check_depth(depth)?;
        for n in parent.children() {
            match n.kind() {
                "text" => self.run(n.text(), font)?,
                "softbreak" => self.run(" ", font)?,
                "html_inline"
                    if ["<br>", "<br/>", "<br />"]
                        .iter()
                        .any(|tag| n.text().eq_ignore_ascii_case(tag)) =>
                {
                    self.body.write_all(b"<w:r><w:br/></w:r>")?
                }
                "linebreak" => self.body.write_all(b"<w:r><w:br/></w:r>")?,
                "code" => self.run(n.text(), Font { code: true, ..font })?,
                "emph" | "strong" | "strikethrough" => self.inlines(
                    n,
                    Font {
                        italic: font.italic || n.kind() == "emph",
                        bold: font.bold || n.kind() == "strong",
                        strike: font.strike || n.kind() == "strikethrough",
                        ..font
                    },
                    depth + 1,
                )?,
                "link" => {
                    if let Some(fragment) = n.url().strip_prefix('#') {
                        let anchor = percent_decode_str(fragment)
                            .decode_utf8()
                            .map_err(io::Error::other)?
                            .into_owned();
                        write!(
                            self.body,
                            r#"<w:hyperlink w:anchor="{}">"#,
                            mark_name(&anchor)
                        )?;
                        self.wanted.push(anchor);
                    } else {
                        let target = crate::markdown_references::delivery_link(
                            &self.source_url,
                            &self.target_url,
                            n.url(),
                        )?;
                        let id = self.relationship("hyperlink", &target, true);
                        write!(self.body, r#"<w:hyperlink r:id="{id}">"#)?;
                    }
                    self.inlines(n, Font { link: true, ..font }, depth + 1)?;
                    self.body.write_all(b"</w:hyperlink>")?;
                }
                "image" => self.image(n)?,
                _ => {
                    return Err(io::Error::other(crate::ui_format!(
                        "第 {} 行暂不支持导出 {}",
                        "Cannot export {1} on line {0}",
                        n.line(),
                        n.kind()
                    )));
                }
            }
        }
        Ok(())
    }
    fn image(&mut self, node: Node<'_>) -> io::Result<()> {
        let path = crate::markdown_preview::local_image_path(&self.source_url, node.url())?;
        let (rel, w, h) = if let Some(value) = self.images.get(&path) {
            value.clone()
        } else {
            let mut pic = Picture::open(&path).map_err(|e| {
                io::Error::other(crate::ui_format!(
                    "图片 {}：{e}",
                    "Image {}: {e}",
                    path.display()
                ))
            })?;
            let name = format!("media/image{}.{}", self.images.len() + 1, pic.ext);
            let rel = self.relationship("image", &name, false);
            self.zip
                .start_file(format!("word/{name}"), SimpleFileOptions::default())?;
            super::copy_checked(&mut pic.file, &mut self.zip, self.check)?;
            let entry = (rel, pic.width, pic.height);
            self.images.insert(path, entry.clone());
            entry
        };
        let scale = (f64::from(self.content_width) * 635. / f64::from(w))
            .min(f64::from(self.content_height) * 635. / f64::from(h))
            .min(9525.);
        self.drawing_id += 1;
        let alt = node.plain();
        super::validate_text(&alt)?;
        let xml = drawing(
            self.drawing_id,
            &rel,
            &escape(&alt),
            (f64::from(w) * scale).round().max(1.) as u64,
            (f64::from(h) * scale).round().max(1.) as u64,
        );
        self.body.write_all(xml.as_bytes())
    }
    fn table(&mut self, table: Node<'_>, depth: usize) -> io::Result<()> {
        let aligns = table.alignments();
        if aligns.is_empty() || aligns.len() > 63 {
            return Err(io::Error::other(crate::i18n::tr(
                "Word 表格需要 1 至 63 列",
            )));
        }
        let weights = table.column_weights();
        let sum: u32 = weights.iter().sum();
        let widths: Vec<u32> = weights
            .into_iter()
            .map(|v| v * self.content_width / sum)
            .collect();
        write!(
            self.body,
            r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblBorders><w:top w:val="single" w:sz="4" w:color="A6AEB7"/><w:bottom w:val="single" w:sz="4" w:color="A6AEB7"/><w:insideH w:val="single" w:sz="4" w:color="D9DEE2"/></w:tblBorders><w:tblCellMar><w:top w:w="65" w:type="dxa"/><w:left w:w="100" w:type="dxa"/><w:bottom w:w="30" w:type="dxa"/><w:right w:w="100" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#,
            self.content_width
        )?;
        for w in &widths {
            write!(self.body, r#"<w:gridCol w:w="{w}"/>"#)?;
        }
        self.body.write_all(b"</w:tblGrid>")?;
        for row in table.children() {
            let head = row.kind() == "table_header";
            self.body.write_all(b"<w:tr>")?;
            if head {
                self.body.write_all(b"<w:trPr><w:tblHeader/></w:trPr>")?;
            }
            for ((cell, align), width) in row.children().zip(&aligns).zip(&widths) {
                write!(
                    self.body,
                    r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>"#
                )?;
                if head {
                    self.body
                        .write_all(br#"<w:shd w:val="clear" w:fill="EEF1F4"/>"#)?;
                }
                self.body.write_all(b"</w:tcPr>")?;
                self.start_p(
                    Context::default(),
                    None,
                    match align {
                        b'r' => Some("right"),
                        b'c' => Some("center"),
                        _ => None,
                    },
                )?;
                let page_width = self.content_width;
                self.content_width = width.saturating_sub(200).max(1);
                self.inlines(
                    cell,
                    Font {
                        bold: head,
                        ..Default::default()
                    },
                    depth + 1,
                )?;
                self.content_width = page_width;
                self.body.write_all(b"</w:p></w:tc>")?;
            }
            self.body.write_all(b"</w:tr>")?;
        }
        self.body.write_all(b"</w:tbl>")
    }
}

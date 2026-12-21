//! Read local, reflowable EPUB publications in spine order. All resources stay inside the archive.
mod formats;

#[derive(Debug)]
struct MissingCalibre;
impl std::fmt::Display for MissingCalibre {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if crate::i18n::english() {
            "Install calibre, then reopen this Kindle book."
        } else {
            "阅读此 Kindle 格式需要 calibre。安装后重新打开原书即可。"
        })
    }
}
impl std::error::Error for MissingCalibre {}

pub fn missing_calibre(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|e| e.is::<MissingCalibre>())
}

pub fn calibre_available() -> bool {
    formats::calibre().is_some()
}

use crate::{Document, WorkspaceFile, file_snapshot, office::invalid};
use roxmltree::{Document as Xml, Node};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, Read},
    path::Path,
    sync::Arc,
};
use zip::ZipArchive;

const FILE_LIMIT: u64 = 512 << 20;
const PART_LIMIT: usize = 8 << 20;
const EXPANDED_LIMIT: usize = 48 << 20;
#[derive(Default)]
pub struct Book {
    pages: Option<formats::Pages>,
    pub title: String,
    pub start: usize,
    pub depths: HashMap<usize, usize>,
    pub fingerprint: String,
    pub rows: Vec<Paragraph>,
    pub contents: Vec<(String, usize)>,
    pub anchors: HashMap<String, usize>,
    archive: Option<std::sync::Mutex<ZipArchive<File>>>,
    pictures: HashMap<String, Arc<Vec<u8>>>,
}
#[derive(Default)]
pub struct Paragraph {
    pub text: String,
    pub heading: bool,
    pub image: Option<String>,
    pub links: Vec<(String, String)>,
}
impl Book {
    fn empty(path: &Path) -> Self {
        Self {
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            ..Self::default()
        }
    }
    pub fn from_plain_text(path: &Path, text: &str) -> io::Result<Self> {
        use sha2::{Digest, Sha256};
        use std::sync::LazyLock;
        static CHAPTER: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"^(第[〇零一二三四五六七八九十百千万两0-9０-９]+[章回卷部节]|(?i:chapter|part)\s+(?:[0-9]+|[IVXLCDM]+)\b)").unwrap()
        });
        let mut book = Self::empty(path);
        book.fingerprint = file_snapshot::hex_digest(&Sha256::digest(text.as_bytes()).into());
        for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if book.rows.len() >= 200_000 {
                return Err(limit());
            }
            let heading = line.len() < 240 && CHAPTER.is_match(line);
            if heading {
                book.contents.push((line.to_string(), book.rows.len()));
            }
            book.rows.push(Paragraph {
                text: line.to_string(),
                heading,
                ..Default::default()
            });
        }
        if book.rows.is_empty() {
            book.rows.push(Paragraph::default());
        }
        if book.contents.first().is_none_or(|(_, row)| *row != 0) {
            book.contents.insert(0, (book.title.clone(), 0));
        }
        Ok(book)
    }
    pub fn fixed_pages(&self) -> bool {
        self.pages.is_some()
    }
    pub fn picture(&self, key: &str) -> io::Result<Vec<u8>> {
        if let Some(bytes) = self.pictures.get(key) {
            return Ok(bytes.as_ref().clone());
        }
        let mut archive = self
            .archive
            .as_ref()
            .ok_or_else(|| invalid("Missing image"))?
            .lock()
            .map_err(|_| invalid("Image archive unavailable"))?;
        let entry = archive.by_name(key)?;
        if entry.size() > PART_LIMIT as u64 {
            return Err(limit());
        }
        let data = crate::office::read_part_checked(entry.take(PART_LIMIT as u64 + 1), &|| Ok(()))?;
        drop(archive);
        if data.len() > PART_LIMIT || !safe_picture(&data) {
            return Err(limit());
        }
        Ok(data)
    }
    pub fn page_image(&self, index: usize) -> io::Result<Vec<u8>> {
        self.page_image_checked(index, &|| Ok(()))
    }
    pub fn page_image_checked(
        &self,
        index: usize,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<Vec<u8>> {
        check()?;
        self.pages
            .as_ref()
            .ok_or_else(|| invalid("Expected page image"))?
            .image(index, check)
    }

    pub fn chapter(&self, row: usize) -> &str {
        let next = self.contents.partition_point(|(_, start)| *start <= row);
        next.checked_sub(1)
            .and_then(|i| self.contents.get(i))
            .map_or(&self.title, |(title, _)| title)
    }
}
fn unsupported(zh: &str, en: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        if crate::i18n::english() { en } else { zh }.to_owned(),
    )
}
fn limit() -> io::Error {
    invalid(crate::ui_format!(
        "电子书超过阅读大小限制",
        "Book exceeds the reading size limit"
    ))
}
struct Package<'a> {
    zip: ZipArchive<File>,
    remaining: usize,
    check: &'a dyn Fn() -> io::Result<()>,
}
impl Package<'_> {
    fn bytes(&mut self, name: &str) -> io::Result<Vec<u8>> {
        (self.check)()?;
        let f = self.zip.by_name(name)?;
        let allowed = PART_LIMIT.min(self.remaining);
        if f.size() > allowed as u64 {
            return Err(limit());
        }
        let data = crate::office::read_part_checked(f.take(allowed as u64 + 1), self.check)?;
        if data.len() > allowed {
            return Err(limit());
        }
        self.remaining -= data.len();
        Ok(data)
    }
    fn xml(&mut self, name: &str) -> io::Result<String> {
        let mut xml = String::from_utf8(self.bytes(name)?).map_err(invalid)?;
        // Accept the standard XHTML doctype without loading any external declarations.
        if let Some(start) = xml.find("<!DOCTYPE")
            && let Some(end) = xml[start..].find('>')
            && !xml[start..start + end].contains('[')
        {
            xml.replace_range(start..=start + end, "");
        }
        // Common EPUB 2 publications use the XHTML nbsp entity.
        Ok(xml.replace("&nbsp;", "&#160;"))
    }
}
fn parse(xml: &str) -> io::Result<Xml<'_>> {
    Xml::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 250_000,
            ..Default::default()
        },
    )
    .map_err(invalid)
}
fn tag<'a>(n: Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}
fn content(n: Node<'_, '_>) -> String {
    n.descendants()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn reference(base: &str, href: &str) -> Option<String> {
    let home = url::Url::parse("https://epub.invalid/").ok()?;
    let mut file = home.clone();
    file.set_path(base);
    let resolved = file.join(href).ok()?;
    if resolved.origin() != home.origin() || resolved.query().is_some() {
        return None;
    }
    let path = percent_encoding::percent_decode_str(resolved.path().trim_start_matches('/'))
        .decode_utf8()
        .ok()?;
    let mut dest = path.into_owned();
    if let Some(id) = resolved.fragment() {
        dest.push('#');
        dest.push_str(
            &percent_encoding::percent_decode_str(id)
                .decode_utf8()
                .ok()?,
        );
    }
    Some(dest)
}
struct Chapter<'a> {
    path: &'a str,
    book: &'a mut Book,
    current: Paragraph,
}
impl Chapter<'_> {
    fn flush(&mut self) {
        let mut row = std::mem::take(&mut self.current);
        row.text = row.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !row.text.is_empty() || row.image.is_some() {
            self.book.rows.push(row);
        }
    }
    fn collect(&mut self, n: Node<'_, '_>, depth: usize) -> io::Result<()> {
        if depth > 128 || self.book.rows.len() > 200_000 {
            return Err(limit());
        }
        if n.is_text() {
            self.current.text.push_str(n.text().unwrap_or_default());
            return Ok(());
        }
        if !n.is_element() {
            return Ok(());
        }
        let name = tag(n);
        if matches!(
            name,
            "script" | "style" | "head" | "iframe" | "object" | "audio" | "video"
        ) {
            return Ok(());
        }
        let block = matches!(
            name,
            "section"
                | "div"
                | "p"
                | "aside"
                | "blockquote"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "li"
                | "tr"
                | "br"
                | "dt"
                | "dd"
                | "figcaption"
                | "pre"
                | "img"
                | "image"
        );
        if block {
            self.flush();
        }
        if let Some(id) = n.attribute("id") {
            self.book
                .anchors
                .entry(format!("{}#{id}", self.path))
                .or_insert(self.book.rows.len());
        }
        if name == "img" || name == "image" {
            let src = n
                .attribute("src")
                .or_else(|| n.attribute(("http://www.w3.org/1999/xlink", "href")))
                .or_else(|| n.attribute("href"));
            self.current.image = src.and_then(|s| reference(self.path, s));
            self.current.text = n.attribute("alt").unwrap_or("").to_string();
        }
        if name == "a"
            && let Some(dest) = n.attribute("href").and_then(|s| reference(self.path, s))
        {
            self.current.links.push((content(n), dest));
        }
        if matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            self.current.heading = true;
        }
        if matches!(name, "td" | "th") {
            self.current.text.push(' ');
        }
        for child in n.children() {
            self.collect(child, depth + 1)?;
        }
        if block {
            self.flush();
        }
        Ok(())
    }
}
pub(crate) fn open(
    path: &Path,
    check: &dyn Fn() -> io::Result<()>,
    directory: Option<&Path>,
) -> io::Result<(WorkspaceFile, String)> {
    let path = path.canonicalize()?;
    if !crate::formats::has_adapter(&path, crate::formats::Adapter::Ebook) {
        return Err(invalid("EPUB"));
    }
    let file = crate::external::open_regular(&path)?;
    if file.metadata()?.len() > FILE_LIMIT {
        return Err(limit());
    }
    let (snapshot, digest) =
        file_snapshot::capture_with_check(file.take(FILE_LIMIT + 1), check, directory)?;
    if snapshot.as_file().metadata()?.len() > FILE_LIMIT {
        return Err(limit());
    }
    let mut book = formats::read(&path, snapshot, check)?;
    book.fingerprint = file_snapshot::hex_digest(&digest);
    if book.rows.is_empty() {
        return Err(invalid(crate::ui_format!(
            "没有可阅读的内容",
            "No readable content"
        )));
    }
    let text = book
        .rows
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Ok((
        WorkspaceFile::Text(Document::ebook(path, digest, book)),
        text,
    ))
}

fn read_epub(path: &Path, file: File, check: &dyn Fn() -> io::Result<()>) -> io::Result<Book> {
    let mut pkg = Package {
        zip: ZipArchive::new(file)?,
        remaining: EXPANDED_LIMIT,
        check,
    };
    if pkg.zip.len() > 16_384 {
        return Err(limit());
    }
    if pkg.zip.index_for_name("META-INF/encryption.xml").is_some() {
        let xml = pkg.xml("META-INF/encryption.xml")?;
        let encryption = parse(&xml)?;
        if encryption
            .descendants()
            .filter(|n| tag(*n) == "EncryptionMethod")
            .any(|n| {
                !matches!(
                    n.attribute("Algorithm"),
                    Some("http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC")
                )
            })
        {
            return Err(unsupported(
                "暂不能阅读受保护的电子书",
                "This book is protected by DRM",
            ));
        }
    }
    let container = pkg.xml("META-INF/container.xml")?;
    let root = parse(&container)?;
    let opf = root
        .descendants()
        .find(|n| tag(*n) == "rootfile")
        .and_then(|n| n.attribute("full-path"))
        .ok_or_else(|| invalid("Missing EPUB rootfile"))?;
    let package = pkg.xml(opf)?;
    let document = parse(&package)?;
    let package_element = document.root_element();
    if tag(package_element) != "package"
        || !matches!(
            package_element
                .attribute("version")
                .and_then(|v| v.split('.').next()),
            Some("2" | "3")
        )
    {
        return Err(unsupported(
            "此书的 EPUB 版本暂不支持",
            "Unsupported EPUB version",
        ));
    }
    let spine = document
        .descendants()
        .find(|n| tag(*n) == "spine")
        .ok_or_else(|| invalid("Missing EPUB spine"))?;
    if spine.attribute("page-progression-direction") == Some("rtl")
        || document.descendants().any(|n| {
            (tag(n) == "meta"
                && n.attribute("property") == Some("rendition:layout")
                && n.text().is_some_and(|t| t.trim() == "pre-paginated"))
                || n.attribute("properties").is_some_and(|p| {
                    p.split_whitespace()
                        .any(|x| x == "rendition:layout-pre-paginated")
                })
        })
    {
        return Err(unsupported(
            "暂不支持此书的固定版式或从右向左的阅读顺序",
            "Fixed layout or right-to-left reading order is not supported yet",
        ));
    }
    let mut book = Book {
        title: document
            .descendants()
            .find(|n| tag(*n) == "title")
            .map(content)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            }),
        depths: HashMap::new(),
        start: 0,
        pages: None,
        fingerprint: String::new(),
        rows: vec![],
        contents: vec![],
        anchors: HashMap::new(),
        pictures: HashMap::new(),
        archive: None,
    };
    let items: HashMap<_, _> = document
        .descendants()
        .filter(|n| tag(*n) == "item")
        .filter_map(|n| {
            Some((
                n.attribute("id")?,
                (reference(opf, n.attribute("href")?)?, n),
            ))
        })
        .collect();
    let mut first_body = document
        .descendants()
        .find(|n| tag(*n) == "reference" && n.attribute("type") == Some("text"))
        .and_then(|n| n.attribute("href"))
        .and_then(|h| reference(opf, h));
    let mut nav = Vec::new();
    let navigation = items
        .values()
        .find(|(_, n)| {
            n.attribute("properties")
                .unwrap_or("")
                .split_whitespace()
                .any(|p| p == "nav")
        })
        .or_else(|| spine.attribute("toc").and_then(|id| items.get(id)));
    if let Some((path, _)) = navigation {
        let xml = pkg.xml(path)?;
        let tree = parse(&xml)?;
        if let Some(start) = tree
            .descendants()
            .find(|n| {
                tag(*n) == "a"
                    && n.attribute(("http://www.idpf.org/2007/ops", "type"))
                        .unwrap_or("")
                        .split_whitespace()
                        .any(|t| t == "bodymatter")
            })
            .and_then(|n| n.attribute("href"))
            .and_then(|h| reference(path, h))
        {
            first_body = Some(start);
        }
        if let Some(toc) = tree.descendants().find(|n| {
            tag(*n) == "navMap"
                || (tag(*n) == "nav"
                    && n.attribute(("http://www.idpf.org/2007/ops", "type"))
                        .unwrap_or("")
                        .split_whitespace()
                        .any(|t| t == "toc"))
        }) {
            for n in toc.descendants() {
                let entry = match tag(n) {
                    "a" => n.attribute("href").map(|h| (content(n), h)),
                    "navPoint" => n
                        .children()
                        .find(|n| tag(*n) == "navLabel")
                        .zip(
                            n.children()
                                .find(|n| tag(*n) == "content")
                                .and_then(|n| n.attribute("src")),
                        )
                        .map(|(label, href)| (content(label), href)),
                    _ => None,
                };
                if let Some((label, href)) = entry
                    && let Some(dest) = reference(path, href)
                {
                    let depth = n
                        .ancestors()
                        .filter(|a| matches!(tag(*a), "li" | "navPoint"))
                        .count()
                        .saturating_sub(1);
                    nav.push((label, dest, depth));
                }
            }
        }
    }
    let mut fallbacks = Vec::new();
    for section in spine.children().filter(|n| tag(*n) == "itemref") {
        let (path, item) = section
            .attribute("idref")
            .and_then(|id| items.get(id))
            .ok_or_else(|| invalid("Missing EPUB chapter"))?;
        if !matches!(
            item.attribute("media-type"),
            Some("application/xhtml+xml" | "text/html")
        ) {
            return Err(unsupported(
                "此章节的格式暂不支持",
                "Unsupported EPUB chapter format",
            ));
        }
        let xml = pkg.xml(path)?;
        let tree = parse(&xml)?;
        let body = tree
            .descendants()
            .find(|n| tag(*n) == "body")
            .ok_or_else(|| invalid("Missing EPUB chapter body"))?;
        if body.ancestors().filter(Node::is_element).any(|n| {
            n.attribute("dir") == Some("rtl")
                || n.attribute("style")
                    .is_some_and(|v| v.contains("vertical-"))
        }) {
            return Err(unsupported(
                "暂不支持此书的文字方向",
                "This book’s writing direction is not supported yet",
            ));
        }
        let start = book.rows.len();
        book.anchors.insert(path.clone(), start);
        let mut chapter = Chapter {
            path,
            book: &mut book,
            current: Default::default(),
        };
        chapter.collect(body, 0)?;
        chapter.flush();
        if book.rows.len() > start {
            let label = book.rows[start..]
                .iter()
                .find(|p| p.heading)
                .map(|p| p.text.clone())
                .or_else(|| tree.descendants().find(|n| tag(*n) == "title").map(content))
                .unwrap_or_else(|| path.clone());
            fallbacks.push((label, start));
        }
    }
    if book.rows.is_empty() {
        return Err(invalid(crate::ui_format!(
            "此书没有可阅读的章节",
            "No readable chapters in this book"
        )));
    }
    book.start = first_body
        .and_then(|dest| book.anchors.get(&dest).copied())
        .filter(|i| *i < book.rows.len())
        .unwrap_or(0);
    for (label, dest, depth) in nav {
        if let Some(&row) = book.anchors.get(&dest)
            && row < book.rows.len()
        {
            book.depths.insert(row, depth);
            book.contents.push((label, row));
        }
    }
    let indexed: HashSet<_> = book.contents.iter().map(|(_, r)| *r).collect();
    book.contents
        .extend(fallbacks.into_iter().filter(|(_, r)| !indexed.contains(r)));
    book.contents.sort_by_key(|(_, row)| *row);
    book.archive = Some(std::sync::Mutex::new(pkg.zip));
    Ok(book)
}

fn safe_picture(bytes: &[u8]) -> bool {
    let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
    else {
        return false;
    };
    matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) && reader
        .into_dimensions()
        .is_ok_and(|(w, h)| u64::from(w) * u64::from(h) <= 16_000_000)
}

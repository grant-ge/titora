use super::{
    MarkdownExportOptions, MarkdownListMode, MarkdownTableMode, Media,
    notices::{Location, Locations},
    structure::{Lists, Styles},
    xml::{self, Node},
};
use crate::office::invalid;
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
};

type Anchors = HashMap<String, String>;
fn heading_text(n: &Node, styles: &Styles, text: &mut String) -> io::Result<()> {
    match n.name.as_str() {
        "del" | "moveFrom" | "drawing" | "instrText" | "pPr" | "rPr" => return Ok(()),
        "r" if n
            .child("rPr")
            .map(|r| styles.run(r))
            .transpose()?
            .is_some_and(|s| s.hidden) =>
        {
            return Ok(());
        }
        "t" => text.push_str(&n.text),
        "br" | "cr" => text.push('\n'),
        "tab" => text.push('\t'),
        _ => {}
    }
    for child in &n.children {
        heading_text(child, styles, text)?;
    }
    Ok(())
}
pub(super) fn anchors(
    xml: &str,
    styles: &Styles,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<Anchors> {
    let mut result = HashMap::new();
    let mut used = HashSet::new();
    let mut pending = Vec::new();
    xml::visit(xml, "body", |n| {
        check()?;
        if n.name == "bookmarkStart" {
            if let Some(id) = n.attr("name") {
                pending.push(id.to_owned());
            }
            return Ok(());
        }
        if n.name == "p" && styles.paragraph(&n)?.heading.is_some() {
            let mut title = String::new();
            heading_text(&n, styles, &mut title)?;
            let base: String = title
                .to_lowercase()
                .chars()
                .filter(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-'))
                .map(|ch| if ch == ' ' { '-' } else { ch })
                .collect();
            let mut slug = base.clone();
            let mut index = 0;
            while !used.insert(slug.clone()) {
                index += 1;
                slug = format!("{base}-{index}");
            }
            pending.extend(
                n.descendants()
                    .filter(|b| b.name == "bookmarkStart")
                    .filter_map(|b| b.attr("name").map(str::to_owned)),
            );
            for id in pending.drain(..) {
                result.insert(id, slug.clone());
            }
        } else {
            pending.clear();
        }
        Ok(())
    })?;
    Ok(result)
}
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' | '*' | '_' | '[' | ']' | '`' | '~' | '<' | '>' => {
                out.push('\\');
                out.push(c);
            }
            '&' => out.push_str("&amp;"),
            _ => out.push(c),
        }
    }
    out
}
fn protect_line(line: &str) -> String {
    let s = line.trim_start();
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let mut out = line.to_owned();
    if s.starts_with(['#', '+', '-', '=']) {
        out.insert(line.len() - s.len(), '\\');
    } else if digits > 0
        && digits <= 9
        && (s[digits..].starts_with(". ") || s[digits..].starts_with(") "))
    {
        out.insert(line.len() - s.len() + digits, '\\');
    }
    out
}
fn fence(s: &str, min: usize) -> String {
    let max = s.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    "`".repeat((max + 1).max(min))
}
fn url_target(s: &str) -> String {
    s.replace(' ', "%20")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('(', "%28")
        .replace(')', "%29")
        .replace('\\', "%5C")
}
#[derive(Clone, Copy, Default, Eq, PartialEq)]
struct Face {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}
#[derive(Default)]
struct Inlines {
    literal: bool,
    out: String,
    text: String,
    face: Face,
}
impl Inlines {
    fn add(&mut self, s: &str, face: Face) {
        if self.literal {
            self.out.push_str(s);
            return;
        }
        if self.face != face {
            self.flush();
            self.face = face;
        }
        self.text.push_str(s);
    }
    fn raw(&mut self, s: &str) {
        self.flush();
        self.out.push_str(s);
    }
    fn flush(&mut self) {
        let s = std::mem::take(&mut self.text);
        if s.is_empty() {
            return;
        }
        let content = s.trim();
        if content.is_empty() {
            self.out.push_str(&s);
            return;
        }
        self.out.push_str(&s[..s.len() - s.trim_start().len()]);
        let marker = format!(
            "{}{}{}",
            if self.face.strike { "~~" } else { "" },
            if self.face.bold { "**" } else { "" },
            if self.face.italic { "*" } else { "" }
        );
        self.out.push_str(&marker);
        if self.face.code {
            let f = fence(content, 1);
            let pad = if content.starts_with('`') || content.ends_with('`') {
                " "
            } else {
                ""
            };
            self.out.push_str(&format!("{f}{pad}{content}{pad}{f}"));
        } else {
            self.out.push_str(&escape(content));
        }
        self.out.extend(marker.chars().rev());
        self.out.push_str(&s[s.trim_end().len()..]);
    }
    fn finish(mut self) -> String {
        self.flush();
        self.out
    }
}
struct Renderer<'a, 'm> {
    media: Media<'m>,
    styles: &'a Styles,
    lists: Lists,
    anchors: Anchors,
    options: &'a MarkdownExportOptions,
    indents: Vec<usize>,
    prior_list: bool,
    started: bool,
    paragraphs: usize,
    tables: usize,
    location: Location,
}
pub(super) fn write(
    xml: &str,
    styles: &Styles,
    lists: Lists,
    anchors: Anchors,
    options: &MarkdownExportOptions,
    media: Media<'_>,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut r = Renderer {
        media,
        styles,
        lists,
        anchors,
        options,
        indents: vec![],
        prior_list: false,
        started: false,
        paragraphs: 0,
        tables: 0,
        location: Location::After(0),
    };
    xml::visit(xml, "body", |node| {
        check()?;
        r.block(&node)
    })?;
    writeln!(r.media.output.file)?;
    Ok(())
}
impl Renderer<'_, '_> {
    fn warn(&mut self, msg: &'static str) {
        Locations::record(
            self.media.output.warnings.entry(msg).or_default(),
            self.location,
        );
    }
    fn block(&mut self, n: &Node) -> io::Result<()> {
        self.location = Location::After(self.paragraphs);
        match n.name.as_str() {
            "p" => {
                self.paragraphs += 1;
                self.location = Location::Paragraph(self.paragraphs);
                let style = self.styles.paragraph(n)?;
                if style.code {
                    let mut code = Inlines {
                        literal: true,
                        ..Default::default()
                    };
                    self.inline_children(n, &mut code)?;
                    let text = code.finish();
                    let f = fence(&text, 3);
                    return self.emit(&format!("{f}\n{text}\n{f}"), false);
                }
                let mut text = self.inline_text(n)?;
                if let Some(num) = style.num.filter(|id| *id != 0) {
                    let level = style.level.unwrap_or(0);
                    if level > 8 {
                        return Err(invalid(crate::i18n::tr("Word 列表层级超出范围")));
                    }
                    let (mut marker, custom) = self.lists.marker(num, level)?;
                    if self.options.lists == MarkdownListMode::Bullets {
                        marker = "-".into();
                    } else if custom {
                        self.warn(crate::i18n::tr("自定义编号样式按十进制列表导出"));
                    }
                    for (symbol, check) in [("☑ ", "[x] "), ("☒ ", "[x] "), ("☐ ", "[ ] ")] {
                        if let Some(rest) = text.strip_prefix(symbol) {
                            text = format!("{check}{rest}");
                            break;
                        }
                    }
                    self.indents.resize(level, 4);
                    let indent = self.indents.iter().sum::<usize>();
                    self.indents.push(marker.len() + 1);
                    let continuation = " ".repeat(indent + marker.len() + 1);
                    let body = text.replace('\n', &format!("\n{continuation}"));
                    return self.emit(&format!("{}{marker} {body}", " ".repeat(indent)), true);
                }
                if text.is_empty() {
                    return Ok(());
                }
                if let Some(h) = style.heading {
                    text = format!("{} {text}", "#".repeat(h));
                } else if style.quote {
                    text = text
                        .lines()
                        .map(|s| format!("> {s}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                } else {
                    text = text
                        .split('\n')
                        .map(protect_line)
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                self.emit(&text, false)
            }
            "tbl" => {
                self.tables += 1;
                let table = self.table(n)?;
                self.emit(&table, false)
            }
            "sdt" | "sdtContent" | "customXml" => {
                for child in &n.children {
                    if !matches!(child.name.as_str(), "sdtPr" | "sdtEndPr" | "customXmlPr") {
                        self.block(child)?;
                    }
                }
                Ok(())
            }
            "sectPr" => {
                self.location = Location::Section;
                if n.children
                    .iter()
                    .any(|c| matches!(c.name.as_str(), "headerReference" | "footerReference"))
                {
                    self.warn(crate::i18n::tr("仅导出正文，页眉页脚省略"));
                }
                Ok(())
            }
            "bookmarkStart" | "bookmarkEnd" | "proofErr" => Ok(()),
            _ => {
                self.warn(crate::i18n::tr(
                    "正文包含无法表示的 Word 对象，导出将省略该对象",
                ));
                for child in n.descendants() {
                    self.paragraphs += usize::from(child.name == "p");
                    self.tables += usize::from(child.name == "tbl");
                }
                Ok(())
            }
        }
    }
    fn emit(&mut self, s: &str, list: bool) -> io::Result<()> {
        if self.started {
            self.media
                .output
                .file
                .write_all(if list && self.prior_list {
                    b"\n"
                } else {
                    b"\n\n"
                })?;
        }
        self.media.output.file.write_all(s.as_bytes())?;
        self.started = true;
        self.prior_list = list;
        if !list {
            self.indents.clear();
        }
        Ok(())
    }
    fn inline_text(&mut self, n: &Node) -> io::Result<String> {
        let mut out = Inlines::default();
        self.inline_children(n, &mut out)?;
        Ok(out.finish())
    }
    fn inline_children(&mut self, n: &Node, out: &mut Inlines) -> io::Result<()> {
        for child in &n.children {
            self.inline(child, Face::default(), out)?;
        }
        Ok(())
    }
    fn inline(&mut self, n: &Node, face: Face, out: &mut Inlines) -> io::Result<()> {
        match n.name.as_str() {
            "pPr" => {
                if n.enabled("pageBreakBefore") {
                    self.warn(crate::i18n::tr("段前分页设置省略"));
                }
                if n.child("sectPr").is_some() {
                    self.warn(crate::i18n::tr("分节及其页眉页脚版式省略"));
                }
            }
            "r" => {
                let mut face = face;
                if let Some(r) = n.child("rPr") {
                    let style = self.styles.run(r)?;
                    if style.hidden {
                        self.warn(crate::i18n::tr("隐藏文字省略"));
                        return Ok(());
                    }
                    face = Face {
                        bold: style.bold,
                        italic: style.italic,
                        strike: style.strike || style.double_strike,
                        code: style.code,
                    };
                }
                for child in &n.children {
                    self.inline(child, face, out)?;
                }
            }
            "t" => out.add(&n.text, face),
            "br" | "cr" => {
                if n.attr("type") == Some("page") {
                    self.warn(crate::i18n::tr("手动分页转换为换行"));
                }
                out.raw(if out.literal { "\n" } else { "  \n" });
            }
            "tab" => out.add(if out.literal { "\t" } else { "    " }, face),
            "noBreakHyphen" => out.add("‑", face),
            "softHyphen" => out.add("\u{ad}", face),
            "hyperlink" if out.literal => {
                self.warn(crate::i18n::tr("代码段内的链接仅保留显示文字"));
                self.inline_children(n, out)?;
            }
            "hyperlink" => {
                let label = self.inline_text(n)?;
                let mut url = if let Some(id) = n.attr("r:id") {
                    self.media.link(id)?
                } else {
                    String::new()
                };
                if let Some(anchor) = n.attr("anchor") {
                    if !url.is_empty() {
                        url.push('#');
                        url.push_str(anchor);
                    } else if let Some(slug) = self.anchors.get(anchor) {
                        url = format!("#{slug}");
                    } else {
                        self.warn(crate::i18n::tr("非标题书签的链接仅保留显示文字"));
                    }
                }
                if url.is_empty() {
                    out.raw(&label);
                } else {
                    out.raw(&format!("[{label}]({})", url_target(&url)));
                }
            }
            "drawing" if out.literal => self.warn(crate::i18n::tr("代码段内的绘图对象省略")),
            "drawing" => {
                if n.descendants().any(|n| n.name == "wp:anchor") {
                    self.warn(crate::i18n::tr("浮动图片转为正文行内图片，环绕与定位省略"));
                }
                let mut pics = n.descendants().filter(|p| p.name == "a:blip").peekable();
                if pics.peek().is_none() {
                    self.warn(crate::i18n::tr("图表或其他绘图对象省略"));
                }
                let alt = n
                    .descendants()
                    .find(|p| p.name == "wp:docPr")
                    .and_then(|p| p.attr("plain:descr").or(p.attr("plain:name")))
                    .unwrap_or(crate::i18n::tr("图片"));
                let frame = n
                    .descendants()
                    .find(|item| item.name == "wp:extent")
                    .and_then(|item| {
                        Some((
                            item.attr("plain:cx")?.parse().ok()?,
                            item.attr("plain:cy")?.parse().ok()?,
                        ))
                    });
                for p in pics {
                    let id = p
                        .attr("r:embed")
                        .ok_or_else(|| invalid(crate::i18n::tr("图片缺少嵌入资源")))?;
                    let asset = self.media.image(id)?;
                    if frame.is_some_and(|(cx, cy)| !asset.matches_extent(cx, cy)) {
                        self.warn(crate::i18n::tr("Markdown 使用原图尺寸，Word 图框尺寸省略"));
                    }
                    out.raw(&format!("![{}]({})", escape(alt), url_target(&asset.link)));
                }
                if n.descendants().any(|n| n.name == "a:srcRect") {
                    self.warn(crate::i18n::tr("图片使用原始文件，裁剪效果省略"));
                }
            }
            "ins" | "moveTo" => {
                self.warn(crate::i18n::tr("按接受修订后的正文导出，修订记录省略"));
                for child in &n.children {
                    self.inline(child, face, out)?;
                }
            }
            "del" | "moveFrom" => {
                self.warn(crate::i18n::tr("按接受修订后的正文导出，修订记录省略"))
            }
            "fldSimple" | "fldChar" | "instrText" => {
                self.warn(crate::i18n::tr(
                    "Word 字段保留已保存的显示结果，字段指令省略",
                ));
                if n.name == "fldSimple" {
                    for child in &n.children {
                        self.inline(child, face, out)?;
                    }
                }
            }
            "footnoteReference" => self.warn(crate::i18n::tr("脚注及其引用省略")),
            "endnoteReference" => self.warn(crate::i18n::tr("尾注及其引用省略")),
            "commentRangeStart" | "commentRangeEnd" | "commentReference" => {
                self.warn(crate::i18n::tr("批注及批注范围省略"))
            }
            "rPr"
            | "bookmarkStart"
            | "bookmarkEnd"
            | "proofErr"
            | "lastRenderedPageBreak"
            | "sdtPr"
            | "sdtEndPr" => {}
            "sdt" | "sdtContent" | "smartTag" => {
                for child in &n.children {
                    self.inline(child, face, out)?;
                }
            }
            _ => self.warn(crate::i18n::tr(
                "正文包含无法表示的 Word 对象，导出将省略该对象",
            )),
        }
        Ok(())
    }
    fn table(&mut self, n: &Node) -> io::Result<String> {
        let mut rows = Vec::new();
        let mut header = false;
        let mut align = Vec::new();
        for (row_index, row) in n.children.iter().filter(|c| c.name == "tr").enumerate() {
            self.location = Location::Cell(crate::WordCell {
                table: self.tables,
                row: row_index + 1,
                column: 0,
            });
            if let Some(props) = row.child("trPr") {
                if props.child("del").is_some() {
                    self.warn(crate::i18n::tr("按最终版本省略已删除的表格行"));
                    self.paragraphs += row.descendants().filter(|n| n.name == "p").count();
                    continue;
                }
                if props.child("ins").is_some() {
                    self.warn(crate::i18n::tr("保留新增表格行，修订记录省略"));
                }
            }
            let first = rows.is_empty();
            if first {
                header = row.child("trPr").is_some_and(|p| p.enabled("tblHeader"));
            }
            let mut cells = vec![];
            for (column, cell) in row.children.iter().filter(|c| c.name == "tc").enumerate() {
                self.location = Location::Cell(crate::WordCell {
                    table: self.tables,
                    row: row_index + 1,
                    column: column + 1,
                });
                let mut paragraphs = vec![];
                for p in &cell.children {
                    match p.name.as_str() {
                        "p" => {
                            self.paragraphs += 1;
                            paragraphs.push(self.inline_text(p)?);
                        }
                        "tcPr" => {}
                        _ => {
                            return Err(invalid(crate::ui_format!(
                                "{}含嵌套结构，无法可靠转换为 Markdown",
                                "{} contains a nested structure and cannot be reliably converted to Markdown",
                                self.location
                            )));
                        }
                    }
                }
                let align_cell = cell
                    .child("p")
                    .and_then(|p| p.child("pPr"))
                    .and_then(|p| p.val("jc"));
                if first {
                    align.push(match align_cell {
                        Some("right" | "end") => "---:",
                        Some("center") => ":---:",
                        _ => "---",
                    });
                }
                cells.push(paragraphs.join("<br>").replace("  \n", "<br>"));
                if let Some(props) = cell.child("tcPr") {
                    if props
                        .children
                        .iter()
                        .any(|n| matches!(n.name.as_str(), "cellDel" | "cellIns" | "cellMerge"))
                    {
                        return Err(invalid(crate::ui_format!(
                            "{}含单元格结构修订，请在 Word 中处理修订后再转换",
                            "{} contains cell revisions. Resolve the revisions in Word before converting.",
                            self.location
                        )));
                    }
                    if props.child("vMerge").is_some()
                        || props.val("gridSpan").is_some_and(|s| s != "1")
                    {
                        self.warn(crate::i18n::tr("合并单元格展开，内容保留在起始格"));
                    }
                    let span = props
                        .val("gridSpan")
                        .unwrap_or("1")
                        .parse::<usize>()
                        .map_err(invalid)?;
                    if !(1..=63).contains(&span) || cells.len() + span - 1 > 63 {
                        return Err(invalid(crate::i18n::tr("无效的 Word 表格列数")));
                    }
                    for _ in 1..span {
                        cells.push(String::new());
                        if first {
                            align.push("---");
                        }
                    }
                }
            }
            rows.push(cells);
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return Ok(String::new());
        }
        if self.options.tables == MarkdownTableMode::Rows {
            let labels: Vec<_> = (0..width)
                .map(|i| {
                    if header {
                        rows[0].get(i).cloned().unwrap_or_default()
                    } else {
                        crate::ui_format!("第 {} 列", "Column {}", i + 1)
                    }
                })
                .collect();
            let mut out = Vec::new();
            for (i, row) in rows.iter().skip(usize::from(header)).enumerate() {
                let mut fields = vec![crate::ui_format!("第 {} 行", "Row {}", i + 1)];
                for (label, value) in labels.iter().zip(row) {
                    fields.push(format!("- {label}：{value}"));
                }
                out.push(fields.join("\n"));
            }
            return Ok(if out.is_empty() {
                labels.join(" · ")
            } else {
                out.join("\n\n")
            });
        }
        for row in &mut rows {
            row.resize(width, String::new());
        }
        if !header {
            rows.insert(0, vec![String::new(); width]);
        }
        align.resize(width, "---");
        let line = |row: Vec<String>| {
            format!(
                "| {} |",
                row.into_iter()
                    .map(|s| s.replace('|', "\\|"))
                    .collect::<Vec<_>>()
                    .join(" | ")
            )
        };
        let mut lines: Vec<_> = rows.into_iter().map(line).collect();
        lines.insert(1, format!("| {} |", align.join(" | ")));
        Ok(lines.join("\n"))
    }
}

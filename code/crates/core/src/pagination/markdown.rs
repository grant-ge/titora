//! Paginate GFM blocks directly into the shared physical page model.
use super::*;
use crate::markdown_word::{
    WordExportOptions, WordSpacing,
    parser::{Node, Tree},
};
use percent_encoding::percent_decode_str;
use std::{collections::HashSet, path::Path};
use url::Url;

type Shaper<'a, T> = dyn Fn(&[Span], f64) -> io::Result<Vec<Shaped<T>>> + 'a;
type Images<'a> = dyn Fn(&Url) -> io::Result<(u32, u32)> + 'a;

pub(crate) struct Resources<'a, T> {
    pub shape: &'a Shaper<'a, T>,
    pub image_size: &'a Images<'a>,
    pub selected_anchors: Option<&'a HashSet<String>>,
    pub check: &'a dyn Fn() -> io::Result<()>,
}

pub(crate) fn paginate<T: Clone>(
    text: &str,
    source: &Path,
    destination: Url,
    options: WordExportOptions,
    resources: Resources<T>,
    emit: &mut dyn FnMut(&Page<T>),
) -> io::Result<()> {
    (resources.check)()?;
    crate::markdown_word::validate_text(text)?;
    let tree = Tree::parse(text)?;
    let (width, height, margin) = options.dimensions()?;
    let margin = f64::from(margin) / 20.;
    let setup = PageSetup {
        width: f64::from(width) / 20.,
        height: f64::from(height) / 20.,
        left: margin,
        right: margin,
        top: margin,
        bottom: margin,
        ..Default::default()
    };
    let mut create = |_, _, _| {
        Ok(Page {
            setup,
            marks: vec![],
        })
    };
    let mut layout = Layout {
        resources,
        emit,
        destination,
        base: Url::from_file_path(source)
            .map_err(|_| invalid(crate::i18n::tr("Markdown 路径无效")))?,
        gap: 0.,
        compact: options.spacing == WordSpacing::Compact,
        anchors: HashSet::new(),
        targets: HashSet::new(),
        flow: Flow {
            notes: Vec::new(),
            note_height: 0.,
            emit: None,
            create: &mut create,
            section: 0,
            in_section: 0,
            logical: 1,
            pages: vec![],
            setup,
            y: margin,
        },
    };
    layout.flow.next()?;
    for block in tree.root().children() {
        layout.block(block, 0., 0, None, 0)?;
    }
    if let Some(target) = layout.targets.difference(&layout.anchors).next() {
        return Err(invalid(crate::ui_format!(
            "找不到 Markdown 标题链接：#{target}",
            "Markdown heading link not found: #{target}"
        )));
    }
    (layout.resources.check)()?;
    for page in &layout.flow.pages {
        (layout.emit)(page);
    }
    Ok(())
}

struct Layout<'a, T> {
    resources: Resources<'a, T>,
    flow: Flow<'a, T>,
    emit: &'a mut dyn FnMut(&Page<T>),
    base: Url,
    destination: Url,
    compact: bool,
    gap: f64,
    anchors: HashSet<String>,
    targets: HashSet<String>,
}
struct Run {
    text: String,
    font: Font,
    image: Option<InlineImage>,
    link: Option<String>,
}
impl Run {
    fn text(text: &str, font: Font, link: Option<&str>) -> Self {
        Self {
            text: text.into(),
            font,
            image: None,
            link: link.map(str::to_owned),
        }
    }
    fn span(&self) -> Span<'_> {
        Span {
            text: &self.text,
            font: self.font,
            image: self.image.as_ref(),
            link: self.link.as_deref(),
        }
    }
}
fn nested(depth: usize) -> io::Result<()> {
    if depth > 128 {
        Err(invalid(crate::i18n::tr("Markdown 嵌套超过 128 层")))
    } else {
        Ok(())
    }
}
impl<T: Clone> Layout<'_, T> {
    fn flush(&mut self) -> io::Result<()> {
        let complete = self.flow.pages.len().saturating_sub(1);
        for page in self.flow.pages.drain(..complete) {
            (self.resources.check)()?;
            (self.emit)(&page);
        }
        Ok(())
    }
    fn reserve(&mut self, height: f64, gap: f64) -> io::Result<()> {
        if height > self.flow.capacity() {
            return Err(invalid(crate::i18n::tr("内容超过单页可排印高度")));
        }
        if self.flow.y > self.flow.setup.top && height + gap > self.flow.room() {
            self.flow.next()?;
            self.flush()?;
        }
        if self.flow.y > self.flow.setup.top {
            self.flow.y += gap;
        }
        Ok(())
    }
    fn block(
        &mut self,
        n: Node,
        inset: f64,
        quote: usize,
        marker: Option<&str>,
        depth: usize,
    ) -> io::Result<()> {
        (self.resources.check)()?;
        nested(depth)?;
        match n.kind() {
            "list" => {
                for (i, item) in n.children().enumerate() {
                    let mark = if item.kind() == "tasklist" {
                        if item.checked() {
                            "☑".into()
                        } else {
                            "☐".into()
                        }
                    } else if n.ordered() {
                        format!("{}.", i as i64 + i64::from(n.start()))
                    } else {
                        "•".into()
                    };
                    let mut marker = Some(mark.as_str());
                    let width = self.flow.setup.usable() - inset;
                    if width < 20. {
                        return Err(invalid(crate::i18n::tr("列表嵌套超过可排印宽度")));
                    }
                    let run = Run::text(&mark, Font::default(), None);
                    let label = (self.resources.shape)(&[run.span()], width)?;
                    let indent = (label[0].width + 6.).max(20.);
                    for child in item.children() {
                        if marker.is_some()
                            && !matches!(child.kind(), "paragraph" | "heading" | "code_block")
                        {
                            self.paragraph(None, inset + indent, quote, marker.take(), depth + 1)?;
                        }
                        self.block(child, inset + indent, quote, marker.take(), depth + 1)?;
                    }
                    if marker.is_some() {
                        self.paragraph(None, inset + indent, quote, marker, depth + 1)?;
                    }
                }
            }
            "block_quote" => {
                let mut marker = marker;
                for child in n.children() {
                    self.block(child, inset + 14., quote + 1, marker.take(), depth + 1)?;
                }
            }
            "paragraph" | "heading" | "code_block" => {
                self.paragraph(Some(n), inset, quote, marker, depth)?
            }
            "table" => self.table(n, inset, depth)?,
            "thematic_break" => {
                self.reserve(7., self.gap)?;
                self.flow.mark(Mark::Fill {
                    x: self.flow.setup.left + inset,
                    top: self.flow.y + 3.,
                    width: self.flow.setup.usable() - inset,
                    height: 0.7,
                    rgb: 0xaeb6bf,
                });
                self.flow.y += 7.;
                self.gap = 5.;
            }
            k => {
                return Err(invalid(crate::ui_format!(
                    "第 {} 行暂不支持排印 {k}",
                    "Cannot print {k} on line {}",
                    n.line()
                )));
            }
        }
        self.flush()
    }
    fn inlines(
        &mut self,
        n: Node,
        font: Font,
        link: Option<&str>,
        width: f64,
        depth: usize,
        out: &mut Vec<Run>,
    ) -> io::Result<()> {
        nested(depth)?;
        for child in n.children() {
            (self.resources.check)()?;
            match child.kind() {
                "text" => out.push(Run::text(child.text(), font, link)),
                "softbreak" => out.push(Run::text(" ", font, link)),
                "linebreak" => out.push(Run::text("\n", font, link)),
                "html_inline"
                    if ["<br>", "<br/>", "<br />"]
                        .iter()
                        .any(|t| child.text().eq_ignore_ascii_case(t)) =>
                {
                    out.push(Run::text("\n", font, link))
                }
                "code" => out.push(Run::text(child.text(), Font { mono: true, ..font }, link)),
                "strong" | "emph" | "strikethrough" => {
                    let mut f = font;
                    match child.kind() {
                        "strong" => f.bold = Some(true),
                        "emph" => f.italic = Some(true),
                        _ => f.strike = Some(true),
                    }
                    self.inlines(child, f, link, width, depth + 1, out)?;
                }
                "link" => {
                    let target = if let Some(anchor) = child.url().strip_prefix('#') {
                        let anchor = percent_decode_str(anchor)
                            .decode_utf8()
                            .map_err(invalid)?
                            .into_owned();
                        self.targets.insert(anchor.clone());
                        self.resources
                            .selected_anchors
                            .is_none_or(|names| names.contains(&anchor))
                            .then(|| format!("#{anchor}"))
                    } else {
                        Some(crate::markdown_references::delivery_link(
                            &self.base,
                            &self.destination,
                            child.url(),
                        )?)
                    };
                    self.inlines(
                        child,
                        Font {
                            color: Some(0x205880),
                            ..font
                        },
                        target.as_deref(),
                        width,
                        depth + 1,
                        out,
                    )?;
                }
                "image" => {
                    let url = crate::markdown_preview::local_image_url(&self.base, child.url())?;
                    let (w, h) = (self.resources.image_size)(&url)?;
                    let scale = 0.75_f64
                        .min(width / f64::from(w))
                        .min((self.flow.capacity() - 14.) / f64::from(h));
                    out.push(Run {
                        text: "\u{fffc}".into(),
                        font,
                        image: Some(InlineImage {
                            id: url.to_string(),
                            width: f64::from(w) * scale,
                            height: f64::from(h) * scale,
                        }),
                        link: link.map(str::to_owned),
                    });
                }
                k => {
                    return Err(invalid(crate::ui_format!(
                        "第 {} 行暂不支持排印 {k}",
                        "Cannot print {k} on line {}",
                        child.line()
                    )));
                }
            }
        }
        Ok(())
    }
    fn lines(&self, runs: &[Run], font: Font, width: f64) -> io::Result<Vec<Shaped<T>>> {
        let mut spans = Vec::new();
        let mut lines = Vec::new();
        let blank = Run::text(" ", font, None);
        let mut finish = |spans: &mut Vec<Span>| -> io::Result<()> {
            (self.resources.check)()?;
            if spans.is_empty() {
                lines.extend((self.resources.shape)(&[blank.span()], width)?);
            } else {
                lines.extend((self.resources.shape)(spans, width)?);
                spans.clear();
            }
            Ok(())
        };
        for run in runs {
            for (i, text) in run.text.split('\n').enumerate() {
                if i > 0 {
                    finish(&mut spans)?;
                }
                if !text.is_empty() {
                    spans.push(Span { text, ..run.span() });
                }
            }
        }
        finish(&mut spans)?;
        Ok(lines)
    }
    fn paragraph(
        &mut self,
        n: Option<Node>,
        inset: f64,
        quote: usize,
        marker: Option<&str>,
        depth: usize,
    ) -> io::Result<()> {
        let heading = n.filter(|n| n.kind() == "heading");
        let code = n.is_some_and(|n| n.kind() == "code_block");
        let padding = if code { 7. } else { 0. };
        let width = self.flow.setup.usable() - inset - padding * 2.;
        if width < FONT {
            return Err(invalid(crate::i18n::tr("段落缩进超过可排印宽度")));
        }
        let font = Font {
            size: Some(if let Some(h) = heading {
                [20., 16., 14., 13., 12., 11.][h.heading() as usize - 1]
            } else if code {
                10.
            } else {
                FONT
            }),
            bold: heading.map(|_| true),
            mono: code,
            ..Default::default()
        };
        let mut runs = vec![];
        if let Some(n) = n {
            if code {
                runs.push(Run::text(
                    n.text().strip_suffix('\n').unwrap_or(n.text()),
                    font,
                    None,
                ));
            } else {
                self.inlines(n, font, None, width, depth + 1, &mut runs)?;
            }
        }
        let lines = self.lines(&runs, font, width)?;
        let mut label = if let Some(marker) = marker {
            let r = Run::text(marker, Font::default(), None);
            (self.resources.shape)(&[r.span()], inset.max(20.))?
                .into_iter()
                .next()
        } else {
            None
        };
        let mut first = true;
        let mut gap = self.gap.max(if heading.is_some() { 9. } else { 0. });
        let x = self.flow.setup.left + inset;
        for line in lines {
            (self.resources.check)()?;
            let leading = if self.compact { 1.5 } else { 3. };
            let height = line.height.max(label.as_ref().map_or(0., |m| m.height)) + leading;
            self.reserve(height, gap)?;
            let y = self.flow.y;
            if first && let Some(h) = heading {
                let base = h.heading_slug();
                let mut name = base.clone();
                let mut i = 1;
                while !self.anchors.insert(name.clone()) {
                    name = format!("{base}-{i}");
                    i += 1;
                }
                self.flow.mark(Mark::Destination { name, x, top: y });
            }
            if code {
                self.flow.mark(Mark::Fill {
                    x,
                    top: y,
                    width: width + 2. * padding,
                    height,
                    rgb: 0xf0f2f4,
                });
            }
            if quote > 0 {
                self.flow.mark(Mark::Fill {
                    x: x - 9.,
                    top: y,
                    width: 2.,
                    height,
                    rgb: 0xb8c4cb,
                });
            }
            let baseline = y + leading / 2. + line.ascent;
            if let Some(m) = label.take() {
                self.flow.mark(Mark::Text {
                    x: x - 5. - m.width,
                    baseline,
                    clip: None,
                    paint: m.paint,
                });
            }
            self.flow.mark(Mark::Text {
                x: x + padding,
                baseline,
                clip: None,
                paint: line.paint,
            });
            self.flow.y += height;
            first = false;
            gap = 0.;
        }
        self.gap = if self.compact || marker.is_some() {
            3.
        } else {
            6.
        };
        Ok(())
    }
    fn table(&mut self, n: Node, inset: f64, depth: usize) -> io::Result<()> {
        let align = n.alignments();
        let weights = n.column_weights();
        let sum: f64 = weights.iter().map(|v| f64::from(*v)).sum();
        let widths: Vec<_> = weights
            .iter()
            .map(|v| (self.flow.setup.usable() - inset) * f64::from(*v) / sum)
            .collect();
        if widths.is_empty() || widths.iter().any(|w| *w < 2. * PAD + FONT) {
            return Err(invalid(crate::i18n::tr("表格列宽不足以排印正文")));
        }
        self.reserve(0., self.gap)?;
        let mut header: Option<Columns<T>> = None;
        let mut first = true;
        for row in n.children() {
            let font = Font {
                bold: Some(row.kind() == "table_header"),
                ..Default::default()
            };
            let mut cols = vec![];
            for ((cell, w), a) in row.children().zip(&widths).zip(&align) {
                let available = w - 2. * PAD;
                let mut runs = Vec::new();
                self.inlines(cell, font, None, available, depth + 1, &mut runs)?;
                cols.push(
                    self.lines(&runs, font, available)?
                        .into_iter()
                        .map(|line| {
                            let free = (available - line.width).max(0.);
                            let dx = match a {
                                b'r' => free,
                                b'c' => free / 2.,
                                _ => 0.,
                            };
                            Line {
                                notes: Vec::new(),
                                source_end: 0,
                                shaped: line,
                                dx,
                                clip: false,
                                above: 0.,
                                below: 0.,
                                keep_height: 0.,
                            }
                        })
                        .collect(),
                );
            }
            if row.kind() == "table_header" {
                header = Some(cols);
                continue;
            }
            let header_height = header.as_ref().map_or(0., row_height);
            let paint_header = |flow: &mut Flow<'_, T>| {
                if let Some(header) = &header {
                    flow.row(header.clone(), &widths, inset, 0., &|_| Ok(()), false)?;
                }
                Ok(())
            };
            if first {
                let whole = header_height + row_height(&cols);
                let minimum = header_height + first_row_line(&cols);
                self.reserve(
                    if whole <= self.flow.capacity() {
                        whole
                    } else {
                        minimum.min(self.flow.capacity())
                    },
                    0.,
                )?;
                paint_header(&mut self.flow)?;
                first = false;
            }
            self.flow
                .row(cols, &widths, inset, header_height, &paint_header, false)?;
            self.flush()?;
        }
        if first && let Some(header) = header {
            self.flow
                .row(header, &widths, inset, 0., &|_| Ok(()), false)?;
        }
        self.gap = 6.;
        Ok(())
    }
}

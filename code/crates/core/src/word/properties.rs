//! Splice named styles and alignment into the original paragraph properties.
use super::*;
use quick_xml::events::BytesStart;

struct ValueSite {
    element: Range<usize>,
    value: Range<usize>,
}

pub(super) struct ParagraphProperties {
    opening: Range<usize>,
    has_properties: bool,
    style: Option<ValueSite>,
    alignment: Option<ValueSite>,
    pub(super) before_jc: Option<usize>,
    pub(super) protected: bool,
}

impl ParagraphProperties {
    pub(super) fn new(opening: Range<usize>) -> Self {
        Self {
            opening,
            has_properties: false,
            style: None,
            alignment: None,
            before_jc: None,
            protected: false,
        }
    }
    pub(super) fn container(&mut self, opening: Range<usize>) {
        self.protected |= self.has_properties;
        self.opening = opening;
        self.has_properties = true;
    }
    pub(super) fn property(
        &mut self,
        tag: &[u8],
        e: &BytesStart<'_>,
        reader: &NsReader<&[u8]>,
        span: Range<usize>,
    ) -> io::Result<()> {
        let slot = match tag {
            b"pStyle" => &mut self.style,
            b"jc" => &mut self.alignment,
            b"textDirection" | b"textAlignment" | b"textboxTightWrap" | b"outlineLvl"
            | b"divId" | b"cnfStyle" | b"rPr" | b"sectPr" | b"pPrChange" => {
                self.before_jc.get_or_insert(span.start);
                return Ok(());
            }
            _ => return Ok(()),
        };
        if slot.is_some() {
            self.protected = true;
            return Ok(());
        }
        for a in e.attributes() {
            let a = a.map_err(invalid)?;
            let (ns, key) = reader.resolver().resolve_attribute(a.key);
            if word(&ns) && key.as_ref() == b"val" {
                // quick-xml borrows this raw value from the original opening tag.
                let at = span.start + 1 + (a.value.as_ptr().addr() - e.as_ref().as_ptr().addr());
                *slot = Some(ValueSite {
                    element: span,
                    value: at..at + a.value.len(),
                });
                return Ok(());
            }
        }
        self.protected = true;
        Ok(())
    }
    pub(super) fn close(&mut self, tag: &[u8], span: Range<usize>, xml: &str) {
        let slot = match tag {
            b"pStyle" => &mut self.style,
            b"jc" => &mut self.alignment,
            _ => return,
        };
        if let Some(site) = slot {
            if xml[site.element.end..span.start].trim().is_empty() {
                site.element.end = span.end;
            } else {
                self.protected = true;
            }
        }
    }
    pub(super) fn patches(
        &self,
        xml: &str,
        strict: bool,
        style: Option<Option<&str>>,
        alignment: Option<Option<Alignment>>,
        out: &mut Vec<(Range<usize>, String)>,
    ) -> io::Result<()> {
        let ns = if strict {
            "http://purl.oclc.org/ooxml/wordprocessingml/main"
        } else {
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        };
        let align = alignment.map(|a| {
            a.map(|v| match v {
                Alignment::Left if strict => "start",
                Alignment::Right if strict => "end",
                Alignment::Left => "left",
                Alignment::Center => "center",
                Alignment::Right => "right",
                Alignment::Justify => "both",
            })
        });
        let opening = &xml[self.opening.clone()];
        let expand = opening.ends_with("/>");
        let wrap = !self.has_properties;
        let mut children = String::new();
        // pStyle must precede jc. If p or pPr is self-closing, expand it only once.
        for (tag, edit, site, insert) in [
            ("pStyle", style, &self.style, self.opening.end),
            (
                "jc",
                align,
                &self.alignment,
                self.before_jc.unwrap_or(self.opening.end),
            ),
        ] {
            let Some(value) = edit else { continue };
            let value = value.map(quick_xml::escape::escape);
            match (site, value) {
                (Some(s), Some(v)) => out.push((s.value.clone(), v.into_owned())),
                (Some(s), None) => out.push((s.element.clone(), String::new())),
                (None, Some(v)) => {
                    let declaration = if wrap {
                        String::new()
                    } else {
                        format!(r#" xmlns:w="{ns}""#)
                    };
                    let node = format!(r#"<w:{tag}{declaration} w:val="{v}"/>"#);
                    if wrap || expand {
                        children.push_str(&node);
                    } else {
                        out.push((insert..insert, node));
                    }
                }
                (None, None) => return Err(invalid(crate::i18n::tr("段落没有可移除的属性"))),
            }
        }
        if children.is_empty() {
            return Ok(());
        }
        if wrap {
            children = format!(r#"<w:pPr xmlns:w="{ns}">{children}</w:pPr>"#);
        }
        if expand {
            let name = opening[1..]
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap();
            out.push((
                self.opening.end - 2..self.opening.end,
                format!(">{children}</{name}>"),
            ));
        } else {
            out.push((self.opening.end..self.opening.end, children));
        }
        Ok(())
    }
}

impl WordDocument {
    /// IDs are opaque package values. Labels are the names from the styles part.
    pub fn paragraph_styles(&self) -> Vec<(&str, &str)> {
        self.styles.options()
    }
    pub fn paragraph_style(&self, i: usize) -> Option<&str> {
        match self.style_edits.get(&i) {
            Some(value) => value.as_deref(),
            None => self.paragraphs.get(i)?.style.as_deref(),
        }
    }
    pub fn paragraph_style_label(&self, i: usize) -> &str {
        self.paragraph_style(i)
            .or_else(|| self.styles.default_id())
            .map_or(crate::i18n::tr("默认段落"), |id| {
                self.styles
                    .label(id)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(id)
            })
    }
    pub fn can_style(&self, i: usize) -> bool {
        self.read_only.is_none()
            && self
                .paragraphs
                .get(i)
                .is_some_and(|p| p.plain && !p.properties.protected)
    }
    pub fn set_paragraph_style(&mut self, i: usize, style: Option<&str>) -> io::Result<()> {
        if !self.can_style(i) {
            return Err(invalid(crate::i18n::tr("此段落无法可靠修改样式")));
        }
        if style == self.paragraphs[i].style.as_deref() {
            self.style_edits.remove(&i);
            self.refresh_list_labels();
            return Ok(());
        }
        if style.is_some_and(|id| !self.styles.has_paragraph(id)) {
            return Err(invalid(crate::i18n::tr("文档中没有此段落样式")));
        }
        self.styles.paragraph(style, self.paragraph_format(i))?;
        self.style_edits.insert(i, style.map(str::to_owned));
        self.refresh_list_labels();
        Ok(())
    }
}
impl WordDocument {
    pub fn can_align(&self, index: usize) -> bool {
        self.read_only.is_none()
            && self.paragraphs.get(index).is_some_and(|p| {
                p.plain
                    && !p.properties.protected
                    && (p.properties.alignment.is_none() || p.format.alignment.is_some())
            })
    }

    pub fn direct_alignment(&self, index: usize) -> Option<Alignment> {
        self.alignments
            .get(&index)
            .copied()
            .unwrap_or_else(|| self.paragraphs.get(index).and_then(|p| p.format.alignment))
    }

    pub fn effective_alignment(&self, index: usize) -> io::Result<Alignment> {
        Ok(self.paragraph_appearance(index)?.alignment)
    }

    pub fn paragraph_appearance(&self, index: usize) -> io::Result<WordParagraphAppearance> {
        let base = self.effective_format(index)?;
        Ok(WordParagraphAppearance {
            alignment: base.paragraph.alignment.unwrap_or_default(),
            points: base.font.size,
            bold: base.font.bold.unwrap_or(false),
            italic: base.font.italic.unwrap_or(false),
        })
    }

    pub(crate) fn effective_format(
        &self,
        index: usize,
    ) -> io::Result<crate::word_style::Formatting> {
        self.paragraphs
            .get(index)
            .ok_or_else(|| invalid(crate::i18n::tr("段落不存在")))?;
        self.styles
            .paragraph(self.paragraph_style(index), self.paragraph_format(index))
    }

    pub(super) fn paragraph_format(&self, index: usize) -> ParagraphFormat {
        ParagraphFormat {
            alignment: self.direct_alignment(index),
            ..self.paragraphs[index].format
        }
    }

    /// None removes direct formatting so the paragraph inherits its style.
    pub fn set_alignment(&mut self, index: usize, value: Option<Alignment>) -> io::Result<()> {
        if !self.can_align(index) {
            return Err(invalid(crate::i18n::tr("此段落的对齐属性无法可靠修改")));
        }
        if value == self.paragraphs[index].format.alignment {
            self.alignments.remove(&index);
        } else {
            self.alignments.insert(index, value);
        }
        Ok(())
    }
}

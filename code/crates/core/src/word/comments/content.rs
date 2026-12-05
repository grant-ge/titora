//! Rebuild supported comment content for the transient print document.
use super::{Node, escape, invalid};
use crate::markdown_word::media::drawing;
use std::{fmt::Write, io};

#[derive(Default)]
pub(super) struct CommentBody {
    paragraphs: Vec<String>,
}

impl CommentBody {
    pub fn read(node: Node) -> io::Result<Self> {
        let mut body = Self::default();
        body.append(node)?;
        Ok(body)
    }

    fn append(&mut self, node: Node) -> io::Result<()> {
        match node.name.as_str() {
            "annotationRef" | "bookmarkStart" | "bookmarkEnd" | "proofErr" | "pPr" => {}
            "rPr" if node.enabled("vanish") => {
                return Err(invalid(crate::i18n::tr(
                    "批注包含隐藏文字，无法生成批注附录",
                )));
            }
            "rPr" => {}
            "comment" | "p" | "r" | "hyperlink" => {
                if node.name == "p" {
                    self.paragraphs.push(String::new());
                }
                for child in node.children {
                    self.append(child)?;
                }
            }
            "br" | "cr" => self.paragraphs.push(String::new()),
            "tab" => self
                .line()?
                .push_str(r#"<w:r><w:t xml:space="preserve"> </w:t></w:r>"#),
            "t" => {
                for (i, line) in node.text.split('\n').enumerate() {
                    if i != 0 {
                        self.paragraphs.push(String::new());
                    }
                    write!(
                        self.line()?,
                        r#"<w:r><w:t xml:space="preserve">{}</w:t></w:r>"#,
                        escape(line)
                    )
                    .unwrap();
                }
            }
            "drawing" => {
                let pic = (*node
                    .picture
                    .ok_or_else(|| invalid(crate::i18n::tr("批注中的 drawing 缺少图像")))?)
                .map_err(|reason| {
                    invalid(crate::ui_format!(
                        "批注图片：{reason}",
                        "Comment image: {reason}"
                    ))
                })?;
                let image = pic.image;
                self.line()?.push_str(&drawing(
                    pic.ordinal,
                    &escape(&image.id),
                    &escape(&pic.label),
                    (image.width * 12700.).round() as u64,
                    (image.height * 12700.).round() as u64,
                ));
            }
            kind => {
                return Err(invalid(crate::ui_format!(
                    "批注包含暂不支持的内容（{kind}），可仅导出正文",
                    "Comment contains unsupported content ({kind}). Export the body only."
                )));
            }
        }
        Ok(())
    }

    fn line(&mut self) -> io::Result<&mut String> {
        self.paragraphs
            .last_mut()
            .ok_or_else(|| invalid(crate::i18n::tr("批注文字或图片缺少所属段落")))
    }

    pub fn write(&self, out: &mut String, namespace: &str) {
        for runs in &self.paragraphs {
            write!(out, r#"<w:p xmlns:w="{namespace}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">{runs}</w:p>"#).unwrap();
        }
    }
}

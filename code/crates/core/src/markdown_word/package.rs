use super::{WordExportOptions, WordSpacing};
use std::fmt::Write;
pub const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
pub const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/></Types>"#;
pub fn styles(options: WordExportOptions) -> String {
    let (after, line) = match options.spacing {
        WordSpacing::Standard => (120, 300),
        WordSpacing::Compact => (60, 264),
    };
    let mut s = format!(
        r#"{HEAD}<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Microsoft YaHei"/><w:sz w:val="22"/><w:lang w:val="en-US" w:eastAsia="zh-CN"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="{after}" w:line="{line}" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#
    );
    for (level, size) in [40, 32, 28, 26, 24, 22].into_iter().enumerate() {
        let h = level + 1;
        write!(s,r#"<w:style w:type="paragraph" w:styleId="Heading{h}"><w:name w:val="heading {h}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="180" w:after="80"/><w:outlineLvl w:val="{level}"/></w:pPr><w:rPr><w:b/><w:sz w:val="{size}"/></w:rPr></w:style>"#).unwrap();
    }
    s.push_str(r#"<w:style w:type="paragraph" w:styleId="BlockText"><w:name w:val="Block Text"/><w:basedOn w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="SourceCode"><w:name w:val="Source Code"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="80" w:before="60"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/><w:sz w:val="20"/></w:rPr></w:style><w:style w:type="character" w:styleId="VerbatimChar"><w:name w:val="Verbatim Char"/><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/></w:rPr></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="205880"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#);
    s
}
pub struct Numbering {
    pub level: usize,
    pub start: i32,
    pub ordered: bool,
    pub task: bool,
}
pub fn numbering(lists: &[Numbering]) -> String {
    let mut out = format!(r#"{HEAD}<w:numbering xmlns:w="{W}">"#);
    for (i, list) in lists.iter().enumerate() {
        let (level, start) = (list.level, list.start);
        let numfmt = if list.ordered { "decimal" } else { "bullet" };
        let marker = if list.task {
            String::new()
        } else if list.ordered {
            format!("%{}.", level + 1)
        } else {
            "•".into()
        };
        let left = 420 * (level + 1);
        write!(out,r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="multilevel"/><w:lvl w:ilvl="{level}"><w:start w:val="{start}"/><w:numFmt w:val="{numfmt}"/><w:lvlText w:val="{marker}"/><w:lvlJc w:val="left"/><w:pPr><w:tabs><w:tab w:val="num" w:pos="{left}"/></w:tabs><w:ind w:left="{left}" w:hanging="300"/></w:pPr></w:lvl></w:abstractNum>"#).unwrap();
    }
    for i in 0..lists.len() {
        write!(
            out,
            r#"<w:num w:numId="{}"><w:abstractNumId w:val="{i}"/></w:num>"#,
            i + 1
        )
        .unwrap();
    }
    out.push_str("</w:numbering>");
    out
}

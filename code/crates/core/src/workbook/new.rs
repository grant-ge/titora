use super::{CONTENT, Workbook, invalid};
use std::{
    io::{self, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use zip::{ZipWriter, write::SimpleFileOptions};

impl Workbook {
    /// Create an empty one-sheet workbook atomically at a new path.
    pub fn create(path: &Path) -> io::Result<()> {
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .xlsx 扩展名")));
        }
        let path = std::path::absolute(path)?;
        let mut file = NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| invalid(crate::i18n::tr("缺少目标目录")))?,
        )?;
        const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
        let mut zip = ZipWriter::new(file.as_file_mut());
        for (name, xml) in [
            (
                "[Content_Types].xml",
                format!(
                    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{CONTENT}"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#
                ),
            ),
            (
                "_rels/.rels",
                format!(
                    r#"<Relationships xmlns="{REL}"><Relationship Id="book" Type="{R}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/workbook.xml",
                format!(
                    r#"<workbook xmlns="{S}" xmlns:r="{R}"><sheets><sheet name="工作表1" sheetId="1" r:id="sheet1"/></sheets></workbook>"#
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    r#"<Relationships xmlns="{REL}"><Relationship Id="sheet1" Type="{R}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/worksheets/sheet1.xml",
                format!(
                    r#"<worksheet xmlns="{S}"><dimension ref="A1"/><sheetFormatPr defaultColWidth="16" defaultRowHeight="18"/><sheetData/></worksheet>"#
                ),
            ),
        ] {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(xml.as_bytes())?;
        }
        zip.finish()?.sync_all()?;
        file.persist_noclobber(path)?;
        Ok(())
    }
}

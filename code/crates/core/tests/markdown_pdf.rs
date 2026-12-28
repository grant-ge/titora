#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::tempdir;
use titora_core::{Document, PdfDocument, WordExportOptions, WordPaper, WordSpacing};
const SOURCE: &str = include_str!("fixtures/markdown-quote.md");
const PNG: &[u8] = include_bytes!("fixtures/registration.png");
fn open(dir: &Path) -> Document {
    fs::write(dir.join("registration.png"), PNG).unwrap();
    let path = dir.join("报价.md");
    fs::write(&path, SOURCE).unwrap();
    Document::open(&path).unwrap().0
}
#[test]
fn typesets_current_revision_and_preserves_other_files() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let doc = open(dir);
    let path = dir.join("报价.pdf");
    let revision = SOURCE
        .replace("9,450.75", "10,125.80")
        .replace("4,050.75", "4,725.80");
    assert_eq!(
        doc.export_markdown_pdf(&revision, &path, Default::default(), || false)
            .unwrap(),
        1
    );
    let pdf = PdfDocument::open(&path).unwrap();
    assert_eq!(pdf.search("10,125.80", 8, || false).unwrap().hits.len(), 2);
    assert!(pdf.search("9,450.75", 8, || false).unwrap().hits.is_empty());
    let original = fs::read(&path).unwrap();
    assert_eq!(
        doc.export_markdown_pdf("other", &path, Default::default(), || false)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_to_string(doc.path()).unwrap(), SOURCE);
}
#[test]
fn cancelled_or_invalid_markdown_leaves_destination_empty() {
    let tmp = tempdir().unwrap();
    let doc = open(tmp.path());
    let dir = tmp.path().join("exports");
    fs::create_dir(&dir).unwrap();
    let pdf = dir.join("report.pdf");
    let count = Cell::new(0);
    let result = doc.export_markdown_pdf(&SOURCE.repeat(10), &pdf, Default::default(), || {
        count.set(count.get() + 1);
        count.get() == 250
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    for invalid in [
        "[条款](#不存在)",
        "![](missing.png)",
        "![](https://example.com/logo.png)",
        "<iframe>raw</iframe>",
    ] {
        assert!(
            doc.export_markdown_pdf(invalid, &pdf, Default::default(), || false)
                .is_err()
        );
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}
#[test]
fn repeats_table_headings_when_a_row_wraps_onto_another_page() {
    let dir = tempdir().unwrap();
    let doc = open(dir.path());
    let mut source = String::from("| 项目编号 | 检查记录 | 金额 |\n|:---|:---|---:|\n");
    for i in 1..=50 {
        source.push_str(&format!("| REF-{i:03} | 安装后逐项检查 | 120.00 |\n"));
    }
    let notes = (1..=95)
        .map(|i| format!("项目记录 NOTE-{i:03}"))
        .collect::<Vec<_>>()
        .join("<br>");
    source.push_str(&format!("| REF-051 | {notes} | 38,500.00 |\n"));
    let options = WordExportOptions {
        paper: WordPaper::A4,
        margin_mm: 18,
        spacing: WordSpacing::Compact,
    };
    let path = dir.path().join("登记表.pdf");
    let pages = doc
        .export_markdown_pdf(&source, &path, options, || false)
        .unwrap();
    let pdf = PdfDocument::open(&path).unwrap();
    assert!(pages >= 3);
    let headers = pdf.search("项目编号", pages + 1, || false).unwrap();
    assert_eq!(
        headers.hits.iter().map(|h| h.page).collect::<Vec<_>>(),
        (1..=pages).collect::<Vec<_>>()
    );
    assert_eq!(pdf.search("REF-", 100, || false).unwrap().hits.len(), 51);
    assert_eq!(pdf.search("NOTE-", 100, || false).unwrap().hits.len(), 95);
    assert_eq!(pdf.search("38,500.00", 2, || false).unwrap().hits.len(), 1);
}

#[test]
#[ignore = "requires Poppler tools and Python for independent geometry checks"]
fn independently_reopens_quote_and_paginated_appendix() {
    let tmp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_MD_PDF_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| tmp.path().into());
    let doc = open(&dir);
    let mut source = SOURCE
        .replace("9,450.75", "10,125.80")
        .replace("4,050.75", "4,725.80");
    source.push_str("\n[查看附件](#签收) · [项目网站](https://example.com/docone)\n");
    for i in 1..=36 {
        source.push_str(&format!(
            "\n验收条款 {i:02}　安装人员须核对设备编号及登记色块。\n"
        ));
    }
    source.push_str("\n## 签收\n\n经办人签字并归档。\n");
    let pdf = dir.join("交付.pdf");
    let preview = dir.join("预览.pdf");
    let options = WordExportOptions {
        paper: WordPaper::Letter,
        margin_mm: 25,
        spacing: WordSpacing::Standard,
    };
    let pages = doc
        .export_markdown_pdf(&source, &preview, options, || false)
        .unwrap();
    assert!(pages >= 2);
    assert_eq!(
        doc.export_markdown_pdf(&source, &pdf, options, || false)
            .unwrap(),
        pages
    );
    let check = Command::new("python3")
        .arg("-c")
        .arg(include_str!("fixtures/check_markdown_pdf.py"))
        .arg(&dir)
        .arg(pages.to_string())
        .arg(if cfg!(any(windows, feature = "cairo-print-validation")) {
            "cairo"
        } else {
            "quartz"
        })
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
#[ignore = "independently decodes the PDF image with Poppler and Pillow"]
fn linked_jpeg_keeps_its_colors_and_target() -> io::Result<()> {
    let dir = tempdir()?;
    let doc = open(dir.path());
    let jpeg = dir.path().join("印章.jpg");
    fs::write(&jpeg, include_bytes!("fixtures/registration.jpg"))?;
    let source = "# 验收照片\n\n[![印章](印章.jpg)](https://example.com/o'brien)";
    let pdf = dir.path().join("验收照片.pdf");
    assert_eq!(
        doc.export_markdown_pdf(source, &pdf, Default::default(), || false)?,
        1
    );
    let check = Command::new("python3")
        .current_dir(dir.path())
        .args([
            "-c",
            r#"
from PIL import Image
from subprocess import check_output, run
from pathlib import Path
pdf = '验收照片.pdf'
assert "https://example.com/o'brien" in check_output(['pdfinfo', '-url', pdf], text=True)
run(['pdfimages', '-png', pdf, 'extracted'], check=True)
image, = Path('.').glob('extracted-*.png')
with Image.open(image) as raw, Image.open('印章.jpg') as jpg:
    got, source = raw.convert('RGB'), jpg.convert('RGB')
    assert got.size == source.size == (32, 16)
    for point in [(8,4), (24,4), (8,12), (24,12)]:
        assert max(abs(a-b) for a,b in zip(got.getpixel(point), source.getpixel(point))) < 4
"#,
        ])
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    fs::write(jpeg, &include_bytes!("fixtures/registration.jpg")[..16])?;
    let invalid = dir.path().join("损坏.pdf");
    assert!(
        doc.export_markdown_pdf(source, &invalid, Default::default(), || false)
            .is_err()
    );
    assert!(!invalid.exists());
    Ok(())
}

#[test]
#[ignore = "reads PDF page destinations and relocated URLs using Poppler"]
fn reviewed_ranges_keep_images_and_only_link_to_included_headings() -> io::Result<()> {
    let tmp = tempdir()?;
    let doc = open(tmp.path());
    let text = format!(
        "# First\n\n![印章](registration.png)\n\n[Here](#first) · [Last](#last) · [报价](附件.md)\n\n{}# Last",
        "核对条款。\n\n".repeat(95)
    );
    let revision = doc.markdown_print_revision(text, Default::default());
    let stage = tmp.path().join("stage.pdf");
    let dest = tmp.path().join("original.pdf");
    assert!(
        revision
            .write(&stage, &dest, Some(1..=1), &|| false)
            .is_err()
    );
    let count = revision.write(&stage, &dest, None, &|| false)?;
    assert!(count > 1);
    fs::remove_file(tmp.path().join("registration.png"))?;
    let folder = tmp.path().join("交付");
    fs::create_dir(&folder)?;
    let final_path = folder.join("定稿.pdf");
    assert_eq!(
        revision.write(&final_path, &final_path, Some(1..=1), &|| false)?,
        1
    );
    let check = Command::new("python3")
        .args([
            "-c",
            r##"
import subprocess, sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
for file, expected, prefix in [(sys.argv[1], {"1", sys.argv[3]}, ""), (sys.argv[2], {"1"}, "../")]:
    body = ET.fromstring(subprocess.check_output(["pdftohtml", "-xml", "-i", "-stdout", file]))
    links = {a.get("href") for a in body.iter("a")}
    assert {v.rsplit("#",1)[1] for v in links if ".html#" in v} == expected, links
    assert prefix+"附件.md" in {unquote(v) for v in links}, links
    images = subprocess.check_output(["pdfimages", "-list", file], text=True).splitlines()[2:]
    assert any(row.split()[2:5] == ["image", "32", "16"] for row in images), images
"##,
        ])
        .arg(&stage)
        .arg(&final_path)
        .arg(count.to_string())
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    Ok(())
}

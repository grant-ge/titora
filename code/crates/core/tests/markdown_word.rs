use std::{fs, io::Read, path::Path, process::Command};
use tempfile::tempdir;
use titora_core::{Document, WordDocument, WordExportOptions, WordPaper, WordSpacing};
use zip::ZipArchive;
const SOURCE: &str = include_str!("fixtures/markdown-quote.md");
const IMAGE: &[u8] = include_bytes!("fixtures/registration.png");
fn make_doc(dir: &Path) -> Document {
    fs::create_dir_all(dir.join("资料")).unwrap();
    fs::write(dir.join("registration.png"), IMAGE).unwrap();
    let path = dir.join("报价.md");
    fs::write(&path, "# 旧草稿").unwrap();
    Document::open(&path).unwrap().0
}
fn part(path: &Path, name: &str) -> String {
    let mut zip = ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut s = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}
#[test]
fn exports_the_current_revision_as_editable_word_content() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let doc = make_doc(dir);
    let path = dir.join("quote.docx");
    doc.export_docx(SOURCE, &path, Default::default()).unwrap();
    let xml = part(&path, "word/document.xml");
    for expected in [
        "Heading1",
        "Heading2",
        "<w:tbl>",
        "<w:numPr>",
        "<w:hyperlink w:anchor=",
        "<wp:inline>",
        "<w:tblHeader/>",
        "w:val=\"right\"",
        "<w:br/>",
        "☑",
        "☐",
        "9,450.75",
        "交付批次",
    ] {
        assert!(xml.contains(expected), "missing {expected}");
    }
    assert!(!xml.contains("旧草稿"));
    let num = part(&path, "word/numbering.xml");
    assert!(num.contains("<w:start w:val=\"3\"/>"));
    let mut zip = ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
    let mut image = vec![];
    zip.by_name("word/media/image1.png")
        .unwrap()
        .read_to_end(&mut image)
        .unwrap();
    assert_eq!(image, IMAGE);
    let mut word = WordDocument::open(&path).unwrap();
    assert_eq!(word.text(0), Some("华东项目交付报价"));
    let idx = (0..word.paragraphs().len())
        .find(|i| word.text(*i) == Some("4,050.75"))
        .unwrap();
    word.set_text(0, "修订报价").unwrap();
    word.set_text(idx, "4,100.00").unwrap();
    word.save().unwrap();
    assert_eq!(
        WordDocument::open(&path).unwrap().text(idx),
        Some("4,100.00")
    );
    assert_eq!(WordDocument::open(&path).unwrap().text(0), Some("修订报价"));
    assert_eq!(fs::read_to_string(doc.path()).unwrap(), "# 旧草稿");
}
#[test]
fn preserves_existing_outputs_and_reports_unconvertible_inputs() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let doc = make_doc(dir);
    let path = dir.join("quote.docx");
    for source in [
        "![missing](no.png)",
        "![external](https://example.org/x.jpg)",
        "<div>正文</div>",
        "[失效](#缺失)",
        "bad\x01",
    ] {
        assert!(
            doc.export_docx(source, &path, Default::default()).is_err(),
            "{source}"
        );
        assert!(!path.exists());
    }
    let calls = std::cell::Cell::new(0);
    let cancelled = doc.export_docx_cancellable(SOURCE, &path, Default::default(), || {
        calls.set(calls.get() + 1);
        calls.get() > 8
    });
    assert_eq!(
        cancelled.unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    assert!(!path.exists());
    fs::write(&path, b"existing").unwrap();
    assert!(doc.export_docx(SOURCE, &path, Default::default()).is_err());
    assert_eq!(fs::read(path).unwrap(), b"existing");
}
#[test]
#[ignore = "independent DOCX re-import with Pandoc"]
fn pandoc_reopens_headings_lists_table_picture_and_code() {
    let tmp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_MD_WORD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| tmp.path().into());
    let doc = make_doc(&dir);
    let out = dir.join("交付报价.docx");
    doc.export_docx(SOURCE, &out, Default::default()).unwrap();
    let result = Command::new("pandoc")
        .arg(&out)
        .args(["-t", "json"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let ast: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let blocks = ast["blocks"].as_array().unwrap();
    for ty in ["Header", "Table", "OrderedList", "CodeBlock"] {
        assert!(blocks.iter().any(|v| v["t"] == ty), "{ty}: {ast}");
    }
    let list = blocks.iter().find(|v| v["t"] == "OrderedList").unwrap();
    assert_eq!(list["c"][0][0], 3);
    let repr = ast.to_string();
    for text in [
        "BulletList",
        "Strong",
        "9,450.75",
        "打印登记色块",
        "image1.png",
        "HD-024",
        "Link",
    ] {
        assert!(repr.contains(text), "{text}");
    }
}
#[test]
fn exports_jpeg_and_rebases_links_for_a_different_output_folder() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let doc = make_doc(dir);
    fs::create_dir(dir.join("out")).unwrap();
    fs::write(
        dir.join("资料/样 张.jpg"),
        include_bytes!("fixtures/registration.jpg"),
    )
    .unwrap();
    let out = dir.join("out/test.docx");
    doc.export_docx("![图](<资料/样 张.jpg>) ![同图](资料/样%20张.jpg) [附件](<资料/样 张.jpg>)\n\n[网页](https://example.org/?x=1&y=2)",&out,WordExportOptions{paper:WordPaper::Letter,spacing:WordSpacing::Compact,margin_mm:18}).unwrap();
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains("12240") && xml.matches("wp:docPr").count() == 2);
    let rel = part(&out, "word/_rels/document.xml.rels");
    assert!(
        rel.contains("../%E8%B5%84%E6%96%99/%E6%A0%B7%20%E5%BC%A0.jpg")
            && rel.contains("x=1&amp;y=2")
            && rel.matches("relationships/image").count() == 1,
        "{rel}"
    );
}

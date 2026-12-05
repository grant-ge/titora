use std::{
    cell::Cell,
    fs,
    io::{self, Read, Write},
    path::Path,
    process::Command,
};
use tempfile::tempdir;
use titora_core::{
    Document, MarkdownExportOptions, MarkdownListMode, MarkdownTableMode, WordDocument,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
const SOURCE: &str = include_str!("fixtures/markdown-quote.md");
const PNG: &[u8] = include_bytes!("fixtures/registration.png");
fn quote(dir: &Path) -> WordDocument {
    let source = dir.join("报价.md");
    fs::write(&source, SOURCE).unwrap();
    fs::write(dir.join("registration.png"), PNG).unwrap();
    let doc = Document::open(&source).unwrap().0;
    let path = dir.join("quote.docx");
    doc.export_docx(SOURCE, &path, Default::default()).unwrap();
    WordDocument::open(&path).unwrap()
}
#[test]
fn exports_edited_revision_into_markdown_with_working_relative_assets() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = quote(dir);
    let idx = (0..doc.paragraphs().len())
        .find(|i| doc.text(*i) == Some("4,050.75"))
        .unwrap();
    doc.set_text(idx, "4,100.00").unwrap();
    let job = doc.markdown_export().unwrap();
    fs::write(doc.path(), b"changed on disk").unwrap();
    doc.set_text(idx, "other revision").unwrap();
    let out = dir.join("交付 副本.md");
    let plan = job.prepare(&out, &Default::default(), || false).unwrap();
    assert_eq!(plan.warnings().collect::<Vec<_>>(), Vec::<&str>::new());
    assert_eq!(
        plan.media_directory(),
        Some(
            dir.canonicalize()
                .unwrap()
                .join("交付 副本.media")
                .as_path()
        )
    );
    assert!(!out.exists() && !dir.join("交付 副本.media").exists());
    plan.publish(|| false).unwrap();
    let text = fs::read_to_string(&out).unwrap();
    for s in [
        "# 华东项目交付报价",
        "## 费用明细",
        "**9,450.75**",
        "4,100.00",
        "[交付步骤](#交付步骤)",
        "3. 到场",
        "   - 核对",
        "4. 完成",
        "- [x] 金额",
        "- [ ] 等待",
        "```\n项目编号",
        "![打印登记色块]",
    ] {
        assert!(text.contains(s), "{s}: {text}");
    }
    assert!(!text.contains("other revision"));
    let image = dir.join("交付 副本.media/image-1.png");
    assert_eq!(fs::read(&image).unwrap(), PNG);
    let (again, source) = Document::open(&out).unwrap();
    again
        .export_docx(&source, &dir.join("roundtrip.docx"), Default::default())
        .unwrap();
    assert_eq!(fs::read(doc.path()).unwrap(), b"changed on disk");
}
#[test]
fn publishing_cancels_or_rolls_back_without_overwriting_either_destination() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let job = quote(dir).markdown_export().unwrap();
    let out = dir.join("result.md");
    let media = dir.join("result.media");
    let opt = MarkdownExportOptions::default();
    let plan = job.prepare(&out, &opt, || false).unwrap();
    let calls = Cell::new(0);
    assert_eq!(
        plan.publish(|| {
            calls.set(calls.get() + 1);
            calls.get() == 3
        })
        .unwrap_err()
        .kind(),
        io::ErrorKind::Interrupted
    );
    assert!(!out.exists() && !media.exists());
    let plan = job.prepare(&out, &opt, || false).unwrap();
    fs::write(&out, "other document").unwrap();
    assert!(plan.publish(|| false).is_err());
    assert!(!media.exists());
    assert_eq!(fs::read_to_string(&out).unwrap(), "other document");
    fs::remove_file(&out).unwrap();
    let plan = job.prepare(&out, &opt, || false).unwrap();
    fs::create_dir(&media).unwrap();
    fs::write(media.join("image-1.png"), "another image").unwrap();
    assert!(plan.publish(|| false).is_err());
    assert_eq!(
        fs::read_to_string(media.join("image-1.png")).unwrap(),
        "another image"
    );
    assert!(!out.exists());
    assert!(job.prepare(&out, &opt, || true).is_err());
}
#[test]
fn conversion_notices_can_be_declined_without_leaving_files() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let original = quote(dir);
    let changed = dir.join("revisions.docx");
    let mut source = ZipArchive::new(fs::File::open(original.path()).unwrap()).unwrap();
    let mut dest = ZipWriter::new(fs::File::create(&changed).unwrap());
    for i in 0..source.len() {
        let mut part = source.by_index(i).unwrap();
        if part.name() == "word/document.xml" {
            let mut xml = String::new();
            part.read_to_string(&mut xml).unwrap();
            assert!(xml.contains("<w:body>"));
            let revisions = r#"<w:p><w:del w:id="2"><w:r><w:delText>撤回内容</w:delText></w:r></w:del><w:ins w:id="3"><w:r><w:rPr><w:rStyle w:val="ClauseEmphasis"/><w:b w:val="false"/></w:rPr><w:t>新版本</w:t></w:r></w:ins></w:p>"#;
            let code = r#"<w:p><w:pPr><w:pStyle w:val="SourceCode"/></w:pPr><w:moveFrom><w:r><w:t>过时键名</w:t></w:r></w:moveFrom><w:r><w:rPr><w:vanish/></w:rPr><w:t>隐藏草案</w:t></w:r><w:moveTo><w:r><w:t>key[*]</w:t><w:tab/><w:t>value</w:t></w:r></w:moveTo></w:p>"#;
            let table = r#"<w:tbl><w:tr><w:tc><w:p><w:ins><w:r><w:t>新条款</w:t></w:r></w:ins></w:p></w:tc><w:tc><w:p><w:ins><w:r><w:t>最终价</w:t></w:r></w:ins></w:p></w:tc></w:tr><w:tr><w:trPr><w:del/></w:trPr><w:tc><w:p><w:r><w:t>已撤回的行</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
            dest.start_file(part.name(), SimpleFileOptions::default())
                .unwrap();
            dest.write_all(
                xml.replacen(
                    "<w:body>",
                    &format!("<w:body>{revisions}{code}{table}{revisions}"),
                    1,
                )
                .as_bytes(),
            )
            .unwrap();
        } else if part.name() == "word/styles.xml" {
            let mut xml = String::new();
            part.read_to_string(&mut xml).unwrap();
            let styles = r#"<w:style w:type="character" w:styleId="ClauseStrong"><w:rPr><w:b/></w:rPr></w:style><w:style w:type="character" w:styleId="ClauseEmphasis"><w:basedOn w:val="ClauseStrong"/><w:rPr><w:i/></w:rPr></w:style>"#;
            dest.start_file(part.name(), SimpleFileOptions::default())
                .unwrap();
            dest.write_all(
                xml.replace("</w:styles>", &format!("{styles}</w:styles>"))
                    .as_bytes(),
            )
            .unwrap();
        } else {
            dest.raw_copy_file(part).unwrap();
        }
    }
    dest.finish().unwrap();
    let exports = dir.join("exports");
    fs::create_dir(&exports).unwrap();
    let job = WordDocument::open(&changed)
        .unwrap()
        .markdown_export()
        .unwrap();
    let out = exports.join("报价.md");
    let prepare = || job.prepare(&out, &Default::default(), || false).unwrap();
    let plan = prepare();
    assert!(plan.warnings().any(|notice| notice.contains("修订")));
    let notes = plan.review_notes();
    assert!(notes.contains("按接受修订后的正文导出，修订记录省略 · 正文第 1–2 段、表 1 第 1 行第 1–2 个单元格、正文第 6 段"), "{notes}");
    assert!(notes.contains("隐藏文字省略 · 正文第 2 段"), "{notes}");
    assert!(
        notes.contains("按最终版本省略已删除的表格行 · 表 1 第 2 行"),
        "{notes}"
    );
    drop(plan);
    assert_eq!(fs::read_dir(&exports).unwrap().count(), 0);
    prepare().publish(|| false).unwrap();
    let text = fs::read_to_string(out).unwrap();
    assert!(text.lines().any(|line| line == "*新版本*"));
    for hidden in ["撤回内容", "隐藏草案", "过时键名", "已撤回的行"] {
        assert!(!text.contains(hidden) && !notes.contains(hidden));
    }
    assert!(text.contains("```\nkey[*]\tvalue\n```"), "{text}");
}

#[test]
fn selectable_list_and_table_modes_and_media_parent() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let doc = quote(dir);
    let dest = dir.join("exports");
    let images = dir.join("图片");
    fs::create_dir(&dest).unwrap();
    fs::create_dir(&images).unwrap();
    let out = dest.join("result.md");
    let opt = MarkdownExportOptions {
        media_parent: Some(images.clone()),
        tables: MarkdownTableMode::Rows,
        lists: MarkdownListMode::Bullets,
    };
    doc.markdown_export()
        .unwrap()
        .prepare(&out, &opt, || false)
        .unwrap()
        .publish(|| false)
        .unwrap();
    let md = fs::read_to_string(out).unwrap();
    assert!(
        md.contains("- 到场")
            && md.contains("第 1 行")
            && md.contains("../")
            && !md.contains("| ---"),
        "{md}"
    );
    assert_eq!(
        fs::read(images.join("result.media/image-1.png")).unwrap(),
        PNG
    );
}
#[test]
#[ignore = "requires independent DOCX generation and GFM re-import with Pandoc"]
fn independently_authored_word_file_exports_as_structured_gfm() {
    let temp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_WORD_MD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| temp.path().into());
    fs::write(dir.join("source.md"), SOURCE).unwrap();
    fs::write(dir.join("registration.png"), PNG).unwrap();
    let docx = dir.join("independent.docx");
    assert!(
        Command::new("pandoc")
            .current_dir(&dir)
            .args(["-f", "gfm", "source.md", "-o"])
            .arg(&docx)
            .status()
            .unwrap()
            .success()
    );
    let doc = WordDocument::open(&docx).unwrap();
    let out = dir.join("客户报价.md");
    let plan = doc
        .markdown_export()
        .unwrap()
        .prepare(&out, &Default::default(), || false)
        .unwrap();
    let warnings = plan.warnings().collect::<Vec<_>>();
    let (_, w, h) = doc
        .paragraphs()
        .iter()
        .find_map(|p| p.inline_picture(0))
        .unwrap();
    if (w * 4. / 3. - 32.).abs() >= 0.5 || (h * 4. / 3. - 16.).abs() >= 0.5 {
        assert_eq!(warnings, ["Markdown 使用原图尺寸，Word 图框尺寸省略"]);
    } else {
        assert!(warnings.is_empty(), "{warnings:?}");
    }
    plan.publish(|| false).unwrap();
    let result = Command::new("pandoc")
        .args(["-f", "gfm", "-t", "json"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(result.status.success());
    let ast: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let repr = ast.to_string();
    for t in [
        "Header",
        "Table",
        "AlignRight",
        "OrderedList",
        "BulletList",
        "BlockQuote",
        "CodeBlock",
        "Image",
        "Strong",
        "Link",
        "9,450.75",
        "#交付步骤",
    ] {
        assert!(repr.contains(t), "{t}: {repr}");
    }
    let list = ast["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["t"] == "OrderedList")
        .unwrap();
    assert_eq!(list["c"][0][0], 3);
    assert_eq!(list["c"][1].as_array().unwrap().len(), 2);
    assert_eq!(
        fs::read(dir.join("客户报价.media/image-1.png")).unwrap(),
        PNG
    );
    let reopened = dir.join("reopened.docx");
    let process = Command::new("pandoc")
        .current_dir(&dir)
        .arg(out.file_name().unwrap())
        .args(["-f", "gfm", "-o"])
        .arg(&reopened)
        .output()
        .unwrap();
    assert!(
        process.status.success(),
        "{}",
        String::from_utf8_lossy(&process.stderr)
    );
    let mut package = ZipArchive::new(fs::File::open(reopened).unwrap()).unwrap();
    let embedded: Vec<_> = package
        .file_names()
        .filter(|name| name.starts_with("word/media/") && !name.ends_with('/'))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        embedded.len(),
        1,
        "{}",
        String::from_utf8_lossy(&process.stderr)
    );
    let mut bytes = Vec::new();
    package
        .by_name(&embedded[0])
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, PNG);
}

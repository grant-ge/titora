use std::{fs, io::Read};
use tempfile::tempdir;
use titora_core::{Document, PreviewImages, Tree};

const PNG: &[u8] = include_bytes!("fixtures/registration.png");
const JPEG: &[u8] = include_bytes!("fixtures/registration.jpg");

#[test]
fn same_relative_image_in_two_folders_and_after_save_as_matches_export() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = "# 核对签章\n\n![签章](<附件/签 章>)\n";
    for (folder, image) in [("甲", PNG), ("乙", JPEG)] {
        let assets = root.join(folder).join("附件");
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("签 章"), image).unwrap();
    }
    fs::write(root.join("甲/合同.md"), source).unwrap();
    let tree = Tree::open(&root).unwrap();
    let (first, text) = Document::open(&tree.root.join("甲/合同.md")).unwrap();
    let other = first.save_as(&root.join("乙/合同.md"), &text).unwrap();
    for (document, image, ext) in [(&first, PNG, "png"), (&other, JPEG, "jpeg")] {
        let preview = PreviewImages::prepare(document.path(), &text).unwrap();
        assert!(preview.issues.is_empty(), "{:?}", preview.issues);
        assert!(preview.markdown.is_none());
        let path = preview.file_for("附件/签%20章").unwrap();
        assert_eq!(fs::read(path).unwrap(), image);
        assert_eq!(preview.file_for("附件/签 章"), Some(path));
        let target = document.path().with_extension("docx");
        document
            .export_docx(&text, &target, Default::default())
            .unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(target).unwrap()).unwrap();
        let mut embedded = Vec::new();
        zip.by_name(&format!("word/media/image1.{ext}"))
            .unwrap()
            .read_to_end(&mut embedded)
            .unwrap();
        assert_eq!(embedded, image);
        assert_eq!(fs::read_to_string(document.path()).unwrap(), source);
    }
}

#[test]
fn expands_references_in_lists_quotes_and_tables_but_preserves_code_and_links() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("说明.md");
    fs::write(root.join("图 片.png"), PNG).unwrap();
    let text = "# 说明\n\n> [![页首][图]](合同.pdf)\n\n- ![图][]\n\n| 项 | 图 |\n|---|---|\n| 章 | ![图] |\n\n`![忽略][图]`\n\n~~~text\n![图]\n~~~\n\n[图]: <图 片.png> \"标题\"\n";
    let preview = PreviewImages::prepare(&path, text).unwrap();
    let resources = PreviewImages::resources(&path, text).unwrap();
    assert!(resources.markdown.is_none());
    assert!(resources.issues.is_empty());
    assert!(resources.same_files(&preview));
    assert_eq!(
        fs::read(resources.file_for("图%20片.png").unwrap()).unwrap(),
        PNG
    );
    assert!(preview.issues.is_empty());
    let expanded = preview.markdown.unwrap();
    assert!(expanded.contains("> [![页首]("), "{expanded}");
    assert!(expanded.contains(")](合同.pdf)"));
    assert!(expanded.contains("- ![图]("));
    assert!(expanded.contains("| 章 | ![图]("));
    assert!(expanded.contains("`![忽略][图]`\n\n~~~text\n![图]\n~~~"));
    assert!(expanded.contains("[图]: <图 片.png> \"标题\""));
    let again = PreviewImages::prepare(&path, &expanded).unwrap();
    assert!(again.markdown.is_none(), "{expanded}");
    assert!(again.issues.is_empty(), "{expanded}");
    assert_eq!(
        fs::read(again.file_for("图%20片.png").unwrap()).unwrap(),
        PNG
    );
}

#[test]
fn missing_and_remote_images_report_the_source_line_and_recheck_cleanly() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("说明.md");
    let text = "![签字](缺失.png)\n\n![远图](https://example.invalid/remote.png)\n\n![共享](//server/pic.jpg)\n\n![目录](.)\n\n`![不处理](x.png)`";
    let missing = PreviewImages::prepare(&path, text).unwrap();
    assert_eq!(missing.issues.len(), 4);
    assert!(missing.issues[0].contains("第 1 行 · 签字 · 缺失.png"));
    assert!(missing.issues[1].contains("第 3 行 · 远图"));
    assert!(missing.file_for("缺失.png").is_none());
    fs::write(root.join("缺失.png"), PNG).unwrap();
    fs::write(root.join("其他.png"), JPEG).unwrap();
    let refreshed = PreviewImages::prepare(&path, text).unwrap();
    assert_eq!(refreshed.issues.len(), 3);
    assert_eq!(
        refreshed
            .file_for("缺失.png")
            .unwrap()
            .canonicalize()
            .unwrap(),
        root.join("缺失.png")
    );
    for target in [
        "其他.png",
        "https://example.invalid/remote.png",
        "file://server/pic.jpg",
        ".",
    ] {
        assert!(refreshed.file_for(target).is_none());
    }
}

#[test]
fn decoded_literals_and_parent_directory_are_resolved_once() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("正文")).unwrap();
    fs::write(root.join("图 #100%20.png"), PNG).unwrap();
    let text = "![编号](../图%20%23100%2520.png)";
    let preview = PreviewImages::prepare(&root.join("正文/文档.md"), text).unwrap();
    assert!(preview.issues.is_empty());
    assert_eq!(
        preview
            .file_for("../图%20%23100%2520.png")
            .unwrap()
            .canonicalize()
            .unwrap(),
        root.join("图 #100%20.png")
    );
    assert!(preview.file_for("../图%20%23100%20.png").is_none());
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires Poppler pdfimages and Python Pillow"]
fn pdf_contains_the_image_from_the_directory_selected_by_save_as() {
    use std::process::Command;
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let text = "# 签章\n\n![客户章][章]\n\n[章]: <签 章.png>\n";
    let first = Document::create(&root.join("合同.md")).unwrap();
    fs::create_dir(root.join("归档")).unwrap();
    let copy = first.save_as(&root.join("归档/合同.md"), text).unwrap();
    for (doc, color) in [(&first, "red"), (&copy, "blue")] {
        let dir = doc.path().parent().unwrap();
        let image = dir.join("签 章.png");
        let make = Command::new("python3")
            .args([
                "-c",
                "import sys
from PIL import Image
Image.new('RGB', (32, 16), sys.argv[2]).save(sys.argv[1])",
            ])
            .arg(&image)
            .arg(color)
            .output()
            .unwrap();
        assert!(
            make.status.success(),
            "{}",
            String::from_utf8_lossy(&make.stderr)
        );
        let ready = PreviewImages::prepare(doc.path(), text).unwrap();
        let resolved = ready.file_for("签%20章.png").unwrap();
        assert_eq!(resolved, image);
        let path = doc.path().with_extension("pdf");
        doc.export_markdown_pdf(text, &path, Default::default(), || false)
            .unwrap();
        let extract = Command::new("pdfimages")
            .arg("-png")
            .arg(path)
            .arg(dir.join("印章"))
            .output()
            .unwrap();
        assert!(
            extract.status.success(),
            "{}",
            String::from_utf8_lossy(&extract.stderr)
        );
        let compare = Command::new("python3")
            .args([
                "-c",
                "import sys
from PIL import Image
a, b = [Image.open(p).convert('RGB') for p in sys.argv[1:]]
assert a.size == b.size and a.tobytes() == b.tobytes()",
            ])
            .arg(resolved)
            .arg(dir.join("印章-000.png"))
            .output()
            .unwrap();
        assert!(
            compare.status.success(),
            "{}",
            String::from_utf8_lossy(&compare.stderr)
        );
    }
}

#[test]
fn table_image_reference_preserves_literal_pipe_and_neighboring_cells() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("左右.png"), PNG).unwrap();
    let md =
        "| 项 | 示意 | 备注 |\n|---|---|---|\n| 1 | ![甲\\|乙][图] | 保留 |\n\n[图]: <左右.png>\n";
    let path = root.join("示意.md");
    let images = PreviewImages::prepare(&path, md).unwrap();
    assert!(images.issues.is_empty());
    let expanded = images.markdown.as_deref().unwrap();
    assert_eq!(
        expanded.lines().filter(|s| s.starts_with("| 1 ")).count(),
        1
    );
    let row = expanded.lines().find(|s| s.starts_with("| 1 ")).unwrap();
    let boundaries = row
        .match_indices('|')
        .filter(|(i, _)| *i == 0 || row.as_bytes()[i - 1] != b'\\')
        .count();
    assert_eq!(boundaries, 4, "{expanded}");
    let again = PreviewImages::prepare(&path, expanded).unwrap();
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    assert!(again.file_for("左右.png").is_some(), "{expanded}");
}

use std::{collections::HashMap, fs, io};
use tempfile::tempdir;
use titora_core::{
    Document, WorkspaceFile,
    batch::{self, BatchRevision, Collision, Progress, Request, Route},
};

#[test]
fn locations_refer_to_the_editor_revision_and_the_link_occurrence() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("草稿.md");
    fs::write(&path, "# 磁盘内容").unwrap();
    fs::write(
        dir.path().join("合同 A(2).md"),
        "\u{feff}# 金额\r\n\r\n# 金额",
    )
    .unwrap();
    let (doc, _) = Document::open(&path).unwrap();
    let source = "# 已更改\n\n[自身](#已更改) [本文件](草稿.md#已更改) [附件](<合同 A(2).md#金额-1>)\n\n[失效标题][条款] 与 [失效文件](未交付.pdf)\n\n> [再次引用][条款]\n\n`[示例](fake.md)` 和 [网站](https://example.invalid)\n\n[条款]: <合同 A(2).md#金额-2>";
    let issues = doc.review_markdown_references(source, || false).unwrap();
    assert_eq!(issues.iter().map(|s| s.line).collect::<Vec<_>>(), [5, 5, 7]);
    assert!(issues.iter().all(|s| !s.required));
    assert!(issues[0].reason.contains("金额-2"));
    assert!(issues[1].reason.contains("不存在"));
    assert_eq!(issues[0].target, issues[2].target);
    let required = doc
        .review_markdown_references(
            "[跳转](#磁盘内容)\n\n![示例][图]\n\n[图]: lost.png",
            || false,
        )
        .unwrap();
    assert_eq!(
        required
            .iter()
            .map(|i| (i.line, i.required))
            .collect::<Vec<_>>(),
        [(1, true), (3, true)]
    );
    assert_eq!(
        doc.review_markdown_references(source, || true)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::Interrupted
    );
}

#[test]
fn batch_review_freezes_the_revision_and_never_replaces_the_target_on_decline() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.md");
    let target = path.with_extension("docx");
    fs::write(&path, "# 磁盘报价").unwrap();
    fs::write(&target, b"prior delivery").unwrap();
    let (doc, _) = WorkspaceFile::open(&path).unwrap();
    let mut req = Request::new(doc.path().into()).unwrap();
    req.collision = Collision::Replace;
    let plan = batch::preview(&[req], None, &[], || false).unwrap();
    let source = "[附件](稍后补发.pdf)";
    for accept in [false, true] {
        let job = BatchRevision::capture(&doc, source, None, Route::MarkdownWord).unwrap();
        let mut result = Progress::Started;
        let mut seen = false;
        batch::execute(
            &plan,
            HashMap::from([(doc.path().into(), Ok(job))]),
            || false,
            |_, p| result = p,
            |_, notes| {
                assert!(notes.contains("第 1 行") && notes.contains("稍后补发.pdf"));
                assert_eq!(fs::read(&target).unwrap(), b"prior delivery");
                seen = true;
                accept
            },
        );
        assert!(seen);
        if accept {
            assert!(matches!(result, Progress::Written(_)));
            let (word, _) = WorkspaceFile::open(&target).unwrap();
            let WorkspaceFile::Word(word) = word else {
                panic!()
            };
            assert_eq!(word.text(0), Some("附件"));
        } else {
            assert!(matches!(result, Progress::Skipped(_)));
            assert_eq!(fs::read(&target).unwrap(), b"prior delivery");
        }
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn batch_pdf_checks_disk_links_and_isolates_required_failures() {
    let dir = tempdir().unwrap();
    let mut reqs = Vec::new();
    for (name, source) in [
        ("甲", "[附件](晚到.md)"),
        ("乙", "![印章](missing.png)"),
        ("丙", "[引用](#定稿)\n\n## 定稿"),
    ] {
        let path = dir.path().join(format!("{name}.md"));
        fs::write(&path, source).unwrap();
        let mut req = Request::new(path.canonicalize().unwrap()).unwrap();
        req.route = Route::MarkdownPdf;
        reqs.push(req);
    }
    let plan = batch::preview(&reqs, None, &[], || false).unwrap();
    let mut states = vec![Progress::Started; plan.len()];
    batch::execute(
        &plan,
        HashMap::new(),
        || false,
        |i, p| states[i] = p,
        |entry, notes| {
            assert!(notes.contains("晚到.md"));
            assert!(!entry.target().exists());
            true
        },
    );
    assert!(matches!(states[0], Progress::Written(_)));
    assert!(
        matches!(&states[1],Progress::Failed(s) if s.contains("第 1 行") && s.contains("missing.png"))
    );
    assert!(matches!(states[2], Progress::Written(_)));
    assert!(!dir.path().join("乙.pdf").exists());
    assert!(
        fs::read(dir.path().join("甲.pdf"))
            .unwrap()
            .starts_with(b"%PDF")
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independently reads PDF hyperlink annotations with Poppler"]
fn moved_delivery_keeps_pdf_attachments_relative_in_single_and_batch_exports() -> io::Result<()> {
    use std::process::Command;
    use url::Url;
    let tmp = tempdir()?;
    let root = tmp.path().join("原交付目录");
    let out = root.join("成品");
    let assets = root.join("附件");
    fs::create_dir_all(&out)?;
    fs::create_dir(&assets)?;
    fs::write(assets.join("报价 #100%.md"), "# 单价")?;
    let source = "[附件](<附件/报价 %23100%25.md#单价>)";
    let path = root.join("合同.md");
    fs::write(&path, source)?;
    let (doc, text) = Document::open(&path)?;
    doc.export_markdown_pdf(&text, &out.join("单份.pdf"), Default::default(), || false)?;
    let mut req = Request::new(doc.path().into()).unwrap();
    req.route = Route::MarkdownPdf;
    let plan = batch::preview(&[req], Some(&out), &[], || false)?;
    let mut state = Progress::Started;
    batch::execute(
        &plan,
        HashMap::new(),
        || false,
        |_, s| state = s,
        |_, _| panic!("有效引用无需确认"),
    );
    assert!(matches!(state, Progress::Written(_)));
    let moved = tmp.path().join("客户已归档");
    fs::rename(&root, &moved)?;
    for name in ["单份.pdf", "合同.pdf"] {
        let pdf = moved.join("成品").join(name);
        let result = Command::new("pdfinfo").arg("-url").arg(&pdf).output()?;
        assert!(result.status.success());
        let output = String::from_utf8(result.stdout).unwrap();
        let urls: Vec<_> = output
            .lines()
            .skip(1)
            .map(|line| line.split_whitespace().last().unwrap())
            .collect();
        assert!(!urls.is_empty(), "{output}");
        for target in urls {
            assert!(target.starts_with("../"), "{target}");
            let link = Url::from_file_path(pdf.canonicalize()?)
                .unwrap()
                .join(target)
                .unwrap();
            assert_eq!(
                link.to_file_path().unwrap().canonicalize()?,
                moved.join("附件/报价 #100%.md").canonicalize()?
            );
            assert_eq!(
                percent_encoding::percent_decode_str(link.fragment().unwrap())
                    .decode_utf8()
                    .unwrap(),
                "单价"
            );
        }
    }
    Ok(())
}

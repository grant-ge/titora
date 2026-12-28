use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::Command,
};
use tempfile::tempdir;
use titora_core::WordDocument;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAIN: &str = "custom/body.xml";
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/custom/body.xml"/></Relationships>"#;
const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="bin" ContentType="application/octet-stream"/><Override PartName="/custom/body.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
const BODY: &str = r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><d:body><d:p><d:pPr><d:keepNext/></d:pPr><d:r><d:t>合同金额 </d:t></d:r><d:r><d:rPr><d:b/></d:rPr><d:t>12</d:t></d:r><d:r><d:t>00 元</d:t></d:r></d:p><d:tbl><d:tr><d:tc><d:p><d:r><d:t xml:space="default">甲&amp;乙</d:t></d:r></d:p></d:tc></d:tr></d:tbl><d:p><d:ins d:id="3" d:author="测试"><d:r><d:t>保留修订</d:t></d:r></d:ins></d:p><d:sectPr><d:pgSz d:w="11906" d:h="16838"/></d:sectPr></d:body></d:document>"#;

fn fixture(path: &Path, body: &str, rels: &str) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name,bytes) in [("_rels/.rels",rels.as_bytes()),("[Content_Types].xml",TYPES.as_bytes()),(MAIN,body.as_bytes()),("custom/embeddings/item.bin",&[0,0xff,1,2][..]),("custom/_rels/body.xml.rels",br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/package" Target="embeddings/item.bin"/></Relationships>"#)] {
        zip.start_file(name,SimpleFileOptions::default()).unwrap();zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}
fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
    let mut result = BTreeMap::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let mut bytes = vec![];
        file.read_to_end(&mut bytes).unwrap();
        result.insert(file.name().to_owned(), bytes);
    }
    result
}

fn styled_fixture(source: &Path, body: &str, styles: &str) {
    fixture(source, body, RELS);
    let mut entries = parts(source);
    entries.insert("custom/_rels/body.xml.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="../format/text.xml"/></Relationships>"#.to_vec());
    entries.insert("[Content_Types].xml".into(), TYPES.replace("</Types>",r#"<Override PartName="/format/text.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#).into_bytes());
    entries.insert("format/text.xml".into(), styles.as_bytes().to_vec());
    let mut zip = ZipWriter::new(File::create(source).unwrap());
    for (name, bytes) in entries {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    drop(zip.finish().unwrap());
}

#[test]
fn edits_body_and_table_preserving_all_other_parts_and_run_styles() {
    let d = tempdir().unwrap();
    let path = d.path().join("合同.docx");
    fixture(&path, BODY, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    assert_eq!(doc.text(0), Some("合同金额 1200 元"));
    assert_eq!(doc.text(1), Some("甲&乙"));
    assert!(!doc.paragraphs()[2].editable());
    assert!(doc.set_text(2, "修改").is_err());
    doc.set_text(0, "合同金额 5938 元").unwrap();
    doc.set_text(1, " 甲<丙> ").unwrap();
    let copy = d.path().join("交付.docx");
    doc.save_as(&copy).unwrap();
    let mut before = parts(&path);
    let mut after = parts(&copy);
    assert_eq!(before.remove(MAIN).unwrap(), BODY.as_bytes());
    let xml = String::from_utf8(after.remove(MAIN).unwrap()).unwrap();
    assert!(xml.contains(r#"<d:rPr><d:b/></d:rPr><d:t>5938</d:t>"#));
    assert!(xml.contains(r#"<d:t xml:space="preserve"> 元</d:t>"#));
    assert!(xml.contains(r#"<d:t xml:space="preserve"> 甲&lt;丙&gt; </d:t>"#));
    assert!(xml.contains(r#"<d:ins d:id="3" d:author="测试">"#));
    assert_eq!(before, after);
    let reopened = WordDocument::open(&copy).unwrap();
    assert_eq!(reopened.text(0), Some("合同金额 5938 元"));
    assert_eq!(reopened.text(1), Some(" 甲<丙> "));
    doc.set_text(0, "合同金额 6000 元").unwrap();
    doc.save().unwrap();
    assert_eq!(
        WordDocument::open(&copy).unwrap().text(0),
        Some("合同金额 6000 元")
    );
}

#[test]
fn changed_source_blocks_overwrite_and_still_allows_copy_from_open_snapshot() {
    let d = tempdir().unwrap();
    let path = d.path().join("原件.docx");
    fixture(&path, BODY, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    doc.set_text(0, "新价").unwrap();
    let external = b"another application replaced the original";
    fs::write(&path, external).unwrap();
    assert!(doc.save().is_err());
    assert!(doc.save_as(&path).is_err());
    let copy = d.path().join("我的版本.docx");
    doc.save_as(&copy).unwrap();
    assert_eq!(WordDocument::open(&copy).unwrap().text(0), Some("新价"));
    assert_eq!(fs::read(path).unwrap(), external);
}

#[test]
fn refuses_external_main_relationships_and_wrong_content_types() {
    let d = tempdir().unwrap();
    let path = d.path().join("测试.docx");
    fixture(
        &path,
        BODY,
        &RELS.replace("Target=", r#"TargetMode="External" Target="#),
    );
    assert!(WordDocument::open(&path).is_err());
    fixture(
        &path,
        BODY,
        &RELS.replace("/custom/body.xml", "/custom/embeddings/item.bin"),
    );
    assert!(WordDocument::open(&path).is_err());
}

#[test]
#[ignore = "uses the independent Pandoc DOCX writer and reader"]
fn independent_reader_reopens_modified_table_with_media() {
    let d = tempdir().unwrap();
    // Small PNG used to check that unrelated embedded media survives a document edit.
    fs::write(
        d.path().join("标记.png"),
        [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 144, 72,
            113, 255, 15, 0, 3, 30, 1, 195, 186, 227, 29, 117, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
            96, 130,
        ],
    )
    .unwrap();
    fs::write(d.path().join("合同.md"),"# 采购合同\n\n双方确认以下报价。\n\n|项目|金额|\n|---|---:|\n|服务费|1200 元|\n\n![合同标记](标记.png)\n").unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("pandoc")
            .current_dir(d.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    run(&["合同.md", "-o", "合同.docx"]);
    let path = d.path().join("合同.docx");
    let output = d.path().join("交付.docx");
    let mut doc = WordDocument::open(&path).unwrap();
    let amount = (0..doc.paragraphs().len())
        .find(|&i| doc.text(i) == Some("1200 元"))
        .unwrap();
    doc.set_text(amount, "1560 元").unwrap();
    doc.save_as(&output).unwrap();
    let text = String::from_utf8(run(&["交付.docx", "-t", "plain"])).unwrap();
    assert!(
        text.contains("采购合同") && text.contains("1560 元") && !text.contains("1200 元"),
        "{text}"
    );
    let mut old = parts(&path);
    let mut new = parts(&output);
    assert!(old.keys().any(|name| name.starts_with("word/media/")));
    old.remove("word/document.xml");
    new.remove("word/document.xml");
    assert_eq!(old, new);
}

#[test]
fn edit_protection_and_tracking_settings_are_respected_at_their_related_location() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    for (rule, locked) in [
        (r#"<x:documentProtection x:enforcement="on"/>"#, true),
        ("<x:trackRevisions/>", true),
        (r#"<x:trackRevisions x:val="0"/>"#, false),
    ] {
        fixture(&path, BODY, RELS);
        let mut entries = parts(&path);
        entries.insert("custom/_rels/body.xml.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="../config/options.xml"/></Relationships>"#.to_vec());
        entries.insert("config/options.xml".into(),format!(r#"<x:settings xmlns:x="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{rule}</x:settings>"#).into_bytes());
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for (name, bytes) in entries {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&bytes).unwrap();
        }
        drop(zip.finish().unwrap());
        let mut doc = WordDocument::open(&path).unwrap();
        assert_eq!(doc.read_only_reason().is_some(), locked);
        assert_eq!(doc.text(2), Some("保留修订"));
        assert_eq!(doc.set_text(1, "修改").is_err(), locked);
        assert_eq!(
            doc.set_alignment(1, Some(titora_core::WordAlignment::Center))
                .is_err(),
            locked
        );
    }
}

#[test]
fn multi_paragraph_field_results_stay_read_only() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    let body = BODY
        .replace(
            "<d:body>",
            r#"<d:body><d:p><d:r><d:fldChar d:fldCharType="begin"/></d:r></d:p>"#,
        )
        .replace(
            "<d:tbl>",
            r#"<d:p><d:r><d:fldChar d:fldCharType="end"/></d:r></d:p><d:tbl>"#,
        );
    fixture(&path, &body, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    assert_eq!(doc.text(1), Some("合同金额 1200 元"));
    assert!(doc.set_text(1, "改字段结果").is_err());
    doc.set_text(3, "改表格单元格").unwrap();
    doc.save().unwrap();
    assert_eq!(
        WordDocument::open(&path).unwrap().text(3),
        Some("改表格单元格")
    );
}

#[test]
fn disjoint_edits_leave_intervening_styled_text_in_its_original_run() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("样式.docx");
    fixture(&path, BODY, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    doc.set_text(0, "确认金额 1200 圆").unwrap();
    doc.save().unwrap();
    let xml = String::from_utf8(parts(&path).remove(MAIN).unwrap()).unwrap();
    assert!(xml.contains("<d:rPr><d:b/></d:rPr><d:t>12</d:t>"));
    assert_eq!(
        WordDocument::open(&path).unwrap().text(0),
        Some("确认金额 1200 圆")
    );
}

#[test]
fn mixed_workspace_recovers_contract_edits_after_external_replacement() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let word = root.join("合同.DOCX");
    let markdown = root.join("说明.md");
    fixture(&word, BODY, RELS);
    let original = parts(&word);
    fs::write(&markdown, "项目说明").unwrap();
    let store = DraftStore::new(root.join("恢复")).unwrap();
    let (mut file, _) = WorkspaceFile::open(&word).unwrap();
    let WorkspaceFile::Word(doc) = &mut file else {
        panic!("expected DOCX")
    };
    doc.set_text(0, "第一次修改").unwrap();
    let id = store.checkpoint_word(None, doc).unwrap();
    let base = id.with_extension("wordbase");
    let base_modified = fs::metadata(&base).unwrap().modified().unwrap();
    doc.set_text(0, "最终金额 1888 元").unwrap();
    assert_eq!(store.checkpoint_word(Some(&id), doc).unwrap(), id);
    assert_eq!(
        fs::metadata(&base).unwrap().modified().unwrap(),
        base_modified
    );
    assert_eq!(store.entries().unwrap(), std::slice::from_ref(&id));
    let session = Session {
        tabs: vec![
            SavedTab {
                path: markdown,
                draft: None,
                text_position: None,
                grid: None,
            },
            SavedTab {
                path: word.clone(),
                draft: Some(id.clone()),
                text_position: None,
                grid: None,
            },
        ],
        active: Some(1),
        pinned: Some(0),
        preview: true,
        ..Default::default()
    };
    session.save(&root).unwrap();
    drop(file);
    fs::write(&word, b"external change").unwrap();
    let mut restored = Session::load(&root).unwrap().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    assert_eq!((restored.active, restored.pinned), (Some(1), Some(0)));
    assert_eq!(restored.tabs[0].text, "项目说明");
    let tab = &mut restored.tabs[1];
    assert_eq!(tab.document.path(), word);
    assert!(tab.document.save("").is_err());
    let copy = root.join("恢复的合同.docx");
    tab.document.save_as(&copy, "").unwrap();
    assert_eq!(
        WordDocument::open(&copy).unwrap().text(0),
        Some("最终金额 1888 元")
    );
    let after = parts(&copy);
    for (name, bytes) in original {
        if name != MAIN {
            assert_eq!(after.get(&name), Some(&bytes));
        }
    }
    assert_eq!(fs::read(&word).unwrap(), b"external change");
    DraftStore::remove(&id).unwrap();
    assert!(!base.exists());
    assert!(store.entries().unwrap().is_empty());
}

#[test]
fn recovery_retains_updated_conflict_baseline_after_an_earlier_save() {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("合同.docx");
    fixture(&path, BODY, RELS);
    let mut word = WordDocument::open(&path).unwrap();
    word.set_text(0, "已保存的金额").unwrap();
    word.save().unwrap();
    word.set_text(1, "未保存的表格").unwrap();
    let store = DraftStore::new(root.join("drafts")).unwrap();
    let id = store.checkpoint_word(None, &word).unwrap();
    drop(word);
    let mut recovered = Session::default().restore_tabs(Some(&store));
    assert_eq!(recovered.tabs.len(), 1);
    let WorkspaceFile::Word(doc) = &mut recovered.tabs[0].document else {
        panic!("expected DOCX");
    };
    doc.save().unwrap();
    let reopened = WordDocument::open(&path).unwrap();
    assert_eq!(reopened.text(0), Some("已保存的金额"));
    assert_eq!(reopened.text(1), Some("未保存的表格"));
    fs::write(id.with_extension("wordbase"), "broken snapshot").unwrap();
    let unreadable = Session::default().restore_tabs(Some(&store));
    assert!(unreadable.tabs.is_empty());
    assert_eq!(unreadable.warnings.len(), 1);
    assert!(id.exists());
}

#[test]
fn table_positions_keep_rows_columns_and_multi_paragraph_cells_together() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    let table = "<d:tbl><d:tr><d:tc><d:p/><d:p/></d:tc><d:tc><d:p/></d:tc></d:tr><d:tr><d:tc><d:p/></d:tc></d:tr></d:tbl>";
    fixture(
        &path,
        &BODY.replace("<d:sectPr>", &format!("{table}<d:sectPr>")),
        RELS,
    );
    let doc = WordDocument::open(&path).unwrap();
    let cells: Vec<_> = doc
        .paragraphs()
        .iter()
        .map(|p| p.cell.map(|c| (c.table, c.row, c.column)))
        .collect();
    assert_eq!(
        cells,
        [
            None,
            Some((1, 1, 1)),
            None,
            Some((2, 1, 1)),
            Some((2, 1, 1)),
            Some((2, 1, 2)),
            Some((2, 2, 1))
        ]
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn print_fixture() -> String {
    let terms = "付款条款应由双方书面确认。".repeat(60);
    format!(
        r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><d:body>
    <d:p><d:r><d:t>合同正文</d:t></d:r></d:p>
    <d:p><d:pPr><d:sectPr><d:pgSz d:w="10000" d:h="8000"/><d:pgMar d:top="400" d:left="600" d:bottom="400" d:right="600"/></d:sectPr></d:pPr><d:r><d:t>第一节结束</d:t></d:r></d:p>
    <d:p><d:r><d:t>第二节开始</d:t><d:br d:type="page"/><d:t>附件明细</d:t></d:r></d:p>
    <d:tbl><d:tblGrid><d:gridCol d:w="1440"/><d:gridCol d:w="4320"/></d:tblGrid><d:tr><d:tc><d:p><d:r><d:t>付款条件</d:t></d:r></d:p></d:tc><d:tc><d:p><d:r><d:t>{terms}尾款结清</d:t></d:r></d:p></d:tc></d:tr></d:tbl>
    <d:p><d:pPr><d:pageBreakBefore/></d:pPr><d:r><d:t>双方签字</d:t></d:r></d:p>
    <d:sectPr><d:pgSz d:w="7200" d:h="8400"/><d:pgMar d:top="600" d:left="720" d:bottom="600" d:right="720"/></d:sectPr>
    </d:body></d:document>"#
    )
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn exports_updated_word_body_and_keeps_existing_destinations() {
    let d = tempdir().unwrap();
    let path = d.path().join("合同.docx");
    let pdf = d.path().join("合同.pdf");
    fixture(&path, &print_fixture(), RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    doc.set_text(0, "合同修订稿").unwrap();
    assert!(doc.export_body_pdf(&pdf).unwrap() >= 5);
    let saved = fs::read(&pdf).unwrap();
    assert!(saved.starts_with(b"%PDF-"));
    assert!(doc.export_body_pdf(&pdf).is_err());
    assert_eq!(fs::read(&pdf).unwrap(), saved);
    fixture(&path, BODY, RELS);
    let error = WordDocument::open(&path)
        .unwrap()
        .export_body_pdf(&d.path().join("修订.pdf"))
        .unwrap_err();
    assert_eq!(error.to_string(), "正文第 3 段含插入修订，暂不支持排印");
    assert!(!d.path().join("修订.pdf").exists());
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn word_pdf_reports_the_blocking_object_in_preview_and_batch() {
    use titora_core::batch::{self, Collision, Progress, Request, Route};
    let dir = tempdir().unwrap();
    let source = dir.path().join("条款.docx");
    let output = dir.path().join("条款.pdf");
    fs::write(&output, b"previous delivery").unwrap();
    for (markup, location) in [
        (
            "<d:p><d:r><d:footnoteReference d:id='2'/></d:r></d:p>",
            "正文第 2 段含脚注引用，但文档缺少脚注部件",
        ),
        (
            "<d:p><d:r><d:endnoteReference d:id='2'/></d:r></d:p>",
            "正文第 2 段含尾注引用",
        ),
        ("<d:altChunk/>", "正文第 1 段之后含外部格式内容块"),
        (
            "<d:p><d:r><d:object/></d:r></d:p>",
            "正文第 2 段含嵌入对象（OLE）",
        ),
        (
            "<d:tbl><d:tr><d:tc><d:p/></d:tc><d:tc><d:tcPr><d:gridSpan d:val='2'/></d:tcPr><d:p/></d:tc></d:tr></d:tbl>",
            "表 1 第 1 行第 2 个单元格含横向合并单元格",
        ),
        (
            "<d:tbl><d:tr><d:tc><d:p/><d:tbl><d:tr><d:tc><d:p/></d:tc></d:tr></d:tbl></d:tc></d:tr></d:tbl>",
            "表 1 第 1 行第 1 个单元格含嵌套表格",
        ),
        (
            "<d:p><d:r><d:rPr><d:rPrChange/></d:rPr></d:r></d:p>",
            "正文第 2 段含格式修订",
        ),
        (
            "<d:p><m:oMath xmlns:m='http://purl.oclc.org/ooxml/officeDocument/math'/></d:p>",
            "正文第 2 段含数学公式",
        ),
    ] {
        fixture(
            &source,
            &format!(
                "<d:document xmlns:d='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><d:body><d:p/>{markup}</d:body></d:document>"
            ),
            RELS,
        );
        let original = fs::read(&source).unwrap();
        let print = WordDocument::open(&source)
            .unwrap()
            .body_pdf_range_export()
            .unwrap();
        let preview = dir.path().join("preview.pdf");
        let reason = print(&preview, Some(1..=1), &|| false)
            .unwrap_err()
            .to_string();
        assert_eq!(reason, format!("{location}，暂不支持排印"));
        assert!(!preview.exists());

        let mut request = Request::new(source.canonicalize().unwrap()).unwrap();
        request.route = Route::WordPdf;
        request.collision = Collision::Replace;
        let entries = batch::preview(&[request], None, &[], || false).unwrap();
        let mut state = Progress::Started;
        batch::execute(
            &entries,
            Default::default(),
            || false,
            |_, p| state = p,
            |_, _| false,
        );
        assert!(
            matches!(state, Progress::Failed(ref message) if message == &reason),
            "{state:?}"
        );
        assert_eq!(fs::read(&output).unwrap(), b"previous delivery");
        assert_eq!(fs::read(&source).unwrap(), original);
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn word_print_accepts_single_column_spans_and_explicitly_visible_text() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("正常.docx");
    let normal = print_fixture();
    let ordinary = normal
        .replace(
            "<d:tr>",
            "<d:tr><d:trPr><d:gridBefore d:val='0'/><d:gridAfter d:val='0'/></d:trPr>",
        )
        .replace("<d:tc>", "<d:tc><d:tcPr><d:gridSpan d:val='1'/></d:tcPr>")
        .replace(
            "<d:r><d:t>",
            "<d:r><d:rPr><d:vanish d:val='off'/></d:rPr><d:t>",
        );
    fixture(&src, &normal, RELS);
    let pages = WordDocument::open(&src)
        .unwrap()
        .export_body_pdf(&dir.path().join("原版.pdf"))
        .unwrap();
    fixture(&src, &ordinary, RELS);
    let updated = WordDocument::open(&src)
        .unwrap()
        .export_body_pdf(&dir.path().join("单列.pdf"))
        .unwrap();
    assert_eq!(updated, pages);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "checks physical PDF pages, searchable Chinese and boxes using Poppler"]
fn poppler_checks_typeset_contract() {
    let d = tempdir().unwrap();
    let docx = d.path().join("合同.docx");
    let pdf = d.path().join("排印.pdf");
    fixture(&docx, &print_fixture(), RELS);
    let mut doc = WordDocument::open(&docx).unwrap();
    doc.set_text(0, "采购合同修订稿").unwrap();
    let count = doc.export_body_pdf(&pdf).unwrap();
    let out = Command::new("pdftotext")
        .args(["-layout"])
        .arg(&pdf)
        .arg("-")
        .output()
        .unwrap();
    assert!(out.status.success());
    let extracted = String::from_utf8(out.stdout).unwrap();
    let pages: Vec<String> = extracted
        .split_terminator('\x0c')
        .map(|s| s.chars().filter(|c| !c.is_whitespace()).collect())
        .collect();
    assert_eq!(pages.len(), count);
    assert_eq!(pages[0], "采购合同修订稿第一节结束");
    assert_eq!(pages[1], "第二节开始");
    assert!(pages[2].starts_with("附件明细付款条件"));
    assert_eq!(pages[count - 1], "双方签字");
    let all = pages.concat();
    assert_eq!(all.matches("付款条款应由双方书面确认。").count(), 60);
    assert_eq!(all.matches("尾款结清").count(), 1);
    let out = Command::new("pdfinfo")
        .args(["-f", "1", "-l", "2"])
        .arg(&pdf)
        .output()
        .unwrap();
    assert!(out.status.success());
    let info = String::from_utf8(out.stdout).unwrap();
    assert!(
        info.contains("500 x 400 pts") && info.contains("360 x 420 pts"),
        "{info}"
    );
    let out = Command::new("pdftotext")
        .args(["-f", "1", "-l", "1", "-bbox"])
        .arg(&pdf)
        .arg("-")
        .output()
        .unwrap();
    assert!(out.status.success());
    let bbox = String::from_utf8(out.stdout).unwrap();
    let x: f64 = bbox
        .split("xMin=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let y: f64 = bbox
        .split("yMin=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((x - 30.).abs() < 1. && (y - 20.).abs() < 4., "{bbox}");
    let table = Command::new("pdftotext")
        .args(["-f", "3", "-l", "3", "-bbox"])
        .arg(&pdf)
        .arg("-")
        .output()
        .unwrap();
    assert!(table.status.success());
    let table = String::from_utf8(table.stdout).unwrap();
    for (phrase, left) in [(">付款条件", 40.), (">付款条款应", 112.)] {
        let word = table.lines().find(|line| line.contains(phrase)).unwrap();
        let x: f64 = word
            .split("xMin=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!((x - left).abs() < 1., "{word}");
    }
    if let Some(output) = std::env::var_os("DOCONE_QA_PDF") {
        fs::copy(&pdf, output).unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "checks Word style inheritance, text runs and spacing in the PDF using Poppler"]
fn poppler_checks_styled_contract_before_and_after_save() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("采购合同.docx");
    let body = r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><d:body>
        <d:p><d:pPr><d:pStyle d:val="ContractTitle"/></d:pPr><d:r><d:t>采购服务合同</d:t></d:r></d:p>
        <d:p><d:pPr><d:spacing d:before="200" d:after="280"/></d:pPr><d:r><d:t>合同含税总价为 </d:t></d:r><d:r><d:rPr><d:rStyle d:val="Amount"/></d:rPr><d:t>12000</d:t></d:r><d:r><d:t> 元。</d:t></d:r></d:p>
        <d:p><d:r><d:t>付款日以双方书面确认为准。</d:t></d:r></d:p>
        <d:p><d:pPr><d:jc d:val="right"/><d:spacing d:before="480"/></d:pPr><d:r><d:rPr><d:b d:val="off"/><d:sz d:val="20"/></d:rPr><d:t>双方签署</d:t></d:r></d:p>
        <d:p><d:pPr><d:spacing d:before="400" d:line="560" d:lineRule="exact"/></d:pPr><d:r><d:t>交付日期</d:t><d:br/><d:t>验收日期</d:t></d:r></d:p>
        <d:sectPr><d:pgSz d:w="9000" d:h="6800"/><d:pgMar d:top="600" d:bottom="600" d:left="800" d:right="800"/></d:sectPr></d:body></d:document>"#;
    let styles = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="24"/></w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:type="paragraph" w:default="1" w:styleId="Body"/>
        <w:style w:type="paragraph" w:styleId="Heading"><w:basedOn w:val="Body"/><w:pPr><w:jc w:val="center"/><w:spacing w:after="400"/></w:pPr><w:rPr><w:b/><w:sz w:val="42"/></w:rPr></w:style>
        <w:style w:type="paragraph" w:styleId="ContractTitle"><w:basedOn w:val="Heading"/><w:rPr><w:color w:val="18425E"/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Amount"><w:rPr><w:b/><w:color w:val="8A3529"/></w:rPr></w:style>
        </w:styles>"#;
    styled_fixture(&source, body, styles);
    let mut doc = WordDocument::open(&source).unwrap();
    doc.set_text(1, "合同含税总价为 38500 元。").unwrap();
    use titora_core::WordAlignment::{Center, Left, Right};
    assert_eq!(doc.direct_alignment(0), None);
    assert_eq!(doc.effective_alignment(0).unwrap(), Center);
    doc.set_alignment(0, Some(Left)).unwrap();
    assert_eq!(doc.effective_alignment(0).unwrap(), Left);
    doc.save().unwrap();
    let mut doc = WordDocument::open(&source).unwrap();
    assert_eq!(doc.direct_alignment(0), Some(Left));
    doc.set_alignment(0, None).unwrap();
    assert_eq!(doc.effective_alignment(0).unwrap(), Center);
    assert_eq!(doc.effective_alignment(3).unwrap(), Right);
    let projected = dir.path().join("未保存.pdf");
    let saved = dir.path().join("已保存.pdf");
    assert_eq!(doc.export_body_pdf(&projected).unwrap(), 1);
    doc.save().unwrap();
    WordDocument::open(&source)
        .unwrap()
        .export_body_pdf(&saved)
        .unwrap();
    let extract = |pdf: &Path| {
        let out = Command::new("pdftohtml")
            .args([
                "-xml",
                "-i",
                "-stdout",
                "-noroundcoord",
                "-zoom",
                "1",
                "-nomerge",
            ])
            .arg(pdf)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // Quartz assigns a fresh six-letter font subset name per export. Compare
        // the face, size, color and full page geometry across both documents.
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("<fontspec ")
                    && let Some((attributes, family)) = line.split_once("family=\"")
                    && let Some((subset, face)) = family.split_once('+')
                    && subset.len() == 6
                    && subset.bytes().all(|b| b.is_ascii_uppercase())
                {
                    format!("{attributes}family=\"{face}")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let xml = extract(&projected);
    assert_eq!(xml, extract(&saved));
    if let Some(output) = std::env::var_os("DOCONE_QA_STYLED_PDF") {
        fs::copy(&projected, output).unwrap();
    }
    let plain = Command::new("pdftotext")
        .args(["-layout"])
        .arg(&saved)
        .arg("-")
        .output()
        .unwrap();
    assert!(plain.status.success());
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert!(
        plain.contains("付款日以双方书面确认为准。") && plain.contains("双方签署"),
        "{plain}"
    );
    let text = |needle: &str| {
        xml.lines()
            .find(|s| s.starts_with("<text ") && s.contains(needle))
            .unwrap_or_else(|| panic!("{needle}: {xml}"))
    };
    let attr = |s: &str, key: &str| -> String {
        s.split_once(&format!("{key}=\""))
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap()
            .into()
    };
    let coordinate = |s: &str, key: &str| attr(s, key).parse::<f64>().unwrap();
    let font = |line: &str| {
        xml.lines()
            .find(|s| s.contains("<fontspec ") && attr(s, "id") == attr(line, "font"))
            .unwrap()
    };
    let title = text("采购服务合同");
    let body = text("合同含税总价为");
    let amount = text("38500");
    let terms = text("付款");
    let signature = text("签署");
    assert_eq!(attr(font(title), "size"), "21", "{xml}");
    assert_eq!(attr(font(body), "size"), "12", "{xml}");
    assert_eq!(attr(font(signature), "size"), "10", "{xml}");
    if cfg!(feature = "cairo-print-validation") {
        // Cairo can assign anonymous subset names to CFF fonts.
        assert_ne!(attr(font(title), "family"), attr(font(body), "family"));
        assert_ne!(attr(font(amount), "family"), attr(font(body), "family"));
    } else {
        assert!(
            font(title).contains("Semibold")
                && font(amount).contains("Semibold")
                && !font(body).contains("Semibold"),
            "{xml}"
        );
    }
    assert_eq!(attr(font(title), "color"), "#18425e", "{xml}");
    assert_eq!(attr(font(amount), "color"), "#8a3529", "{xml}");
    assert!(
        (coordinate(title, "left") + coordinate(title, "width") / 2. - 225.).abs() < 1.,
        "{xml}"
    );
    assert!(
        (coordinate(signature, "left") + coordinate(signature, "width") - 410.).abs() < 1.,
        "{xml}"
    );
    let gap =
        |a: &str, b: &str| coordinate(b, "top") - coordinate(a, "top") - coordinate(a, "height");
    // Pango and Core Text report different space between ink and the line box.
    // Check that the explicit paragraph spacing is present in addition to leading.
    let check_gap = |observed: f64, specified: f64| {
        if cfg!(feature = "cairo-print-validation") {
            assert!(
                (specified - 1. ..=specified + 10.).contains(&observed),
                "{xml}"
            );
        } else {
            assert!((observed - specified).abs() < 3., "{xml}");
        }
    };
    check_gap(gap(title, body), 20.);
    check_gap(gap(body, terms), 14.);
    assert!(
        (coordinate(text("验收"), "top") - coordinate(text("交付"), "top") - 28.).abs() < 0.1,
        "{xml}"
    );
    check_gap(gap(terms, signature), 24.);
}

fn drawing(id: &str, w: u32, h: u32) -> String {
    let (x, y) = (w * 12700, h * 12700);
    format!(
        r#"<d:drawing><wp:inline><wp:extent cx="{x}" cy="{y}"/><wp:docPr id="1" name="图标"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="2" name="图标"/><pic:cNvPicPr/></pic:nvPicPr>
    <pic:blipFill><a:blip r:embed="{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
    <pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{x}" cy="{y}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
    </pic:pic></a:graphicData></a:graphic></wp:inline></d:drawing>"#
    )
}

fn image_contract(path: &Path, transform: impl Fn(&str) -> String, png_relation: &str) {
    let png = drawing("P", 88, 72);
    let jpg = drawing("J", 64, 48);
    let body = format!(
        r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
        xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><d:body>
        <d:p><d:pPr><d:spacing d:after="1100"/></d:pPr><d:r><d:t>验收清单</d:t></d:r></d:p>
        <d:p><d:r><d:t>印章</d:t></d:r><d:r>{png}</d:r><d:r><d:t>核对完成</d:t></d:r></d:p>
        <d:tbl><d:tblGrid><d:gridCol d:w="3200"/></d:tblGrid><d:tr><d:tc><d:p><d:r>{jpg}</d:r><d:r><d:t>收货</d:t></d:r></d:p></d:tc></d:tr></d:tbl>
        <d:sectPr><d:pgSz d:w="4800" d:h="3200"/><d:pgMar d:top="400" d:bottom="400" d:left="400" d:right="400"/></d:sectPr>
        </d:body></d:document>"#
    );
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="P" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" {png_relation}/><Relationship Id="J" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="/assets/label.jpg"/></Relationships>"#
    );
    let ct=TYPES.replace("</Types>",r#"<Default Extension="png" ContentType="image/png"/><Default Extension="jpg" ContentType="image/jpeg"/></Types>"#);
    let body = transform(&body);
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, bytes) in [
        (MAIN, body.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        ("[Content_Types].xml", ct.as_bytes()),
        ("custom/_rels/body.xml.rels", rels.as_bytes()),
        (
            "assets/seal.png",
            include_bytes!("fixtures/registration.png").as_slice(),
        ),
        (
            "assets/label.jpg",
            include_bytes!("fixtures/registration.jpg").as_slice(),
        ),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn unsupported_drawing_retains_original_and_does_not_deliver_partial_pdf() {
    let d = tempdir().unwrap();
    let src = d.path().join("附件.docx");
    for (find, repl, relation) in [
        ("wp:inline", "wp:anchor", r#"Target="../assets/seal.png""#),
        (
            "<a:xfrm>",
            "<a:xfrm rot=\"100\">",
            r#"Target="../assets/seal.png""#,
        ),
        (
            "r:embed=\"P\"",
            "r:embed=\"missing\"",
            r#"Target="../assets/seal.png""#,
        ),
        (
            "a:stretch",
            "a:stretch",
            r#"Target="https://example.invalid/seal.png" TargetMode="External""#,
        ),
        ("a:stretch", "a:stretch", r#"Target="../../outside.png""#),
    ] {
        image_contract(&src, |s| s.replace(find, repl), relation);
        let original = fs::read(&src).unwrap();
        let mut doc = WordDocument::open(&src).unwrap();
        doc.set_text(0, "已验收").unwrap();
        let out = d.path().join("附件.pdf");
        assert!(doc.export_body_pdf(&out).is_err(), "{find}");
        assert!(!out.exists());
        assert_eq!(fs::read(&src).unwrap(), original);
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "checks native inline image positions and color orientation with Poppler"]
fn poppler_checks_embedded_images_on_their_original_lines_after_save_as() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("文件.docx");
    image_contract(&src, str::to_owned, r#"Target="../assets/seal.png""#);
    let mut doc = WordDocument::open(&src).unwrap();
    doc.set_text(0, "采购验收清单").unwrap();
    assert!(doc.set_text(1, "请核对完成").is_err());
    doc.set_text(1, "合同印章\u{fffc}已复核").unwrap();
    assert!(doc.set_text(2, "新增\u{fffc}\u{fffc}收货").is_err());
    let preview = dir.path().join("预览.pdf");
    assert_eq!(doc.export_body_pdf(&preview).unwrap(), 3);
    let copy = dir.path().join("交付.docx");
    doc.save_as(&copy).unwrap();
    let original = parts(&src);
    let modified = parts(&copy);
    for part in original.keys().filter(|k| k.as_str() != MAIN) {
        assert_eq!(original[part], modified[part]);
    }
    let pdf = dir.path().join("交付.pdf");
    let doc = WordDocument::open(&copy).unwrap();
    assert_eq!(doc.export_body_pdf(&pdf).unwrap(), 3);
    if let Some(path) = std::env::var_os("DOCONE_QA_IMAGE_PDF") {
        fs::copy(&pdf, path).unwrap();
    }

    let pages = Command::new("pdftotext")
        .arg("-layout")
        .arg(&pdf)
        .arg("-")
        .output()
        .unwrap();
    assert!(pages.status.success());
    let text = String::from_utf8(pages.stdout).unwrap();
    let text: Vec<_> = text
        .split_terminator('\x0c')
        .map(|p| p.split_whitespace().collect::<String>())
        .collect();
    assert_eq!(text, ["采购验收清单", "合同印章已复核", "收货"]);
    let list = Command::new("pdfimages")
        .arg("-list")
        .arg(&pdf)
        .output()
        .unwrap();
    assert!(list.status.success());
    let info = String::from_utf8(list.stdout).unwrap();
    let raster: Vec<_> = info
        .lines()
        .skip(2)
        .map(|s| s.split_whitespace().collect::<Vec<_>>())
        .collect();
    assert_eq!(raster.len(), 2, "{info}");
    for (n, row) in raster.iter().enumerate() {
        assert_eq!(row[0], (n + 2).to_string());
        assert_eq!(&row[2..5], ["image", "32", "16"]);
    }
    let geometry = |input: &Path| {
        let out = Command::new("pdftohtml")
            .current_dir(dir.path())
            .args(["-xml", "-stdout", "-noroundcoord", "-zoom", "1"])
            .arg(input)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("<image ") || l.starts_with("<text "))
            .map(|l| l.split(" src=").next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let positions = geometry(&pdf);
    assert_eq!(geometry(&preview), positions);
    let boxes: Vec<_> = positions
        .iter()
        .filter(|l| l.starts_with("<image "))
        .map(String::as_str)
        .collect();
    if cfg!(feature = "cairo-print-validation") {
        // The inline picture follows four shaped characters. Bound the variation
        // in their advance, and keep its physical size and the standalone image exact.
        assert_eq!(boxes.len(), 2);
        let coords: Vec<f64> = boxes[0]
            .split('"')
            .skip(1)
            .step_by(2)
            .map(|v| v.parse().unwrap())
            .collect();
        assert!((coords[0] - 20.).abs() < 1. && (coords[1] - 64.).abs() < 1.5);
        assert_eq!(coords[2..], [88., 72.]);
        assert_eq!(
            boxes[1],
            r#"<image top="24.000000" left="24.000000" width="64.000000" height="48.000000""#
        );
    } else {
        assert_eq!(
            boxes,
            [
                r#"<image top="20.000000" left="64.000000" width="88.000000" height="72.000000""#,
                r#"<image top="24.000000" left="24.000000" width="64.000000" height="48.000000""#
            ]
        );
    }
    let prefix = dir.path().join("page");
    let status = Command::new("pdftoppm")
        .args(["-r", "72"])
        .arg(&pdf)
        .arg(&prefix)
        .status()
        .unwrap();
    assert!(status.success());
    for (page, left, top, w, h) in [(2, 64, 20, 88, 72), (3, 24, 24, 64, 48)] {
        let ppm = fs::read(dir.path().join(format!("page-{page}.ppm"))).unwrap();
        let data = ppm.strip_prefix(b"P6\n240 160\n255\n").unwrap();
        let pixel = |x: usize, y: usize| &data[(y * 240 + x) * 3..(y * 240 + x) * 3 + 3];
        for (x, y, expected) in [
            (w / 4, h / 4, [213u8, 44, 39]),
            (3 * w / 4, h / 4, [33, 133, 78]),
            (w / 4, 3 * h / 4, [42, 78, 201]),
            (3 * w / 4, 3 * h / 4, [239, 186, 42]),
        ] {
            assert!(
                pixel(left + x, top + y)
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) < 8),
                "page {page}: {:?}",
                pixel(left + x, top + y)
            );
        }
        for (x, y) in [
            (left - 1, top + h / 2),
            (left + w + 1, top + h / 2),
            (left + w / 2, top - 1),
            (left + w / 2, top + h + 1),
        ] {
            assert!(
                pixel(x, y).iter().all(|v| *v > 245),
                "page {page} outside image ({x},{y}): {:?}",
                pixel(x, y)
            );
        }
    }
}

#[test]
fn consecutive_inline_pictures_preserve_anchor_order_and_the_original_media() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    image_contract(
        &path,
        |b| {
            b.replace(
                "</d:drawing></d:r><d:r><d:t>核对完成",
                &format!(
                    "</d:drawing>{}</d:r><d:r><d:t>核对完成",
                    drawing("P", 16, 12)
                ),
            )
            .replacen(
                "<d:r><d:drawing>",
                "<d:r><d:rPr><d:b/></d:rPr><d:drawing>",
                1,
            )
        },
        r#"Target="../assets/seal.png""#,
    );
    let mut doc = WordDocument::open(&path).unwrap();
    assert_eq!(doc.text(1), Some("印章\u{fffc}\u{fffc}核对完成"));
    let updated = "甲方和乙方印章\u{fffc} 新增<&> \u{fffc}已验收";
    doc.set_text(1, updated).unwrap();
    assert!(doc.set_text(1, "甲方印章\u{fffc}已验收").is_err());
    let found = doc.find_index().matches("已验收", || false).unwrap();
    let change = doc.replace_all_matches(&found, "已签收").unwrap();
    assert_eq!(
        doc.text(1),
        Some("甲方和乙方印章\u{fffc} 新增<&> \u{fffc}已签收")
    );
    let image = doc.find_index().matches("\u{fffc}", || false).unwrap();
    assert_eq!(
        (0..image.len())
            .map(|i| image.get(i).unwrap().paragraph)
            .collect::<Vec<_>>(),
        [1, 1, 2]
    );
    assert_eq!(doc.replace_all_matches(&image, "删除").unwrap().skipped, 3);
    doc.replay_replacement(&change, false).unwrap();
    let before = parts(&path);
    doc.save().unwrap();
    assert_eq!(WordDocument::open(&path).unwrap().text(1), Some(updated));
    let after = parts(&path);
    let xml = std::str::from_utf8(&after[MAIN]).unwrap();
    assert!(xml.contains(r#"</d:drawing></d:r><d:r><d:rPr><d:b/></d:rPr><d:t xml:space="preserve"> 新增&lt;&amp;&gt; </d:t></d:r><d:r><d:rPr><d:b/></d:rPr><d:drawing>"#));
    for (name, data) in before.iter().filter(|(k, _)| k.as_str() != MAIN) {
        assert_eq!(data, &after[name]);
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "imports a Pandoc-authored inline picture and checks its PDF dimensions with Poppler"]
fn pandoc_inline_image_survives_edit_save_and_print() {
    let d = tempdir().unwrap();
    fs::write(
        d.path().join("registration.png"),
        include_bytes!("fixtures/registration.png"),
    )
    .unwrap();
    fs::write(
        d.path().join("order.md"),
        "交付合同\n\n印章 ![](registration.png){width=48pt height=24pt} 完成核对。",
    )
    .unwrap();
    assert!(
        Command::new("pandoc")
            .args(["order.md", "-o", "order.docx"])
            .current_dir(d.path())
            .status()
            .unwrap()
            .success()
    );
    let src = d.path().join("order.docx");
    let mut doc = WordDocument::open(&src).unwrap();
    doc.set_text(1, "甲方印章 \u{fffc} 已完成核对。").unwrap();
    doc.save().unwrap();
    let doc = WordDocument::open(&src).unwrap();
    assert_eq!(doc.export_body_pdf(&d.path().join("order.pdf")).unwrap(), 1);
    let xml = Command::new("pdftohtml")
        .args([
            "-xml",
            "-noroundcoord",
            "-zoom",
            "1",
            "-stdout",
            "order.pdf",
        ])
        .current_dir(d.path())
        .output()
        .unwrap();
    assert!(xml.status.success());
    let xml = String::from_utf8(xml.stdout).unwrap();
    assert!(
        xml.lines().any(|line| line.starts_with("<image ")
            && line.contains(r#"width="48.000000" height="24.000000""#)),
        "{xml}"
    );
}

#[cfg(target_os = "macos")]
fn running_contract(path: &Path, field: &str) {
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let relns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let paper = r#"<w:pgSz w:w="6000" w:h="4400"/><w:pgMar w:top="400" w:bottom="400" w:left="400" w:right="400" w:header="160" w:footer="160"/>"#;
    let refs = r#"<w:headerReference w:type="default" r:id="odd"/><w:headerReference w:type="even" r:id="even"/><w:headerReference w:type="first" r:id="first"/><w:footerReference w:type="default" r:id="numbers"/><w:footerReference w:type="even" r:id="numbers"/><w:footerReference w:type="first" r:id="numbers"/>"#;
    let body = format!(
        r#"<w:document xmlns:w="{ns}" xmlns:r="{relns}"><w:body>
    <w:p><w:r><w:t>采购合同</w:t></w:r></w:p>
    <w:p><w:pPr><w:pageBreakBefore/><w:sectPr>{refs}<w:titlePg/>{paper}<w:pgNumType w:start="3"/></w:sectPr></w:pPr><w:r><w:t>交付日期</w:t></w:r></w:p>
    <w:p><w:r><w:t>金额清单</w:t></w:r></w:p>
    <w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>签署日期</w:t></w:r></w:p>
    <w:sectPr>{paper}<w:pgNumType w:start="8"/></w:sectPr></w:body></w:document>"#
    );
    let mut rels = String::from(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    let mut ct = TYPES.to_string();
    let mut entries = BTreeMap::new();
    for (id, kind, content) in [
        ("odd", "header", "合同条款"),
        ("even", "header", "验收清单"),
        ("first", "header", "采购协议"),
        ("numbers", "footer", ""),
        ("settings", "settings", ""),
    ] {
        let name = format!("stories/{id}.xml");
        rels.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{relns}/{kind}" Target="../{name}"/>"#
        ));
        ct=ct.replace("</Types>",&format!(r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/></Types>"#));
        let data = match kind {
            "header" => format!(
                r#"<w:hdr xmlns:w="{ns}"><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>{content}</w:t></w:r></w:p></w:hdr>"#
            ),
            "settings" => {
                format!(r#"<w:settings xmlns:w="{ns}"><w:evenAndOddHeaders/></w:settings>"#)
            }
            _ => format!(
                r#"<w:ftr xmlns:w="{ns}"><w:p><w:pPr><w:jc w:val="center"/></w:pPr>
            <w:r><w:t>页码 </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>{field}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>997</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
            <w:r><w:t> / </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>998</w:t></w:r></w:fldSimple>
            <w:r><w:t> · 本节 </w:t></w:r><w:fldSimple w:instr=" SECTIONPAGES "/></w:p></w:ftr>"#
            ),
        };
        entries.insert(name, data);
    }
    rels.push_str("</Relationships>");
    entries.insert("custom/_rels/body.xml.rels".into(), rels);
    entries.insert(MAIN.into(), body);
    entries.insert("_rels/.rels".into(), RELS.into());
    entries.insert("[Content_Types].xml".into(), ct);
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, xml) in entries {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn unsupported_running_field_keeps_source_editable_and_pdf_destination_intact() {
    let d = tempdir().unwrap();
    let src = d.path().join("协议.docx");
    running_contract(&src, "STYLEREF chapter");
    let mut doc = WordDocument::open(&src).unwrap();
    doc.set_text(0, "采购确认").unwrap();
    let copy = d.path().join("修订.docx");
    doc.save_as(&copy).unwrap();
    assert_eq!(WordDocument::open(&copy).unwrap().text(0), Some("采购确认"));
    let pdf = d.path().join("文件.pdf");
    let err = doc.export_body_pdf(&pdf).unwrap_err();
    assert!(
        err.to_string().contains("STYLEREF") && err.to_string().contains("页脚"),
        "{err}"
    );
    assert!(!pdf.exists());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "checks section headers, page fields and page bounds with Poppler"]
fn poppler_checks_running_text_after_restart_and_repagination() {
    let d = tempdir().unwrap();
    let src = d.path().join("协议.docx");
    running_contract(&src, " PAGE \\* MERGEFORMAT ");
    let mut doc = WordDocument::open(&src).unwrap();
    let read = |pdf: &Path| {
        let out = Command::new("pdftotext")
            .arg("-layout")
            .arg(pdf)
            .arg("-")
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .split_terminator('\x0c')
            .map(|s| s.split_whitespace().collect::<String>())
            .collect::<Vec<_>>()
    };
    let pdf = d.path().join("合同.pdf");
    assert_eq!(doc.export_body_pdf(&pdf).unwrap(), 4);
    assert_eq!(
        read(&pdf),
        [
            "采购协议采购合同页码3/4·本节2",
            "验收清单交付日期页码4/4·本节2",
            "验收清单金额清单页码8/4·本节2",
            "合同条款签署日期页码9/4·本节2"
        ]
    );
    let bounds = Command::new("pdftotext")
        .args(["-f", "1", "-l", "1", "-bbox"])
        .arg(&pdf)
        .arg("-")
        .output()
        .unwrap();
    assert!(bounds.status.success());
    let bounds = String::from_utf8(bounds.stdout).unwrap();
    let coordinate = |text: &str, key: &str| {
        bounds
            .lines()
            .find(|l| l.contains(&format!(">{text}</word>")))
            .unwrap()
            .split_once(&format!("{key}=\""))
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    assert!((coordinate("采购协议", "xMax") - 280.).abs() < 1.);
    let ink_tolerance = if cfg!(feature = "cairo-print-validation") {
        4.
    } else {
        1.
    };
    assert!(
        (coordinate("采购协议", "yMin") - 8.).abs() < ink_tolerance,
        "{bounds}"
    );
    assert!(coordinate("采购合同", "yMin") >= coordinate("采购协议", "yMax"));
    assert!((coordinate("页码", "yMax") - 212.).abs() < ink_tolerance);
    if let Some(path) = std::env::var_os("DOCONE_QA_RUNNING_PDF") {
        fs::copy(&pdf, path).unwrap();
    }
    doc.set_text(0, &"双方约定按期验收。".repeat(85)).unwrap();
    let copy = d.path().join("交付.docx");
    doc.save_as(&copy).unwrap();
    for (name, data) in parts(&src) {
        if name != MAIN {
            assert_eq!(parts(&copy)[&name], data);
        }
    }
    let pdf = d.path().join("交付.pdf");
    let pages = WordDocument::open(&copy)
        .unwrap()
        .export_body_pdf(&pdf)
        .unwrap();
    let text = read(&pdf);
    assert!(pages > 4);
    assert_eq!(text.len(), pages);
    for (i, page) in text.iter().enumerate() {
        let (n, section_total) = if i < pages - 2 {
            (3 + i, pages - 2)
        } else {
            (8 + i - (pages - 2), 2)
        };
        assert!(
            page.ends_with(&format!("页码{n}/{pages}·本节{section_total}")),
            "{page}"
        );
    }
}

#[test]
fn replace_exact_occurrences_preserves_runs_protected_text_and_recovered_drafts() {
    use titora_core::{DraftStore, SavedTab, Session};
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    let body = BODY
        .replace(">12<", ">甲<")
        .replace(">00 元<", ">方甲方 元<")
        .replace("甲&amp;乙", "甲方")
        .replace("保留修订", "甲方原条款");
    fixture(&path, &body, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    let index = doc.find_index();
    assert!(index.matches("", || false).unwrap().is_empty());
    assert!(index.matches("甲方", || true).is_err());
    let found = index.matches("甲方", || false).unwrap();
    let hits: Vec<_> = (0..found.len()).map(|i| found.get(i).unwrap()).collect();
    assert_eq!(
        hits.iter()
            .map(|h| (h.paragraph, h.editable))
            .collect::<Vec<_>>(),
        [(0, true), (0, true), (1, true), (2, false)]
    );
    let removed = doc.replace_matches(&hits[..1], "甲方", "").unwrap();
    let single = dir.path().join("单处.docx");
    doc.save_as(&single).unwrap();
    let xml = String::from_utf8(parts(&single).remove(MAIN).unwrap()).unwrap();
    assert!(xml.contains("<d:b/></d:rPr><d:t></d:t>") && xml.contains("<d:t>甲方 元</d:t>"));
    doc.replay_replacement(&removed, false).unwrap();
    assert!(doc.replace_all_matches(&found, "乙📄").is_err());
    let found = doc.find_index().matches("甲方", || false).unwrap();
    let op = doc.replace_all_matches(&found, "乙📄").unwrap();
    assert_eq!((op.count, op.skipped), (3, 1));
    assert_eq!(doc.text(0), Some("合同金额 乙📄乙📄 元"));
    assert_eq!(doc.text(2), Some("甲方原条款"));
    let store = DraftStore::new(dir.path().join("恢复")).unwrap();
    let saved = store.checkpoint_word(None, &doc).unwrap();
    let session = Session {
        tabs: vec![SavedTab {
            path: doc.path().into(),
            draft: Some(saved),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let copy = dir.path().join("恢复.docx");
    restored.tabs[0].document.save_as(&copy, "").unwrap();
    let mut original = parts(&path);
    let mut changed = parts(&copy);
    let expected = body
        .replace("<d:t>甲</d:t>", "<d:t>乙📄</d:t>")
        .replace(">方甲方 元<", ">乙📄 元<")
        .replace(">甲方</d:t>", ">乙📄</d:t>");
    assert_eq!(
        String::from_utf8(changed.remove(MAIN).unwrap()).unwrap(),
        expected
    );
    original.remove(MAIN);
    assert_eq!(original, changed);
    doc.replay_replacement(&op, false).unwrap();
    assert_eq!(doc.text(1), Some("甲方"));
    doc.replay_replacement(&op, true).unwrap();
    doc.set_text(1, "手动修改").unwrap();
    assert!(doc.replay_replacement(&op, false).is_err());
    assert_eq!(doc.text(0), Some("合同金额 乙📄乙📄 元"));
    let mut other = WordDocument::open(&path).unwrap();
    assert!(other.replay_replacement(&op, true).is_err());
}

#[test]
fn stale_or_overlapping_search_results_cannot_partially_edit_a_contract() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    fixture(&path, &BODY.replace("甲&amp;乙", "1200"), RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    let found = doc.find_index().matches("1200", || false).unwrap();
    let hits: Vec<_> = (0..found.len()).map(|i| found.get(i).unwrap()).collect();
    doc.set_text(1, "1201").unwrap();
    assert!(doc.replace_matches(&hits, "1200", "5000").is_err());
    assert_eq!(doc.text(0), Some("合同金额 1200 元"));
    assert!(
        doc.replace_matches(&[hits[0].clone(), hits[0].clone()], "1200", "5000")
            .is_err()
    );
    assert!(doc.replace_matches(&hits[..1], "1200", "a\nb").is_err());
    assert_eq!(doc.text(1), Some("1201"));
}

#[test]
fn alignment_changes_only_the_target_property_and_recovers_alongside_text() {
    use titora_core::{DraftStore, Session, WordAlignment::*, WorkspaceFile};
    let dir = tempdir().unwrap();
    let path = dir.path().join("段落.docx");
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let body = BODY.replace("<d:keepNext/>", "<d:keepNext/><d:ind d:left='200'/><d:outlineLvl d:val='1'/>")
        .replace("<d:tc><d:p>", "<d:tc><d:p><d:pPr><d:jc keep='yes' d:val = 'right'></d:jc></d:pPr>")
        .replace("<d:sectPr>", "<d:p foreign='a'/><d:p><d:pPr data='b'/></d:p><d:p><d:pPr><d:pPrChange/></d:pPr></d:p><d:sectPr>");
    fixture(&path, &body, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    doc.set_text(1, " 更新 ").unwrap();
    doc.set_alignment(0, Some(Center)).unwrap();
    doc.set_alignment(1, Some(Left)).unwrap();
    doc.set_alignment(3, Some(Right)).unwrap();
    doc.set_alignment(4, Some(Center)).unwrap();
    for i in [2, 5, 99] {
        assert!(doc.set_alignment(i, Some(Center)).is_err());
    }
    let store = DraftStore::new(dir.path().join("drafts")).unwrap();
    store.checkpoint_word(None, &doc).unwrap();
    let mut recovery = Session::default().restore_tabs(Some(&store));
    assert!(recovery.warnings.is_empty());
    let WorkspaceFile::Word(recovered) = &mut recovery.tabs[0].document else {
        panic!()
    };
    let copy = dir.path().join("恢复.docx");
    recovered.save_as(&copy).unwrap();
    let mut before = parts(&path);
    let mut after = parts(&copy);
    before.remove(MAIN);
    let edited = String::from_utf8(after.remove(MAIN).unwrap()).unwrap();
    assert_eq!(after, before);
    let jc = |v: &str| format!(r#"<w:jc xmlns:w="{ns}" w:val="{v}"/>"#);
    assert_eq!(
        edited,
        body.replace("<d:outlineLvl", &format!("{}<d:outlineLvl", jc("center")))
            .replace("'right'></d:jc>", "'left'></d:jc>")
            .replace(
                "xml:space=\"default\">甲&amp;乙",
                "xml:space=\"preserve\"> 更新 "
            )
            .replace(
                "foreign='a'/>",
                &format!(
                    r#"foreign='a'><w:pPr xmlns:w="{ns}"><w:jc w:val="right"/></w:pPr></d:p>"#
                )
            )
            .replace("data='b'/>", &format!("data='b'>{}</d:pPr>", jc("center")))
    );
    let mut copy = WordDocument::open(&copy).unwrap();
    assert_eq!(copy.effective_alignment(3).unwrap(), Right);
    copy.set_alignment(1, None).unwrap();
    copy.save().unwrap();
    assert_eq!(
        parts(copy.path())[MAIN],
        edited
            .replace("<d:jc keep='yes' d:val = 'left'></d:jc>", "")
            .as_bytes()
    );
    doc.set_alignment(0, None).unwrap();
    doc.set_alignment(1, Some(Right)).unwrap();
    doc.set_alignment(3, None).unwrap();
    doc.set_alignment(4, None).unwrap();
    doc.set_text(1, "甲&乙").unwrap();
    doc.save().unwrap();
    assert_eq!(parts(&path)[MAIN], body.as_bytes());
}

#[test]
fn strict_default_namespace_and_locally_rebound_prefix_keep_qualified_values() {
    use titora_core::WordAlignment::{Center, Right};
    let dir = tempdir().unwrap();
    let path = dir.path().join("严格.docx");
    let ns = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    let body = format!(
        r#"<document xmlns="{ns}" xmlns:w="urn:private"><body><p><r><t>A</t></r></p><p><pPr><jc xmlns:v="{ns}" w:val="keep" v:val='start'/></pPr><r><t>B</t></r></p></body></document>"#
    );
    fixture(&path, &body, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    doc.set_alignment(0, Some(Center)).unwrap();
    doc.set_alignment(1, Some(Right)).unwrap();
    doc.save().unwrap();
    let edited = String::from_utf8(parts(&path).remove(MAIN).unwrap()).unwrap();
    assert!(edited.contains("w:val=\"keep\" v:val='end'"));
    let doc = WordDocument::open(&path).unwrap();
    assert_eq!(doc.direct_alignment(0), Some(Center));
    assert_eq!(doc.direct_alignment(1), Some(Right));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "measures editable body and cell alignment in exported PDF with Poppler"]
fn alignment_geometry_of_unsaved_snapshot_and_reopened_docx() {
    use titora_core::WordAlignment::{Center, Right};
    let dir = tempdir().unwrap();
    let path = dir.path().join("Contract.docx");
    let p = |text: &str| format!("<d:p><d:r><d:t>{text}</d:t></d:r></d:p>");
    let body = format!(
        r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><d:body>{}{}{}<d:tbl><d:tblGrid><d:gridCol d:w="2800"/><d:gridCol d:w="4200"/></d:tblGrid><d:tr><d:tc>{}</d:tc><d:tc>{}</d:tc></d:tr></d:tbl><d:sectPr><d:pgSz d:w="9000" d:h="12000"/><d:pgMar d:left="800" d:right="1200"/></d:sectPr></d:body></d:document>"#,
        p("Left"),
        p("Center"),
        p("Right"),
        p("Cell"),
        p("Next")
    );
    fixture(&path, &body, RELS);
    let mut doc = WordDocument::open(&path).unwrap();
    doc.set_alignment(1, Some(Center)).unwrap();
    doc.set_alignment(2, Some(Right)).unwrap();
    doc.set_alignment(3, Some(Right)).unwrap();
    let preview = dir.path().join("preview.pdf");
    let job = doc.body_pdf_export().unwrap();
    doc.set_alignment(3, Some(Center)).unwrap();
    job(&preview).unwrap();
    doc.set_alignment(3, Some(Right)).unwrap();
    doc.save().unwrap();
    let saved = dir.path().join("saved.pdf");
    WordDocument::open(&path)
        .unwrap()
        .export_body_pdf(&saved)
        .unwrap();
    for pdf in [preview, saved] {
        let out = Command::new("pdftotext")
            .arg("-bbox")
            .arg(pdf)
            .arg("-")
            .output()
            .unwrap();
        assert!(out.status.success());
        let xml = String::from_utf8(out.stdout).unwrap();
        let x = |word: &str, key: &str| -> f64 {
            xml.lines()
                .find(|line| line.contains(&format!(">{word}</word>")))
                .unwrap()
                .split_once(&format!("{key}=\""))
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        assert!((x("Left", "xMin") - 40.).abs() < 2., "{xml}");
        assert!(
            ((x("Center", "xMin") + x("Center", "xMax")) / 2. - 215.).abs() < 2.,
            "{xml}"
        );
        assert!((x("Right", "xMax") - 390.).abs() < 2., "{xml}");
        assert!((x("Cell", "xMax") - 176.).abs() < 2., "{xml}");
        assert!((x("Next", "xMin") - 184.).abs() < 2., "{xml}");
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "Poppler measures the glyph positions produced by the two native Word print backends"]
fn justified_body_cell_and_soft_breaks_keep_the_final_line_short() {
    use titora_core::WordAlignment::{Justify, Left};
    let dir = tempdir().unwrap();
    let src = dir.path().join("contract.docx");
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let xml = format!(
        r#"<w:document xmlns:w="{ns}"><w:body>
    <w:p><w:pPr><w:pStyle w:val="Contract"/><w:jc w:val="left"/></w:pPr><w:r><w:t>采购 Alpha Beta Gamma 交付 Delta Epsilon 复核 Omega</w:t></w:r></w:p>
    <w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:r><w:t>签署复核</w:t><w:br/><w:t>End</w:t></w:r></w:p>
    <w:tbl><w:tblGrid><w:gridCol w:w="2540"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>本合同约定交付时间和签署条件各方确认生效</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
    <w:sectPr><w:pgSz w:w="4900" w:h="10000"/><w:pgMar w:left="800" w:right="600" w:top="500" w:bottom="500"/></w:sectPr></w:body></w:document>"#
    );
    fixture(&src, &xml, RELS);
    let measure = |path: &Path| {
        let out = Command::new("pdftotext")
            .arg("-bbox")
            .arg(path)
            .arg("-")
            .output()
            .unwrap();
        assert!(out.status.success());
        let xml = String::from_utf8(out.stdout).unwrap();
        let mut rows = BTreeMap::<i32, (f64, f64, String)>::new();
        for word in xml.lines().filter(|l| l.contains("<word ")) {
            let n = |key: &str| {
                word.split_once(&format!("{key}=\""))
                    .unwrap()
                    .1
                    .split('"')
                    .next()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap()
            };
            let label = word.split_once('>').unwrap().1.split('<').next().unwrap();
            let row = rows
                .entry(n("yMin").round() as i32)
                .or_insert((f64::MAX, 0., String::new()));
            row.0 = row.0.min(n("xMin"));
            row.1 = row.1.max(n("xMax"));
            row.2.push_str(label);
        }
        rows.into_values().collect::<Vec<_>>()
    };
    for compact in [false, true] {
        let mut items = parts(&src);
        let settings = if compact {
            "<w:compat><w:doNotExpandShiftReturn/></w:compat>"
        } else {
            ""
        };
        items.insert("custom/_rels/body.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/><Relationship Id="f" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_vec());
        items.insert(
            "custom/settings.xml".into(),
            format!(r#"<w:settings xmlns:w="{ns}">{settings}</w:settings>"#).into_bytes(),
        );
        items.insert("custom/styles.xml".into(), format!(r#"<w:styles xmlns:w="{ns}"><w:style w:type="paragraph" w:styleId="Body"><w:pPr><w:jc w:val="both"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Contract"><w:basedOn w:val="Body"/></w:style></w:styles>"#).into_bytes());
        let mut zip = ZipWriter::new(File::create(&src).unwrap());
        for (name, bytes) in items {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&bytes).unwrap();
        }
        zip.finish().unwrap();
        let mut doc = WordDocument::open(&src).unwrap();
        assert_eq!(doc.direct_alignment(1), Some(Justify));
        assert!(doc.can_align(1));
        assert_eq!(doc.effective_alignment(0).unwrap(), Left);
        doc.set_alignment(0, None).unwrap();
        assert_eq!(doc.effective_alignment(0).unwrap(), Justify);
        doc.set_alignment(2, Some(Justify)).unwrap();
        let preview = dir.path().join(format!("preview-{compact}.pdf"));
        let deliver = dir.path().join(format!("deliver-{compact}.pdf"));
        let job = doc.body_pdf_export().unwrap();
        doc.set_alignment(2, Some(Left)).unwrap();
        job(&preview).unwrap();
        doc.set_alignment(2, Some(Justify)).unwrap();
        let copy = dir.path().join(format!("saved-{compact}.docx"));
        doc.save_as(&copy).unwrap();
        WordDocument::open(&copy)
            .unwrap()
            .export_body_pdf(&deliver)
            .unwrap();
        let rows = measure(&preview);
        assert_eq!(rows, measure(&deliver));
        let soft = rows
            .iter()
            .position(|r| r.2 == "签署复核")
            .unwrap_or_else(|| panic!("{rows:?}"));
        assert!(soft >= 2, "{rows:?}");
        for row in &rows[..soft - 1] {
            assert!(
                (row.0 - 40.).abs() < 2. && (row.1 - 215.).abs() < 2.,
                "{rows:?}"
            );
        }
        assert!(rows[soft - 1].1 < 207., "{rows:?}");
        if compact {
            assert!(rows[soft].1 < 100., "{rows:?}");
        } else {
            assert!((rows[soft].1 - 215.).abs() < 2., "{rows:?}");
        }
        assert_eq!(rows[soft + 1].2, "End");
        assert!(rows[soft + 1].1 < 100.);
        let cells = &rows[soft + 2..];
        assert!(cells.len() >= 2, "{rows:?}");
        for row in &cells[..cells.len() - 1] {
            assert!(
                (row.0 - 44.).abs() < 2. && (row.1 - 163.).abs() < 2.,
                "{rows:?}"
            );
        }
        assert!(cells.last().unwrap().1 < 158., "{rows:?}");
        assert_eq!(
            rows.iter().map(|r| r.2.as_str()).collect::<String>(),
            "采购AlphaBetaGamma交付DeltaEpsilon复核Omega签署复核End本合同约定交付时间和签署条件各方确认生效"
        );
    }
}

const STYLE_CATALOG: &str = r#"<d:styles xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<d:style d:type="paragraph" d:default="1" d:styleId="Body"><d:name d:val="正文"/></d:style>
<d:style d:type="paragraph" d:styleId="Heading"><d:pPr><d:pageBreakBefore/><d:jc d:val="center"/></d:pPr><d:rPr><d:b/><d:sz d:val="40"/></d:rPr></d:style>
<d:style d:type="paragraph" d:styleId="A&amp;&apos;&quot;"><d:name d:val="合同标题"/><d:basedOn d:val="Heading"/></d:style>
<d:style d:type="paragraph" d:styleId="Cycle"><d:basedOn d:val="Cycle"/></d:style>
<d:style d:type="table" d:styleId="Table"/><d:style d:type="character" d:styleId="Strong"/></d:styles>"#;

#[test]
fn paragraph_style_edits_preserve_unknown_ids_qualified_values_and_sibling_formatting() {
    use titora_core::WordAlignment::{Center, Right};
    let dir = tempdir().unwrap();
    let path = dir.path().join("原件.docx");
    let xml = BODY.replace("<d:keepNext/>", "<d:pStyle xmlns:q='http://schemas.openxmlformats.org/wordprocessingml/2006/main' val='private' q:val = 'Lost'></d:pStyle><d:keepNext/>")
        .replace("<d:sectPr>", "<d:p/><d:p><d:pPr keep='yes'/></d:p><d:sectPr>");
    styled_fixture(&path, &xml, STYLE_CATALOG);
    let mut doc = WordDocument::open(&path).unwrap();
    let id = "A&'\"";
    assert_eq!(doc.paragraph_style_label(0), "Lost");
    assert_eq!(doc.paragraph_style_label(1), "正文");
    assert!(doc.paragraph_styles().contains(&(id, "合同标题")));
    assert_eq!(doc.paragraph_styles().len(), 4);
    for bad in ["Table", "Strong", "Cycle", "Missing"] {
        assert!(doc.set_paragraph_style(0, Some(bad)).is_err());
    }
    assert!(doc.set_paragraph_style(2, Some("Body")).is_err());
    assert!(doc.set_paragraph_style(99, None).is_err());
    for p in [0, 1, 3, 4] {
        doc.set_paragraph_style(p, Some(id)).unwrap();
        assert_eq!(doc.effective_alignment(p).unwrap(), Center);
        let appearance = doc.paragraph_appearance(p).unwrap();
        assert!(appearance.bold);
        assert_eq!(appearance.points, Some(20.));
        doc.set_alignment(p, Some(Right)).unwrap();
    }
    doc.set_text(1, " 修订 ").unwrap();
    let copy = dir.path().join("样式.docx");
    doc.save_as(&copy).unwrap();
    let mut before = parts(&path);
    let mut after = parts(&copy);
    before.remove(MAIN);
    let main = String::from_utf8(after.remove(MAIN).unwrap()).unwrap();
    assert_eq!(before, after);
    assert!(main.contains("val='private' q:val = 'A&amp;&apos;&quot;'></d:pStyle><d:keepNext/>"));
    let mut reopened = WordDocument::open(&copy).unwrap();
    for p in [0, 1, 3, 4] {
        assert_eq!(reopened.paragraph_style(p), Some(id));
        assert_eq!(reopened.effective_alignment(p).unwrap(), Right);
        reopened.set_paragraph_style(p, None).unwrap();
    }
    assert_eq!(reopened.text(1), Some(" 修订 "));
    reopened.save().unwrap();
    let cleaned = WordDocument::open(&copy).unwrap();
    assert_eq!(cleaned.paragraph_style_label(0), "正文");
    assert_eq!(cleaned.direct_alignment(0), Some(Right));
    for p in [0, 1, 3, 4] {
        doc.set_paragraph_style(p, (p == 0).then_some("Lost"))
            .unwrap();
        doc.set_alignment(p, None).unwrap();
    }
    doc.set_text(1, "甲&乙").unwrap();
    let undo = dir.path().join("还原.docx");
    doc.save_as(&undo).unwrap();
    assert_eq!(parts(&undo), parts(&path));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "checks pagination inherited from an applied paragraph style in a PDF reader"]
fn inherited_page_break_and_direct_override_survive_style_change_and_reopen() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("pagination.docx");
    let body = r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><d:body><d:p><d:r><d:t>Cover</d:t></d:r></d:p><d:p><d:r><d:t>Chapter</d:t></d:r></d:p><d:p><d:pPr><d:pageBreakBefore d:val="off"/></d:pPr><d:r><d:rPr><d:b d:val="0"/><d:sz d:val="20"/></d:rPr><d:t>Terms</d:t></d:r></d:p></d:body></d:document>"#;
    styled_fixture(&src, body, STYLE_CATALOG);
    let mut doc = WordDocument::open(&src).unwrap();
    for p in [1, 2] {
        doc.set_paragraph_style(p, Some("A&'\"")).unwrap();
    }
    let job = doc.body_pdf_export().unwrap();
    let live = dir.path().join("live.pdf");
    doc.save().unwrap();
    doc.set_paragraph_style(1, None).unwrap();
    assert_eq!(job(&live).unwrap(), 2);
    let saved = dir.path().join("saved.pdf");
    assert_eq!(
        WordDocument::open(&src)
            .unwrap()
            .export_body_pdf(&saved)
            .unwrap(),
        2
    );
    let single = dir.path().join("cleared.pdf");
    assert_eq!(doc.export_body_pdf(&single).unwrap(), 1);
    for pdf in [live, saved] {
        let out = Command::new("pdftotext")
            .arg(&pdf)
            .arg("-")
            .output()
            .unwrap();
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        let pages: Vec<_> = text.split('\x0c').map(str::trim).collect();
        assert_eq!(pages[0], "Cover");
        assert_eq!(
            pages[1].split_whitespace().collect::<Vec<_>>(),
            ["Chapter", "Terms"]
        );
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn printed_pages(doc: &WordDocument, path: &Path) -> Vec<String> {
    let count = doc.export_body_pdf(path).unwrap();
    read_printed_pages(path, count)
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn read_printed_pages(path: &Path, count: usize) -> Vec<String> {
    let out = Command::new("pdftotext")
        .args(["-enc", "UTF-8", "-layout"])
        .arg(path)
        .arg("-")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let pages: Vec<_> = text
        .strip_suffix('\x0c')
        .unwrap()
        .split('\x0c')
        .map(|page| page.split_whitespace().collect::<String>())
        .collect();
    assert_eq!(pages.len(), count);
    pages
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "measures inherited keepNext and keepLines after reopening with an independent PDF reader"]
fn keep_contract_headings_overrides_and_oversized_paragraphs() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("合同.docx");
    fs::write(&path, include_bytes!("fixtures/keep-contract.docx")).unwrap();
    let mut doc = WordDocument::open(&path).unwrap();
    let original = printed_pages(&doc, &dir.path().join("original.pdf"));
    assert_eq!(original[0], "Cover1Cover2Cover3Cover4合同条款");
    doc.set_paragraph_style(1, Some("ContractHeading")).unwrap();
    let actual = printed_pages(&doc, &dir.path().join("live.pdf"));
    assert_eq!(
        actual,
        [
            "Cover1Cover2Cover3Cover4",
            "合同条款验收明细数量核验签署日期",
            "项目A项目B项目C项目D",
            "付款一付款二付款三签收A签收B",
            "签收C签收D",
            "附件封面",
            "Annex01Annex02Annex03Annex04Annex05",
            "Annex06Annex07Annex08Annex09Annex10",
            "Annex11Annex12附件结束",
            "正文一正文二正文三正文四页末签章",
            "新页条款"
        ]
    );
    doc.save().unwrap();
    assert_eq!(
        printed_pages(
            &WordDocument::open(&path).unwrap(),
            &dir.path().join("reopened.pdf")
        ),
        actual
    );
    doc.set_paragraph_style(1, None).unwrap();
    assert_eq!(
        printed_pages(&doc, &dir.path().join("reverted.pdf")),
        original
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "verifies a linked table caption, long cell and hard page break with Poppler"]
fn keep_contract_caption_cells_and_manual_break() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("table.docx");
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let p = |text: &str, fmt: &str| {
        format!(
            "<d:p><d:pPr>{fmt}<d:spacing d:after='0' d:line='400' d:lineRule='exact'/></d:pPr><d:r><d:t>{}</d:t></d:r></d:p>",
            text.replace('|', "</d:t><d:br/><d:t>")
        )
    };
    let xs = [
        p("PrefaceA|PrefaceB|PrefaceC|PrefaceD", ""),
        p("Caption", "<d:keepNext/>"),
        format!(
            "<d:tbl><d:tblGrid><d:gridCol d:w='4000'/></d:tblGrid><d:tr><d:tc>{}{}{}</d:tc></d:tr></d:tbl>",
            p("CellA|CellB", ""),
            p("Terms", "<d:keepNext/>"),
            p("TermA|TermB", "<d:keepLines/>")
        ),
        p(
            "Before|Boundary",
            "<d:pageBreakBefore/><d:keepLines/><d:keepNext/>",
        )
        .replace("<d:br/>", "<d:br d:type='page'/>"),
        p("After", ""),
    ];
    let body = format!(
        "<d:document xmlns:d='{ns}'><d:body>{}<d:sectPr><d:pgSz d:w='7200' d:h='2800'/><d:pgMar d:top='400' d:bottom='400' d:left='400' d:right='400'/></d:sectPr></d:body></d:document>",
        xs.join("")
    );
    fixture(&path, &body, RELS);
    let pages = printed_pages(
        &WordDocument::open(&path).unwrap(),
        &dir.path().join("table.pdf"),
    );
    assert_eq!(
        pages,
        [
            "PrefaceAPrefaceBPrefaceCPrefaceD",
            "CaptionCellACellB",
            "TermsTermATermB",
            "Before",
            "BoundaryAfter"
        ]
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "checks oversized chains, direct keepNext overrides and trailing paragraphs by page"]
fn keep_contract_long_chains_and_unlinked_tails() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("chain.docx");
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let styles = format!(
        "<w:styles xmlns:w='{ns}'><w:style w:type='paragraph' w:styleId='Link'><w:pPr><w:keepNext/></w:pPr></w:style></w:styles>"
    );
    let p = |label: &str, props: &str| {
        format!(
            "<w:p><w:pPr>{props}<w:spacing w:after='0' w:line='400' w:lineRule='exact'/></w:pPr><w:r><w:t>{}</w:t></w:r></w:p>",
            label.replace('|', "</w:t><w:br/><w:t>")
        )
    };
    let link = "<w:pStyle w:val='Link'/>";
    let break_before = "<w:pageBreakBefore/>";
    let mut body = p("Start", "");
    for n in 1..=9 {
        body += &p(&format!("K{n}"), link);
    }
    body += &p("K10", "");
    body += &p("A|B|C|D", break_before);
    body += &p("E", &format!("{link}<w:keepNext w:val='off'/>"));
    body += &p("F", "");
    body += &p("G|H|I|J", break_before);
    body += &p("L|M|N", link);
    body += &p("P|Q|R|S", break_before);
    body += &p("T|U", link);
    let body = format!(
        "<w:document xmlns:w='{ns}'><w:body>{body}<w:sectPr><w:pgSz w:w='7200' w:h='2800'/><w:pgMar w:top='400' w:bottom='400'/></w:sectPr></w:body></w:document>"
    );
    styled_fixture(&path, &body, &styles);
    assert_eq!(
        printed_pages(
            &WordDocument::open(&path).unwrap(),
            &dir.path().join("chain.pdf")
        ),
        [
            "Start",
            "K1K2K3K4K5",
            "K6K7K8K9K10",
            "ABCDE",
            "F",
            "GHIJL",
            "MN",
            "PQRST",
            "U"
        ]
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn cancel_word_pdf_while_writing_pages_and_retry() -> std::io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("合同.docx");
    fs::write(&source, include_bytes!("fixtures/keep-contract.docx"))?;
    let job = WordDocument::open(&source)?.body_pdf_range_export()?;
    let staging = tempdir()?;
    let target = staging.path().join("合同.pdf");
    let polls = std::cell::Cell::new(0);
    let err = job(&target, None, &|| {
        if fs::read_dir(staging.path()).unwrap().next().is_some() {
            polls.set(polls.get() + 1);
        }
        polls.get() >= 4
    })
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(fs::read_dir(staging.path())?.count(), 0);
    assert_eq!(job(&target, Some(2..=3), &|| false)?, 2);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "reads text from a selected range with pdftotext"]
fn contract_print_range_preserves_unicode_and_captured_revision() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("合同.docx");
    fs::write(&source, include_bytes!("fixtures/keep-contract.docx")).unwrap();
    let mut doc = WordDocument::open(&source).unwrap();
    doc.set_text(1, "结算条款").unwrap();
    let job = doc.body_pdf_range_export().unwrap();
    doc.set_text(1, "另一版本").unwrap();
    let output = dir.path().join("前两页.pdf");
    for invalid in [0..=2, 11..=12] {
        assert!(job(&output, Some(invalid), &|| false).is_err());
        assert!(!output.exists());
    }
    assert_eq!(
        job(&output, None, &|| true).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    assert!(!output.exists());
    let count = job(&output, Some(1..=2), &|| false).unwrap();
    assert_eq!(
        read_printed_pages(&output, count),
        [
            "Cover1Cover2Cover3Cover4结算条款",
            "验收明细数量核验签署日期"
        ]
    );
}

#[test]
fn clause_insertion_preserves_existing_edits_style_numbering_and_package_parts()
-> std::io::Result<()> {
    use titora_core::WordAlignment;
    let dir = tempdir()?;
    let src = dir.path().join("采购.docx");
    let original = include_bytes!("fixtures/numbered-contract.docx");
    fs::write(&src, original)?;
    let mut d = WordDocument::open(&src)?;
    assert_eq!(d.paragraphs()[1].list_label(), Some("1."));
    d.set_text(2, "核对数量 42 台")?;
    d.set_alignment(1, Some(WordAlignment::Right))?;
    let i = d.insert_clause_after(1)?;
    assert_eq!(i, 2);
    assert_eq!(d.paragraph_style(i), Some("Compact"));
    assert_eq!(d.direct_alignment(i), Some(WordAlignment::Right));
    d.set_text(i, " 验收 & 交接 ")?;
    let j = d.insert_clause_after(i)?;
    d.set_text(j, "支付尾款")?;
    // Insert between the original anchor and both previously inserted clauses.
    let top = d.insert_clause_after(1)?;
    d.set_text(top, "查验发票")?;
    assert_eq!(d.text(5), Some("核对数量 42 台"));
    for (idx, expected) in [(1, "1."), (2, "2."), (3, "3."), (4, "4."), (5, "5.")] {
        assert_eq!(d.paragraphs()[idx].list_label(), Some(expected));
    }
    d.undo_clause()?;
    assert_eq!(d.text(2), Some(" 验收 & 交接 "));
    d.undo_clause()?;
    assert_eq!(d.text(3), Some("核对数量 42 台"));
    d.redo_clause()?;
    d.redo_clause()?;
    let saved = dir.path().join("副本.docx");
    d.save_as(&saved)?;
    let again = WordDocument::open(&saved)?;
    assert_eq!(again.text(3), Some(" 验收 & 交接 "));
    assert_eq!(again.text(4), Some("支付尾款"));
    assert_eq!(again.paragraphs()[5].list_label(), Some("5."));
    assert_eq!(fs::read(src)?, original);
    let mut before = parts(&dir.path().join("采购.docx"));
    let mut after = parts(&saved);
    before.remove("word/document.xml");
    after.remove("word/document.xml");
    assert_eq!(before, after);
    Ok(())
}

#[test]
fn clause_draft_restores_positions_styles_and_conflicts_after_external_change()
-> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("合同.docx");
    fs::write(&src, include_bytes!("fixtures/numbered-contract.docx"))?;
    let mut d = WordDocument::open(&src)?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    d.set_text(3, "签署人：张三")?;
    let slot = store.checkpoint_word(None, &d)?;
    let j = d.insert_clause_after(2)?;
    d.set_text(j, "检查发票")?;
    d.set_paragraph_style(j, Some("BodyText"))?;
    let next = d.insert_clause_after(j)?;
    d.set_text(next, "完成归档")?;
    let i = d.insert_clause_after(1)?;
    d.set_text(i, "核对日期")?;
    store.checkpoint_word(Some(&slot), &d)?;
    fs::write(&src, b"changed externally")?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(ref mut r) = restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(r.text(2), Some("核对日期"));
    assert_eq!(r.text(4), Some("检查发票"));
    assert_eq!(r.text(5), Some("完成归档"));
    assert_eq!(r.paragraph_style(5), Some("BodyText"));
    assert_eq!(r.text(6), Some("签署人：张三"));
    assert!(r.save().is_err());
    let target = dir.path().join("恢复.docx");
    r.save_as(&target)?;
    assert_eq!(
        WordDocument::open(&target)?.paragraphs()[5].list_label(),
        Some("5.")
    );
    assert_eq!(fs::read(src)?, b"changed externally");
    Ok(())
}

#[test]
fn clause_insertion_keeps_revision_and_table_boundaries() -> std::io::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("条款.docx");
    let body = BODY.replace(
        "<d:keepNext/>",
        "<d:keepNext/><d:sectPr><d:type d:val=\"continuous\"/></d:sectPr>",
    );
    fixture(&src, &body, RELS);
    let mut d = WordDocument::open(&src)?;
    for index in [0, 1, 2, 99] {
        assert!(d.insert_clause_after(index).is_err());
    }
    assert!(!d.can_undo_clause());
    let path = dir.path().join("普通.docx");
    fixture(&path, BODY, RELS);
    let mut d = WordDocument::open(&path)?;
    let i = d.insert_clause_after(0)?;
    d.set_text(i, "新增条款")?;
    let saved = dir.path().join("交付.docx");
    d.save_as(&saved)?;
    let xml = parts(&saved);
    let xml = std::str::from_utf8(&xml[MAIN]).unwrap();
    assert!(xml.contains(&BODY[BODY.find("<d:tbl>").unwrap()..]));
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "uses Pandoc and Poppler to verify saved numbering and signature page"]
fn clause_independent_readers_verify_inserted_number_and_signature_page() -> std::io::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("原件.docx");
    fs::write(&src, include_bytes!("fixtures/numbered-contract.docx"))?;
    let mut d = WordDocument::open(&src)?;
    let i = d.insert_clause_after(1)?;
    d.set_text(i, "验收 42 台")?;
    let pdf = dir.path().join("交付.pdf");
    assert_eq!(d.body_pdf_range_export()?(&pdf, None, &|| false)?, 2);
    let target = dir.path().join("新增.docx");
    d.markdown_export()?
        .prepare(&dir.path().join("交付.md"), &Default::default(), || false)?
        .publish(|| false)?;
    d.save_as(&target)?;
    d.undo_clause()?;
    d.save_as(&dir.path().join("撤销.docx"))?;
    d.redo_clause()?;
    d.save_as(&dir.path().join("重做.docx"))?;
    let check = Command::new("python3")
        .current_dir(dir.path())
        .args([
            "-c",
            r#"
from subprocess import check_output
from zipfile import ZipFile
import json,sys
from pathlib import Path
sys.path.insert(0,sys.argv[1])
from build_desktop import verify_clause_files
verify_clause_files(Path.cwd())
doc=json.loads(check_output(['pandoc','新增.docx','-t','json']))
ordered=next(b['c'] for b in doc['blocks'] if b['t']=='OrderedList')
assert ordered[0][0]==1 and len(ordered[1])==3
def words(o):
    if isinstance(o,list):
        return ''.join(map(words,o))
    if isinstance(o,dict):
        return o['c'] if o['t']=='Str' else words(o.get('c',[]))
    return ''
assert [words(item) for item in ordered[1]]==['交付设备','验收42台','核对数量']
pages=check_output(['pdftotext','-layout','交付.pdf','-']).decode().split('\f')
p1=''.join(pages[0].split())
assert all(s in p1 for s in ['1.交付设备','2.验收42台','3.核对数量']) and '签署人' not in p1,p1
assert '签署人' in ''.join(pages[1].split()),pages[1]
images=check_output(['pdfimages','-list','交付.pdf']).decode().splitlines()[2:]
assert images and all(row.split()[0]=='2' for row in images),images
with ZipFile('撤销.docx') as undone, ZipFile('原件.docx') as orig:
    assert undone.read('word/document.xml')==orig.read('word/document.xml')
with ZipFile('新增.docx') as z, ZipFile('原件.docx') as orig:
    for name in orig.namelist():
        if name!='word/document.xml': assert z.read(name)==orig.read(name),name
"#,
        ])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts"))
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    Ok(())
}

#[test]
fn clause_delete_preserves_rich_paragraph_format_edits_and_writable_last_paragraph()
-> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordAlignment, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("合同.docx");
    fixture(&src, BODY, RELS);
    let mut doc = WordDocument::open(&src)?;
    for index in [1, 2, 99] {
        assert!(doc.delete_clause(index).is_err());
    }
    doc.set_alignment(0, Some(WordAlignment::Center))?;
    doc.set_text(0, "合同金额 3600 元")?;
    let expected = dir.path().join("原条款.docx");
    doc.save_as(&expected)?;
    assert_eq!(doc.delete_clause(0)?, 0);
    assert_eq!(doc.text(0), Some(""));
    assert_eq!(doc.paragraphs()[0].list_label(), None);
    doc.set_text(0, "补签说明")?;
    assert_eq!(doc.undo_clause()?, Some(0));
    assert_eq!(doc.direct_alignment(0), Some(WordAlignment::Center));
    assert_eq!(doc.text(0), Some("合同金额 3600 元"));
    let restored = dir.path().join("还原.docx");
    doc.save_as(&restored)?;
    assert_eq!(parts(&restored), parts(&expected));
    assert_eq!(doc.redo_clause()?, Some(0));
    assert_eq!(doc.text(0), Some("补签说明"));
    assert_eq!(doc.text(1), Some("甲&乙"));
    let store = DraftStore::new(dir.path().join("drafts"))?;
    store.checkpoint_word(None, &doc)?;
    let session = Session::default().restore_tabs(Some(&store));
    assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    let WorkspaceFile::Word(d) = &session.tabs[0].document else {
        panic!()
    };
    assert_eq!(d.text(0), Some("补签说明"));
    assert_eq!(d.paragraphs()[0].list_label(), None);
    assert_eq!(d.text(2), Some("保留修订"));

    for element in [
        "<d:sectPr/>",
        "<d:rPr><d:del d:id='1' d:author='编辑'/></d:rPr>",
    ] {
        let body = BODY.replace("<d:keepNext/>", element);
        fixture(&src, &body, RELS);
        assert!(WordDocument::open(&src)?.delete_clause(0).is_err());
    }
    let body = BODY
        .replace(
            "<d:r><d:t>合同金额",
            "<d:bookmarkStart d:id='0' d:name='price'/><d:r><d:t>合同金额",
        )
        .replace(
            "<d:t>00 元</d:t></d:r>",
            "<d:t>00 元</d:t></d:r><d:bookmarkEnd d:id='0'/>",
        );
    fixture(&src, &body, RELS);
    let mut doc = WordDocument::open(&src)?;
    assert!(doc.can_insert_clause_after(0));
    assert!(doc.delete_clause(0).is_err());
    assert!(!doc.can_undo_clause());
    Ok(())
}

#[test]
fn clause_delete_restores_surviving_siblings_and_reads_legacy_drafts() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordAlignment, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("采购.docx");
    fs::write(&src, include_bytes!("fixtures/numbered-contract.docx"))?;
    let mut doc = WordDocument::open(&src)?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    let a = doc.insert_clause_after(1)?;
    doc.set_text(a, "验收 42 台")?;
    doc.set_alignment(a, Some(WordAlignment::Right))?;
    let b = doc.insert_clause_after(a)?;
    doc.set_text(b, "追加验收")?;
    doc.set_paragraph_style(b, Some("BodyText"))?;
    let slot = store.checkpoint_word(None, &doc)?;
    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&slot)?)?;
    assert!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("clause_slots")
            .is_some()
    );
    legacy["inserted"] = serde_json::json!([2, 3]);
    fs::write(&slot, serde_json::to_vec(&legacy)?)?;
    let session = Session::default().restore_tabs(Some(&store));
    assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    let WorkspaceFile::Word(old) = &session.tabs[0].document else {
        panic!()
    };
    assert_eq!(old.text(2), Some("验收 42 台"));
    assert_eq!(old.text(3), Some("追加验收"));
    assert_eq!(doc.delete_clause(1)?, 1);
    assert_eq!(doc.delete_clause(0)?, 0);
    assert_eq!(doc.text(0), Some("验收 42 台"));
    assert_eq!(doc.undo_clause()?, Some(0));
    assert_eq!(doc.undo_clause()?, Some(1));
    assert_eq!(doc.text(1), Some("交付设备"));
    assert_eq!(doc.redo_clause()?, Some(1));
    assert_eq!(doc.redo_clause()?, Some(0));
    store.checkpoint_word(Some(&slot), &doc)?;
    fs::write(&src, b"external version")?;
    let mut session = Session::default().restore_tabs(Some(&store));
    assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    let WorkspaceFile::Word(d) = &mut session.tabs[0].document else {
        panic!()
    };
    assert_eq!(d.text(0), Some("验收 42 台"));
    assert_eq!(d.direct_alignment(0), Some(WordAlignment::Right));
    assert_eq!(d.text(1), Some("追加验收"));
    assert_eq!(d.paragraph_style(1), Some("BodyText"));
    assert_eq!(d.text(2), Some("核对数量"));
    assert_eq!(d.paragraphs()[2].list_label(), Some("3."));
    assert!(d.save().is_err());
    let out = dir.path().join("恢复.docx");
    d.save_as(&out)?;
    assert_eq!(WordDocument::open(&out)?.text(0), Some("验收 42 台"));
    assert_eq!(fs::read(src)?, b"external version");
    doc.undo_clause()?;
    let i = doc.insert_clause_after(0)?;
    assert_eq!(i, 1);
    assert!(!doc.can_redo_clause());
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independently verifies the shortened Word list, signature page and embedded image"]
fn clause_deleted_contract_roundtrips_and_exports() -> std::io::Result<()> {
    let dir = tempdir()?;
    let p = |name: &str| dir.path().join(name);
    let src = p("原件.docx");
    fs::write(&src, include_bytes!("fixtures/numbered-contract.docx"))?;
    let mut doc = WordDocument::open(&src)?;
    assert!(!doc.can_delete_clause(4));
    let index = doc.insert_clause_after(1)?;
    doc.set_text(index, "验收 42 台")?;
    doc.save_as(&p("新增.docx"))?;
    doc.delete_clause(1)?;
    assert_eq!(
        doc.body_pdf_range_export()?(&p("删条款.pdf"), None, &|| false)?,
        2
    );
    doc.markdown_export()?
        .prepare(&p("删条款.md"), &Default::default(), || false)?
        .publish(|| false)?;
    doc.save_as(&p("删除原条款.docx"))?;
    doc.undo_clause()?;
    doc.save_as(&p("还原原条款.docx"))?;
    assert_eq!(parts(&p("还原原条款.docx")), parts(&p("新增.docx")));
    doc.redo_clause()?;
    doc.save_as(&p("重做删除.docx"))?;
    let mut actual = parts(&p("重做删除.docx"));
    assert_eq!(actual, parts(&p("删除原条款.docx")));
    let mut original = parts(&src);
    for package in [&mut actual, &mut original] {
        package.remove("word/document.xml");
    }
    assert_eq!(actual, original);
    let check = Command::new("python3").current_dir(dir.path())
        .args(["-c",r#"
import json,sys
from pathlib import Path
from subprocess import check_output
sys.path.insert(0,sys.argv[1])
from build_desktop import verify_deleted_clause_files
verify_deleted_clause_files(Path.cwd())
doc=json.loads(check_output(['pandoc','删除原条款.docx','-t','json']))
ordered, = [b['c'] for b in doc['blocks'] if b['t']=='OrderedList']
assert ordered[0][0]==1 and len(ordered[1])==2
text=check_output(['pandoc','删除原条款.docx','-t','plain']).decode()
assert '交付设备' not in text and text.index('验收 42 台') < text.index('核对数量') < text.index('签署人')
pages=check_output(['pdftotext','-layout','删条款.pdf','-']).decode().split('\f')
assert '1.验收42台' in ''.join(pages[0].split()) and '签署人' in ''.join(pages[1].split())
rows=check_output(['pdfimages','-list','删条款.pdf']).decode().splitlines()[2:]
assert rows and all(row.split()[0]=='2' for row in rows)
"#]).arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts")).output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    Ok(())
}

#[test]
fn table_row_draft_preserves_mixed_clause_and_row_edits_after_external_replacement()
-> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordAlignment, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("采购合同.docx");
    fs::write(&src, include_bytes!("fixtures/table-contract.docx"))?;
    let mut d = WordDocument::open(&src)?;
    let clause = d.insert_clause_after(1)?;
    d.set_text(clause, "逐项验收")?;
    d.set_alignment(7, Some(WordAlignment::Center))?;
    let row = d.insert_table_row_after(7)?;
    assert_eq!(row, 8);
    assert_eq!(d.text(row), Some(""));
    assert_eq!(d.direct_alignment(row + 1), Some(WordAlignment::Center));
    d.set_text(row, "配件")?;
    d.set_text(row + 1, "80.50")?;
    d.set_paragraph_style(row, Some("BodyText"))?;
    let next = d.insert_table_row_after(row)?;
    d.set_text(next, "运费")?;
    assert_eq!(d.paragraph_style(next), Some("BodyText"));
    d.delete_clause(1)?;
    assert_eq!(d.clause_undo_info().unwrap().1, "删除段落");
    d.undo_clause()?;
    assert_eq!(d.undo_clause()?, Some(row));
    assert_eq!(d.text(next), Some("尾款"));
    assert_eq!(d.undo_clause()?, Some(7));
    assert_eq!(d.text(row), Some("尾款"));
    d.redo_clause()?;
    d.redo_clause()?;
    d.redo_clause()?;
    assert_eq!(d.text(1), Some("逐项验收"));
    assert_eq!(d.text(7), Some("配件"));
    assert_eq!(d.text(9), Some("运费"));
    let store = DraftStore::new(dir.path().join("恢复"))?;
    store.checkpoint_word(None, &d)?;
    fs::write(&src, b"external edit")?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(doc) = &mut restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(doc.text(1), Some("逐项验收"));
    assert_eq!(doc.text(7), Some("配件"));
    assert_eq!(doc.text(8), Some("80.50"));
    assert_eq!(doc.text(9), Some("运费"));
    assert_eq!(doc.direct_alignment(8), Some(WordAlignment::Center));
    assert_eq!(doc.paragraph_style(9), Some("BodyText"));
    assert_eq!(doc.text(11), Some("尾款"));
    assert!(doc.save().is_err());
    let copy = dir.path().join("恢复副本.docx");
    doc.save_as(&copy)?;
    let reference = dir.path().join("原编辑版本.docx");
    d.save_as(&reference)?;
    assert_eq!(parts(&copy), parts(&reference));
    assert_eq!(fs::read(&src)?, b"external edit");
    Ok(())
}

#[test]
fn table_row_templates_handle_empty_cells_namespaces_and_protected_content() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let src = dir.path().join("明细.docx");
    let cell = "<d:p><d:r><d:t xml:space=\"default\">甲&amp;乙</d:t></d:r></d:p>";
    let empty = "<d:p/>";
    let row = BODY.replace(
        cell,
        &format!("{empty}<d:p><d:r><d:rPr><d:b/></d:rPr></d:r></d:p>"),
    );
    fixture(&src, &row, RELS);
    let mut doc = WordDocument::open(&src)?;
    assert!(!doc.can_insert_table_row_after(0));
    let idx = doc.insert_table_row_after(1)?;
    assert_eq!(idx, 3);
    doc.set_text(idx, "采购")?;
    doc.set_text(idx + 1, "数量")?;
    doc.undo_clause()?;
    let file = dir.path().join("未修改.docx");
    doc.save_as(&file)?;
    assert_eq!(parts(&src), parts(&file));
    for marker in ["<d:vMerge/>", "<d:gridSpan d:val='2'/>", "<d:tcPrChange/>"] {
        fixture(
            &src,
            &BODY.replace("<d:tc>", &format!("<d:tc><d:tcPr>{marker}</d:tcPr>")),
            RELS,
        );
        let mut d = WordDocument::open(&src)?;
        assert!(d.insert_table_row_after(1).is_err());
        assert!(!d.can_undo_clause());
    }
    for special in [
        "<d:fldSimple d:instr='SUM(ABOVE)'/>",
        "<d:bookmarkStart d:id='1' d:name='amount'/>",
        "<d:ins d:id='3'/>",
    ] {
        fixture(
            &src,
            &BODY.replace(cell, &cell.replace("<d:r>", &format!("{special}<d:r>"))),
            RELS,
        );
        assert!(!WordDocument::open(&src)?.can_insert_table_row_after(1));
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "reads the edited contract table and signature page with Pandoc and Poppler"]
fn table_row_independent_readers_verify_amount_layout_and_signature() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = |name: &str| dir.path().join(name);
    let src = path("采购合同.docx");
    fs::write(&src, include_bytes!("fixtures/table-contract.docx"))?;
    let mut doc = WordDocument::open(&src)?;
    let i = doc.insert_table_row_after(6)?;
    assert_eq!(i, 7);
    doc.set_text(i, "配件")?;
    doc.set_text(i + 1, "80.50")?;
    assert_eq!(
        doc.body_pdf_range_export()?(&path("明细.pdf"), None, &|| false)?,
        2
    );
    doc.markdown_export()?
        .prepare(&path("明细.md"), &Default::default(), || false)?
        .publish(|| false)?;
    doc.save_as(&path("插行.docx"))?;
    doc.undo_clause()?;
    doc.save_as(&path("撤销插行.docx"))?;
    assert_eq!(parts(&path("撤销插行.docx")), parts(&src));
    doc.redo_clause()?;
    doc.save_as(&path("重做插行.docx"))?;
    let mut actual = parts(&path("重做插行.docx"));
    assert_eq!(actual, parts(&path("插行.docx")));
    let mut baseline = parts(&src);
    let xml = String::from_utf8(actual.remove("word/document.xml").unwrap()).unwrap();
    assert_eq!(xml.matches("014A2301").count(), 1);
    baseline.remove("word/document.xml");
    assert_eq!(baseline, actual);
    let check=Command::new("python3").current_dir(dir.path()).args(["-c", r#"
import json,sys
from pathlib import Path
from subprocess import check_output
sys.path.insert(0,sys.argv[1])
from build_desktop import verify_word_row_files
verify_word_row_files(Path.cwd())
for file in ['插行.docx','明细.md']:
    doc=json.loads(check_output(['pandoc',file,'-t','json']))
    table,=[b['c'] for b in doc['blocks'] if b['t']=='Table']
    def words(obj):
        if isinstance(obj,dict): return [obj['c']] if obj.get('t')=='Str' else words(obj.get('c',[]))
        if isinstance(obj,list): return [s for val in obj for s in words(val)]
        return []
    assert words(table)==['项目','金额','设备','1,200.00','配件','80.50','尾款','200.00'],words(table)
rows=check_output(['pdfimages','-list','明细.pdf']).decode().splitlines()[2:]
assert rows and all(row.split()[0]=='2' for row in rows)
"#]).arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts")).output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    Ok(())
}

#[test]
fn delete_table_row_restores_original_cells_and_surviving_edits_from_draft() -> std::io::Result<()>
{
    use titora_core::{DraftStore, Session, WordAlignment, WorkspaceFile};
    let dir = tempdir()?;
    let path = |name: &str| dir.path().join(name);
    let src = path("采购合同.docx");
    fs::write(&src, include_bytes!("fixtures/table-contract.docx"))?;
    let mut d = WordDocument::open(&src)?;
    d.set_alignment(6, Some(WordAlignment::Center))?;
    d.set_text(6, "1,350.00")?;
    let new_row = d.insert_table_row_after(6)?;
    d.set_text(new_row, "配件")?;
    d.set_text(new_row + 1, "80.50")?;
    d.set_text(10, "250.00")?;
    d.save_as(&path("删除前.docx"))?;
    assert_eq!(d.delete_table_row(6)?, 6);
    assert_eq!(d.text(6), Some("80.50"));
    assert_eq!(d.changed_paragraph_range(false), Some((5, 2, 0)));
    assert_eq!(d.clause_undo_info(), Some((5, "删除表格行")));
    assert_eq!(d.undo_clause()?, Some(6));
    assert_eq!(d.text(6), Some("1,350.00"));
    assert_eq!(d.direct_alignment(6), Some(WordAlignment::Center));
    d.save_as(&path("恢复原行.docx"))?;
    assert_eq!(parts(&path("恢复原行.docx")), parts(&path("删除前.docx")));
    d.redo_clause()?;
    // A new sibling can use a deleted original row as its immutable template.
    let j = d.insert_table_row_after(6)?;
    d.set_text(j, "质保")?;
    d.set_text(j + 1, "50.00")?;
    d.delete_clause(1)?;
    // Remove an inserted row too. The second new row must keep its style and data.
    d.delete_table_row(5)?;
    let store = DraftStore::new(path("草稿"))?;
    store.checkpoint_word(None, &d)?;
    let edited_path = d.path().to_owned();
    fs::write(&edited_path, b"external")?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(doc) = &mut restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(doc.text(4), Some("质保"));
    assert_eq!(doc.text(5), Some("50.00"));
    assert_eq!(doc.text(7), Some("250.00"));
    assert!(doc.save().is_err());
    doc.save_as(&path("草稿副本.docx"))?;
    d.save_as(&path("连续编辑.docx"))?;
    assert_eq!(parts(&path("草稿副本.docx")), parts(&path("连续编辑.docx")));
    assert_eq!(fs::read(edited_path)?, b"external");
    Ok(())
}

#[test]
fn delete_table_row_including_last_row_keeps_a_writable_body_and_other_tables()
-> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir()?;
    let path = |name: &str| dir.path().join(name);
    let src = path("明细.docx");
    // Two tables, an empty separating paragraph, and explicit section settings.
    let original = BODY
        .split_once("<d:tbl>")
        .unwrap()
        .1
        .split_once("</d:tbl>")
        .unwrap()
        .0;
    let body = format!(
        "<d:document xmlns:d='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><d:body><d:tbl>{original}</d:tbl><d:p/><d:tbl>{original}</d:tbl><d:sectPr/></d:body></d:document>"
    );
    fixture(&src, &body, RELS);
    let mut d = WordDocument::open(&src)?;
    d.set_text(2, "保留另一张表")?;
    d.insert_table_row_after(0)?;
    d.set_text(1, "新增明细")?;
    d.delete_table_row(0)?;
    d.delete_table_row(0)?;
    assert_eq!(d.text(0), Some(""));
    assert!(d.paragraphs()[0].cell.is_none());
    d.set_text(0, "取消采购")?;
    d.undo_clause()?;
    assert_eq!(d.text(0), Some("新增明细"));
    assert!(d.paragraphs()[0].cell.is_some());
    d.redo_clause()?;
    assert_eq!(d.text(0), Some("取消采购"));
    let sibling = d.insert_clause_after(0)?;
    d.set_text(sibling, "留存记录")?;
    d.insert_table_row_after(3)?;
    d.set_text(4, "次表新行")?;
    let store = DraftStore::new(path("恢复"))?;
    store.checkpoint_word(None, &d)?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(doc) = &mut restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(doc.text(0), Some("取消采购"));
    assert_eq!(doc.text(1), Some("留存记录"));
    assert_eq!(doc.text(3), Some("保留另一张表"));
    assert_eq!(doc.text(4), Some("次表新行"));
    d.save_as(&path("工作版.docx"))?;
    doc.save_as(&path("恢复版.docx"))?;
    assert_eq!(parts(&path("工作版.docx")), parts(&path("恢复版.docx")));
    // A whole-table replacement may discard only the ordinary table envelope.
    fixture(
        &src,
        &body.replacen(
            "<d:tbl>",
            "<d:tbl><d:bookmarkStart d:id='4' d:name='引用'/>",
            1,
        ),
        RELS,
    );
    let mut marked = WordDocument::open(&src)?;
    assert!(!marked.can_delete_table_row(0));
    assert!(marked.delete_table_row(0).is_err());
    assert!(marked.can_delete_table_row(2));
    Ok(())
}

#[test]
fn delete_table_row_first_and_last_preserves_repeat_header_and_edit_history() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let src = dir.path().join("采购.docx");
    fs::write(&src, include_bytes!("fixtures/table-contract.docx"))?;
    let mut d = WordDocument::open(&src)?;
    assert!(!d.can_delete_table_row(1));
    assert_eq!(d.delete_table_row(8)?, 6);
    assert_eq!(d.text(6), Some("1,200.00"));
    assert_eq!(d.delete_table_row(3)?, 3);
    assert_eq!(d.text(3), Some("设备"));
    assert_eq!(d.delete_table_row(4)?, 3);
    d.set_text(3, "明细取消")?;
    assert!(d.paragraphs()[3].cell.is_none());
    assert_eq!(d.changed_paragraph_range(false), Some((3, 2, 1)));
    d.undo_clause()?;
    assert_eq!(d.changed_paragraph_range(true), Some((3, 1, 2)));
    d.undo_clause()?;
    d.undo_clause()?;
    let copy = dir.path().join("还原.docx");
    d.save_as(&copy)?;
    assert_eq!(parts(&src), parts(&copy));
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independently verifies the shortened contract table, PDF signature, and Word package"]
fn delete_table_row_independent_readers_verify_remaining_amounts_and_signature()
-> std::io::Result<()> {
    let dir = tempdir()?;
    let path = |name: &str| dir.path().join(name);
    let src = path("采购合同.docx");
    fs::write(&src, include_bytes!("fixtures/table-contract.docx"))?;
    let mut doc = WordDocument::open(&src)?;
    let i = doc.insert_table_row_after(6)?;
    doc.set_text(i, "配件")?;
    doc.set_text(i + 1, "80.50")?;
    doc.save_as(&path("重做插行.docx"))?;
    doc.delete_table_row(6)?;
    doc.markdown_export()?
        .prepare(&path("删除明细.md"), &Default::default(), || false)?
        .publish(|| false)?;
    assert_eq!(
        doc.body_pdf_range_export()?(&path("删除明细.pdf"), None, &|| false)?,
        2
    );
    doc.save_as(&path("删行.docx"))?;
    doc.undo_clause()?;
    doc.save_as(&path("撤销删行.docx"))?;
    doc.redo_clause()?;
    doc.save_as(&path("重做删行.docx"))?;
    let result = Command::new("python3")
        .current_dir(dir.path())
        .args([
            "-c",
            r#"
import json,sys
from pathlib import Path
from subprocess import check_output
sys.path.insert(0,sys.argv[1])
from build_desktop import verify_deleted_word_row_files
verify_deleted_word_row_files(Path.cwd())
for file in ['删行.docx','删除明细.md']:
    doc=json.loads(check_output(['pandoc',file,'-t','json']))
    table,=[b['c'] for b in doc['blocks'] if b['t']=='Table']
    def strings(x):
        if isinstance(x,dict): return [x['c']] if x.get('t')=='Str' else strings(x.get('c',[]))
        if isinstance(x,list): return [s for child in x for s in strings(child)]
        return []
    assert strings(table)==['项目','金额','配件','80.50','尾款','200.00'],strings(table)
images=check_output(['pdfimages','-list','删除明细.pdf']).decode().splitlines()[2:]
assert images and all(row.split()[0]=='2' for row in images)
"#,
        ])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts"))
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[test]
fn inline_picture_edits_survive_reindexing_and_conflicting_draft_recovery() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordPictureFile, WorkspaceFile};
    let dir = tempdir()?;
    let path = |name: &str| dir.path().join(name);
    let src = path("设备合同.docx");
    let original = include_bytes!("fixtures/shared-pictures.docx");
    let jpg = include_bytes!("fixtures/replacement-mark.jpg");
    let png = include_bytes!("fixtures/registration.png");
    fs::write(&src, original)?;
    fs::write(path("验收章.jpg"), jpg)?;
    let mut doc = WordDocument::open(&src)?;
    assert_eq!(
        doc.paragraphs()[3].inline_picture(1),
        Some(("验收方印章", 18., 9.))
    );
    assert_eq!(doc.paragraphs()[3].inline_picture_count(), 2);
    let shared = doc.inline_picture_source(3, 1)?;
    assert!(shared.key() == doc.inline_picture_source(3, 0)?.key());
    assert!(shared.read(png.len() as u64 - 1).is_err());
    assert_eq!(shared.read(png.len() as u64)?.as_ref(), png);
    let paragraph = &doc.paragraphs()[3];
    let moved = "新交付方\u{fffc}乙\u{fffc}";
    let offsets = moved
        .match_indices('\u{fffc}')
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    assert_eq!(paragraph.inline_picture_offsets(moved), offsets);
    assert!(
        paragraph
            .inline_picture_offsets("少了一枚章\u{fffc}")
            .is_empty()
    );
    let before = doc.inline_picture_loader(3, 1)?;
    let store = DraftStore::new(path("草稿"))?;
    let slot = store.checkpoint_word(None, &doc)?;
    let picture = WordPictureFile::open(&path("验收章.jpg"))?;
    assert!(doc.replace_inline_picture(3, 1, picture.clone())?);
    assert!(!doc.replace_inline_picture(3, 1, picture.clone())?);
    assert_eq!(doc.clause_undo_info(), Some((3, "替换图片")));
    assert_eq!(before()?.as_ref(), png);
    assert_eq!(doc.inline_picture_loader(3, 1)?()?.as_ref(), jpg);
    let changed = doc.inline_picture_source(3, 1)?;
    assert!(changed.key() != shared.key());
    assert!(changed.read(jpg.len() as u64 - 1).is_err());
    assert_eq!(changed.read(jpg.len() as u64)?.as_ref(), jpg);
    let after = doc.inline_picture_loader(3, 1)?;
    doc.insert_clause_after(1)?;
    doc.set_text(2, "验收 42 台")?;
    doc.set_text(4, "交付方\u{fffc}验收代表\u{fffc}")?;
    doc.undo_clause()?;
    assert_eq!(doc.undo_clause()?, Some(3));
    assert_eq!(doc.inline_picture_loader(3, 1)?()?.as_ref(), png);
    assert_eq!(after()?.as_ref(), jpg);
    doc.redo_clause()?;
    doc.redo_clause()?;
    doc.save_as(&path("连续编辑.docx"))?;
    store.checkpoint_word(Some(&slot), &doc)?;
    fs::remove_file(path("验收章.jpg"))?;
    fs::write(path("连续编辑.docx"), b"external version")?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(r) = &mut restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(r.text(2), Some("验收 42 台"));
    assert_eq!(r.text(4), Some("交付方\u{fffc}验收代表\u{fffc}"));
    assert_eq!(r.inline_picture_loader(4, 0)?()?.as_ref(), png);
    assert_eq!(r.inline_picture_loader(4, 1)?()?.as_ref(), jpg);
    assert!(r.save().is_err());
    r.save_as(&path("恢复.docx"))?;
    doc.save_as(&path("快照.docx"))?;
    assert_eq!(parts(&path("恢复.docx")), parts(&path("快照.docx")));
    assert_eq!(fs::read(src)?, original);
    assert_eq!(fs::read(path("连续编辑.docx"))?, b"external version");
    let asset = fs::read_dir(path("草稿"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension()
                .unwrap_or_default()
                .to_string_lossy()
                .starts_with("wordimage-")
        })
        .unwrap();
    fs::write(&asset, png)?;
    let broken = Session::default().restore_tabs(Some(&store));
    assert!(!broken.warnings.is_empty());
    DraftStore::remove(&slot)?;
    assert!(!asset.exists());
    assert_eq!(fs::read_dir(path("草稿"))?.count(), 0);
    Ok(())
}

#[test]
fn inline_picture_preserves_namespace_aliases_and_avoids_existing_ids_and_parts()
-> std::io::Result<()> {
    use titora_core::WordPictureFile;
    let dir = tempdir()?;
    let path = |name: &str| dir.path().join(name);
    let src = path("印章.docx");
    fs::write(&src, include_bytes!("fixtures/shared-pictures.docx"))?;
    let mut entries = parts(&src);
    let main = "word/document.xml";
    let rels = "word/_rels/document.xml.rels";
    let xml=String::from_utf8(entries.remove(main).unwrap()).unwrap().replace("r:embed=\"rId20\"", "xmlns:q='http://schemas.openxmlformats.org/officeDocument/2006/relationships' q:embed = 'rId&#50;0'");
    entries.insert(main.into(), xml.into_bytes());
    let rel=String::from_utf8(entries.remove(rels).unwrap()).unwrap().replace("</Relationships>",r#"<Relationship Id="rIdTitoraPicture2" Type="urn:existing" Target="media/reserved.bin"/></Relationships>"#);
    entries.insert(rels.into(), rel.into_bytes());
    entries.insert("word/media/reserved.bin".into(), vec![1]);
    let jpg = include_bytes!("fixtures/replacement-mark.jpg");
    let reserved =
        "word/media/titora-81d599f7ad937a2d6530824e8f9e8f04f01d61ad6fc637cf5527057dd804368e.jpeg"
            .to_owned();
    entries.insert(reserved.clone(), vec![42]);
    let mut z = ZipWriter::new(File::create(&src)?);
    for (k, v) in &entries {
        z.start_file(k, SimpleFileOptions::default())?;
        z.write_all(v)?;
    }
    z.finish()?;
    let mut d = WordDocument::open(&src)?;
    fs::write(path("有效.bin"), jpg)?;
    let image = WordPictureFile::open(&path("有效.bin"))?;
    assert!(d.replace_inline_picture(3, 8, image.clone()).is_err());
    d.replace_inline_picture(3, 1, image.clone())?;
    d.replace_inline_picture(3, 0, image)?;
    d.save_as(&path("已替换.docx"))?;
    let edited = parts(&path("已替换.docx"));
    assert_eq!(edited[&reserved], vec![42]);
    assert_eq!(edited.len(), entries.len() + 1);
    let saved = WordDocument::open(&path("已替换.docx"))?;
    assert_eq!(saved.inline_picture_loader(3, 1)?()?.as_ref(), jpg);
    assert_eq!(saved.inline_picture_loader(3, 0)?()?.as_ref(), jpg);
    assert_eq!(
        saved.inline_picture_loader(5, 0)?()?.as_ref(),
        include_bytes!("fixtures/registration.png")
    );
    let png = path("原图.png");
    fs::write(&png, include_bytes!("fixtures/registration.png"))?;
    let original = WordPictureFile::open(&png)?;
    d.replace_inline_picture(3, 0, original.clone())?;
    d.replace_inline_picture(3, 1, original)?;
    d.save_as(&path("原样.docx"))?;
    assert_eq!(parts(&path("原样.docx")), entries);
    fs::write(
        path("损坏.png"),
        &include_bytes!("fixtures/registration.png")[..30],
    )?;
    assert!(WordPictureFile::open(&path("损坏.png")).is_err());
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independently extracts occurrence-specific pictures from DOCX, Markdown and PDF"]
fn inline_picture_independent_readers_verify_images_extent_and_signature() -> std::io::Result<()> {
    use titora_core::WordPictureFile;
    let dir = tempdir()?;
    let p = |name: &str| dir.path().join(name);
    let source = p("原合同.docx");
    fs::write(&source, include_bytes!("fixtures/shared-pictures.docx"))?;
    let jpg = include_bytes!("fixtures/replacement-mark.jpg");
    fs::write(p("新印记.jpg"), jpg)?;
    let mut d = WordDocument::open(&source)?;
    let before = d.body_pdf_range_export()?;
    d.replace_inline_picture(3, 1, WordPictureFile::open(&p("新印记.jpg"))?)?;
    let after = d.body_pdf_range_export()?;
    let md = d.markdown_export()?;
    d.save_as(&p("替换.docx"))?;
    d.undo_clause()?;
    d.save_as(&p("撤销换图.docx"))?;
    assert_eq!(after(&p("印章.pdf"), None, &|| false)?, 2);
    assert_eq!(before(&p("原印章.pdf"), None, &|| false)?, 2);
    md.prepare(&p("印章.md"), &Default::default(), || false)?
        .publish(|| false)?;
    d.redo_clause()?;
    d.save_as(&p("重做换图.docx"))?;
    let result=Command::new("python3").current_dir(dir.path()).args(["-c",r#"
import sys,json
from pathlib import Path
from subprocess import check_output
from urllib.parse import unquote
sys.path.insert(0,sys.argv[1])
from build_desktop import verify_word_picture_files
verify_word_picture_files(Path.cwd())
doc=json.loads(check_output(['pandoc','替换.docx','--extract-media','读回','-t','json']))
def images(o):
    if isinstance(o,list): return [s for v in o for s in images(v)]
    if isinstance(o,dict):
        return [Path(unquote(o['c'][2][0])).read_bytes()] if o.get('t')=='Image' else images(o.get('c',[]))
    return []
pictures=images(doc['blocks'])
assert len(pictures)==3 and pictures[0]==pictures[2] and pictures[1]==Path('新印记.jpg').read_bytes()
from PIL import Image, ImageChops, ImageStat
check_output(['pdfimages','-png','印章.pdf','extracted'])
matched=[]
for path in Path.cwd().glob('extracted-*.png'):
    with Image.open(path) as im:
        if im.size==(24,40) and im.mode=='RGB':
            with Image.open('新印记.jpg') as src:
                matched.append(max(ImageStat.Stat(ImageChops.difference(im,src.convert('RGB'))).mean))
assert matched and min(matched)<10,matched
base=check_output(['pdfimages','-list','原印章.pdf']).decode().splitlines()[2:]
assert all(row.split()[3:5]==['32','16'] for row in base if row.split()[2]=='image')
assert '签署人' in ''.join(check_output(['pdftotext','-f','2','-l','2','印章.pdf','-']).decode().split())
"#]).arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts")).output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[test]
fn inline_picture_preserves_floating_drawings_and_addresses_the_remaining_occurrence()
-> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordPictureFile, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("浮动印章.docx");
    fs::write(&src, include_bytes!("fixtures/shared-pictures.docx"))?;
    let mut entries = parts(&src);
    let main = "word/document.xml";
    let xml = String::from_utf8(entries.remove(main).unwrap())
        .unwrap()
        .replacen("<wp:inline>", "<wp:anchor>", 1)
        .replacen("</wp:inline>", "</wp:anchor>", 1);
    entries.insert(main.into(), xml.as_bytes().to_vec());
    let mut z = ZipWriter::new(File::create(&src)?);
    for (name, bytes) in entries {
        z.start_file(name, SimpleFileOptions::default())?;
        z.write_all(&bytes)?;
    }
    z.finish()?;
    let mut d = WordDocument::open(&src)?;
    let jpg = dir.path().join("章.jpg");
    fs::write(&jpg, include_bytes!("fixtures/replacement-mark.jpg"))?;
    let file = WordPictureFile::open(&jpg)?;
    assert!(d.replace_inline_picture(3, 0, file.clone()).is_err());
    assert!(!d.can_undo_clause());
    d.replace_inline_picture(5, 0, file)?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    let slot = store.checkpoint_word(None, &d)?;
    let snapshot: serde_json::Value = serde_json::from_slice(&fs::read(slot)?)?;
    assert!(snapshot["picture_assets"]["2"].is_string());
    let mut state = Session::default().restore_tabs(Some(&store));
    assert!(state.warnings.is_empty(), "{:?}", state.warnings);
    let WorkspaceFile::Word(doc) = &mut state.tabs[0].document else {
        panic!()
    };
    let copy = dir.path().join("还原.docx");
    doc.save_as(&copy)?;
    let edited = String::from_utf8(parts(&copy).remove(main).unwrap()).unwrap();
    assert_eq!(edited.replace("rIdTitoraPicture3", "rId20"), xml);
    Ok(())
}

#[test]
fn paragraph_typing_and_clause_changes_share_one_chronological_history() -> std::io::Result<()> {
    let d = tempdir()?;
    let source = d.path().join("采购合同.docx");
    fs::write(&source, include_bytes!("fixtures/numbered-contract.docx"))?;
    let mut doc = WordDocument::open(&source)?;
    doc.set_paragraph_input(1, "交付 4", 1)?;
    doc.set_paragraph_input(1, "交付 42 台", 1)?;
    doc.finish_paragraph_input();
    let added = doc.insert_clause_after(1)?;
    doc.set_paragraph_input(added, "验收后结算", 2)?;
    doc.save()?;
    let saved = WordDocument::open(&source)?;
    assert_eq!(saved.text(1), Some("交付 42 台"));
    assert_eq!(saved.text(added), Some("验收后结算"));
    doc.undo_clause()?;
    assert_eq!(doc.text(added), Some(""));
    doc.undo_clause()?;
    assert_eq!(doc.paragraphs().len() + 1, saved.paragraphs().len());
    doc.undo_clause()?;
    assert_eq!(doc.text(1), Some("交付设备"));
    assert_eq!(doc.undo_clause()?, None);
    for _ in 0..3 {
        doc.redo_clause()?;
    }
    assert_eq!(doc.text(added), Some("验收后结算"));
    doc.set_text(added, "另行修订")?;
    assert!(doc.undo_clause().is_err());
    assert_eq!(doc.text(added), Some("另行修订"));
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn projecting_text_revisions_leaves_other_print_issues_and_source_intact() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("合同.docx");
    let output = dir.path().join("合同.pdf");
    for (object, issue) in [
        ("<d:r><d:footnoteReference d:id='1'/></d:r>", "脚注引用"),
        (
            "<d:pPr><d:rPr><d:del d:id='8'/></d:rPr></d:pPr>",
            "删除修订",
        ),
        (
            "<d:r><d:rPr><d:rPrChange d:id='4'/></d:rPr></d:r>",
            "格式修订",
        ),
    ] {
        let xml = BODY.replace("<d:ins d:id=", &format!("{object}<d:ins d:id="));
        fixture(&input, &xml, RELS);
        let before = fs::read(&input).unwrap();
        let doc = WordDocument::open(&input).unwrap();
        let revision = doc.word_print_revision().unwrap();
        assert!(
            revision
                .revision_notice()
                .unwrap()
                .contains("1 处插入、0 处删除")
        );
        let error = revision.job(true)(&output, None, &|| false).unwrap_err();
        assert!(error.to_string().contains(issue), "{error}");
        assert!(!output.exists());
        assert_eq!(fs::read(&input).unwrap(), before);
    }
}

#[test]
fn preview_maps_supported_drawings_past_literal_and_protected_objects() -> std::io::Result<()> {
    let source = include_bytes!("fixtures/shared-pictures.docx");
    let mut zip = ZipArchive::new(std::io::Cursor::new(source))?;
    let mut body = String::new();
    zip.by_name("word/document.xml")?
        .read_to_string(&mut body)?;
    let body = body
        .replace("<w:t>交付方</w:t>", "<w:t>交付方\u{fffc}</w:t>")
        .replacen("<wp:inline>", "<wp:anchor>", 1)
        .replacen("</wp:inline>", "</wp:anchor>", 1);
    let dir = tempdir()?;
    let path = dir.path().join("混排印章.docx");
    fixture(&path, &body, RELS);
    let doc = WordDocument::open(&path)?;
    let text = doc.text(3).unwrap();
    let markers: Vec<_> = text
        .match_indices('\u{fffc}')
        .map(|(offset, _)| offset)
        .collect();
    assert_eq!(markers.len(), 3);
    let paragraph = &doc.paragraphs()[3];
    assert!(!paragraph.editable());
    assert_eq!(paragraph.inline_picture_count(), 1);
    assert_eq!(paragraph.inline_picture_offsets(text), vec![markers[2]]);
    Ok(())
}

#[test]
fn picture_only_captions_and_legacy_run_drafts_round_trip() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir()?;
    let path = dir.path().join("合同.docx");
    fs::write(&path, include_bytes!("fixtures/shared-pictures.docx"))?;
    let mut doc = WordDocument::open(&path)?;
    let caption = " 甲&乙 \u{fffc} <签收> ";
    doc.set_text(5, caption)?;
    let hits = doc.find_index().matches("交付方", || false)?;
    doc.replace_all_matches(&hits, "盖章方")?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    let checkpoint = store.checkpoint_word(None, &doc)?;
    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&checkpoint)?)?;
    let runs = legacy["edits"]["3"]["runs"].as_array_mut().unwrap();
    assert_eq!(runs.pop().unwrap(), "");
    fs::write(&checkpoint, serde_json::to_vec(&legacy)?)?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(doc) = &mut restored.tabs[0].document else {
        panic!("缺少合同")
    };
    let copy = dir.path().join("签字.docx");
    doc.save_as(&copy)?;
    let reopened = WordDocument::open(&copy)?;
    assert_eq!(reopened.text(3), Some("盖章方\u{fffc}验收方\u{fffc}"));
    assert_eq!(reopened.text(5), Some(caption));
    assert_eq!(
        reopened
            .inline_picture_source(5, 0)?
            .read(1 << 20)?
            .as_ref(),
        include_bytes!("fixtures/registration.png")
    );
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "uses Poppler to inspect page and table drawing coordinates"]
fn oversized_word_drawings_fit_page_and_table_with_native_text_metrics() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("附件.docx");
    image_contract(
        &path,
        |body| {
            body.replace(&drawing("P", 88, 72), &drawing("P", 400, 200))
                .replace(&drawing("J", 64, 48), &drawing("J", 160, 480))
        },
        r#"Target="../assets/seal.png""#,
    );
    let pdf = dir.path().join("附件.pdf");
    let doc = WordDocument::open(&path).unwrap();
    doc.export_body_pdf(&pdf).unwrap();
    let xml = dir.path().join("pages.xml");
    let output = Command::new("pdftohtml")
        .args(["-q", "-xml", "-zoom", "1"])
        .arg(&pdf)
        .arg(&xml)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let xml = fs::read_to_string(xml).unwrap();
    let mut parser = quick_xml::Reader::from_str(&xml);
    let mut boxes = Vec::new();
    loop {
        use quick_xml::events::Event;
        match parser.read_event().unwrap() {
            Event::Empty(e) if e.name().as_ref() == b"image" => {
                let n = |key: &str| -> i32 {
                    let value = e.try_get_attribute(key).unwrap().unwrap();
                    std::str::from_utf8(&value.value).unwrap().parse().unwrap()
                };
                boxes.push((n("left"), n("top"), n("width"), n("height")));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(boxes.len(), 2);
    let (x, y, w, h) = boxes[0];
    assert_eq!((x, w, h), (20, 200, 100));
    assert!(y >= 20 && y + h <= 140);
    let (x, y, w, h) = boxes[1];
    assert_eq!(x, 24);
    assert!(y >= 24 && y + h <= 136, "{boxes:?}");
    assert!(
        (100..=112).contains(&h) && (w * 3 - h).abs() <= 2,
        "{boxes:?}"
    );
    // The source keeps the full Word drawing dimensions after PDF export.
    assert_eq!(
        doc.paragraphs()[2]
            .inline_picture(0)
            .map(|(_, w, h)| (w, h)),
        Some((160., 480.))
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "reads shaped clusters with Poppler and the platform PDF reader"]
fn color_glyphs_preserve_source_sequences_in_printed_text() -> std::io::Result<()> {
    let dir = tempdir()?;
    let docx = dir.path().join("合同.docx");
    let value = "前📦📦后🏳️‍🌈✅👍🏽甲🇨🇳乙❤❤️丙☀☀️丁1️⃣终";
    let body = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:b/><w:i/><w:strike/><w:color w:val="B43062"/></w:rPr><w:t>{value}</w:t></w:r></w:p></w:body></w:document>"#
    );
    fixture(&docx, &body, RELS);
    let pdf = dir.path().join("签字.pdf");
    WordDocument::open(&docx)?.export_body_pdf(&pdf)?;
    assert_eq!(read_printed_pages(&pdf, 1), [value]);
    let doc = titora_core::PdfDocument::open(&pdf)?;
    for (query, count) in [("📦", 2), ("🏳️‍🌈", 1), ("👍🏽", 1), ("🇨🇳", 1), ("1️⃣", 1)]
    {
        assert_eq!(
            doc.search(query, 10, || false)?.hits.len(),
            count,
            "{query}"
        );
    }
    Ok(())
}

#[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
#[test]
#[ignore = "checks the native PDFKit selection and Poppler visual order in a bidirectional row"]
fn quartz_preserves_composed_text_in_rtl_and_across_run_styles() -> std::io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("双向.docx");
    fixture(
        &source,
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>אב👍🏽גד A👩</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>‍💻B</w:t></w:r></w:p></w:body></w:document>"#,
        RELS,
    );
    let pdf = dir.path().join("双向.pdf");
    WordDocument::open(&source)?.export_body_pdf(&pdf)?;
    let pages = read_printed_pages(&pdf, 1);
    let doc = titora_core::PdfDocument::open(&pdf)?;
    for query in ["אב👍🏽גד", "👩‍💻"] {
        assert!(pages[0].contains(query), "{}", pages[0]);
        assert_eq!(doc.search(query, 4, || false)?.hits.len(), 1, "{query}");
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "exercises overlapping print previews on a shared Word revision with color fonts"]
fn concurrent_word_previews_finish_with_searchable_rtl_art() -> std::io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("签字.docx");
    fs::write(&source, include_bytes!("fixtures/shared-pictures.docx"))?;
    let mut doc = WordDocument::open(&source)?;
    doc.set_text(0, "אב👍🏽גד")?;
    let job = doc.body_pdf_range_export()?;
    let start = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for worker in 0..4 {
            let path = dir.path().join(format!("{worker}.pdf"));
            let job = job.clone();
            let start = &start;
            workers.push(scope.spawn(move || -> std::io::Result<()> {
                start.wait();
                assert!(job(&path, None, &|| false)? > 0);
                assert_eq!(
                    titora_core::PdfDocument::open(&path)?
                        .search("👍🏽", 2, || false)?
                        .hits
                        .len(),
                    1
                );
                Ok(())
            }));
        }
        for worker in workers {
            worker.join().unwrap()?;
        }
        Ok(())
    })
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "checks a footer which wraps after the total grows to two digits"]
fn wrapping_total_fields_keep_range_pages_and_body_in_sync() -> std::io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("条款.docx");
    fs::write(&source, include_bytes!("fixtures/wrapping-page-total.docx"))?;
    let job = WordDocument::open(&source)?.body_pdf_range_export()?;
    let pdf = dir.path().join("完整.pdf");
    let count = job(&pdf, None, &|| false)?;
    assert!(count >= 10);
    let pages = read_printed_pages(&pdf, count);
    let footer = format!("F{}", count.to_string().repeat(7));
    let body = pages
        .iter()
        .map(|page| page.strip_suffix(&footer).unwrap())
        .collect::<String>();
    let expected: String = (0..120).map(|index| format!("P{index:04}")).collect();
    assert_eq!(body, expected);
    let selected = dir.path().join("选页.pdf");
    assert_eq!(job(&selected, Some(count - 1..=count), &|| false)?, 2);
    assert_eq!(read_printed_pages(&selected, 2), pages[count - 2..]);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independently reads the plain contract and the comment appendix with Poppler"]
fn word_comments_follow_print_options_ranges_and_captured_revision() -> std::io::Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("原合同.docx");
    let bytes = include_bytes!("fixtures/commented-contract.docx");
    fs::write(&input, bytes)?;
    let doc = WordDocument::open(&input)?;
    let revision = doc.word_print_revision()?;
    assert!(revision.has_comments());
    let plain = revision.job(false);
    let review = revision.job_with_comments(false, true);
    let full = dir.path().join("审阅版.pdf");
    let body = dir.path().join("正文.pdf");
    let appendix = dir.path().join("附录.pdf");
    assert_eq!(plain(&body, None, &|| false)?, 2);
    assert_eq!(review(&full, None, &|| false)?, 3);
    assert_eq!(fs::read(&input)?, bytes);
    fs::remove_file(input)?;
    review(&appendix, Some(3..=3), &|| false)?;
    let read = |p: &Path| -> std::io::Result<String> {
        let out = std::process::Command::new("pdftotext")
            .arg("-layout")
            .arg(p)
            .arg("-")
            .output()?;
        assert!(out.status.success());
        Ok(String::from_utf8(out.stdout).unwrap())
    };
    let clean = read(&body)?;
    let all = read(&full)?;
    assert!(!clean.contains("陈宁") && !clean.contains("发票抬头"));
    assert!(all.starts_with(&clean));
    let notes = read(&appendix)?;
    assert_eq!(all.strip_prefix(&clean), Some(notes.as_str()));
    for text in [
        "批注 1",
        "陈宁",
        "正文第 2 段",
        "「十个工作日」",
        "以签收日为准。",
        "批注 2",
        "李安",
        "「12,500.00 元」",
        "含税金额 & 发票抬头",
    ] {
        assert!(notes.contains(text), "{text}\n{notes}");
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn incomplete_word_comments_keep_body_export_available_and_private() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("批注合同.docx");
    let src = include_bytes!("fixtures/commented-contract.docx");
    for (case, expected) in [
        ("missing", "批注"),
        ("rich", "drawing"),
        ("thread", "批注回复"),
    ] {
        fs::write(&path, src)?;
        let mut entries = parts(&path);
        match case {
            "missing" => {
                let xml = entries.get_mut("word/comments.xml").unwrap();
                *xml = String::from_utf8(xml.clone())
                    .unwrap()
                    .replace("w:id=\"1\"", "w:id=\"99\"")
                    .into_bytes();
            }
            "rich" => {
                let xml = entries.get_mut("word/comments.xml").unwrap();
                *xml = String::from_utf8(xml.clone())
                    .unwrap()
                    .replace("<w:annotationRef/>", "<w:drawing/>")
                    .into_bytes();
            }
            _ => {
                let rel = entries.get_mut("word/_rels/document.xml.rels").unwrap();
                *rel=String::from_utf8(rel.clone()).unwrap().replace("</Relationships>", r#"<Relationship Id="rx" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/></Relationships>"#).into_bytes();
                entries.insert("word/commentsExtended.xml".into(), br#"<w:commentsEx xmlns:w="http://schemas.microsoft.com/office/word/2012/wordml"><w:commentEx w:paraId="00000001" w:paraIdParent="00000002"/></w:commentsEx>"#.to_vec());
            }
        }
        let mut out = ZipWriter::new(File::create(&path)?);
        for (name, data) in entries {
            out.start_file(name, SimpleFileOptions::default())?;
            out.write_all(&data)?;
        }
        drop(out.finish()?);
        let revision = WordDocument::open(&path)?.word_print_revision()?;
        let plain = dir.path().join(format!("{case}-clean.pdf"));
        let review = dir.path().join(format!("{case}-review.pdf"));
        assert_eq!(revision.job(false)(&plain, None, &|| false)?, 2);
        let error = revision.job_with_comments(false, true)(&review, None, &|| false).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
        assert!(!review.exists());
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "Poppler reads nested Word replies, statuses and the plain body separately"]
fn threaded_comments_keep_parentage_order_and_privacy_after_reopening() -> std::io::Result<()> {
    let dir = tempdir()?;
    let original = include_bytes!("fixtures/threaded-contract.docx");
    let input = dir.path().join("供货合同.docx");
    fs::write(&input, original)?;
    let revision = WordDocument::open(&input)?.word_print_revision()?;
    let clean = dir.path().join("正文.pdf");
    let appendix = dir.path().join("对话.pdf");
    assert_eq!(revision.job(false)(&clean, None, &|| false)?, 2);
    revision.job_with_comments(false, true)(&appendix, Some(3..=3), &|| false)?;
    let read = |p: &Path| -> std::io::Result<String> {
        let result = std::process::Command::new("pdftotext")
            .arg("-layout")
            .arg(p)
            .arg("-")
            .output()?;
        assert!(result.status.success());
        Ok(String::from_utf8(result.stdout).unwrap())
    };
    let notes = read(&appendix)?;
    let body = read(&clean)?;
    let phrases = [
        "批注 1 · 陈宁",
        "已解决",
        "「十个工作日」",
        "回复 1 · 周岚",
        "供应商确认十个工作日。",
        "回复 2（回应回复 1） · 高远",
        "已同步签收安排。",
        "回复 3 · 赵欣",
        "交期复核完成。",
        "批注 2 · 李安",
        "待处理",
        "「12,500.00 元」",
        "回复 1 · 吴敏",
        "开票信息待回传。",
    ];
    let mut remaining = notes.as_str();
    for phrase in phrases {
        assert_eq!(notes.matches(phrase).count(), 1, "{phrase}\n{notes}");
        remaining = remaining
            .split_once(phrase)
            .unwrap_or_else(|| panic!("{phrase}\n{notes}"))
            .1;
        assert!(!body.contains(phrase));
    }
    assert!(!notes.contains("游离草稿"));
    assert_eq!(fs::read(input)?, original);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn broken_or_ambiguous_reply_links_leave_plain_output_available() -> std::io::Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("对话.docx");
    for (case, from, to, expected) in [
        (
            "missing",
            "paraIdParent=\"000000a1\"",
            "paraIdParent=\"FFFF0000\"",
            "父批注",
        ),
        (
            "cycle",
            "paraId=\"000000A1\"",
            "paraId=\"000000A1\" rev:paraIdParent=\"000000C1\"",
            "循环",
        ),
        (
            "duplicate",
            "paraId=\"000000A2\"",
            "paraId=\"000000A1\"",
            "重复",
        ),
        ("status", "done=\"false\"", "done=\"unknown\"", "解决状态"),
    ] {
        fs::write(&input, include_bytes!("fixtures/threaded-contract.docx"))?;
        let mut entries = parts(&input);
        let file = entries.get_mut("word/review/threads.xml").unwrap();
        let xml = std::str::from_utf8(file).unwrap();
        assert!(xml.contains(from));
        *file = xml.replacen(from, to, 1).into_bytes();
        let mut z = ZipWriter::new(File::create(&input)?);
        for (key, data) in entries {
            z.start_file(key, SimpleFileOptions::default())?;
            z.write_all(&data)?;
        }
        drop(z.finish()?);
        let revision = WordDocument::open(&input)?.word_print_revision()?;
        let dest = dir.path().join(format!("{case}.pdf"));
        let err = revision.job_with_comments(false, true)(&dest, None, &|| false).unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
        assert!(!dest.exists());
        assert_eq!(revision.job(false)(&dest, None, &|| false)?, 2);
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "Poppler independently enumerates body and comment images"]
fn illustrated_reply_images_use_the_owning_part_after_reopening() -> std::io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("合同.docx");
    let original = include_bytes!("fixtures/illustrated-comments.docx");
    fs::write(&source, original)?;
    let revision = WordDocument::open(&source)?.word_print_revision()?;
    for (name, include, range, expected) in [
        ("交付正文", false, None, vec![(2, 114, 30)]),
        (
            "审阅全本",
            true,
            None,
            vec![(2, 114, 30), (3, 126, 32), (3, 138, 32)],
        ),
        (
            "凭证附录",
            true,
            Some(3..=3),
            vec![(1, 126, 32), (1, 138, 32)],
        ),
    ] {
        let pdf = dir.path().join(format!("{name}.pdf"));
        revision.job_with_comments(false, include)(&pdf, range, &|| false)?;
        let result = std::process::Command::new("pdfimages")
            .arg("-list")
            .arg(&pdf)
            .output()?;
        assert!(result.status.success());
        let rows = String::from_utf8(result.stdout).unwrap();
        let images: Vec<(usize, usize, usize)> = rows
            .lines()
            .filter_map(|line| {
                let cols: Vec<_> = line.split_whitespace().collect();
                (cols.get(2) == Some(&"image")).then(|| {
                    (
                        cols[0].parse().unwrap(),
                        cols[3].parse().unwrap(),
                        cols[4].parse().unwrap(),
                    )
                })
            })
            .collect();
        assert_eq!(images, expected, "{name}\n{rows}");
    }
    assert_eq!(fs::read(source)?, original);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn unresolved_comment_picture_never_uses_the_same_id_from_the_document() -> std::io::Result<()> {
    for (attribute, value) in [
        ("Id=\"rIdProof\"", "Id=\"missing\""),
        (
            "Target=\"../media/delivery.jpeg\"",
            "Target=\"https://example.invalid/photo.jpeg\" TargetMode=\"External\"",
        ),
    ] {
        let dir = tempdir()?;
        let source = dir.path().join("凭证.docx");
        fs::write(
            &source,
            include_bytes!("fixtures/illustrated-comments.docx"),
        )?;
        let mut entries = parts(&source);
        let rel = entries.get_mut("word/review/_rels/notes.xml.rels").unwrap();
        let original = std::str::from_utf8(rel).unwrap();
        assert!(original.contains(attribute));
        *rel = original.replacen(attribute, value, 1).into_bytes();
        let mut zip = ZipWriter::new(File::create(&source)?);
        for (path, data) in entries {
            zip.start_file(path, SimpleFileOptions::default())?;
            zip.write_all(&data)?;
        }
        drop(zip.finish()?);
        let revision = WordDocument::open(&source)?.word_print_revision()?;
        let review = dir.path().join("审阅.pdf");
        let err = revision.job_with_comments(false, true)(&review, None, &|| false).unwrap_err();
        assert!(err.to_string().contains("批注图片关系"), "{err}");
        assert!(!review.exists());
        assert_eq!(
            revision.job(false)(&dir.path().join("正文.pdf"), None, &|| false)?,
            2
        );
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "Poppler verifies page-local note placement and page-range exports"]
fn footnotes_follow_the_referring_line_across_automatic_page_breaks() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("供货合同.docx");
    let original = include_bytes!("fixtures/footnote-reflow.docx");
    fs::write(&path, original)?;
    let job = WordDocument::open(&path)?.body_pdf_range_export()?;
    let all = tmp.path().join("全本.pdf");
    let count = job(&all, None, &|| false)?;
    assert!(count >= 3);
    let read = |p: &Path| -> std::io::Result<String> {
        let r = std::process::Command::new("pdftotext")
            .arg("-layout")
            .arg(p)
            .arg("-")
            .output()?;
        assert!(r.status.success());
        Ok(String::from_utf8(r.stdout).unwrap())
    };
    let text = read(&all)?;
    let pages: Vec<_> = text.trim_end_matches('\u{c}').split('\u{c}').collect();
    assert_eq!(pages.len(), count);
    let mut assigned = vec![];
    for (anchor, note, marker) in [
        ("TERMS", "N1.", "¹"),
        ("BASIS", "N2.", "²"),
        ("SIGNATURE", "N3.", "³"),
        ("RECEIPT", "N4.", "⁴"),
    ] {
        let idx = pages.iter().position(|p| p.contains(anchor)).unwrap();
        let page = pages[idx];
        assert!(
            page.find(anchor) < page.find(note) && page.contains(note),
            "{page}"
        );
        assert!(page.contains(&format!("{anchor}{marker}")), "{page}");
        assert_eq!(text.matches(note).count(), 1);
        assigned.push(idx);
    }
    assert!(assigned[0] < assigned[1]);
    assert_eq!(assigned[2], assigned[3]);
    let i = assigned[1] + 1;
    let section = tmp.path().join("节选.pdf");
    job(&section, Some(i..=i), &|| false)?;
    assert_eq!(read(&section)?.trim_end_matches('\u{c}'), pages[i - 1]);
    assert_eq!(fs::read(path)?, original);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "Poppler verifies continued footnotes and selection of a continuation page"]
fn long_footnote_continues_without_losing_the_reference_or_repeating_text() -> std::io::Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("条款.docx");
    fs::write(&input, include_bytes!("fixtures/footnote-contract.docx"))?;
    let mut items = parts(&input);
    let story = items.get_mut("word/footnotes.xml").unwrap();
    let long = (1..=96)
        .map(|n| format!("<w:p><w:r><w:t>Note-{n:03}: delivery confirmation.</w:t></w:r></w:p>"))
        .collect::<String>();
    let xml = std::str::from_utf8(story).unwrap();
    *story = xml
        .replace(
            "税费按签约日的约定计算。</w:t></w:r></w:p>",
            "START</w:t></w:r></w:p>INSERT",
        )
        .replace("INSERT", &long)
        .into_bytes();
    let mut out = ZipWriter::new(File::create(&input)?);
    for (n, data) in items {
        out.start_file(n, SimpleFileOptions::default())?;
        out.write_all(&data)?;
    }
    drop(out.finish()?);
    let job = WordDocument::open(&input)?.body_pdf_range_export()?;
    let pdf = dir.path().join("全本.pdf");
    let count = job(&pdf, None, &|| false)?;
    assert!(count >= 3);
    let read = |p: &Path| -> std::io::Result<String> {
        let o = std::process::Command::new("pdftotext")
            .arg("-layout")
            .arg(p)
            .arg("-")
            .output()?;
        assert!(o.status.success());
        Ok(String::from_utf8(o.stdout).unwrap())
    };
    let text = read(&pdf)?;
    let pages: Vec<_> = text.trim_end_matches('\u{c}').split('\u{c}').collect();
    assert!(
        pages[0].contains("START")
            && pages[0].contains("费用。¹")
            && pages[0].contains("Note-001:"),
        "{}",
        pages[0]
    );
    let mut rest = text.as_str();
    for n in 1..=96 {
        let label = format!("Note-{n:03}:");
        assert_eq!(text.matches(&label).count(), 1);
        rest = rest.split_once(&label).unwrap().1;
    }
    let last = dir.path().join("末页.pdf");
    job(&last, Some(count..=count), &|| false)?;
    assert_eq!(
        read(&last)?.trim_end_matches('\u{c}'),
        *pages.last().unwrap()
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn unresolved_or_custom_footnotes_report_the_reason_before_delivery() -> std::io::Result<()> {
    for (part, from, to, expected) in [
        (
            "word/footnotes.xml",
            "w:id=\"20\"",
            "w:id=\"42\"",
            "脚注 20 缺失",
        ),
        (
            "word/footnotes.xml",
            "<w:separator />",
            "<w:t>Private separator</w:t>",
            "自定义脚注分隔",
        ),
        (
            "word/settings.xml",
            "<w:footnotePr>",
            "<w:footnotePr><w:numRestart w:val=\"eachPage\"/>",
            "连续十进制",
        ),
        (
            "word/footnotes.xml",
            "<w:footnoteRef />",
            "<w:drawing/>",
            "drawing",
        ),
    ] {
        let dir = tempdir()?;
        let source = dir.path().join("合同.docx");
        fs::write(&source, include_bytes!("fixtures/footnote-contract.docx"))?;
        let mut entries = parts(&source);
        let xml = entries.get_mut(part).unwrap();
        let original = std::str::from_utf8(xml).unwrap();
        assert!(original.contains(from));
        *xml = original.replacen(from, to, 1).into_bytes();
        let mut writer = ZipWriter::new(File::create(&source)?);
        for (n, bytes) in entries {
            writer.start_file(n, SimpleFileOptions::default())?;
            writer.write_all(&bytes)?;
        }
        drop(writer.finish()?);
        let pdf = dir.path().join("交付.pdf");
        let before = fs::read(&source)?;
        let err = WordDocument::open(&source)?
            .export_body_pdf(&pdf)
            .unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
        assert!(!pdf.exists());
        assert_eq!(fs::read(source)?, before);
    }
    Ok(())
}

#[test]
fn review_preserves_authors_deleted_text_and_table_anchors() -> std::io::Result<()> {
    use titora_core::RevisionKind::*;
    let dir = tempdir()?;
    let input = dir.path().join("review.docx");
    let bytes = include_bytes!("fixtures/revised-contract.docx");
    fs::write(&input, bytes)?;
    let doc = WordDocument::open(&input)?;
    let items = doc.review_source().revisions(|| false)?;
    assert_eq!(
        items
            .iter()
            .map(|i| (i.paragraph, i.kind, i.id.as_str(), i.text.trim()))
            .collect::<Vec<_>>(),
        [
            (1, Delete, "1", "6,800.00"),
            (1, Insert, "2", "7,250.50"),
            (3, Delete, "3", "邮寄"),
            (3, Insert, "4", "现场验收")
        ]
    );
    assert!(items.iter().all(|i| i.author == "DocOne"));
    assert!(doc.paragraphs()[3].cell.is_some());
    assert_eq!(
        doc.review_source().revisions(|| true).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    assert_eq!(fs::read(input)?, bytes);
    Ok(())
}

#[test]
fn inline_choices_survive_undo_draft_and_reopen() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordEmphasis, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("review.docx");
    let bytes = include_bytes!("fixtures/revised-contract.docx");
    fs::write(&src, bytes)?;
    let mut d = WordDocument::open(&src)?;
    d.resolve_revisions(1, true)?;
    assert_eq!(d.text(1), Some("交付金额为7,250.50元。"));
    assert_eq!(d.review_source().revisions(|| false)?.len(), 2);
    d.resolve_revisions(3, false)?;
    assert_eq!(d.text(3), Some("邮寄"));
    assert_eq!(d.undo_clause()?, Some(3));
    assert_eq!(d.text(3), Some("现场验收"));
    assert_eq!(d.redo_clause()?, Some(3));
    assert!(d.review_source().revisions(|| false)?.is_empty());
    d.format_selection(0, 0..6, WordEmphasis::Bold)?;
    let i = d.insert_clause_after(0)?;
    d.set_text(i, "新条款")?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    store.checkpoint_word(None, &d)?;
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(ref mut r) = restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(r.text(1), Some("新条款"));
    assert_eq!(r.text(4), Some("邮寄"));
    let out = dir.path().join("resolved.docx");
    r.save_as(&out)?;
    let saved = WordDocument::open(&out)?;
    assert_eq!(saved.text(2), Some("交付金额为7,250.50元。"));
    assert_eq!(saved.text(4), Some("邮寄"));
    let data = parts(&out);
    let xml = std::str::from_utf8(&data["word/document.xml"]).unwrap();
    assert!(!xml.contains("<w:del") && !xml.contains("<w:ins"));
    assert_eq!(xml.matches("<w:b/>").count(), 2);
    assert_eq!(fs::read(src)?, bytes);
    Ok(())
}

#[test]
fn selection_preserves_clusters_and_unrelated_run_properties() -> std::io::Result<()> {
    use titora_core::WordEmphasis::*;
    let dir = tempdir()?;
    let src = dir.path().join("styles.docx");
    let body = BODY
        .replace("d:", "w:")
        .replace("xmlns:d=", "xmlns:w=")
        .replace("合同金额 ", "e\u{301}😀金额 ");
    fixture(&src, &body, RELS);
    let original = parts(&src);
    let mut doc = WordDocument::open(&src)?;
    assert!(doc.format_selection(0, 0..1, Bold).is_err());
    assert!(doc.format_selection(0, 3..4, Red).is_err());
    assert!(!doc.can_undo_clause());
    let end = doc.text(0).unwrap().find("200").unwrap();
    doc.format_selection(0, 3..end, Underline)?;
    doc.format_selection(0, 3..end, Red)?;
    doc.undo_clause()?;
    doc.redo_clause()?;
    doc.set_paragraph_input(0, "示例", 1)?;
    doc.undo_clause()?;
    let out = dir.path().join("out.docx");
    doc.save_as(&out)?;
    let mut result = parts(&out);
    let xml = String::from_utf8(result.remove(MAIN).unwrap()).unwrap();
    assert!(xml.contains("<w:b/><w:color") && xml.contains("w:val=\"single\""));
    for (name, data) in result {
        assert_eq!(original[&name], data)
    }
    assert_eq!(
        WordDocument::open(&out)?.text(0),
        Some("e\u{301}😀金额 1200 元")
    );
    Ok(())
}

#[test]
fn inline_undo_preserves_previous_typing_and_safe_draft_replay() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WordEmphasis, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("type.docx");
    fs::write(&src, include_bytes!("fixtures/revised-contract.docx"))?;
    let mut doc = WordDocument::open(&src)?;
    let original = doc.text(0).unwrap().to_owned();
    let text = "新合同 A&B <客户>";
    doc.set_paragraph_input(0, text, 2)?;
    doc.format_selection(0, 0..9, WordEmphasis::Italic)?;
    doc.undo_clause()?;
    assert_eq!(doc.text(0), Some(text));
    doc.undo_clause()?;
    assert_eq!(doc.text(0), Some(original.as_str()));
    doc.redo_clause()?;
    doc.redo_clause()?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    store.checkpoint_word(None, &doc)?;
    let restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Word(r) = &restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(r.text(0), Some(text));
    let target = dir.path().join("typed.docx");
    doc.save_as(&target)?;
    assert_eq!(WordDocument::open(&target)?.text(0), Some(text));
    Ok(())
}

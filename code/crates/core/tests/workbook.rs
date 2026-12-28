use std::{collections::BTreeMap, fs, io::Read, path::Path, process::Command};
use tempfile::tempdir;
use titora_core::{CellValue, Workbook};
use zip::ZipArchive;
const QUOTE: &[u8] = include_bytes!("fixtures/quote.xlsx");
fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut p = zip.by_index(i).unwrap();
            let mut bytes = vec![];
            p.read_to_end(&mut bytes).unwrap();
            (p.name().into(), bytes)
        })
        .collect()
}
fn write_parts(src: &Path, content: BTreeMap<String, Vec<u8>>) {
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let mut zip = ZipWriter::new(fs::File::create(src).unwrap());
    for (name, bytes) in content {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
}
fn formula(book: &mut Workbook, i: usize, addr: &str, expr: &str, cached: Option<&str>) {
    assert_eq!(
        book.cell(i, addr).unwrap(),
        CellValue::Formula {
            expression: expr.into(),
            cached: cached.map(str::to_owned)
        }
    );
}
#[test]
fn opening_for_editing_keeps_a_healthy_sheet_available_after_first_sheet_fails() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut content = parts(&path);
    let workbook = String::from_utf8(content.remove("xl/workbook.xml").unwrap()).unwrap();
    content.insert(
        "xl/workbook.xml".into(),
        workbook
            .replace("state=\"hidden\"", "state=\"visible\"")
            .into_bytes(),
    );
    content.insert(
        "xl/worksheets/sheet1.xml".into(),
        b"<worksheet><row></worksheet>".to_vec(),
    );
    write_parts(&path, content);
    let before = fs::read(&path).unwrap();
    let (titora_core::WorkspaceFile::Excel(mut book), _) =
        titora_core::WorkspaceFile::open_for_editing(&path, &|| Ok(())).unwrap()
    else {
        panic!("expected a workbook");
    };
    assert!(book.cell(0, "A1").is_err());
    assert!(!book.sheets()[1].hidden);
    formula(&mut book, 1, "B1", "'客户报价'!D4", Some("341"));
    assert!(book.cell(0, "A1").is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}
#[test]
fn edits_quote_and_recalculates_price_lines_preserving_other_parts() {
    let d = tempdir().unwrap();
    let src = d.path().join("报价.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut book = Workbook::open(&src).unwrap();
    assert_eq!(book.sheets()[0].name, "客户报价");
    assert!(book.sheets()[1].hidden);
    assert_eq!(book.cell(0, "a2").unwrap(), CellValue::Text("实施".into()));
    assert_eq!(
        book.cell(1, "B1").unwrap(),
        CellValue::Formula {
            expression: "'客户报价'!D4".into(),
            cached: Some("341".into())
        }
    );
    book.set_number(0, "b2", 4.).unwrap();
    book.set_number(0, "c2", 90.25).unwrap();
    formula(&mut book, 0, "D2", "B2*$C$2", Some("361"));
    formula(&mut book, 0, "D4", "SUM(D2:D3)", Some("541"));
    formula(&mut book, 1, "B1", "'客户报价'!D4", Some("541"));
    for addr in ["A1", "D4", "XFE1", "A0"] {
        assert!(book.set_number(0, addr, 5.).is_err());
    }
    assert!(book.set_number(0, "B2", f64::NAN).is_err());
    let copy = d.path().join("交付.xlsx");
    book.save_as(&copy).unwrap();
    let before = parts(&src);
    let after = parts(&copy);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (name, data) in before {
        if !matches!(
            name.as_str(),
            "xl/workbook.xml" | "xl/worksheets/sheet1.xml" | "xl/worksheets/sheet2.xml"
        ) {
            assert_eq!(data, after[&name], "{name}");
        }
    }
    let mut reopened = Workbook::open(&copy).unwrap();
    formula(&mut reopened, 0, "D4", "SUM(D2:D3)", Some("541"));
    formula(&mut reopened, 1, "B1", "'客户报价'!D4", Some("541"));
    book.set_number(0, "b2", 5.).unwrap();
    book.save().unwrap();
    formula(
        &mut Workbook::open(&copy).unwrap(),
        0,
        "D4",
        "SUM(D2:D3)",
        Some("631.25"),
    );
    assert_eq!(fs::read(src).unwrap(), QUOTE);
}
#[test]
fn external_changes_block_overwrite_but_snapshot_can_be_saved_as() {
    let d = tempdir().unwrap();
    let src = d.path().join("冲突.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut book = Workbook::open(&src).unwrap();
    book.set_number(0, "B2", 7.).unwrap();
    fs::write(&src, b"external").unwrap();
    assert!(book.save().is_err());
    assert!(book.save_as(&src).is_err());
    assert_eq!(fs::read(&src).unwrap(), b"external");
    let out = d.path().join("恢复.xlsx");
    book.save_as(&out).unwrap();
    assert_eq!(
        Workbook::open(&out).unwrap().cell(0, "B2").unwrap(),
        CellValue::Number(7.)
    );
}
#[test]
#[ignore = "validates formulas, chart and print settings using independent openpyxl reader"]
fn openpyxl_reopens_edited_quote() {
    let d = tempdir().unwrap();
    let src = d.path().join("样本.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut book = Workbook::open(&src).unwrap();
    book.set_number(0, "B2", 4.).unwrap();
    book.set_number(0, "C2", 90.25).unwrap();
    let out = d.path().join("客户报价.xlsx");
    book.save_as(&out).unwrap();
    let result = Command::new("python3")
        .args([
            "-c",
            r#"
import sys, openpyxl
p=sys.argv[1]
doc=openpyxl.load_workbook(p)
s=doc['客户报价']
assert doc.sheetnames==['客户报价','交付说明']
assert doc.worksheets[1].sheet_state=='hidden' and len(s._charts)==1
assert s['B2'].data_type==s['C2'].data_type=='n' and s['B2'].value==4 and s['C2'].value==90.25
assert s['C2'].number_format=='#,##0.00' and '$A$1:$D$4' in str(s.print_area)
assert s['D2'].value=='=B2*$C$2' and s['D4'].value=='=SUM(D2:D3)'
assert doc.worksheets[1]['B1'].value=="='客户报价'!D4" and doc.calculation.fullCalcOnLoad
nums=openpyxl.load_workbook(p,data_only=True)
assert nums.active['D2'].value==361 and nums.active['D4'].value==541
assert nums.worksheets[1]['B1'].value==541
"#,
        ])
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn unsupported_late_sheet_preserves_input_and_aborts_partial_output() {
    let d = tempdir().unwrap();
    let src = d.path().join("组合公式.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut content = parts(&src);
    let xml = content.get_mut("xl/worksheets/sheet2.xml").unwrap();
    *xml = String::from_utf8(xml.clone())
        .unwrap()
        .replace("<f>", "<f t=\"array\" ref=\"B1:B2\">")
        .into_bytes();
    write_parts(&src, content);
    let before = fs::read(&src).unwrap();
    let mut doc = Workbook::open(&src).unwrap();
    doc.set_number(0, "C2", 50.).unwrap();
    let copy = d.path().join("交付.xlsx");
    assert!(doc.save_as(&copy).is_err());
    assert!(!copy.exists());
    assert!(doc.save().is_err());
    assert_eq!(fs::read(&src).unwrap(), before);
}

#[test]
fn quote_workspace_recovers_prices_selection_and_preserves_external_copy() {
    use titora_core::{DraftStore, GridBookmark, SavedTab, Session, Tree, WorkspaceFile};
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("报价.XLSX");
    fs::write(&path, QUOTE).unwrap();
    let tree = Tree::open(&root).unwrap();
    let (mut file, text) = WorkspaceFile::open(&tree.visible()[0].0.path).unwrap();
    assert!(text.is_empty());
    let WorkspaceFile::Excel(book) = &mut file else {
        panic!("expected XLSX")
    };
    assert_eq!(book.sheet_size(0).unwrap(), (4, 4));
    assert!(book.number_editable(0, "c2").unwrap());
    assert!(book.number_editable(0, "Z99").unwrap());
    for addr in ["A2", "D4"] {
        assert!(!book.number_editable(0, addr).unwrap());
    }
    assert_eq!(
        Workbook::cell_position(" xfd1048576 ").unwrap(),
        (1048576, 16384)
    );
    assert!(Workbook::cell_position("XFE1").is_err());
    let store = DraftStore::new(root.join("drafts")).unwrap();
    book.set_number(0, "B2", 4.).unwrap();
    let slot = store.checkpoint_workbook(None, book).unwrap();
    let base = slot.with_extension("sheetbase");
    let first = fs::metadata(&base).unwrap().modified().unwrap();
    book.set_number(0, "C2", 90.25).unwrap();
    assert_eq!(store.checkpoint_workbook(Some(&slot), book).unwrap(), slot);
    assert_eq!(fs::metadata(&base).unwrap().modified().unwrap(), first);
    assert_eq!(
        store.entries().unwrap().as_slice(),
        std::slice::from_ref(&slot)
    );
    Session {
        tabs: vec![SavedTab {
            path: path.clone(),
            draft: Some(slot.clone()),
            text_position: None,
            grid: Some(GridBookmark {
                sheet: "客户报价".into(),
                first_row: 1,
                first_column: 1,
                selected: Some("C2".into()),
            }),
        }],
        active: Some(0),
        pinned: Some(0),
        preview: true,
        ..Session::default()
    }
    .save(&root)
    .unwrap();
    drop(file);
    fs::write(&path, b"external").unwrap();
    let mut restored = Session::load(&root).unwrap().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    assert_eq!((restored.active, restored.pinned), (Some(0), Some(0)));
    let tab = restored.tabs.pop().unwrap();
    assert_eq!(tab.grid.as_ref().unwrap().selected.as_deref(), Some("C2"));
    assert_eq!(tab.grid.as_ref().unwrap().sheet, "客户报价");
    assert_eq!(tab.draft.as_ref(), Some(&slot));
    let mut doc = tab.document;
    assert!(doc.save("").is_err());
    let out = root.join("恢复报价.xlsx");
    doc.save_as(&out, "").unwrap();
    let mut copy = Workbook::open(&out).unwrap();
    formula(&mut copy, 0, "D4", "SUM(D2:D3)", Some("541"));
    assert_eq!(fs::read(path).unwrap(), b"external");
    DraftStore::remove(&slot).unwrap();
    assert!(!slot.exists() && !base.exists());
}

#[test]
fn corrupt_sheet_base_warns_and_falls_back_to_original_for_older_session() {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("报价.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    let store = DraftStore::new(root.join("drafts")).unwrap();
    book.set_number(0, "C2", 50.).unwrap();
    let id = store.checkpoint_workbook(None, &book).unwrap();
    fs::write(id.with_extension("sheetbase"), "损坏").unwrap();
    let session: Session =
        serde_json::from_value(serde_json::json!({"tabs":[{"path":path}]})).unwrap();
    let mut restored = session.restore_tabs(Some(&store));
    assert_eq!(restored.warnings.len(), 1);
    let tab = restored.tabs.pop().unwrap();
    assert!(tab.draft.is_none() && tab.grid.is_none());
    let WorkspaceFile::Excel(mut original) = tab.document else {
        panic!("expected original workbook")
    };
    formula(&mut original, 0, "D4", "SUM(D2:D3)", Some("341"));
    assert!(id.exists());
}

#[test]
fn csv_exports_clicked_revision_and_never_publishes_incomplete_output() {
    use titora_core::CsvDelimiter;
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    book.set_number(0, "B2", 4.).unwrap();
    book.set_number(0, "C2", 90.25).unwrap();
    let export = book.csv_export(0).unwrap();
    let summary = book.csv_export(1).unwrap();
    book.set_number(0, "B2", 7.).unwrap();
    drop(book);
    fs::remove_file(path).unwrap();
    let out = dir.path().join("报价.csv");
    export.write(&out, CsvDelimiter::Comma, true).unwrap();
    let expected =
        "\u{feff}项目,数量,单价,小计\r\n实施,4,90.25,361\r\n培训,3,60,180\r\n合计,,,541\r\n";
    assert_eq!(fs::read_to_string(&out).unwrap(), expected);
    let audit = dir.path().join("审核.csv");
    summary.write(&audit, CsvDelimiter::Comma, false).unwrap();
    assert!(fs::read_to_string(audit).unwrap().ends_with(",541\r\n"));
    fs::write(dir.path().join("源.xlsx"), QUOTE).unwrap();
    let book = Workbook::open(&dir.path().join("源.xlsx")).unwrap();
    assert!(
        book.csv_export(0)
            .unwrap()
            .write(&out, CsvDelimiter::Tab, false)
            .is_err()
    );
    assert_eq!(fs::read_to_string(out).unwrap(), expected);
}

#[test]
#[ignore = "independent Python csv reader verifies multiline fields and sparse rows"]
fn csv_dialects_roundtrip_quoted_unicode_and_empty_cells() {
    use titora_core::CsvDelimiter;
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut contents = parts(&path);
    let strings = contents.get_mut("xl/sharedStrings.xml").unwrap();
    *strings = String::from_utf8(strings.clone())
        .unwrap()
        .replace("实施", "咨询,\t&quot;甲&quot;;\n二期")
        .into_bytes();
    let xml = contents.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *xml = String::from_utf8(xml.clone())
        .unwrap()
        .replace(
            "</sheetData>",
            "<row r=\"6\"><c r=\"C6\" t=\"b\"><v>1</v></c></row></sheetData>",
        )
        .into_bytes();
    write_parts(&path, contents);
    let book = Workbook::open(&path).unwrap();
    for (i, (delimiter, sep)) in [
        (CsvDelimiter::Comma, ","),
        (CsvDelimiter::Tab, "\t"),
        (CsvDelimiter::Semicolon, ";"),
    ]
    .into_iter()
    .enumerate()
    {
        let out = dir.path().join(format!("{i}.csv"));
        book.csv_export(0)
            .unwrap()
            .write(&out, delimiter, false)
            .unwrap();
        let result = Command::new("python3")
            .args([
                "-c",
                r#"import csv,sys
with open(sys.argv[1],encoding="utf-8",newline="") as f:
    rows=list(csv.reader(f,delimiter=sys.argv[2],strict=True))
assert len(rows)==6 and all(len(row)==4 for row in rows)
assert rows[0][0]=='项目' and rows[1][0]=='咨询,\t"甲";\n二期'
assert rows[3]==['合计','','','341'] and rows[4]==['']*4
assert rows[5]==['','','TRUE','']"#,
            ])
            .arg(out)
            .arg(sep)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
fn cancelling_csv_while_writing_cleans_up_the_temporary_output() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("报价.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let target = tempdir().unwrap();
    let path = target.path().join("取消.csv");
    let export = Workbook::open(&src).unwrap().csv_export(0).unwrap();
    let err = export
        .write_cancellable(&path, titora_core::CsvDelimiter::Comma, true, || {
            fs::read_dir(target.path()).unwrap().next().is_some()
        })
        .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
}

#[test]
fn csv_preserves_cached_boolean_and_empty_string_formulas() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("类型.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut contents = parts(&src);
    let xml = contents.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *xml = String::from_utf8(xml.clone()).unwrap().replace("</sheetData>", r#"<row r="5"><c r="A5" t="b"><f>1=1</f><v>1</v></c><c r="B5" t="str"><f>""</f><v></v></c></row></sheetData>"#).into_bytes();
    write_parts(&src, contents);
    let out = dir.path().join("输出.csv");
    Workbook::open(&src)
        .unwrap()
        .csv_export(0)
        .unwrap()
        .write(&out, titora_core::CsvDelimiter::Comma, false)
        .unwrap();
    assert!(fs::read_to_string(out).unwrap().ends_with("TRUE,,,\r\n"));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "validates both landscape quote pages with independent Poppler readers"]
fn printable_quote_keeps_repeated_titles_amounts_and_last_column_inside_margins() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("客户报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/print-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&src).unwrap();
    book.set_number(0, "E4", 3.).unwrap();
    let pdf = dir.path().join("交付.pdf");
    let job = book.sheet_pdf_export(0);
    book.set_number(0, "E4", 7.).unwrap();
    let out = pdf.clone();
    assert_eq!(
        std::thread::spawn(move || job(&out))
            .join()
            .unwrap()
            .unwrap(),
        2
    );
    book.set_number(0, "E4", 3.).unwrap();
    let saved = dir.path().join("更新.xlsx");
    book.save_as(&saved).unwrap();
    let pdf2 = dir.path().join("重开.pdf");
    assert_eq!(
        Workbook::open(&saved)
            .unwrap()
            .export_sheet_pdf(0, &pdf2)
            .unwrap(),
        2
    );
    let extract = |p: &Path| {
        let cmd = Command::new("pdftotext")
            .arg("-bbox")
            .arg(p)
            .arg("-")
            .output()
            .unwrap();
        assert!(cmd.status.success());
        cmd.stdout
    };
    // Poppler includes the PDF creation time, so compare only the rendered pages.
    let bbox = |p: &Path| {
        String::from_utf8(extract(p))
            .unwrap()
            .split_once("<body>")
            .unwrap()
            .1
            .to_owned()
    };
    assert_eq!(bbox(&pdf), bbox(&pdf2));
    if let Some(dest) = std::env::var_os("DOCONE_QA_QUOTE_PDF") {
        fs::copy(&pdf, dest).unwrap();
    }
    let script = r#"import sys,subprocess,xml.etree.ElementTree as E
root=E.fromstring(subprocess.check_output(['pdftotext','-bbox',sys.argv[1],'-']))
pages=root.findall('.//{*}page')
assert len(pages)==2
all_words=[]
for p in pages:
    assert abs(float(p.get('width'))-841.89)<1 and abs(float(p.get('height'))-595.28)<1
    words=p.findall('.//{*}word')
    text=''.join(w.text or '' for w in words)
    assert '华东项目服务报价' in text and '报价金额' in text, text
    for w in words:
        assert float(w.get('xMin'))>=39.5 and float(w.get('xMax'))<=802.5, w.attrib
        assert float(w.get('yMin'))>=31 and float(w.get('yMax'))<=560, w.attrib
    all_words.append(words)
joined=''.join(w.text or '' for words in all_words for w in words)
assert not any(x in joined for x in ['HIDDEN','OUTSIDE','INTERNAL','NOT-FOR-CLIENT'])
first=next(w for w in all_words[0] if w.text=='4,050.75')
last=next(w for w in all_words[1] if w.text=='9,450.75')
assert '合计' in ''.join(w.text or '' for w in all_words[1])
assert 798<float(first.get('xMax'))<802.5 and abs(float(last.get('xMax'))-float(first.get('xMax')))<1
"#;
    let cmd = Command::new("python3")
        .args(["-c", script])
        .arg(&pdf)
        .output()
        .unwrap();
    assert!(
        cmd.status.success(),
        "{}",
        String::from_utf8_lossy(&cmd.stderr)
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn print_ranges_do_not_publish_partial_files_or_replace_existing_pdf() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("报价.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut source = parts(&src);
    let detail = source.get_mut("xl/worksheets/sheet2.xml").unwrap();
    *detail = String::from_utf8(detail.clone())
        .unwrap()
        .replace("'客户报价'!D4", "'缺表'!D4")
        .into_bytes();
    write_parts(&src, source);
    let mut doc = Workbook::open(&src).unwrap();
    doc.set_number(0, "B2", 4.).unwrap();
    let file = dir.path().join("客户.pdf");
    assert!(
        doc.export_sheet_pdf(1, &file)
            .unwrap_err()
            .to_string()
            .contains("B1")
    );
    assert!(!file.exists());
    assert_eq!(doc.export_sheet_pdf(0, &file).unwrap(), 1);
    let output = fs::read(&file).unwrap();
    assert!(doc.export_sheet_pdf(0, &file).is_err());
    assert_eq!(fs::read(&file).unwrap(), output);
    let mut contents = parts(&src);
    let book = contents.get_mut("xl/workbook.xml").unwrap();
    *book = String::from_utf8(book.clone())
        .unwrap()
        .replace(
            "客户报价!$A$1:$D$4",
            "客户报价!$A$1:$B$2,客户报价!$C$3:$D$4",
        )
        .into_bytes();
    let sheet = contents.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = String::from_utf8(sheet.clone())
        .unwrap()
        .replace(
            "</sheetData>",
            "</sheetData><mergeCells><mergeCell ref=\"C3:D4\"/></mergeCells>",
        )
        .into_bytes();
    write_parts(&src, contents);
    let target = dir.path().join("部分.pdf");
    let err = Workbook::open(&src)
        .unwrap()
        .export_sheet_pdf(0, &target)
        .unwrap_err();
    assert!(err.to_string().contains("合并"), "{err}");
    assert!(!target.exists());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads manual page breaks, page order and rounded currency values with Poppler"]
fn manual_quote_pages_follow_sheet_order_and_round_to_displayed_cents() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("分页.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut contents = parts(&src);
    let sheet = contents.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet=String::from_utf8(sheet.clone()).unwrap().replace("<sheetData>", r#"<cols><col min="3" max="4" width="19" customWidth="1"/></cols><sheetData>"#).replace("</worksheet>",r#"<pageSetup paperSize="1" scale="75" pageOrder="overThenDown"/><rowBreaks><brk id="2" man="1"/></rowBreaks><colBreaks><brk id="2" man="1"/></colBreaks></worksheet>"#).into_bytes();
    write_parts(&src, contents);
    let mut book = Workbook::open(&src).unwrap();
    book.set_number(0, "C2", 2.625).unwrap();
    book.set_number(0, "C3", -1000.005).unwrap();
    let out = dir.path().join("分页.pdf");
    assert_eq!(book.export_sheet_pdf(0, &out).unwrap(), 4);
    let output = Command::new("pdftotext")
        .arg("-layout")
        .arg(&out)
        .arg("-")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let pages: Vec<_> = text.split('\u{c}').collect();
    assert!(pages[0].contains("项目") && !pages[0].contains("小计"));
    assert!(pages[1].contains("2.63") && pages[1].contains("5.25"));
    assert!(pages[2].contains("合计") && !pages[2].contains("单价"));
    assert!(pages[3].contains("-1,000.01"), "{text}");
}

#[test]
fn new_workbook_sparse_input_survives_draft_restore_and_repeated_saves() {
    use titora_core::{DraftStore, SavedTab, Session, Tree, WorkspaceFile};
    let tmp = tempdir().unwrap();
    let tree = Tree::open(tmp.path()).unwrap();
    let menu = tree.target(&tree.root).unwrap();
    let path = menu.create_workbook("现场用量.xlsx").unwrap();
    let original = fs::read(&path).unwrap();
    assert!(menu.create_workbook("现场用量.xlsx").is_err());
    assert!(menu.create_workbook("无效表格.csv").is_err());
    let mut w = Workbook::open(&path).unwrap();
    assert_eq!(w.sheet_size(0).unwrap(), (0, 0));
    assert_eq!(w.cell(0, "B2").unwrap(), CellValue::Blank);
    w.set_number(0, "AA20", 0.).unwrap();
    w.set_number(0, "C2", 12.25).unwrap();
    w.set_number(0, "Z20", -7.).unwrap();
    w.set_number(0, "XFD1048576", 1.).unwrap();
    assert_eq!(
        w.sheet_size(0).unwrap(),
        (Workbook::MAX_ROWS, Workbook::MAX_COLUMNS)
    );
    w.restore_blank(0, "XFD1048576").unwrap();
    assert_eq!(w.sheet_size(0).unwrap(), (20, 27));
    assert_eq!(fs::read(&path).unwrap(), original);
    let store = DraftStore::new(tree.root.join("drafts")).unwrap();
    let draft = store.checkpoint_workbook(None, &w).unwrap();
    let session = Session {
        tabs: vec![SavedTab {
            path: path.clone(),
            draft: Some(draft),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut w) = restored.tabs[0].document else {
        panic!("expected workbook")
    };
    w.save().unwrap();
    w.set_number(0, "B3", 55.).unwrap();
    w.save().unwrap();
    let mut copy = Workbook::open(&path).unwrap();
    for (addr, n) in [("C2", 12.25), ("Z20", -7.), ("AA20", 0.), ("B3", 55.)] {
        assert_eq!(copy.cell(0, addr).unwrap(), CellValue::Number(n));
    }
    assert_eq!(copy.cell(0, "A1").unwrap(), CellValue::Blank);
    assert_eq!(copy.sheet_size(0).unwrap(), (20, 27));
}

#[test]
fn inserts_in_prefixed_sheet_and_preserves_row_styles_merges_and_formula_caches() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("模板.xlsx");
    Workbook::create(&path).unwrap();
    let mut content = parts(&path);
    let sheet = "xl/worksheets/sheet1.xml";
    let ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let xml = format!(
        r#"<x:worksheet xmlns:x="{ns}" xmlns:m="urn:docone:test"><x:dimension ref="B3:AB8"/><x:sheetData><x:row r="3" spans="2:28" ht="25" m:key='a"b&amp;c'><x:c r="B3" s="0"/><x:c r="Z3"><x:v/></x:c><x:c r="AB3"><x:f>SUM(A3:AA3)</x:f><x:v>0</x:v></x:c><x:extLst/></x:row><x:row r="5" ht="17"/><x:row r="8"><x:c r="B8"><x:v></x:v></x:c></x:row></x:sheetData><x:mergeCells count="1"><x:mergeCell ref="B6:D7"/></x:mergeCells></x:worksheet>"#
    );
    content.insert(sheet.into(), xml.into_bytes());
    write_parts(&path, content);
    let mut w = Workbook::open(&path).unwrap();
    for addr in ["C6", "D7"] {
        assert!(!w.number_editable(0, addr).unwrap());
        assert!(w.set_number(0, addr, 999.).is_err());
    }
    for (addr, v) in [
        ("AA3", 30.),
        ("Z3", 20.),
        ("B3", 10.),
        ("A3", 1.),
        ("AC3", 500.),
        ("A1", 4.),
        ("B5", 5.),
        ("B6", 6.),
        ("B8", 8.),
        ("B12", 12.),
    ] {
        w.set_number(0, addr, v).unwrap();
    }
    formula(&mut w, 0, "AB3", "SUM(A3:AA3)", Some("61"));
    w.save().unwrap();
    let checked = parts(&path);
    let updated = std::str::from_utf8(&checked[sheet]).unwrap();
    assert!(updated.contains(r#"<x:dimension ref="A1:AC12"/>"#));
    assert!(updated.contains("ht=\"25\"") && updated.contains("a&quot;b&amp;c"));
    assert!(updated.contains(r#"<x:c r="B3" s="0"><x:v>10</x:v></x:c>"#));
    assert!(updated.contains(r#"<x:row r="5" ht="17"><x:c r="B5">"#));
    assert!(updated.contains("</x:c><x:extLst/></x:row>"));
    assert!(!updated.contains("spans="));
    let mut saved = Workbook::open(&path).unwrap();
    formula(&mut saved, 0, "AB3", "SUM(A3:AA3)", Some("61"));
    assert_eq!(saved.cell(0, "B12").unwrap(), CellValue::Number(12.));
}

#[test]
#[ignore = "requires openpyxl, Python CSV, and Poppler on macOS"]
fn read_blank_book_and_verify_unsaved_sparse_csv_pdf_and_final_xlsx() {
    use titora_core::{CsvDelimiter, Tree};
    let dir = tempdir().unwrap();
    let tree = Tree::open(dir.path()).unwrap();
    let path = tree
        .target(&tree.root)
        .unwrap()
        .create_workbook("现场复核.xlsx")
        .unwrap();
    let mut w = Workbook::open(&path).unwrap();
    w.set_number(0, "B2", 42.).unwrap();
    w.set_number(0, "D4", 9450.75).unwrap();
    w.csv_export(0)
        .unwrap()
        .write(&path.with_extension("csv"), CsvDelimiter::Comma, true)
        .unwrap();
    #[cfg(target_os = "macos")]
    assert_eq!(
        w.sheet_pdf_export(0)(&path.with_extension("pdf")).unwrap(),
        1
    );
    let result = Command::new("python3")
        .args([
            "-c",
            r#"
import csv, openpyxl, sys, subprocess
from pathlib import Path
p = Path(sys.argv[1])
s = openpyxl.load_workbook(p).active
assert s.title == '工作表1' and s['B2'].value is None
with p.with_suffix('.csv').open(encoding='utf-8-sig',newline='') as f:
    rows = list(csv.reader(f))
assert rows == [['','','',''],['','42','',''],['','','',''],['','','','9450.75']],rows
if sys.platform == 'darwin':
    pdf = subprocess.check_output(['pdftotext','-layout',str(p.with_suffix('.pdf')),'-']).decode()
    assert '9450.75' in pdf and '42' in pdf,pdf
"#,
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    w.set_number(0, "B2", 43.).unwrap();
    w.save().unwrap();
    let result = Command::new("python3")
        .args([
            "-c",
            r#"
import openpyxl,sys
for read_only in (False,True):
    b = openpyxl.load_workbook(sys.argv[1],read_only=read_only)
    s = b.active
    assert s.calculate_dimension() == 'B2:D4'
    assert s['B2'].value == 43 and s['D4'].value == 9450.75
    assert s['B2'].data_type == s['D4'].data_type == 'n'
    assert s['A1'].value is None
    b.close()
"#,
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
#[ignore = "checks preserved Excel styles, merges, sparse coordinates and cached totals with openpyxl"]
fn fills_blanks_in_a_customer_template_and_reopens_its_totals() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("到货清单.xlsx");
    let run = |script: &str, path: &Path| {
        let result = Command::new("python3")
            .args(["-c", script])
            .arg(path)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    run(
        r#"
import openpyxl,sys
from openpyxl.styles import PatternFill
b = openpyxl.Workbook()
s = b.active
s.title = '到货'
s.merge_cells('A1:C1')
s['A1'] = '项目到货清单'
s['B3'].number_format = '#,##0.00'
s['B3'].fill = PatternFill('solid',fgColor='FFB7CAE2')
s['D7'] = '=SUM(B3:B6)'
s.row_dimensions[4].height = 26
b.create_sheet('封存').sheet_state = 'hidden'
b.save(sys.argv[1])
"#,
        &src,
    );
    let mut w = Workbook::open(&src).unwrap();
    assert!(w.set_number(0, "B1", 45.).is_err());
    for (addr, value) in [("B3", 853.25), ("B4", 200.), ("B6", -30.)] {
        w.set_number(0, addr, value).unwrap();
    }
    formula(&mut w, 0, "D7", "SUM(B3:B6)", Some("1023.25"));
    let csv = src.with_extension("csv");
    w.csv_export(0)
        .unwrap()
        .write(&csv, titora_core::CsvDelimiter::Comma, true)
        .unwrap();
    let copy = tmp.path().join("到货复核.xlsx");
    w.save_as(&copy).unwrap();
    run(
        r#"
import openpyxl,sys
b = openpyxl.load_workbook(sys.argv[1])
s = b.active
assert s['A1'].value=='项目到货清单' and str(s.merged_cells)=='A1:C1'
assert s['B3'].number_format == '#,##0.00' and s['B3'].fill.fgColor.rgb=='FFB7CAE2'
assert s.row_dimensions[4].height==26 and b['封存'].sheet_state=='hidden'
assert s['B3'].data_type=='n' and s['B3'].value==853.25 and s['B4'].value==200 and s['B6'].value==-30
assert s['D7'].value=='=SUM(B3:B6)'
assert openpyxl.load_workbook(sys.argv[1],data_only=True).active['D7'].value==1023.25
"#,
        &copy,
    );
    run(
        r#"
import csv,openpyxl,sys
from pathlib import Path
p = Path(sys.argv[1])
s=openpyxl.load_workbook(p).active
assert s['B3'].value is None and s['B4'].value is None
with p.with_suffix('.csv').open(encoding='utf-8-sig',newline='') as f:
    rows=list(csv.reader(f))
assert rows[6][3]=='1023.25' and rows[3][1]=='200'
"#,
        &src,
    );
}

#[test]
fn global_new_creates_each_format_and_preserves_existing_documents() {
    use titora_core::WorkspaceFile;
    let tmp = tempdir().unwrap();
    for suffix in ["md", "markdown", "DOCX", "XLSX"] {
        let path = tmp.path().join(format!("新建文档.{suffix}"));
        WorkspaceFile::create(&path).unwrap();
        let original = fs::read(&path).unwrap();
        let _ = WorkspaceFile::open(&path).unwrap();
        assert!(WorkspaceFile::create(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    let pdf = tmp.path().join("新文档.pdf");
    assert!(WorkspaceFile::create(&pdf).is_err());
    assert!(!pdf.exists());
}

#[test]
fn sparse_entry_honors_enabled_protection_flags() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("保护.xlsx");
    Workbook::create(&path).unwrap();
    let template = parts(&path);
    for (book, sheet, editable) in [
        ("<workbookProtection/>", "", true),
        (
            "<workbookProtection lockStructure=\"0\"/>",
            "<sheetProtection sheet=\"false\"/>",
            true,
        ),
        ("<workbookProtection lockStructure=\"1\"/>", "", false),
        ("", "<sheetProtection sheet=\"true\"/>", false),
    ] {
        let mut entries = template.clone();
        for (part, marker, insert, before) in [
            ("xl/workbook.xml", "<sheets>", book, true),
            ("xl/worksheets/sheet1.xml", "<sheetData/>", sheet, false),
        ] {
            let xml = std::str::from_utf8(&entries[part]).unwrap();
            let replacement = if before {
                format!("{insert}{marker}")
            } else {
                format!("{marker}{insert}")
            };
            entries.insert(part.into(), xml.replace(marker, &replacement).into_bytes());
        }
        write_parts(&path, entries);
        let mut w = Workbook::open(&path).unwrap();
        assert_eq!(w.number_editable(0, "B2").unwrap(), editable);
        assert_eq!(w.set_number(0, "B2", 44.).is_ok(), editable);
    }
}

#[test]
fn new_quote_retains_identifier_types_xml_whitespace_and_mixed_drafts() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("新报价.xlsx");
    Workbook::create(&path).unwrap();
    let mut w = Workbook::open(&path).unwrap();
    for (addr, raw) in [
        ("A1", "品名"),
        ("B1", "00123"),
        ("C1", "'42"),
        ("D1", "123456789012345678"),
        ("B3", "42"),
        ("C3", "-65.25"),
        ("AA4", "=这是备注"),
        ("A5", " <耐磨&型>\n分批交付\t🚚 "),
        ("B5", "字面 _x000A_/_x005F_ 与\r回车"),
        ("D10", "暂存"),
    ] {
        w.set_input(0, addr, raw).unwrap();
    }
    w.set_input(0, "D10", "").unwrap();
    assert_eq!(w.sheet_size(0).unwrap(), (5, 27));
    assert!(w.set_text(0, "E10", "无效\0内容").is_err());
    assert!(w.set_text(0, "E10", &"🚚".repeat(16384)).is_err());
    let store = DraftStore::new(tmp.path().join("drafts")).unwrap();
    let slot = store.checkpoint_workbook(None, &w).unwrap();
    let session = Session {
        tabs: vec![SavedTab {
            path: w.path().to_owned(),
            draft: Some(slot),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    assert_eq!(restored.tabs.len(), 1);
    assert!(restored.tabs[0].draft.is_some());
    let WorkspaceFile::Excel(ref mut w) = restored.tabs[0].document else {
        panic!("workbook expected")
    };
    w.save().unwrap();
    let mut saved = Workbook::open(&path).unwrap();
    for (addr, text) in [
        ("A1", "品名"),
        ("B1", "00123"),
        ("C1", "42"),
        ("D1", "123456789012345678"),
        ("AA4", "=这是备注"),
        ("A5", " <耐磨&型>\n分批交付\t🚚 "),
        ("B5", "字面 _x000A_/_x005F_ 与\r回车"),
    ] {
        assert_eq!(saved.cell(0, addr).unwrap(), CellValue::Text(text.into()));
    }
    assert_eq!(saved.cell(0, "B3").unwrap(), CellValue::Number(42.));
    assert_eq!(saved.cell(0, "C3").unwrap(), CellValue::Number(-65.25));
    assert_eq!(saved.cell(0, "D10").unwrap(), CellValue::Blank);
    saved.set_input(0, "C1", "17").unwrap();
    assert_eq!(saved.cell(0, "C1").unwrap(), CellValue::Text("17".into()));
}

#[test]
fn shared_text_is_copied_once_and_protected_phonetics_remain_intact() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("项目.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut original = parts(&path);
    let table = "xl/sharedStrings.xml";
    let xml = String::from_utf8(original[table].clone()).unwrap().replace(
        "<si><t>实施</t></si>",
        "<si><t>实施</t><rPh sb=\"0\" eb=\"2\"><t>shi shi</t></rPh></si>",
    );
    original.insert(table.into(), xml.into_bytes());
    let sheet = "xl/worksheets/sheet1.xml";
    let xml = String::from_utf8(original[sheet].clone())
        .unwrap()
        .replace("<c r=\"B1\" t=\"s\"><v>1", "<c r=\"B1\" t=\"s\"><v>0");
    original.insert(sheet.into(), xml.into_bytes());
    write_parts(&path, original.clone());
    let mut w = Workbook::open(&path).unwrap();
    assert_eq!(w.cell(0, "A2").unwrap(), CellValue::Text("实施".into()));
    assert!(!w.input_editable(0, "A2").unwrap());
    assert!(w.set_text(0, "A2", "新").is_err());
    assert!(!w.input_editable(0, "D4").unwrap());
    assert!(w.set_text(0, "D4", "新").is_err());
    w.set_input(0, "A1", "采购项").unwrap();
    w.set_input(0, "B1", "采购项").unwrap();
    w.set_input(0, "B4", "说明").unwrap();
    let out = tmp.path().join("新表.xlsx");
    w.save_as(&out).unwrap();
    let updated = parts(&out);
    let table = std::str::from_utf8(&updated[table]).unwrap();
    assert_eq!(table.matches("采购项").count(), 1);
    assert!(table.contains("<rPh sb=\"0\" eb=\"2\"><t>shi shi</t></rPh>"));
    let mut reopened = Workbook::open(&out).unwrap();
    assert_eq!(
        reopened.cell(0, "A1").unwrap(),
        CellValue::Text("采购项".into())
    );
    assert_eq!(
        reopened.cell(0, "B1").unwrap(),
        CellValue::Text("采购项".into())
    );
    // Restore the initial label, and save the same snapshot again.
    let mut first = Workbook::open(&path).unwrap();
    let CellValue::Text(label) = first.cell(0, "A1").unwrap() else {
        panic!()
    };
    w.set_input(0, "A1", &label).unwrap();
    w.save().unwrap();
    assert_eq!(
        Workbook::open(&out).unwrap().cell(0, "A1").unwrap(),
        CellValue::Text(label)
    );
}

#[test]
#[ignore = "XlsxWriter, openpyxl, Python CSV and Poppler on macOS"]
fn independently_reads_shared_and_inline_rich_item_edits_in_contract_quote() {
    use titora_core::{CsvDelimiter, DraftStore, SavedTab, Session, WorkspaceFile};
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let run = |script: &str, path: &Path| {
        let r = Command::new("python3")
            .args(["-c", script])
            .arg(path)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    };
    run(
        r#"
import sys,xlsxwriter,openpyxl
from pathlib import Path
d=Path(sys.argv[1])
b=xlsxwriter.Workbook(d/'shared.xlsx')
s=b.add_worksheet('项目报价')
s.set_column('A:A',27); s.set_column('B:B',14); s.set_column('C:C',30)
s.set_row(1,35)
bold=b.add_format({'bold':True,'font_color':'#9A2400'})
cell=b.add_format({'bg_color':'#CCE8D2','text_wrap':True})
s.write_row(0,0,['品名','数量','备注'])
for row in (1,2):
    s.write_rich_string(row,0,bold,'阀门',' 配套件',cell)
    s.write(row,1,5)
s.write_formula('B4','=SUM(B2:B3)',None,10)
b.close()
w=openpyxl.load_workbook(d/'shared.xlsx',rich_text=True)
w.save(d/'inline.xlsx')
"#,
        &root,
    );
    for kind in ["shared", "inline"] {
        let path = root.join(format!("{kind}.xlsx"));
        let source = fs::read(&path).unwrap();
        let mut w = Workbook::open(&path).unwrap();
        assert_eq!(
            w.cell(0, "A2").unwrap(),
            CellValue::Text("阀门 配套件".into())
        );
        w.set_input(0, "A2", "阀体 配套件").unwrap();
        w.set_input(0, "B2", "12").unwrap();
        w.set_input(0, "C2", "首批交付\n余量次日发货").unwrap();
        let store = DraftStore::new(root.join(format!("{kind}-drafts"))).unwrap();
        let slot = store.checkpoint_workbook(None, &w).unwrap();
        let mut recovered = Session {
            tabs: vec![SavedTab {
                path: path.clone(),
                draft: Some(slot),
                text_position: None,
                grid: None,
            }],
            ..Default::default()
        }
        .restore_tabs(Some(&store));
        assert!(recovered.warnings.is_empty());
        assert_eq!(recovered.tabs.len(), 1);
        let WorkspaceFile::Excel(ref mut w) = recovered.tabs[0].document else {
            panic!()
        };
        let dest = root.join(format!("{kind}-交付.xlsx"));
        let csv = w.csv_export(0).unwrap();
        #[cfg(target_os = "macos")]
        let pdf = w.sheet_pdf_export(0);
        w.set_input(0, "C2", "已收货").unwrap();
        w.save_as(&dest).unwrap();
        csv.write(&dest.with_extension("csv"), CsvDelimiter::Comma, true)
            .unwrap();
        #[cfg(target_os = "macos")]
        assert_eq!(pdf(&dest.with_extension("pdf")).unwrap(), 1);
        run(
            r#"
import sys,csv,openpyxl,subprocess
from pathlib import Path
from openpyxl.cell.rich_text import CellRichText,TextBlock
p=Path(sys.argv[1]); b=openpyxl.load_workbook(p,rich_text=True); s=b.active
for addr,expected in [('A2','阀体'),('A3','阀门')]:
    c=s[addr]
    assert isinstance(c.value,CellRichText) and str(c.value)==expected+' 配套件',c.value
    run=c.value[0]
    assert isinstance(run,TextBlock) and run.text==expected and run.font.b and run.font.color.rgb.endswith('9A2400')
    assert c.fill.fgColor.rgb.endswith('CCE8D2') and c.alignment.wrap_text
assert s['C2'].value=='已收货' and s['B4'].value=='=SUM(B2:B3)'
assert openpyxl.load_workbook(p,data_only=True).active['B4'].value==17
with p.with_suffix('.csv').open(encoding='utf-8-sig',newline='') as f: rows=list(csv.reader(f))
assert rows[1]==['阀体 配套件','12','首批交付\n余量次日发货'] and rows[2][0]=='阀门 配套件' and rows[3][1]=='17',rows
if sys.platform=='darwin':
    text=subprocess.check_output(['pdftotext','-layout',str(p.with_suffix('.pdf')),'-']).decode()
    for v in ['阀体','阀门','首批交付','余量次日发货','17']: assert v in text,text
    assert '已收货' not in text
    import xml.etree.ElementTree as ET
    pdf=ET.fromstring(subprocess.check_output(['pdftohtml','-xml','-i','-stdout',str(p.with_suffix('.pdf'))]))
    colors={n.get('id'):n.get('color','').lower() for n in pdf.iter('fontspec')}
    styled=[''.join(n.itertext()) for n in pdf.iter('text') if colors[n.get('font')]=='#9a2400']
    assert any('阀体' in line for line in styled) and any('阀门' in line for line in styled),styled
"#,
            &dest,
        );
        assert_eq!(fs::read(&path).unwrap(), source);
    }
}

#[test]
fn existing_plain_shared_variants_reuse_indices_and_local_run_namespaces_survive() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("原表.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut source = parts(&path);
    let sst = "xl/sharedStrings.xml";
    let sheet = "xl/worksheets/sheet1.xml";
    let xml=String::from_utf8(source[sst].clone()).unwrap().replace("<si><t>实施</t></si>",r#"<si><r><rPr><b/></rPr><k:t xmlns:k="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><![CDATA[实施]]></k:t></r></si>"#);
    source.insert(sst.into(), xml.into_bytes());
    write_parts(&path, source.clone());
    let mut w = Workbook::open(&path).unwrap();
    let CellValue::Text(other) = w.cell(0, "B1").unwrap() else {
        panic!()
    };
    w.set_input(0, "A1", &other).unwrap();
    let out = tmp.path().join("副本.xlsx");
    w.save_as(&out).unwrap();
    let saved = parts(&out);
    assert_eq!(saved[sst], source[sst]);
    assert_ne!(saved[sheet], source[sheet]);
    assert_eq!(
        Workbook::open(&out).unwrap().cell(0, "A1").unwrap(),
        CellValue::Text(other)
    );
    w.set_text(0, "A2", " 实施完成 ").unwrap();
    w.save().unwrap();
    let saved = parts(&out);
    let table = std::str::from_utf8(&saved[sst]).unwrap();
    assert_eq!(table.matches("xmlns:k=").count(), 2);
    assert!(!table.contains("uniqueCount="));
    assert_eq!(
        Workbook::open(&out).unwrap().cell(0, "A2").unwrap(),
        CellValue::Text(" 实施完成 ".into())
    );
}

#[test]
#[ignore = "openpyxl independently verifies inherited number formats"]
fn blank_identifier_fields_honor_cell_row_and_column_text_formats() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("物料编号.xlsx");
    let run = |script: &str, path: &Path| {
        let r = Command::new("python3")
            .args(["-c", script])
            .arg(path)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    };
    run(
        r#"
import sys,openpyxl
b=openpyxl.Workbook(); s=b.active
s.column_dimensions['B'].number_format='@'
s.row_dimensions[5].number_format='@'
s['C9'].number_format='@'
s['B5'].number_format='0.00'
s.row_dimensions[8].number_format='0.00'
b.save(sys.argv[1])
"#,
        &path,
    );
    let mut w = Workbook::open(&path).unwrap();
    for addr in ["B3", "D5", "C9", "B5", "B8", "A10"] {
        w.set_input(0, addr, "42").unwrap();
    }
    let output = dir.path().join("交付.xlsx");
    w.save_as(&output).unwrap();
    run(
        r#"
import sys,openpyxl
s=openpyxl.load_workbook(sys.argv[1]).active
for a in ('B3','D5','C9'): assert (s[a].value,s[a].data_type,s[a].number_format)==('42','s','@'),a
for a in ('B5','B8'): assert (s[a].value,s[a].data_type,s[a].number_format)==(42,'n','0.00'),a
assert s['A10'].value==42 and s['A10'].data_type=='n'
"#,
        &output,
    );
}

#[test]
fn rectangular_paste_is_atomic_and_clipboard_values_round_trip() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("报价.xlsx");
    fs::write(&source, QUOTE).unwrap();
    let mut book = Workbook::open(&source).unwrap();
    let target = "b2".parse().unwrap();
    let paste =
        |book: &mut Workbook, at: &str, tsv: &str| book.paste_values(0, at.parse().unwrap(), tsv);
    let (selected, changes) = book
        .paste_values(0, target, "4\t90.25\r\n3\t60\r\n")
        .unwrap();
    assert_eq!(selected.to_string(), "B2:C3");
    assert!(changes > 0);
    assert_eq!(book.copy_values(0, selected).unwrap(), "4\t90.25\r\n3\t60");
    formula(&mut book, 0, "D4", "SUM(D2:D3)", Some("541"));
    for (at, tsv) in [
        ("B2", "8\t75\t覆写公式"),
        ("B2", "9\t72\n2\t单价有误"),
        ("B2:C3", "6\t50"),
        ("B2", "8\t75\n2"),
        ("B2", "8\t\"引号未闭合"),
        ("XFD1048576", "1\t2"),
        ("B2", "8\t\"75\"末尾多字"),
    ] {
        assert!(paste(&mut book, at, tsv).is_err(), "{at}: {tsv:?}");
        assert_eq!(book.copy_values(0, selected).unwrap(), "4\t90.25\r\n3\t60");
        formula(&mut book, 0, "D4", "SUM(D2:D3)", Some("541"));
    }
    let tsv = "\"首批\t收货\"\t00123\r\n\"说明\n第二行\"\t\"他说\"\"已收\"\"\"\r\n";
    let (notes, _) = paste(&mut book, "AA8", tsv).unwrap();
    assert_eq!(
        book.copy_values(0, notes).unwrap(),
        tsv.trim_end_matches("\r\n")
    );
    let copy = book.copy_values(0, notes).unwrap();
    let (target, _) = paste(&mut book, "AC8:AD9", &copy).unwrap();
    assert_eq!(book.copy_values(0, target).unwrap(), copy);
    paste(&mut book, "B2", "\t90.25").unwrap();
    formula(&mut book, 0, "D2", "B2*$C$2", Some("0"));
    assert_eq!(book.cell(0, "B2").unwrap(), CellValue::Blank);
    let store = titora_core::DraftStore::new(tmp.path().join("drafts")).unwrap();
    let draft = store.checkpoint_workbook(None, &book).unwrap();
    let session = titora_core::Session {
        tabs: vec![titora_core::SavedTab {
            path: book.path().into(),
            draft: Some(draft),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let titora_core::WorkspaceFile::Excel(ref mut recovered) = restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(recovered.cell(0, "B2").unwrap(), CellValue::Blank);
    assert_eq!(recovered.copy_values(0, target).unwrap(), copy);
    let output = tmp.path().join("确认.xlsx");
    recovered.save_as(&output).unwrap();
    let mut saved = Workbook::open(&output).unwrap();
    assert_eq!(saved.cell(0, "B2").unwrap(), CellValue::Blank);
    formula(&mut saved, 0, "D4", "SUM(D2:D3)", Some("180"));
    assert_eq!(saved.copy_values(0, target).unwrap(), copy);
    assert_eq!(fs::read(source).unwrap(), QUOTE);
}

#[test]
fn quote_formulas_handle_precedence_ranges_rounding_and_pending_results() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("复核.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut entries = parts(&path);
    let key = "xl/worksheets/sheet1.xml";
    let original = String::from_utf8(entries[key].clone()).unwrap();
    let cases = [
        ("ROUND((B2+3)*-2/4+1.005e1,2)", Some("6.55")),
        ("ROUND(-1.005,2)", Some("-1.01")),
        ("ROUND(125,-1)", Some("130")),
        ("ROUND(-1.25,1)", Some("-1.3")),
        ("ROUNDUP(-3.14159,1)", Some("-3.2")),
        ("ROUNDDOWN(-3.14159,1)", Some("-3.1")),
        ("ROUNDUP(31415.92654,-2)", Some("31500")),
        ("ROUNDDOWN(31415.92654,-2)", Some("31400")),
        ("ROUNDUP(-0.00001,-2)", Some("-100")),
        ("ROUNDDOWN(-0.00001,-2)", Some("0")),
        ("ROUNDUP(1.1*100,0)", Some("110")),
        ("ROUNDDOWN(1.15*100,0)", Some("115")),
        ("ROUNDUP(0,-400)", Some("0")),
        ("ROUNDUP(0.57,2)", Some("0.57")),
        ("ROUNDDOWN(0.57,2)", Some("0.57")),
        ("ROUNDUP(B2/0,0)", Some("#DIV/0!")),
        ("COUNT(1/0+Unrecognized(2),7)", None),
        ("COUNTA(1/0+Unrecognized(2),7)", None),
        ("ROUNDDOWN(1)", None),
        ("SUM(B2:$B$3,1,B2*2,20%,A2)", Some("15.2")),
        ("Min(B2:B80,A2)", Some("2")),
        ("MAX(-5,-3,A2,Z98:Z99)", Some("-3")),
        ("AVERAGE(A2:B3,0,MIN(B2:B3))", Some("2")),
        ("AVERAGE(Z98:Z99)", Some("#DIV/0!")),
        ("MAX(Z98:Z99)", Some("0")),
        ("MIN(B2:Z2)", None),
        ("SUM(B2:Z2)", None),
        ("B2/(1-1)", Some("#DIV/0!")),
        ("1/0+Unrecognized(2)", None),
        ("1+SUM(D2,3)", None),
        ("SUM(B2,Unrecognized(2))", None),
        ("1+2 trailing", None),
    ];
    for (expr, expected) in cases {
        let xml = original.replace("<f>B2*$C$2</f>", &format!("<f>{expr}</f>"));
        assert_ne!(xml, original);
        entries.insert(key.into(), xml.into_bytes());
        write_parts(&path, entries.clone());
        let mut book = Workbook::open(&path).unwrap();
        book.paste_values(0, "B2:B3".parse().unwrap(), "4\n2")
            .unwrap();
        formula(&mut book, 0, "D2", expr, expected);
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independently reads rounded purchase and credit amounts with openpyxl and Poppler"]
fn directed_quote_rounding_survives_repricing_undo_and_delivery() -> std::io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("原报价.xlsx");
    fs::write(&source, QUOTE)?;
    let mut package = parts(&source);
    let detail = package.get_mut("xl/worksheets/sheet1.xml").unwrap();
    let expr = "ROUNDUP(B2/12,0)*$C$2";
    let xml = String::from_utf8(detail.clone())
        .unwrap()
        .replace("<f>B2*$C$2</f><v>161.0</v>", &format!("<f>{expr}</f>"));
    assert!(xml.contains(expr));
    *detail = xml.into_bytes();
    write_parts(&source, package);
    let original = fs::read(&source)?;
    let mut book = Workbook::open(&source)?;
    formula(&mut book, 0, "D2", expr, Some("80.5"));
    book.set_formula(0, "E2", "ROUNDDOWN(-D2*1.239%,2)")?;
    book.set_number(0, "B2", 25.)?;
    let range = "D2:E2".parse()?;
    assert_eq!(book.copy_values(0, range)?, "241.5\t-2.99");
    book.undo()?;
    assert_eq!(book.copy_values(0, range)?, "80.5\t-0.99");
    book.redo()?;
    book.csv_export(0)?.write(
        &dir.path().join("报价.csv"),
        titora_core::CsvDelimiter::Comma,
        false,
    )?;
    book.sheet_print_revision(0)
        .job(titora_core::SheetPrintOptions {
            area: titora_core::SheetPrintArea::UsedCells,
            scaling: titora_core::SheetScaling::FitWidth,
            ..Default::default()
        })(&dir.path().join("报价.pdf"), None, &|| false)?;
    let delivery = dir.path().join("交付.xlsx");
    book.save_as(&delivery)?;
    assert_eq!(
        Workbook::open(&delivery)?.copy_values(0, range)?,
        "241.5\t-2.99"
    );
    assert_eq!(fs::read(source)?, original);
    let check = Command::new("python3").current_dir(dir.path()).args(["-c", r#"
import csv
from decimal import Decimal as D, ROUND_UP, ROUND_DOWN
from openpyxl import load_workbook
from subprocess import check_output
source = load_workbook('交付.xlsx', data_only=True)
sheet = source.worksheets[0]
boxes = (D(str(sheet['B2'].value)) / 12).to_integral_value(rounding=ROUND_UP)
price = boxes * D(str(sheet['C2'].value))
credit = (-price * D('0.01239')).quantize(D('.01'), rounding=ROUND_DOWN)
assert [D(str(sheet[k].value)) for k in ('D2','E2')] == [price,credit]
assert source.worksheets[1]['B1'].value == float(price + 180)
formulas = load_workbook('交付.xlsx').worksheets[0]
assert [formulas[k].value for k in ('D2','E2')] == ['=ROUNDUP(B2/12,0)*$C$2','=ROUNDDOWN(-D2*1.239%,2)']
with open('报价.csv',newline='',encoding='utf-8') as f:
    assert list(map(D,list(csv.reader(f))[1][3:5])) == [price,credit]
pdf = check_output(['pdftotext','-layout','报价.pdf','-']).decode()
assert all(str(n) in pdf for n in (price,credit)),pdf
"#]).output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "checks saved XLSX, CSV and a two-page PDF with openpyxl and Poppler"]
fn independent_readers_agree_after_pasting_quote_lines() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let path = dir.join("原报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/print-quote.xlsx")).unwrap();
    let mut entries = parts(&path);
    let key = "xl/worksheets/sheet1.xml";
    let xml = String::from_utf8(entries[key].clone())
        .unwrap()
        .replace("<f>E4*F4</f>", "<f>ROUND(E4*F4*(1-10%),2)</f>");
    entries.insert(key.into(), xml.into_bytes());
    write_parts(&path, entries);
    let mut book = Workbook::open(&path).unwrap();
    book.paste_values(0, "E4".parse().unwrap(), "3\t1350.25\n4\t101.5")
        .unwrap();
    assert_eq!(
        book.copy_values(0, "G4:G5".parse().unwrap()).unwrap(),
        "3645.68\r\n406"
    );
    let csv = dir.join("交付.csv");
    book.csv_export(0)
        .unwrap()
        .write(&csv, titora_core::CsvDelimiter::Comma, true)
        .unwrap();
    assert_eq!(book.export_sheet_pdf(0, &dir.join("交付.pdf")).unwrap(), 2);
    book.save_as(&dir.join("交付.xlsx")).unwrap();
    let result = Command::new("python3")
        .current_dir(dir)
        .args([
            "-c",
            r#"
from openpyxl import load_workbook
from subprocess import check_output
import csv
book = load_workbook('交付.xlsx',data_only=True)
sheet = book.worksheets[0]
assert [sheet[k].value for k in ('E4','F4','E5','F5','G4','G5')] == [3,1350.25,4,101.5,3645.68,406]
assert abs(sheet['G29'].value-9249.68)<1e-8, sheet['G29'].value
assert book['报价汇总'].sheet_state=='visible' and book['报价汇总']['B1'].value==sheet['G29'].value
assert load_workbook('交付.xlsx').worksheets[0]['G4'].value == '=ROUND(E4*F4*(1-10%),2)'
with open('交付.csv',encoding='utf-8-sig',newline='') as f: rows=list(csv.reader(f))
for row,amount in [(4,3645.68),(5,406),(29,9249.68)]: assert abs(float(rows[row-1][6])-amount)<1e-8
pages=check_output(['pdftotext','-layout','交付.pdf','-']).decode().split('\f')
assert '3,645.68' in pages[0] and '406.00' in pages[0] and '9,249.68' in pages[1],pages
"#,
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn moving_through_history_restores_whole_ranges_and_prior_sparse_edits() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("报价.xlsx");
    fs::write(&source, QUOTE).unwrap();
    let mut book = Workbook::open(&source).unwrap();
    book.set_number(0, "B2", 7.).unwrap();
    let values = "B2:C3".parse().unwrap();
    let before = book.copy_values(0, values).unwrap();
    book.paste_values(0, values, "6\t30\r\n2\t11").unwrap();
    let notes = "AZ90:BA90".parse().unwrap();
    book.paste_values(0, notes, "零件\t00127").unwrap();
    let saved = tmp.path().join("已保存.xlsx");
    book.save_as(&saved).unwrap();
    assert_eq!(book.undo().unwrap(), Some((0, notes)));
    assert!(book.sheet_size(0).unwrap().0 < 90);
    assert_eq!(book.undo().unwrap(), Some((0, values)));
    assert_eq!(book.copy_values(0, values).unwrap(), before);
    assert_eq!(book.cell(0, "B2").unwrap(), CellValue::Number(7.));
    assert_eq!(book.redo().unwrap(), Some((0, values)));
    formula(&mut book, 0, "D4", "SUM(D2:D3)", Some("202"));
    assert!(book.paste_values(0, values, "2\tbad\r\n1\t2").is_err());
    assert_eq!(book.redo().unwrap(), Some((0, notes)));
    assert_eq!(book.copy_values(0, notes).unwrap(), "零件\t00127");
    book.undo().unwrap();
    book.set_number(0, "B2", 6.).unwrap(); // no change, keep the redo branch
    assert!(book.can_redo());
    book.set_number(0, "C2", 5.).unwrap();
    assert!(!book.can_redo());
    book.save().unwrap();
    formula(
        &mut Workbook::open(&saved).unwrap(),
        0,
        "D4",
        "SUM(D2:D3)",
        Some("52"),
    );
}

#[test]
fn clearing_shared_and_styled_cells_preserves_unselected_text_styles_and_totals() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("模板.xlsx");
    fs::write(&path, include_bytes!("fixtures/print-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    let range = "B4:F4".parse().unwrap();
    let before = book.copy_values(0, range).unwrap();
    book.paste_values(0, range, "\t\t\t\t").unwrap();
    for addr in ["B4", "C4", "D4", "E4", "F4"] {
        assert_eq!(book.cell(0, addr).unwrap(), CellValue::Blank);
    }
    book.undo().unwrap();
    assert_eq!(book.copy_values(0, range).unwrap(), before);
    book.redo().unwrap();
    let output = tmp.path().join("调整.xlsx");
    book.save_as(&output).unwrap();
    let mut copy = Workbook::open(&output).unwrap();
    assert_eq!(copy.cell(0, "B4").unwrap(), CellValue::Blank);
    assert_eq!(copy.cell(0, "F4").unwrap(), CellValue::Blank);
    assert_eq!(
        copy.cell(0, "D5").unwrap(),
        Workbook::open(&path).unwrap().cell(0, "D5").unwrap()
    );
    formula(&mut copy, 0, "G4", "E4*F4", Some("0"));
    let files = parts(&output);
    let sheet = String::from_utf8_lossy(&files["xl/worksheets/sheet1.xml"]);
    assert!(sheet.contains(r#"<c r="F4" s="3"></c>"#), "{sheet}");
    let strings = String::from_utf8_lossy(&files["xl/sharedStrings.xml"]);
    assert!(!strings.split("<si>").next().unwrap().contains("count="));
    assert!(
        book.paste_values(0, "B2:C2".parse().unwrap(), "意外\t覆盖合并格")
            .is_err()
    );
}

#[test]
fn local_sheet_names_ranges_and_cycles_use_the_current_revision() {
    use titora_core::CsvDelimiter;
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("报价.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut source = parts(&path);
    let book = source.get_mut("xl/workbook.xml").unwrap();
    *book = String::from_utf8(book.clone())
        .unwrap()
        .replace("客户报价", "O'Brien 明细")
        .into_bytes();
    let key = "xl/worksheets/sheet2.xml";
    let initial = String::from_utf8(source[key].clone()).unwrap();
    for (i, (expr, expected)) in [
        ("SUM('o''BRIEN 明细'!$B$2:B20)", Some("14")),
        ("AVERAGE('O''Brien 明细'!B2:B1048576,2)", Some("4")),
        ("MAX('O''Brien 明细'!B2:B1048576)", Some("7")),
        (
            "SUM('O''Brien 明细'!B2:'O''Brien 明细'!B3)+交付说明!C1",
            Some("12"),
        ),
        ("'O''Brien 明细'!D4+交付说明!C1", Some("546")),
        ("SUM('O''Brien 明细'!B2:交付说明!C1)", None),
        ("SUM(交付说明!B1:B2)", None),
        ("'缺少明细'!C1", None),
        ("'[外部.xlsx]O''Brien 明细'!A1", None),
        ("[Other.xlsx]Sheet1!A1", None),
        ("SUM(万一:交付说明!A1)", None),
    ]
    .into_iter()
    .enumerate()
    {
        source.insert(
            key.into(),
            initial.replace("'客户报价'!D4", expr).into_bytes(),
        );
        write_parts(&path, source.clone());
        let mut w = Workbook::open(&path).unwrap();
        w.set_number(0, "B2", 4.).unwrap();
        w.set_number(0, "C2", 90.25).unwrap();
        w.set_number(0, "B20", 7.).unwrap();
        w.set_number(1, "C1", 5.).unwrap();
        // The sum includes sparse inputs on either sheet regardless of the order of edits.
        formula(&mut w, 1, "B1", expr, expected);
        let csv = w.csv_export(1).unwrap();
        w.set_number(0, "B2", 100.).unwrap();
        w.undo().unwrap();
        formula(&mut w, 1, "B1", expr, expected);
        let dest = tmp.path().join(format!("{i}.xlsx"));
        w.save_as(&dest).unwrap();
        formula(&mut Workbook::open(&dest).unwrap(), 1, "B1", expr, expected);
        let dest = tmp.path().join(format!("{i}.csv"));
        let output = csv.write(&dest, CsvDelimiter::Comma, false);
        if let Some(value) = expected {
            output.unwrap();
            assert!(
                fs::read_to_string(&dest)
                    .unwrap()
                    .ends_with(&format!(",{value},5\r\n"))
            );
        } else {
            assert!(output.unwrap_err().to_string().contains("交付说明!B1"));
            assert!(!dest.exists());
        }
    }
    // The dependency returns to its starting cell through a second worksheet.
    source.insert(
        key.into(),
        initial
            .replace("'客户报价'!D4", "'O''Brien 明细'!D2")
            .into_bytes(),
    );
    let detail = source.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *detail = String::from_utf8(detail.clone())
        .unwrap()
        .replace("B2*$C$2", "交付说明!B1")
        .into_bytes();
    write_parts(&path, source);
    let mut w = Workbook::open(&path).unwrap();
    w.set_number(0, "B2", 4.).unwrap();
    formula(&mut w, 0, "D2", "交付说明!B1", None);
    formula(&mut w, 1, "B1", "'O''Brien 明细'!D2", None);
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "Poppler independently reads the cross-sheet total from the captured PDF revision"]
fn cross_sheet_pdf_prints_the_clicked_revision_after_source_is_removed() {
    let tmp = tempdir().unwrap();
    let src = tmp.path().join("客户报价.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut w = Workbook::open(&src).unwrap();
    w.set_number(0, "B2", 4.).unwrap();
    w.set_number(0, "C2", 90.25).unwrap();
    let export = w.sheet_pdf_export(1);
    w.set_number(0, "B2", 7.).unwrap();
    drop(w);
    fs::remove_file(src).unwrap();
    let pdf = tmp.path().join("交付说明.pdf");
    assert_eq!(export(&pdf).unwrap(), 1);
    let text = Command::new("pdftotext")
        .arg(pdf)
        .arg("-")
        .output()
        .unwrap();
    let total = String::from_utf8(text.stdout).unwrap();
    assert!(text.status.success() && total.contains("541"), "{total}");
}

#[test]
fn dependency_reads_are_lazy_and_grouped_results_never_become_exported_totals() {
    use titora_core::CsvDelimiter;
    let dir = tempdir().unwrap();
    let src = dir.path().join("报价.xlsx");
    fs::write(&src, QUOTE).unwrap();
    let mut archive = parts(&src);
    let first = "xl/worksheets/sheet1.xml";
    let second = "xl/worksheets/sheet2.xml";
    let detail = String::from_utf8(archive[first].clone()).unwrap();
    let summary = String::from_utf8(archive[second].clone()).unwrap();
    archive.insert(second.into(), b"<invalid/>".to_vec());
    write_parts(&src, archive.clone());
    let mut w = Workbook::open(&src).unwrap();
    w.set_number(0, "B2", 4.).unwrap();
    formula(&mut w, 0, "D2", "B2*$C$2", Some("322"));
    archive.insert(
        first.into(),
        detail.replace("B2*$C$2", "交付说明!B1").into_bytes(),
    );
    for xml in [
        Vec::new(),
        b"<invalid/>".to_vec(),
        summary
            .replace("<f>", "<f t=\"array\" ref=\"B1:B2\">")
            .into_bytes(),
    ] {
        archive.insert(second.into(), xml);
        write_parts(&src, archive.clone());
        let mut w = Workbook::open(&src).unwrap();
        w.set_number(0, "B2", 4.).unwrap();
        assert!(w.cell(0, "D2").is_err());
        let csv = dir.path().join("交付.csv");
        assert!(
            w.csv_export(0)
                .unwrap()
                .write(&csv, CsvDelimiter::Comma, false)
                .is_err()
        );
        assert!(!csv.exists());
    }
}

fn styled_quote(path: &Path, price_width: u8) {
    fs::write(path, QUOTE).unwrap();
    let mut files = parts(path);
    let styles = files.get_mut("xl/styles.xml").unwrap();
    *styles = String::from_utf8(styles.clone())
        .unwrap()
        .replace(
            "formatCode=\"#,##0.00\"",
            "formatCode=\"&quot;¥&quot;#,##0.00\"",
        )
        .replace("<cellXfs count=\"2\">", "<cellXfs count=\"4\">")
        .replace(
            "</cellXfs>",
            "<xf numFmtId=\"10\"/><xf numFmtId=\"11\"/></cellXfs>",
        )
        .into_bytes();
    let sheet = files.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = String::from_utf8(sheet.clone())
        .unwrap()
        .replace(
            "<sheetData>",
            &format!("<cols><col min=\"2\" max=\"2\" style=\"2\" width=\"16\"/><col min=\"3\" max=\"4\" width=\"{price_width}\" customWidth=\"1\"/></cols><sheetData>"),
        )
        .replace("<row r=\"3\"", "<row r=\"3\" s=\"1\" customFormat=\"1\"")
        .into_bytes();
    write_parts(path, files);
}

#[test]
fn styled_grid_preserves_precision_and_edits_from_the_pasted_display() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("折扣报价.xlsx");
    styled_quote(&src, 22);
    let mut w = Workbook::open(&src).unwrap();
    assert_eq!(w.display_cell(0, "B2").unwrap().text, "200.00%");
    assert_eq!(w.display_cell(0, "B3").unwrap().text, "¥3.00");
    assert_eq!(w.display_cell(0, "D2").unwrap().text, "¥161.00");
    w.paste_values(0, "B2:C2".parse().unwrap(), "12.345%\t-¥1,234.565")
        .unwrap();
    let cell = w.display_cell(0, "C2").unwrap();
    assert!(cell.numeric && cell.notice.is_none());
    assert_eq!(cell.text, "-¥1,234.57");
    assert_eq!(w.display_cell(0, "B2").unwrap().text, "12.35%");
    assert_eq!(w.display_cell(0, "D2").unwrap().text, "-¥152.41");
    assert_eq!(
        w.copy_values(0, "B2:C2".parse().unwrap()).unwrap(),
        "0.12345\t-1234.565"
    );
    for bad in ["12,34.50", "$1,234.00", "10%", "NaN"] {
        assert!(
            w.paste_values(0, "B2:C2".parse().unwrap(), &format!("25%\t{bad}"))
                .is_err()
        );
    }
    assert_eq!(w.cell(0, "B2").unwrap(), CellValue::Number(0.12345));
    w.set_input(0, "B8", "0.07%").unwrap();
    assert_eq!(w.cell(0, "B8").unwrap(), CellValue::Number(0.0007));
    w.set_input(0, "A8", "12.5%").unwrap();
    assert_eq!(w.cell(0, "A8").unwrap(), CellValue::Text("12.5%".into()));
    w.set_input(0, "C2", "-1234.565").unwrap();
    assert_eq!(w.display_cell(0, "C2").unwrap().text, "-¥1,234.57");
    let copy = dir.path().join("确认.xlsx");
    w.save_as(&copy).unwrap();
    let mut reopened = Workbook::open(&copy).unwrap();
    assert_eq!(reopened.display_cell(0, "B8").unwrap().text, "0.07%");
    assert_eq!(reopened.display_cell(0, "D2").unwrap().text, "-¥152.41");
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "openpyxl, Python csv and Poppler independently read the grid's displayed and stored values"]
fn independent_readers_match_styled_grid_currency_percentage_and_formula() {
    use titora_core::CsvDelimiter;
    let dir = tempdir().unwrap();
    let src = dir.path().join("折扣.xlsx");
    styled_quote(&src, 22);
    let mut w = Workbook::open(&src).unwrap();
    w.set_input(0, "B2", "12.345%").unwrap();
    w.set_input(0, "C2", "-¥1,234.565").unwrap();
    let narrow = dir.path().join("窄列.xlsx");
    styled_quote(&narrow, 8);
    let mut narrow = Workbook::open(&narrow).unwrap();
    narrow.set_input(0, "C2", "-¥1,234.565").unwrap();
    let target = dir.path().join("窄列.pdf");
    assert!(
        narrow
            .export_sheet_pdf(0, &target)
            .unwrap_err()
            .to_string()
            .contains("第 2 行第 3 列")
    );
    assert!(!target.exists());
    let display: Vec<_> = ["B2", "C2", "D2", "D4"]
        .into_iter()
        .map(|addr| w.display_cell(0, addr).unwrap().text)
        .collect();
    w.csv_export(0)
        .unwrap()
        .write(&dir.path().join("报价.csv"), CsvDelimiter::Comma, false)
        .unwrap();
    w.export_sheet_pdf(0, &dir.path().join("报价.pdf")).unwrap();
    w.save_as(&dir.path().join("报价.xlsx")).unwrap();
    let script = r#"
import csv, sys
from openpyxl import load_workbook
from subprocess import check_output
sheet = load_workbook('报价.xlsx',data_only=True).active
assert [sheet[a].value for a in ('B2','C2')] == [.12345, -1234.565]
assert abs(sheet['D2'].value + 152.410) < .005
assert load_workbook('报价.xlsx').active['D2'].value=='=B2*$C$2'
with open('报价.csv',encoding='utf-8',newline='') as f: row=list(csv.reader(f))[1]
assert [float(v) for v in row[1:]] == [sheet[a].value for a in ('B2','C2','D2')]
pdf=check_output(['pdftotext','-layout','报价.pdf','-']).decode()
assert all(text in pdf for text in sys.argv[1:]), (pdf,sys.argv[1:])
"#;
    let check = Command::new("python3")
        .current_dir(dir.path())
        .args(["-c", script])
        .args(display)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn unreadable_display_format_exposes_the_raw_value_and_typed_formula_caches_stay_text() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("合同编号.xlsx");
    styled_quote(&src, 22);
    let mut files = parts(&src);
    let sheet = files.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = String::from_utf8(sheet.clone())
        .unwrap()
        .replace("r=\"C2\" s=\"1\"", "r=\"C2\" s=\"3\"")
        .replace(
            "<c r=\"D2\" s=\"1\"><f>B2*$C$2</f><v>161.0</v>",
            "<c r=\"D2\" t=\"str\" s=\"1\"><f>TEXT(C2,&quot;00000&quot;)</f><v>00161</v>",
        )
        .into_bytes();
    write_parts(&src, files);
    let mut w = Workbook::open(&src).unwrap();
    let raw = w.display_cell(0, "C2").unwrap();
    assert_eq!(raw.text, "80.5");
    assert!(raw.numeric && raw.notice.unwrap().contains("数字格式"));
    let cached = w.display_cell(0, "D2").unwrap();
    assert_eq!(cached.text, "00161");
    assert!(!cached.numeric && cached.notice.is_none());
    w.set_input(0, "C2", "80.75").unwrap();
    let pending = w.display_cell(0, "D2").unwrap();
    assert_eq!(pending.text, "待重算");
    assert!(pending.notice.is_some());
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        let path = dir.path().join("交付.pdf");
        let err = w.export_sheet_pdf(0, &path).unwrap_err();
        assert!(err.to_string().contains("客户报价!C2"));
        assert!(!path.exists());
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "verifies worksheet print options and margins with Poppler"]
fn sheet_print_options_use_captured_formulas_and_clip_to_the_chosen_rectangle()
-> std::io::Result<()> {
    use titora_core::{SheetOrientation, SheetPrintArea, SheetPrintOptions, SheetScaling};
    let dir = tempdir()?;
    let path = dir.path().join("合同报价.xlsx");
    let fixture = include_bytes!("fixtures/print-quote.xlsx");
    fs::write(&path, fixture)?;
    let mut book = Workbook::open(&path)?;
    book.set_number(0, "E4", 4.)?;
    let revision = book.sheet_print_revision(0);
    book.set_number(0, "E4", 9.)?;
    let mut options = SheetPrintOptions {
        area: SheetPrintArea::Selection("B4:G5".parse()?),
        orientation: SheetOrientation::Portrait,
        scaling: SheetScaling::ActualSize,
        ..Default::default()
    };
    let actual = dir.path().join("两页.pdf");
    assert_eq!(revision.job(options)(&actual, None, &|| false)?, 2);
    options.scaling = SheetScaling::FitWidth;
    let fit = dir.path().join("整宽.pdf");
    assert_eq!(revision.job(options)(&fit, None, &|| false)?, 1);
    let read = Command::new("python3").args(["-c", r#"
import subprocess,sys,xml.etree.ElementTree as ET
for path,count in zip(sys.argv[1:],(2,1)):
    pages=ET.fromstring(subprocess.check_output(['pdftotext','-bbox',path,'-'])).findall('.//{*}page')
    assert len(pages)==count
    texts=[]
    for p in pages:
        assert abs(float(p.get('width'))-595.28)<1 and abs(float(p.get('height'))-841.89)<1
        words=p.findall('.//{*}word')
        assert all(39 <= float(w.get('xMin')) < float(w.get('xMax')) <= 556.5 for w in words), words
        texts.append(''.join(w.text or '' for w in words))
    text=''.join(texts)
    assert '5,401.00' in texts[-1] and '202.00' in texts[-1], texts
    assert '01' in texts[0] and '02' in texts[0] and '合计' not in text and '服务项目' not in text and 'INTERNAL' not in text, text
"#]).arg(&actual).arg(&fit).output()?;
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    let rejected = dir.path().join("未交付.pdf");
    for area in ["D4:D5", "C2:E2"] {
        options.area = SheetPrintArea::Selection(area.parse()?);
        assert!(revision.job(options)(&rejected, None, &|| false).is_err());
        assert!(!rejected.exists());
    }
    assert_eq!(fs::read(path)?, fixture);
    Ok(())
}

#[test]
fn explicit_formulas_recalculate_restore_drafts_and_replace_stale_calculation_chains() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("报价.xlsx");
    fs::write(&source, QUOTE).unwrap();
    let mut original = parts(&source);
    let chain = "xl/deps/order.xml";
    let rels = "xl/_rels/workbook.xml.rels";
    let types = "[Content_Types].xml";
    let sheet = "xl/worksheets/sheet1.xml";
    let mut change = |name: &str, from: &str, to: &str| {
        let xml = String::from_utf8(original[name].clone()).unwrap();
        assert!(xml.contains(from));
        original.insert(name.into(), xml.replace(from, to).into_bytes());
    };
    change(
        rels,
        "</Relationships>",
        r#"<Relationship Id="calcDoc" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain" Target="deps/order.xml"></Relationship></Relationships>"#,
    );
    change(
        types,
        "</Types>",
        r#"<Override PartName="/xl/deps/order.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/></Types>"#,
    );
    change(sheet, "<f>B2*", "<f ca=\"1\">B2*");
    original.insert(chain.into(), br#"<calcChain xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><c r="D2" i="1"/></calcChain>"#.to_vec());
    write_parts(&source, original.clone());

    let mut book = Workbook::open(&source).unwrap();
    let discounted = "ROUND(B2*C2*90%,2)";
    assert!(book.set_formula(0, "A2", "12").is_err());
    assert!(book.set_formula(0, "D2", "SUM(").is_err());
    assert!(!book.can_undo());
    for (addr, expr) in [("D2", discounted), ("F7", "SUM(D2:D3)"), ("B2", "3+1")] {
        book.set_formula(0, addr, expr).unwrap();
    }
    formula(&mut book, 0, "F7", "SUM(D2:D3)", Some("469.8"));
    formula(&mut book, 1, "B1", "'客户报价'!D4", Some("469.8"));
    assert!(book.set_input(0, "B2", "10").is_err());
    assert!(book.paste_values(0, "F7".parse().unwrap(), "3").is_err());
    book.undo().unwrap();
    formula(&mut book, 0, "F7", "SUM(D2:D3)", Some("324.9"));
    book.redo().unwrap();
    let store = titora_core::DraftStore::new(dir.path().join("draft")).unwrap();
    let draft = store.checkpoint_workbook(None, &book).unwrap();
    let mut restored = titora_core::Session {
        tabs: vec![titora_core::SavedTab {
            path: book.path().to_owned(),
            draft: Some(draft),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let titora_core::WorkspaceFile::Excel(ref mut recovered) = restored.tabs[0].document else {
        panic!()
    };
    let output = dir.path().join("交付.xlsx");
    recovered.save_as(&output).unwrap();
    let mut reopened = Workbook::open(&output).unwrap();
    formula(&mut reopened, 0, "B2", "3+1", Some("4"));
    formula(&mut reopened, 0, "D2", discounted, Some("289.8"));
    formula(&mut reopened, 0, "F7", "SUM(D2:D3)", Some("469.8"));
    formula(&mut reopened, 1, "B1", "'客户报价'!D4", Some("469.8"));
    let saved = parts(&output);
    assert!(!saved.contains_key(chain));
    assert!(!String::from_utf8_lossy(&saved[rels]).contains("calcDoc"));
    assert!(!String::from_utf8_lossy(&saved[types]).contains(chain));
    assert!(String::from_utf8_lossy(&saved[sheet]).contains("<f ca=\"1\">ROUND("));
    for (name, data) in &original {
        if name.starts_with("xl/charts/") {
            assert_eq!(data, &saved[name]);
        }
    }
    for _ in 0..3 {
        book.undo().unwrap();
    }
    let reset = dir.path().join("还原.xlsx");
    book.save_as(&reset).unwrap();
    assert_eq!(parts(&reset), original);
}

#[test]
fn cycle_stays_pending_and_zero_divisor_propagates_until_repaired() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, QUOTE).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    for (expr, expected) in [("D4+1", None), ("1/0", Some("#DIV/0!"))] {
        book.set_formula(0, "D2", expr).unwrap();
        formula(&mut book, 0, "D2", expr, expected);
        formula(&mut book, 1, "B1", "'客户报价'!D4", expected);
        let out = dir.path().join("汇总.csv");
        let export =
            book.csv_export(1)
                .unwrap()
                .write(&out, titora_core::CsvDelimiter::Comma, false);
        if let Some(error) = expected {
            export.unwrap();
            assert!(fs::read_to_string(&out).unwrap().contains(error));
        } else {
            assert!(export.is_err() && !out.exists());
        }
        book.save().unwrap();
        formula(&mut Workbook::open(&path).unwrap(), 0, "D2", expr, expected);
    }
    book.set_formula(0, "D2", "B2*$C$2").unwrap();
    formula(&mut book, 1, "B1", "'客户报价'!D4", Some("341"));
}

#[test]
fn preserves_frozen_counts_scroll_origin_and_other_workbook_views() {
    use titora_core::FrozenPane;
    let d = tempdir().unwrap();
    let src = d.path().join("客户报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/frozen-quote.xlsx")).unwrap();
    let mut pkg = parts(&src);
    let part = "xl/worksheets/sheet1.xml";
    let xml = String::from_utf8(pkg[part].clone()).unwrap()
        .replace("xSplit=\"1\"", "xSplit=\"1.0\"")
        .replace("state=\"frozen\"", "state=\"frozenSplit\"")
        .replace("</sheetViews>", "<sheetView workbookViewId=\"1\"><pane xSplit=\"7\" state=\"frozen\" topLeftCell=\"H1\"/></sheetView></sheetViews>");
    pkg.insert(part.into(), xml.as_bytes().to_vec());
    write_parts(&src, pkg);
    let mut b = Workbook::open(&src).unwrap();
    for (i, expected) in [
        (0, Some((2, 1, 8, 4))),
        (1, Some((1, 0, 6, 1))),
        (2, Some((0, 1, 1, 5))),
        (3, None),
    ] {
        assert_eq!(
            b.frozen_pane(i).unwrap(),
            expected.map(|(rows, columns, first_row, first_column)| FrozenPane {
                rows,
                columns,
                first_row,
                first_column
            })
        );
    }
    b.set_number(0, "E12", 7.).unwrap();
    let out = d.path().join("已核价.xlsx");
    b.save_as(&out).unwrap();
    let after = String::from_utf8(parts(&out)[part].clone()).unwrap();
    let views = |text: &str| {
        text.split_once("<sheetViews>")
            .unwrap()
            .1
            .split_once("</sheetViews>")
            .unwrap()
            .0
            .to_owned()
    };
    assert_eq!(views(&after), views(&xml));
    assert_eq!(
        Workbook::open(&out).unwrap().cell(0, "E12").unwrap(),
        CellValue::Number(7.)
    );
}

#[test]
fn change_frozen_views_without_altering_other_parts_and_recover_the_draft() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let d = tempdir().unwrap();
    let src = d.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/frozen-quote.xlsx")).unwrap();
    let before = parts(&src);
    let mut book = Workbook::open(&src).unwrap();
    let target = "D5:F6".parse().unwrap();
    assert!(!book.set_frozen_pane(0, 2, 1, target).unwrap());
    assert!(book.set_frozen_pane(0, 4, 3, target).unwrap());
    assert!(
        book.set_frozen_pane(0, Workbook::MAX_ROWS, 0, target)
            .is_err()
    );
    let clipboard = "D5".parse().unwrap();
    book.paste_values(0, clipboard, "85").unwrap();
    assert_eq!(book.undo().unwrap(), Some((0, clipboard)));
    assert_eq!(book.frozen_pane(0).unwrap().unwrap().rows, 4);
    assert_eq!(book.undo().unwrap(), Some((0, target)));
    assert_eq!(book.frozen_pane(0).unwrap().unwrap().first_row, 8);
    let reverted = d.path().join("撤销.xlsx");
    book.save_as(&reverted).unwrap();
    assert_eq!(parts(&reverted), before);
    book.redo().unwrap();
    let store = DraftStore::new(d.path().join("drafts")).unwrap();
    let slot = store.checkpoint_workbook(None, &book).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: book.path().into(),
            draft: Some(slot),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut recovered) = restored.tabs[0].document else {
        panic!()
    };
    let copy = d.path().join("配置.xlsx");
    recovered.save_as(&copy).unwrap();
    let mut after = parts(&copy);
    let mut expected = before;
    let part = "xl/worksheets/sheet1.xml";
    let edited = String::from_utf8(after.remove(part).unwrap()).unwrap();
    let prior = String::from_utf8(expected.remove(part).unwrap()).unwrap();
    assert_eq!(after, expected);
    assert_eq!(
        edited.split_once("<sheetViews>").unwrap().0,
        prior.split_once("<sheetViews>").unwrap().0
    );
    assert_eq!(
        edited.split_once("</sheetViews>").unwrap().1,
        prior.split_once("</sheetViews>").unwrap().1
    );
    assert!(edited.contains(r#"topLeftCell="D5" activePane="bottomRight" state="frozen""#));
    assert!(edited.contains(r#"activeCell="D5" sqref="D5:F6""#));
    assert!(recovered.set_frozen_pane(0, 0, 0, target).unwrap());
    recovered.save().unwrap();
    assert_eq!(Workbook::open(&copy).unwrap().frozen_pane(0).unwrap(), None);
}

#[test]
fn new_and_prefixed_sheet_views_preserve_window_attributes_and_another_window() {
    let d = tempdir().unwrap();
    let src = d.path().join("新表.xlsx");
    Workbook::create(&src).unwrap();
    let blank = parts(&src);
    let part = "xl/worksheets/sheet1.xml";
    for (n,views) in [
        "", "<s:sheetViews/>", r#"<s:sheetViews><s:sheetView workbookViewId="1" zoomScale="75"/></s:sheetViews>"#,
        r#"<s:sheetViews><s:sheetView workbookViewId="0" zoomScale="80"/><s:sheetView workbookViewId="1" zoomScale="75"/></s:sheetViews>"#,
        r#"<s:sheetViews><s:sheetView workbookViewId="0" zoomScale="80"><s:selection/><ext:selection xmlns:ext="other"/></s:sheetView></s:sheetViews>"#,
    ].iter().enumerate() {
        let mut pkg=blank.clone();
        pkg.insert(part.into(),format!(r#"<s:worksheet xmlns:s="http://purl.oclc.org/ooxml/spreadsheetml/main"><s:dimension ref="A1"/>{views}<s:sheetData/></s:worksheet>"#).into_bytes());
        write_parts(&src,pkg);
        let mut b=Workbook::open(&src).unwrap();
        b.set_frozen_pane(0,0,1,"B1".parse().unwrap()).unwrap();
        let dest=d.path().join(format!("窗口{n}.xlsx"));b.save_as(&dest).unwrap();
        let pkg=parts(&dest);
        let xml=std::str::from_utf8(&pkg[part]).unwrap();
        assert!(xml.contains(r#"<s:pane xSplit="1" topLeftCell="B1" activePane="topRight" state="frozen"/>"#));
        for retained in [r#"<s:sheetView workbookViewId="1" zoomScale="75"/>"#,r#"zoomScale="80""#,r#"<ext:selection xmlns:ext="other"/>"#] {
            if views.contains(retained) {assert!(xml.contains(retained));}
        }
        assert!(std::str::from_utf8(&pkg["xl/workbook.xml"]).unwrap().contains("<bookViews><workbookView/></bookViews>"));
        assert_eq!(Workbook::open(&dest).unwrap().frozen_pane(0).unwrap().unwrap().columns,1);
    }
}

#[test]
fn frozen_view_and_cell_edits_coexist_and_unfreezing_a_converted_split_survives_recovery() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let d = tempdir().unwrap();
    let path = d.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/frozen-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&path).unwrap();
    let mark = "E12".parse().unwrap();
    b.set_number(0, "E12", 8.).unwrap();
    b.set_frozen_pane(0, 1, 0, mark).unwrap();
    b.set_frozen_pane(3, 2, 2, mark).unwrap();
    b.set_frozen_pane(3, 0, 0, mark).unwrap();
    let store = DraftStore::new(d.path().join("drafts")).unwrap();
    let draft = store.checkpoint_workbook(None, &b).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: b.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut recovered) = restored.tabs[0].document else {
        panic!()
    };
    let out = d.path().join("已修改.xlsx");
    recovered.save_as(&out).unwrap();
    let pkg = parts(&out);
    let split = std::str::from_utf8(&pkg["xl/worksheets/sheet4.xml"]).unwrap();
    assert!(!split.contains("<pane "));
    let mut saved = Workbook::open(&out).unwrap();
    assert_eq!(saved.frozen_pane(0).unwrap().unwrap().rows, 1);
    formula(&mut saved, 0, "F12", "E12*2", Some("16"));
}

#[test]
fn transfers_across_saved_filter_and_manual_hides_without_touching_hidden_cells() {
    let d = tempdir().unwrap();
    let path = d.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&path).unwrap();
    let v = b.visibility(0).unwrap();
    assert!(v.filter_criteria);
    assert_eq!(v.filter_columns.as_ref(), &[(Some(3), "「East」".into())]);
    assert_eq!(v.filter.unwrap().to_string(), "A1:D6");
    let source = "A2:C4".parse().unwrap();
    let tsv = b.copy_visible_values(0, source).unwrap();
    assert_eq!(tsv, "Valve\tEast\r\nBolt\tEast");
    assert!(b.copy_visible_values(0, "B2:B4".parse().unwrap()).is_err());
    assert!(
        b.paste_visible_values(0, "E3".parse().unwrap(), "oops")
            .is_err()
    );
    assert!(
        b.paste_visible_values(0, "E2:G4".parse().unwrap(), "1\t2\t3")
            .is_err()
    );
    let (range, count) = b
        .paste_visible_values(0, "E2".parse().unwrap(), &tsv)
        .unwrap();
    assert_eq!((range.to_string(), count), ("E2:G4".into(), 4));
    assert_eq!(b.copy_visible_values(0, range).unwrap(), tsv);
    b.undo().unwrap();
    b.redo().unwrap();
    b.save().unwrap();
    let mut saved = Workbook::open(&path).unwrap();
    assert_eq!(saved.copy_visible_values(0, range).unwrap(), tsv);
    assert_eq!(
        saved.visibility(0).unwrap().filter_columns,
        v.filter_columns
    );
    assert_eq!(
        saved.copy_values(0, "E3:G3".parse().unwrap()).unwrap(),
        "HiddenTarget\tHiddenNote\tHiddenRegion"
    );
    formula(&mut saved, 0, "H7", "SUM(D2:D6)", Some("191"));
}

#[test]
fn reads_filter_columns_relative_to_the_range_and_retains_mixed_conditions() {
    let d = tempdir().unwrap();
    let path = d.path().join("偏移范围.xlsx");
    Workbook::create(&path).unwrap();
    let mut pkg = parts(&path);
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/>
        <autoFilter ref="$C$3:$G$20">
        <filterColumn colId="1"><filters blank="1"><filter val="A&amp;B"/><filter val="北"/>
        <filter val="南"/><filter val="西"/><dateGroupItem year="2026" dateTimeGrouping="year"/></filters></filterColumn>
        <filterColumn colId="0"><filters blank="1"/></filterColumn>
        <filterColumn colId="4"><customFilters><customFilter operator="greaterThan" val="5"/></customFilters></filterColumn>
        <filterColumn colId="9"><colorFilter dxfId="1"/></filterColumn>
        <filterColumn colId="2" hiddenButton="1"/></autoFilter></worksheet>"#;
    pkg.insert("xl/worksheets/sheet1.xml".into(), sheet.as_bytes().into());
    write_parts(&path, pkg);
    let view = Workbook::open(&path).unwrap().visibility(0).unwrap();
    assert_eq!(view.filter.unwrap().to_string(), "C3:G20");
    assert_eq!(
        view.filter_columns.as_ref(),
        &[
            (
                Some(4),
                "「A&B」、「北」、「南」、等 4 个值、空白、日期组".into()
            ),
            (Some(3), "空白".into()),
            (Some(7), ">5".into()),
            (None, "颜色筛选".into()),
        ]
    );
}

#[test]
fn default_hidden_sheet_resolves_sparse_visible_addresses_and_empty_axes() {
    let d = tempdir().unwrap();
    let path = d.path().join("模板.xlsx");
    Workbook::create(&path).unwrap();
    let mut pkg = parts(&path);
    pkg.insert("xl/worksheets/sheet1.xml".into(),br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetFormatPr defaultRowHeight="15" zeroHeight="1"/><cols><col min="1" max="16384" hidden="1"/></cols><sheetData><row r="7"/><row r="9" hidden="1"/><row r="1048576"/></sheetData></worksheet>"#.to_vec());
    write_parts(&path, pkg);
    let mut book = Workbook::open(&path).unwrap();
    let visible = book.visibility(0).unwrap();
    assert_eq!(visible.rows.next_at(1), Some(7));
    assert_eq!(visible.rows.next_at(8), Some(Workbook::MAX_ROWS));
    assert_eq!(visible.rows.count_through(Workbook::MAX_ROWS), 2);
    assert_eq!(visible.rows.coordinate(2), Some(Workbook::MAX_ROWS));
    assert_eq!(visible.columns.next_at(1), None);
    assert!(
        book.copy_visible_values(0, "A1:B9".parse().unwrap())
            .is_err()
    );
}

#[test]
fn text_filter_preserves_manual_rows_through_undo_recovery_and_reopen() {
    use titora_core::{DraftStore, SavedTab, Session, TextFilter, WorkspaceFile};
    let d = tempdir().unwrap();
    let source = d.path().join("原报价.xlsx");
    let bytes = include_bytes!("fixtures/filtered-quote.xlsx");
    fs::write(&source, bytes).unwrap();
    let mut book = Workbook::open(&source).unwrap();
    let rows = |b: &mut Workbook| {
        let v = b.visibility(0).unwrap();
        (2..=6).filter(|n| v.rows.contains(*n)).collect::<Vec<_>>()
    };
    book.set_text_filter(0, 3, TextFilter::Equals("West".into()), false)
        .unwrap();
    assert!(rows(&mut book).is_empty());
    book.undo().unwrap();
    assert_eq!(rows(&mut book), [2, 4, 6]);
    book.set_text_filter(0, 3, TextFilter::Equals("West".into()), true)
        .unwrap();
    assert_eq!(rows(&mut book), [3]);
    assert_eq!(
        book.copy_visible_values(0, "A2:D6".parse().unwrap())
            .unwrap(),
        "WestOnly\tWest\t91"
    );
    book.undo().unwrap();
    assert_eq!(rows(&mut book), [2, 4, 6]);
    book.redo().unwrap();
    assert_eq!(rows(&mut book), [3]);
    let store = DraftStore::new(d.path().join("恢复")).unwrap();
    let draft = store.checkpoint_workbook(None, &book).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: book.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut b) = restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(rows(b), [3]);
    b.set_number(0, "D3", 100.).unwrap();
    let path = d.path().join("西区.xlsx");
    b.save_as(&path).unwrap();
    let mut b = Workbook::open(&path).unwrap();
    assert_eq!(rows(&mut b), [3]);
    formula(&mut b, 0, "H7", "SUM(D2:D6)", Some("200"));
    assert!(b.visibility(0).unwrap().rows.contains(7));
    assert!(!b.visibility(0).unwrap().columns.contains(2));
    b.set_text(0, "C2", "west").unwrap();
    b.set_text_filter(0, 3, TextFilter::Reapply, false).unwrap();
    assert_eq!(rows(&mut b), [2, 3]);
    b.set_text_filter(0, 3, TextFilter::Clear, true).unwrap();
    assert_eq!(rows(&mut b), [2, 3, 4, 6]);
    b.save().unwrap();
    let mut b = Workbook::open(&path).unwrap();
    assert_eq!(rows(&mut b), [2, 3, 4, 6]);
    assert!(!b.visibility(0).unwrap().filter_criteria);
    assert_eq!(fs::read(source).unwrap(), bytes);
}

#[test]
fn applies_blank_filters_to_sparse_prefixed_rows_and_refuses_advanced_criteria() {
    use titora_core::TextFilter;
    let d = tempdir().unwrap();
    let p = d.path().join("模板.xlsx");
    Workbook::create(&p).unwrap();
    let mut pkg = parts(&p);
    let part = "xl/worksheets/sheet1.xml";
    let xml = r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row r="3"><x:c r="D3" t="inlineStr"><x:is><x:t>A&amp;B</x:t></x:is></x:c></x:row><x:row r="7"/></x:sheetData><x:autoFilter ref="D2:E6"/><x:extLst><x:ext uri="other"><note xmlns="urn:test"/></x:ext></x:extLst></x:worksheet>"#;
    pkg.insert(part.into(), xml.as_bytes().into());
    write_parts(&p, pkg.clone());
    let mut b = Workbook::open(&p).unwrap();
    b.set_text_filter(0, 4, TextFilter::Equals("A&B".into()), false)
        .unwrap();
    let out = d.path().join("副本.xlsx");
    b.save_as(&out).unwrap();
    let mut b = Workbook::open(&out).unwrap();
    let v = b.visibility(0).unwrap();
    assert!(v.rows.contains(3) && !v.rows.contains(6) && v.rows.contains(7));
    b.set_text_filter(0, 4, TextFilter::Blank, false).unwrap();
    b.save().unwrap();
    let data = parts(&out);
    let saved = std::str::from_utf8(&data[part]).unwrap();
    assert!(saved.contains(r#"<x:ext uri="other"><note xmlns="urn:test"/></x:ext>"#));
    let v = Workbook::open(&out).unwrap().visibility(0).unwrap();
    assert!(!v.rows.contains(3) && v.rows.contains(4));
    let custom=xml.replace(r#"<x:autoFilter ref="D2:E6"/>"#,r#"<x:autoFilter ref="D2:E6"><x:filterColumn colId="0"><x:customFilters/></x:filterColumn></x:autoFilter>"#);
    pkg.insert(part.into(), custom.into_bytes());
    write_parts(&p, pkg);
    let mut b = Workbook::open(&p).unwrap();
    assert!(b.set_text_filter(0, 4, TextFilter::Clear, true).is_err());
    assert!(!b.can_undo());
}

#[test]
fn filtered_subtotals_recalculate_locally_across_sheets_and_drop_stale_caches() {
    use titora_core::{CsvDelimiter, TextFilter};
    let dir = tempdir().unwrap();
    let path = dir.path().join("分类汇总.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut pkg = parts(&path);
    let part = "xl/worksheets/sheet1.xml";
    let xml=String::from_utf8(pkg[part].clone()).unwrap().replace("</sheetData>",r#"<row r="8"><c r="D8"><f>SUBTOTAL(109,D2:D6)</f><v>19</v></c><c r="H8"><f>SUBTOTAL(101,D2:D8)</f><v>6.333</v></c></row><row r="9"><c r="H9"><f>AGGREGATE(9,5,D2:D6)</f><v>19</v></c></row></sheetData>"#);
    pkg.insert(part.into(), xml.into_bytes());
    write_parts(&path, pkg);
    let mut b = Workbook::open(&path).unwrap();
    let ref_expr = format!("SUBTOTAL(109,'{}'!D2:D6)", b.sheets()[0].name);
    b.set_formula(1, "J1", &ref_expr).unwrap();
    formula(&mut b, 1, "J1", &ref_expr, Some("19"));
    b.set_text_filter(0, 3, TextFilter::Equals("West".into()), true)
        .unwrap();
    formula(&mut b, 0, "H7", "SUM(D2:D6)", Some("191"));
    formula(&mut b, 0, "D8", "SUBTOTAL(109,D2:D6)", Some("91"));
    formula(&mut b, 0, "H8", "SUBTOTAL(101,D2:D8)", Some("91"));
    formula(&mut b, 0, "H9", "AGGREGATE(9,5,D2:D6)", None);
    formula(&mut b, 1, "J1", &ref_expr, Some("91"));
    let csv = dir.path().join("金额.csv");
    assert!(
        b.csv_export(0)
            .unwrap()
            .write(&csv, CsvDelimiter::Comma, false)
            .is_err()
    );
    assert!(!csv.exists());
    b.save().unwrap();
    let mut b = Workbook::open(&path).unwrap();
    formula(&mut b, 1, "J1", &ref_expr, Some("91"));
    formula(&mut b, 0, "H9", "AGGREGATE(9,5,D2:D6)", None);
    b.set_text_filter(0, 3, TextFilter::Clear, false).unwrap();
    formula(&mut b, 0, "D8", "SUBTOTAL(109,D2:D6)", Some("110"));
    b.undo().unwrap();
    formula(&mut b, 0, "D8", "SUBTOTAL(109,D2:D6)", Some("91"));
}

#[test]
fn multi_value_choices_include_hidden_rows_and_can_release_an_uncertain_import_later() {
    use titora_core::TextFilter;
    let d = tempdir().unwrap();
    let p = d.path().join("筛选.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&p).unwrap();
    let options = b.text_filter_options(0, 3).unwrap();
    assert_eq!(options.choices, ["East", "West"]);
    assert_eq!(options.selected, ["East".to_owned()].into());
    b.set_text_filter(0, 3, TextFilter::Equals("West".into()), false)
        .unwrap();
    b.save().unwrap();
    let mut b = Workbook::open(&p).unwrap();
    assert!(!b.visibility(0).unwrap().rows.contains(3));
    b.set_text_filter(
        0,
        3,
        TextFilter::Selected {
            values: ["West".to_owned(), "East".to_owned()].into(),
            blank: true,
        },
        true,
    )
    .unwrap();
    let v = b.visibility(0).unwrap();
    assert!(v.rows.contains(3) && !v.rows.contains(5));
    assert_eq!(v.filter_columns[0].1, "「East」、「West」、空白");
    b.save().unwrap();
    let mut b = Workbook::open(&p).unwrap();
    let options = b.text_filter_options(0, 3).unwrap();
    assert!(options.blank);
    assert_eq!(
        options.selected,
        ["East".to_owned(), "West".to_owned()].into()
    );
}

#[test]
fn stable_sort_moves_complete_visible_details_with_hidden_columns_as_one_edit() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let d = tempdir().unwrap();
    let p = d.path().join("排序.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let check = |b: &mut Workbook, expected: [&str; 3]| {
        for (n, name) in [2, 4, 6].into_iter().zip(expected) {
            assert_eq!(
                b.cell(0, &format!("A{n}")).unwrap(),
                CellValue::Text(name.into())
            );
            assert_eq!(
                b.cell(0, &format!("B{n}")).unwrap(),
                CellValue::Text(format!("型号-{name}"))
            );
        }
        for (n, name) in [(3, "WestOnly"), (5, "ManualOnly")] {
            assert_eq!(
                b.cell(0, &format!("A{n}")).unwrap(),
                CellValue::Text(name.into())
            );
            assert!(!b.visibility(0).unwrap().rows.contains(n));
        }
    };
    let mut b = Workbook::open(&p).unwrap();
    for (n, name) in [(2, "Valve"), (4, "Bolt"), (6, "Sensor")] {
        b.set_text(0, &format!("B{n}"), &format!("型号-{name}"))
            .unwrap();
    }
    // Equal keys keep their original relative order.
    b.set_number(0, "D6", 7.).unwrap();
    b.set_formula(0, "H8", "SUBTOTAL(109,D2:D6)").unwrap();
    assert_eq!(b.sort_visible_details(0, 4, false).unwrap(), 2);
    check(&mut b, ["Bolt", "Valve", "Sensor"]);
    assert_eq!(b.sort_visible_details(0, 4, false).unwrap(), 0);
    b.undo().unwrap();
    check(&mut b, ["Valve", "Bolt", "Sensor"]);
    b.redo().unwrap();
    check(&mut b, ["Bolt", "Valve", "Sensor"]);
    let store = DraftStore::new(d.path().join("恢复")).unwrap();
    let draft = store.checkpoint_workbook(None, &b).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: b.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut b) = restored.tabs[0].document else {
        panic!()
    };
    check(b, ["Bolt", "Valve", "Sensor"]);
    let out = d.path().join("交付.xlsx");
    b.save_as(&out).unwrap();
    let mut b = Workbook::open(&out).unwrap();
    check(&mut b, ["Bolt", "Valve", "Sensor"]);
    assert_eq!(b.sort_visible_details(0, 4, true).unwrap(), 3);
    check(&mut b, ["Valve", "Sensor", "Bolt"]);
    formula(&mut b, 0, "H8", "SUBTOTAL(109,D2:D6)", Some("17"));
    assert_eq!(b.visibility(0).unwrap().filter_columns[0].1, "「East」");
}

#[test]
fn sort_rejects_attachments_and_out_of_bounds_formula_moves_atomically() {
    let d = tempdir().unwrap();
    let p = d.path().join("带附件报价.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let original = parts(&p);
    let part = "xl/worksheets/sheet1.xml";
    for extra in [
        r#"<hyperlinks><hyperlink ref="B2" location="A7"/></hyperlinks>"#,
        r#"<mergeCells><mergeCell ref="B4:C4"/></mergeCells>"#,
    ] {
        let mut pkg = original.clone();
        let xml = String::from_utf8(pkg[part].clone())
            .unwrap()
            .replace("</worksheet>", &format!("{extra}</worksheet>"));
        pkg.insert(part.into(), xml.into_bytes());
        write_parts(&p, pkg);
        let mut b = Workbook::open(&p).unwrap();
        assert!(b.sort_visible_details(0, 4, false).is_err());
        assert!(!b.can_undo());
        assert_eq!(b.cell(0, "A2").unwrap(), CellValue::Text("Valve".into()));
    }
    write_parts(&p, original);
    let mut b = Workbook::open(&p).unwrap();
    b.set_formula(0, "D4", "A1").unwrap();
    assert!(
        b.sort_visible_details(0, 1, false)
            .unwrap_err()
            .to_string()
            .contains("超出")
    );
    assert_eq!(b.cell(0, "A2").unwrap(), CellValue::Text("Valve".into()));
    b.undo().unwrap();
    assert!(!b.can_undo());
}

#[test]
fn column_visibility_preserves_filtered_rows_frozen_panes_and_drafts() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let d = tempdir().unwrap();
    let path = d.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    let range = "A2:C6".parse().unwrap();
    book.set_frozen_pane(0, 1, 1, range).unwrap();
    assert!(book.set_columns_hidden(0, range, true).unwrap());
    assert!(!book.set_columns_hidden(0, range, true).unwrap());
    assert!(
        book.set_columns_hidden(0, "A1:XFD1".parse().unwrap(), true)
            .is_err()
    );
    assert_eq!(book.undo().unwrap(), Some((0, range)));
    assert_eq!(book.visibility(0).unwrap().columns.coordinate(2), Some(3));
    book.redo().unwrap();
    assert_eq!(book.visibility(0).unwrap().columns.coordinate(1), Some(4));
    let store = DraftStore::new(d.path().join("恢复")).unwrap();
    let draft = store.checkpoint_workbook(None, &book).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: book.path().to_owned(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    assert_eq!(restored.tabs.len(), 1);
    assert!(restored.tabs[0].draft.is_some());
    let WorkspaceFile::Excel(ref mut book) = restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(book.visibility(0).unwrap().columns.coordinate(1), Some(4));
    book.save().unwrap();
    let mut book = Workbook::open(&path).unwrap();
    assert_eq!(book.visibility(0).unwrap().columns.coordinate(1), Some(4));
    assert!(
        book.set_columns_hidden(0, "B2".parse().unwrap(), false)
            .unwrap()
    );
    book.set_text(0, "A2", "Valve updated").unwrap();
    book.save().unwrap();
    let mut book = Workbook::open(&path).unwrap();
    let view = book.visibility(0).unwrap();
    assert_eq!(view.columns.coordinate(1), Some(2));
    assert_eq!(view.columns.coordinate(2), Some(4));
    assert!(!view.rows.contains(3) && !view.rows.contains(5));
    assert_eq!(view.filter_columns[0].0, Some(3));
    assert_eq!(book.frozen_pane(0).unwrap().unwrap().columns, 1);
    assert_eq!(
        book.cell(0, "A2").unwrap(),
        CellValue::Text("Valve updated".into())
    );
}

#[test]
#[ignore = "independent column-run, outline, print and freeze verification with openpyxl"]
fn openpyxl_reads_split_column_widths_and_manual_visibility() {
    let d = tempdir().unwrap();
    let src = d.path().join("source.xlsx");
    let out = d.path().join("output.xlsx");
    let run = |script: &str, file: &Path| {
        assert!(
            Command::new("python3")
                .args(["-c", script])
                .arg(file)
                .status()
                .unwrap()
                .success()
        );
    };
    run(
        r#"
import sys, openpyxl
w = openpyxl.Workbook()
s = w.active
s.append(['Item','Internal','Region','Price','Total'])
s.append(['Valve','Private','East',19,19])
s.freeze_panes = 'C2'
s.column_dimensions.group('B', 'E', outline_level=2, hidden=False)
s.column_dimensions['B'].width = 24.5
s.print_area = 'A1:E2'
w.save(sys.argv[1])
"#,
        &src,
    );
    let mut w = Workbook::open(&src).unwrap();
    w.set_columns_hidden(0, "C1:D2".parse().unwrap(), true)
        .unwrap();
    w.save_as(&out).unwrap();
    run(
        r#"
import sys, openpyxl
s = openpyxl.load_workbook(sys.argv[1]).active
dims = sorted((d.min, d.max, d.width, d.hidden, d.outlineLevel) for d in s.column_dimensions.values())
assert dims == [(2,2,24.5,False,2),(3,4,24.5,True,2),(5,5,24.5,False,2)], dims
assert s.freeze_panes == 'C2' and s['D2'].value == 19 and '$A$1:$E$2' in str(s.print_area)
"#,
        &out,
    );
}

#[test]
fn column_visibility_handles_missing_empty_and_prefixed_definitions() {
    let d = tempdir().unwrap();
    for (i, cols) in [
        "",
        "<ss:cols/>",
        "<ss:cols><ss:col min='2' max='5' width='23'></ss:col></ss:cols>",
    ]
    .into_iter()
    .enumerate()
    {
        let path = d.path().join(format!("{i}.xlsx"));
        fs::write(&path, QUOTE).unwrap();
        let mut files = parts(&path);
        let xml = format!(
            r#"<ss:worksheet xmlns:ss="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{cols}<ss:sheetData/></ss:worksheet>"#
        );
        let sheet = "xl/worksheets/sheet1.xml";
        files.insert(sheet.into(), xml.as_bytes().to_vec());
        write_parts(&path, files);
        let mut book = Workbook::open(&path).unwrap();
        let range = "C1:D2".parse().unwrap();
        assert!(book.set_columns_hidden(0, range, true).unwrap());
        assert_eq!(book.visibility(0).unwrap().columns.coordinate(3), Some(5));
        let hidden = d.path().join(format!("hidden{i}.xlsx"));
        book.save_as(&hidden).unwrap();
        assert_eq!(
            Workbook::open(&hidden)
                .unwrap()
                .visibility(0)
                .unwrap()
                .columns
                .coordinate(3),
            Some(5)
        );
        assert!(book.set_columns_hidden(0, range, false).unwrap());
        let visible = d.path().join(format!("visible{i}.xlsx"));
        book.save_as(&visible).unwrap();
        assert_eq!(parts(&visible)[sheet], xml.as_bytes());
    }
}

#[test]
fn manual_rows_and_filter_exclusions_survive_save_recovery_and_reapply() {
    use titora_core::{DraftStore, SavedTab, Session, TextFilter, WorkspaceFile};
    let d = tempdir().unwrap();
    let p = d.path().join("source.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&p).unwrap();
    book.set_formula(0, "H8", "SUBTOTAL(109,D2:D6)").unwrap();
    let check = |book: &mut Workbook, rows: &[usize], sum: &str| {
        let visible = book.visibility(0).unwrap();
        assert_eq!(
            (2..=6)
                .filter(|&r| visible.rows.contains(r))
                .collect::<Vec<_>>(),
            rows
        );
        formula(book, 0, "H8", "SUBTOTAL(109,D2:D6)", Some(sum));
    };
    let band = "C2:C3".parse().unwrap();
    assert!(book.set_rows_hidden(0, band, true).unwrap());
    assert!(!book.set_rows_hidden(0, band, true).unwrap());
    check(&mut book, &[4, 6], "12");
    book.undo().unwrap();
    check(&mut book, &[2, 4, 6], "19");
    book.redo().unwrap();
    let store = DraftStore::new(d.path().join("drafts")).unwrap();
    let draft = store.checkpoint_workbook(None, &book).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: book.path().to_owned(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(
        restored.warnings.is_empty()
            && restored.tabs.len() == 1
            && restored.tabs[0].draft.is_some()
    );
    let WorkspaceFile::Excel(ref mut book) = restored.tabs[0].document else {
        panic!()
    };
    book.set_text_filter(0, 3, TextFilter::Equals("West".into()), true)
        .unwrap();
    check(book, &[], "0");
    book.save().unwrap();
    let mut book = Workbook::open(&p).unwrap();
    // Changing the stored region does not silently reapply the filter when showing a row.
    book.set_text(0, "C2", "West").unwrap();
    assert!(book.set_rows_hidden(0, band, false).unwrap());
    check(&mut book, &[3], "91");
    book.set_text_filter(0, 3, TextFilter::Reapply, true)
        .unwrap();
    check(&mut book, &[2, 3], "98");
    book.set_text_filter(0, 3, TextFilter::Clear, true).unwrap();
    check(&mut book, &[2, 3, 4, 6], "110");
    book.save().unwrap();
    check(&mut Workbook::open(&p).unwrap(), &[2, 3, 4, 6], "110");
}

#[test]
fn explicitly_showing_an_ambiguous_imported_row_releases_only_its_manual_hide() {
    use titora_core::TextFilter;
    let d = tempdir().unwrap();
    let p = d.path().join("source.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&p).unwrap();
    book.set_text_filter(0, 3, TextFilter::Equals("West".into()), false)
        .unwrap();
    assert!(!book.visibility(0).unwrap().rows.contains(3));
    book.save().unwrap();
    let mut book = Workbook::open(&p).unwrap();
    assert!(
        book.set_rows_hidden(0, "A3".parse().unwrap(), false)
            .unwrap()
    );
    assert!(book.visibility(0).unwrap().rows.contains(3));
    assert!(!book.visibility(0).unwrap().rows.contains(5));
    book.set_text_filter(0, 3, TextFilter::Clear, true).unwrap();
    assert!(book.visibility(0).unwrap().rows.contains(3));
}

#[test]
fn manual_row_ranges_insert_sparse_rows_preserve_heights_and_ignore_filter_boundaries() {
    use titora_core::TextFilter;
    let d = tempdir().unwrap();
    let p = d.path().join("source.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&p).unwrap();
    assert!(
        b.set_rows_hidden(0, "A6:A10".parse().unwrap(), true)
            .unwrap()
    );
    b.set_text_filter(0, 3, TextFilter::Clear, true).unwrap();
    let view = b.visibility(0).unwrap();
    assert_eq!(view.rows.next_at(6), Some(11));
    assert!(view.rows.contains(3));
    assert!(
        b.set_rows_hidden(0, "A7:A9".parse().unwrap(), false)
            .unwrap()
    );
    let out = d.path().join("sparse.xlsx");
    b.save_as(&out).unwrap();
    let mut b = Workbook::open(&out).unwrap();
    assert_eq!(
        (5..=11)
            .filter(|n| b.visibility(0).unwrap().rows.contains(*n))
            .collect::<Vec<_>>(),
        [7, 8, 9, 11]
    );

    let sheet = "xl/worksheets/sheet1.xml";
    let mut files = parts(&p);
    files.insert(sheet.into(),br#"<s:worksheet xmlns:s="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><s:sheetFormatPr defaultRowHeight="22"/><s:sheetData><s:row r="2" ht="35" customHeight="1"/><s:row r="4" ht="0" customHeight="1" outlineLevel="2"/></s:sheetData></s:worksheet>"#.to_vec());
    write_parts(&p, files);
    let mut b = Workbook::open(&p).unwrap();
    assert!(
        b.set_rows_hidden(0, "B2:B5".parse().unwrap(), true)
            .unwrap()
    );
    assert!(
        b.set_rows_hidden(0, "B2:B4".parse().unwrap(), false)
            .unwrap()
    );
    assert!(
        b.set_rows_hidden(0, "A1:A1048576".parse().unwrap(), true)
            .is_err()
    );
    b.save().unwrap();
    let saved = parts(&p);
    let xml = std::str::from_utf8(&saved[sheet]).unwrap();
    assert!(
        xml.contains(r#"ht="35""#)
            && xml.contains(r#"outlineLevel="2""#)
            && !xml.contains(r#"ht="0""#)
    );
    assert!(
        !Workbook::open(&p)
            .unwrap()
            .visibility(0)
            .unwrap()
            .rows
            .contains(5)
    );
}

#[test]
fn restores_pre_visibility_filter_drafts_and_shows_previously_sparse_default_hidden_rows() {
    use titora_core::{DraftStore, SavedTab, Session, TextFilter, WorkspaceFile};
    let d = tempdir().unwrap();
    let p = d.path().join("legacy.xlsx");
    fs::write(&p, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&p).unwrap();
    b.set_text_filter(0, 3, TextFilter::Equals("West".into()), true)
        .unwrap();
    let store = DraftStore::new(d.path().join("drafts")).unwrap();
    let draft = store.checkpoint_workbook(None, &b).unwrap();
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&draft).unwrap()).unwrap();
    let filter = &mut old["filters"]["0"]["filter"];
    let columns = filter.as_object_mut().unwrap().remove("columns").unwrap();
    filter["criteria"] = columns[0][1].clone();
    let session = Session {
        tabs: vec![SavedTab {
            path: b.path().into(),
            draft: Some(draft.clone()),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    };
    fs::write(&draft, serde_json::to_vec(&old).unwrap()).unwrap();
    let mut nested = session.restore_tabs(Some(&store));
    assert!(nested.warnings.is_empty() && nested.tabs[0].draft.is_some());
    let WorkspaceFile::Excel(ref mut recovered) = nested.tabs[0].document else {
        panic!()
    };
    assert!(
        recovered
            .text_filter_options(0, 3)
            .unwrap()
            .selected
            .contains("West")
    );
    let state = &mut old["filters"]["0"];
    let mut legacy = state.get_mut("filter").unwrap().take();
    legacy.as_object_mut().unwrap().remove("both");
    *state = legacy;
    fs::write(&draft, serde_json::to_vec(&old).unwrap()).unwrap();
    let mut restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty() && restored.tabs[0].draft.is_some());
    let WorkspaceFile::Excel(ref mut b) = restored.tabs[0].document else {
        panic!()
    };
    // Imported row 5 was manually hidden, and also fails the current West filter.
    b.set_rows_hidden(0, "A5".parse().unwrap(), false).unwrap();
    assert!(!b.visibility(0).unwrap().rows.contains(5));
    b.set_text_filter(0, 3, TextFilter::Clear, true).unwrap();
    assert!(b.visibility(0).unwrap().rows.contains(5));

    let sheet = "xl/worksheets/sheet1.xml";
    let mut files = parts(&p);
    files.insert(sheet.into(),br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetFormatPr defaultRowHeight="15" zeroHeight="1"/><sheetData/></worksheet>"#.to_vec());
    write_parts(&p, files);
    let mut b = Workbook::open(&p).unwrap();
    assert_eq!(b.visibility(0).unwrap().rows.coordinate(1), None);
    assert!(
        b.set_rows_hidden(0, "A1048574:A1048576".parse().unwrap(), false)
            .unwrap()
    );
    assert!(
        !b.set_rows_hidden(0, "A1048574:A1048576".parse().unwrap(), false)
            .unwrap()
    );
    b.save().unwrap();
    let mut b = Workbook::open(&p).unwrap();
    let visible = b.visibility(0).unwrap();
    assert_eq!(visible.rows.coordinate(1), Some(1048574));
    assert_eq!(visible.rows.count_through(1048576), 3);
}

#[test]
fn sort_formula_quotes_tracks_physical_offsets_caches_overrides_and_recovery() {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let d = tempdir().unwrap();
    let path = d.path().join("原报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/formula-sort-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    // An unsaved number must affect the sort key and travel with the record.
    book.set_number(0, "B4", 3.).unwrap();
    let expr = |r| format!("ROUND($B{r}*C{r}*($H$1+'Rates Q''4'!B$2),2)");
    assert_eq!(book.sort_visible_details(0, 4, false).unwrap(), 3);
    let check = |b: &mut Workbook| {
        assert_eq!(b.cell(0, "A2").unwrap(), CellValue::Text("Clamp".into()));
        formula(b, 0, "D2", &expr(2), Some("33"));
        formula(b, 0, "D3", &expr(3), Some("49.5"));
        assert!(!b.visibility(0).unwrap().rows.contains(3));
        assert_eq!(b.cell(0, "D4").unwrap(), CellValue::Number(45.));
        formula(b, 0, "D5", &expr(5), Some("88"));
        assert_eq!(b.cell(0, "D6").unwrap(), CellValue::Blank);
        formula(b, 0, "D8", "SUM(D2:D6)", Some("215.5"));
        formula(b, 0, "D9", "SUBTOTAL(109,D2:D6)", Some("166"));
        formula(b, 2, "A1", "'报价'!D2", Some("33"));
        formula(b, 2, "A2", "'报价'!D8", Some("215.5"));
    };
    check(&mut book);
    book.set_rows_hidden(0, "A4".parse().unwrap(), true)
        .unwrap();
    formula(&mut book, 0, "D9", "SUBTOTAL(109,D2:D6)", Some("121"));
    book.undo().unwrap();
    check(&mut book);
    let saved = d.path().join("报价副本.xlsx");
    book.save_as(&saved).unwrap();
    check(&mut Workbook::open(&saved).unwrap());
    book.undo().unwrap();
    formula(&mut book, 0, "D4", &expr(4), Some("33"));
    assert_eq!(book.cell(0, "A2").unwrap(), CellValue::Text("Pump".into()));
    book.redo().unwrap();
    check(&mut book);
    book.set_input(0, "D4", "50").unwrap();
    book.set_formula(0, "D5", "B5*C5").unwrap();
    let store = DraftStore::new(d.path().join("drafts")).unwrap();
    let draft = store.checkpoint_workbook(None, &book).unwrap();
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: book.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty() && restored.tabs[0].draft.is_some());
    let WorkspaceFile::Excel(ref mut b) = restored.tabs[0].document else {
        panic!()
    };
    assert_eq!(b.cell(0, "D4").unwrap(), CellValue::Number(50.));
    formula(b, 0, "D5", "B5*C5", Some("80"));
    b.sort_visible_details(0, 4, true).unwrap();
    formula(b, 0, "D2", "B2*C2", Some("80"));
    assert_eq!(b.cell(0, "D4").unwrap(), CellValue::Number(50.));
    formula(b, 0, "D5", &expr(5), Some("33"));
    b.save().unwrap();
    let mut reopened = Workbook::open(b.path()).unwrap();
    formula(&mut reopened, 0, "D5", &expr(5), Some("33"));
    formula(&mut reopened, 2, "A2", "'报价'!D8", Some("212.5"));
}

#[test]
fn formula_sort_uses_fresh_keys_and_relocates_aggregate_ranges_once() {
    let d = tempdir().unwrap();
    let path = d.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/formula-sort-quote.xlsx")).unwrap();
    let mut files = parts(&path);
    let part = "xl/worksheets/sheet1.xml";
    let xml = String::from_utf8(files[part].clone())
        .unwrap()
        .replace("<v>88</v>", "<v>-1000</v>");
    assert!(xml.contains("<v>-1000</v>"));
    files.insert(part.into(), xml.into_bytes());
    write_parts(&path, files);
    let mut b = Workbook::open(&path).unwrap();
    b.set_formula(0, "E2", "SUM(B2*C2, B2:C2, $H$1, 1E2)")
        .unwrap_err(); // text identifiers are sticky
    b.sort_visible_details(0, 4, false).unwrap();
    assert_eq!(b.cell(0, "A5").unwrap(), CellValue::Text("Pump".into()));
    b.set_formula(0, "D5", "SUM(B5*C5, B5:C5, $H$1, 1E2)")
        .unwrap();
    b.sort_visible_details(0, 4, true).unwrap();
    formula(&mut b, 0, "D2", "SUM(B2*C2, B2:C2, $H$1, 1E2)", Some("205"));
    b.set_formula(0, "D2", "D2+1").unwrap();
    assert!(
        b.sort_visible_details(0, 4, false)
            .unwrap_err()
            .to_string()
            .contains("D2")
    );
    assert_eq!(b.cell(0, "A2").unwrap(), CellValue::Text("Pump".into()));
}

#[test]
fn sort_preserves_blank_and_literal_text_when_formula_column_has_exceptions() {
    let d = tempdir().unwrap();
    let path = d.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/formula-sort-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&path).unwrap();
    b.set_text(0, "D6", "待核价").unwrap();
    b.sort_visible_details(0, 1, false).unwrap();
    assert_eq!(b.cell(0, "D4").unwrap(), CellValue::Text("待核价".into()));
    b.set_input(0, "D4", "已询价").unwrap();
    b.save().unwrap();
    let mut b = Workbook::open(&path).unwrap();
    assert_eq!(b.cell(0, "D4").unwrap(), CellValue::Text("已询价".into()));
    assert_eq!(b.cell(0, "D6").unwrap(), CellValue::Number(45.));
    // With an empty exception, the destination must contain neither the old
    // expression nor its cached result, and must accept normal numeric input.
    let blank = d.path().join("空白.xlsx");
    fs::write(&blank, include_bytes!("fixtures/formula-sort-quote.xlsx")).unwrap();
    let mut b = Workbook::open(&blank).unwrap();
    b.sort_visible_details(0, 1, false).unwrap();
    b.save().unwrap();
    let mut b = Workbook::open(&blank).unwrap();
    assert_eq!(b.cell(0, "D4").unwrap(), CellValue::Blank);
    b.set_input(0, "D4", "12").unwrap();
    b.save().unwrap();
    assert_eq!(
        Workbook::open(&blank).unwrap().cell(0, "D4").unwrap(),
        CellValue::Number(12.)
    );
}

#[test]
fn insert_row_moves_formula_records_and_round_trips_drafts_history_and_external_conflicts() {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.xlsx");
    let original = include_bytes!("fixtures/formula-sort-quote.xlsx");
    fs::write(&path, original).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    book.set_number(0, "B4", 3.).unwrap();
    book.set_formula(2, "B2", "SUM('报价'!$D$2:D$6)+$A$1")
        .unwrap();
    let store = DraftStore::new(dir.path().join("drafts")).unwrap();
    let slot = store.checkpoint_workbook(None, &book).unwrap();
    book.insert_row_above(0, "B4".parse().unwrap()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    let verify = |book: &mut Workbook| {
        assert_eq!(book.cell(0, "D4").unwrap(), CellValue::Blank);
        assert_eq!(book.cell(0, "B5").unwrap(), CellValue::Number(3.));
        formula(
            book,
            0,
            "D5",
            "ROUND($B5*C5*($H$1+'Rates Q''4'!B$2),2)",
            Some("33"),
        );
        formula(book, 0, "D10", "SUBTOTAL(109,D2:D7)", Some("166"));
        formula(book, 2, "A2", "'报价'!D9", Some("215.5"));
        formula(book, 2, "B2", "SUM('报价'!$D$2:D$7)+$A$1", Some("303.5"));
        assert_eq!(
            book.visibility(0).unwrap().filter.unwrap().to_string(),
            "A1:E7"
        );
    };
    verify(&mut book);
    store.checkpoint_workbook(Some(&slot), &book).unwrap();
    let copy = dir.path().join("copy.xlsx");
    book.save_as(&copy).unwrap();
    verify(&mut Workbook::open(&copy).unwrap());
    book.undo().unwrap();
    assert_eq!(book.path(), copy.canonicalize().unwrap());
    book.save().unwrap();
    formula(
        &mut Workbook::open(&copy).unwrap(),
        2,
        "A2",
        "'报价'!D8",
        Some("215.5"),
    );
    book.redo().unwrap();
    verify(&mut book);
    book.insert_row_above(0, "A2".parse().unwrap()).unwrap();
    formula(
        &mut book,
        2,
        "B2",
        "SUM('报价'!$D$3:D$8)+$A$1",
        Some("303.5"),
    );
    book.undo().unwrap();
    verify(&mut book);
    fs::write(&path, b"external").unwrap();
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let WorkspaceFile::Excel(ref mut recovered) = restored.tabs[0].document else {
        panic!()
    };
    verify(recovered);
    assert!(recovered.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"external");
    recovered
        .save_as(&dir.path().join("recovered.xlsx"))
        .unwrap();
    DraftStore::remove(&slot).unwrap();
    assert_eq!(fs::read_dir(dir.path().join("drafts")).unwrap().count(), 0);
}

#[test]
fn insert_row_retains_filter_ownership_print_area_frozen_panes_and_merge_ranges() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("filter.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut entries = parts(&path);
    let wb = entries.get_mut("xl/workbook.xml").unwrap();
    *wb=String::from_utf8(wb.clone()).unwrap().replace("</definedNames>",r#"<definedName name="_xlnm.Print_Titles" localSheetId="0">'Filtered quote'!$A:$B,'Filtered quote'!$1:$3</definedName></definedNames>"#).into_bytes();
    let sheet = entries.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = String::from_utf8(sheet.clone())
        .unwrap()
        .replace(
            "<pageMargins",
            r#"<mergeCells count="1"><mergeCell ref="G2:G4"/></mergeCells><pageMargins"#,
        )
        .into_bytes();
    write_parts(&path, entries);
    let mut book = Workbook::open(&path).unwrap();
    book.set_rows_hidden(0, "A2".parse().unwrap(), true)
        .unwrap();
    book.insert_row_above(0, "C3".parse().unwrap()).unwrap();
    book.save().unwrap();
    let saved = parts(&path);
    let main = std::str::from_utf8(&saved["xl/workbook.xml"]).unwrap();
    assert!(main.contains("$A$1:$H$8") && main.contains("$A:$B") && main.contains("$1:$4"));
    let xml = std::str::from_utf8(&saved["xl/worksheets/sheet1.xml"]).unwrap();
    assert!(xml.contains(r#"ref="G2:G5""#));
    let mut reopened = Workbook::open(&path).unwrap();
    let view = reopened.visibility(0).unwrap();
    assert!(view.rows.contains(3));
    for n in [2, 4, 6] {
        assert!(!view.rows.contains(n));
    }
    assert_eq!(view.filter.unwrap().to_string(), "A1:D7");
    let pane = reopened.frozen_pane(0).unwrap().unwrap();
    assert_eq!(
        (pane.rows, pane.columns, pane.first_row, pane.first_column),
        (1, 1, 2, 2)
    );
    reopened.insert_row_above(0, "A1".parse().unwrap()).unwrap();
    let pane = reopened.frozen_pane(0).unwrap().unwrap();
    assert_eq!((pane.rows, pane.first_row), (2, 3));
}

#[test]
fn insert_row_refuses_overflow_and_unsupported_dependencies_atomically() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("quote.xlsx");
    let base = include_bytes!("fixtures/formula-sort-quote.xlsx");
    for injection in [
        "<row r=\"1048576\"/>",
        "<row r=\"18\"><c r=\"D18\"><f>NOW()</f></c></row>",
        "<row r=\"18\"><c r=\"D18\"><f>A$1048576</f></c></row>",
    ] {
        fs::write(&path, base).unwrap();
        let mut entries = parts(&path);
        let sheet = entries.get_mut("xl/worksheets/sheet1.xml").unwrap();
        *sheet = String::from_utf8(sheet.clone())
            .unwrap()
            .replace("</sheetData>", &format!("{injection}</sheetData>"))
            .into_bytes();
        write_parts(&path, entries);
        let before = fs::read(&path).unwrap();
        let mut book = Workbook::open(&path).unwrap();
        assert!(book.insert_row_above(0, "C4".parse().unwrap()).is_err());
        assert!(!book.can_undo());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(book.cell(0, "B4").unwrap(), CellValue::Number(2.));
    }
}

#[test]
fn delete_rows_shrinks_ranges_propagates_ref_errors_and_allows_formula_repair() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("quote.xlsx");
    let fixture = include_bytes!("fixtures/formula-sort-quote.xlsx");
    fs::write(&path, fixture).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    book.set_formula(2, "B1", "SUM('报价'!$D$2:D3)+10").unwrap();
    book.set_formula(2, "B2", "B1*2").unwrap();
    book.set_formula(2, "B3", "SUM('报价'!D6:D$3)").unwrap();
    book.set_formula(2, "B4", "SUM('报价'!D$3:D$6)").unwrap();
    book.set_formula(2, "B5", "SUBTOTAL(109,'报价'!D2:D3)")
        .unwrap();
    book.set_formula(2, "B6", "SUM('报价'!D2:D2,'报价'!D6:D3,'报价'!D2)")
        .unwrap();
    book.set_number(0, "B4", 3.).unwrap();
    let sel = "B2:D3".parse().unwrap();
    book.delete_rows(0, sel).unwrap();
    assert_eq!(fs::read(&path).unwrap(), fixture);
    let check = |b: &mut Workbook| {
        formula(
            b,
            0,
            "D2",
            "ROUND($B2*C2*($H$1+'Rates Q''4'!B$2),2)",
            Some("33"),
        );
        formula(b, 2, "A1", "'报价'!#REF!", Some("#REF!"));
        formula(b, 2, "B1", "SUM('报价'!#REF!)+10", Some("#REF!"));
        formula(b, 2, "B2", "B1*2", Some("#REF!"));
        formula(b, 2, "B3", "SUM('报价'!D4:D$2)", Some("78"));
        formula(b, 2, "B4", "SUM('报价'!D$2:D$4)", Some("78"));
        formula(b, 2, "B5", "SUBTOTAL(109,'报价'!#REF!)", Some("#REF!"));
        formula(
            b,
            2,
            "B6",
            "SUM('报价'!#REF!,'报价'!D4:D2,'报价'!#REF!)",
            Some("#REF!"),
        );
        assert_eq!(b.display_cell(2, "B2").unwrap().text, "#REF!");
        assert_eq!(
            b.visibility(0).unwrap().filter.unwrap().to_string(),
            "A1:E4"
        );
    };
    check(&mut book);
    let csv = dir.path().join("summary.csv");
    book.csv_export(2)
        .unwrap()
        .write(&csv, titora_core::CsvDelimiter::Comma, false)
        .unwrap();
    assert!(fs::read_to_string(csv).unwrap().starts_with("#REF!,#REF!"));
    let saved = dir.path().join("saved.xlsx");
    book.save_as(&saved).unwrap();
    let contents = parts(&saved);
    let summary = String::from_utf8_lossy(&contents["xl/worksheets/sheet3.xml"]);
    assert!(
        summary.contains(r#"<c r="B2" t="e"><f>B1*2</f><v>#REF!</v>"#),
        "{summary}"
    );
    let mut reopened = Workbook::open(&saved).unwrap();
    check(&mut reopened);
    reopened.set_formula(2, "B1", "B3+1").unwrap();
    formula(&mut reopened, 2, "B2", "B1*2", Some("158"));
    reopened.save().unwrap();
    let mut repaired = Workbook::open(&saved).unwrap();
    formula(&mut repaired, 2, "B2", "B1*2", Some("158"));
    assert!(repaired.display_cell(2, "B2").unwrap().numeric);
    book.undo().unwrap();
    formula(&mut book, 2, "A1", "'报价'!D2", Some("88"));
    book.redo().unwrap();
    check(&mut book);
    book.insert_row_above(0, "A3".parse().unwrap()).unwrap();
    formula(
        &mut book,
        2,
        "B6",
        "SUM('报价'!#REF!,'报价'!D5:D2,'报价'!#REF!)",
        Some("#REF!"),
    );
}

#[test]
fn delete_rows_removes_hidden_ownership_merges_and_contracts_print_areas_in_drafts() {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir().unwrap();
    let path = dir.path().join("filtered.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut zip = parts(&path);
    let sheet = zip.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet=String::from_utf8(sheet.clone()).unwrap().replace("<pageMargins",r#"<mergeCells count="3"><mergeCell ref="E2:G2"/><mergeCell ref="G3:G5"/><mergeCell ref="G7:H7"/></mergeCells><pageMargins"#).into_bytes();
    write_parts(&path, zip);
    let mut b = Workbook::open(&path).unwrap();
    b.set_rows_hidden(0, "A2".parse().unwrap(), true).unwrap();
    let store = DraftStore::new(dir.path().join("recover")).unwrap();
    let slot = store.checkpoint_workbook(None, &b).unwrap();
    b.delete_rows(0, "A2:B4".parse().unwrap()).unwrap();
    store.checkpoint_workbook(Some(&slot), &b).unwrap();
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut b) = restored.tabs[0].document else {
        panic!()
    };
    assert!(!b.visibility(0).unwrap().rows.contains(2));
    assert!(b.visibility(0).unwrap().rows.contains(3));
    formula(b, 0, "H4", "SUM(D2:D3)", Some("90"));
    assert!(b.delete_rows(0, "A1:A3".parse().unwrap()).is_err());
    b.save().unwrap();
    let zip = parts(&path);
    let main = String::from_utf8_lossy(&zip["xl/workbook.xml"]);
    assert!(main.contains("$A$1:$H$4") && main.contains("$A$1:$D$3"));
    let sheet = String::from_utf8_lossy(&zip["xl/worksheets/sheet1.xml"]);
    assert!(
        sheet.contains(r#"<mergeCells count="1"><mergeCell ref="G4:H4"/>"#),
        "{sheet}"
    );
    assert!(!sheet.contains("G2:G2"));
    let strings = String::from_utf8_lossy(&zip["xl/sharedStrings.xml"]);
    assert!(!strings.contains("uniqueCount"));
    fs::write(&path, b"external").unwrap();
    assert!(b.save().is_err());
    assert_eq!(fs::read(path).unwrap(), b"external");
}

#[test]
fn delete_rows_across_frozen_band_updates_all_views_and_drops_empty_named_print_areas() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("多窗口.xlsx");
    Workbook::create(&path).unwrap();
    let mut zip = parts(&path);
    let name = "xl/worksheets/sheet1.xml";
    zip.insert(name.into(),r#"<s:worksheet xmlns:s="http://purl.oclc.org/ooxml/spreadsheetml/main"><s:dimension ref="A1:D3"/><s:sheetViews><s:sheetView workbookViewId="0"><s:pane xSplit="1" ySplit="2" state="frozen" topLeftCell="B4" activePane="bottomRight"/><s:selection pane="topRight"/><s:selection pane="bottomRight" activeCell="B4" sqref="B4"/></s:sheetView><s:sheetView workbookViewId="1"><s:pane ySplit="1" state="frozen" topLeftCell="A2"/><s:selection pane="bottomLeft" activeCell="A2" sqref="A2"/></s:sheetView></s:sheetViews><s:sheetData><s:row><s:c r="A1"><s:v>1</s:v></s:c></s:row><s:row/><s:row><s:c r="A3"><s:f>A1+1</s:f><s:v>2</s:v></s:c></s:row></s:sheetData><s:mergeCells count="1"><s:mergeCell ref="A1:B1"/></s:mergeCells></s:worksheet>"#.as_bytes().into());
    let wb = zip.get_mut("xl/workbook.xml").unwrap();
    *wb=String::from_utf8(wb.clone()).unwrap().replace("</sheets>", r#"</sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">工作表1!$A$1:$C$2</definedName><definedName name="_xlnm.Print_Titles" localSheetId="0">工作表1!$1:$2,工作表1!$A:$B</definedName><definedName name="Amount">工作表1!$A$1</definedName></definedNames>"#).into_bytes();
    write_parts(&path, zip);
    let mut b = Workbook::open(&path).unwrap();
    b.delete_rows(0, "A1:A2".parse().unwrap()).unwrap();
    b.save().unwrap();
    formula(&mut b, 0, "A1", "#REF!+1", Some("#REF!"));
    let zip = parts(&path);
    let xml = String::from_utf8_lossy(&zip[name]);
    assert!(
        !xml.contains("ySplit=") && !xml.contains("bottomLeft") && !xml.contains("mergeCells"),
        "{xml}"
    );
    assert!(xml.contains(r#"<s:selection activeCell="A1" sqref="A1"/>"#));
    let main = String::from_utf8_lossy(&zip["xl/workbook.xml"]);
    assert!(
        !main.contains("_xlnm.Print_Area")
            && main.contains("工作表1!$A:$B")
            && main.contains(r#"name="Amount">#REF!"#)
    );
    b.delete_rows(0, "A1".parse().unwrap()).unwrap();
    assert_eq!(b.cell(0, "A1").unwrap(), CellValue::Blank);
    b.set_input(0, "A1", "12").unwrap();
    b.save().unwrap();
    assert_eq!(
        Workbook::open(&path).unwrap().cell(0, "A1").unwrap(),
        CellValue::Number(12.)
    );
}

#[test]
fn insert_column_tracks_cross_sheet_references_edits_and_recovery() {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir().unwrap();
    let path = dir.path().join("报价.xlsx");
    let source = include_bytes!("fixtures/formula-sort-quote.xlsx");
    fs::write(&path, source).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    book.set_number(0, "B4", 3.).unwrap();
    book.set_number(0, "Z2", 10.).unwrap();
    book.set_number(0, "AA2", 5.).unwrap();
    book.set_formula(2, "B1", "SUM('报价'!$Z2:aa$2)+$A$1")
        .unwrap();
    let store = DraftStore::new(dir.path().join("drafts")).unwrap();
    let slot = store.checkpoint_workbook(None, &book).unwrap();
    book.insert_column_left(0, "C2".parse().unwrap()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), source);
    let check = |b: &mut Workbook| {
        assert_eq!(b.cell(0, "C2").unwrap(), CellValue::Blank);
        assert_eq!(b.cell(0, "AA2").unwrap(), CellValue::Number(10.));
        formula(
            b,
            0,
            "E4",
            "ROUND($B4*D4*($I$1+'Rates Q''4'!B$2),2)",
            Some("33"),
        );
        formula(b, 0, "E8", "SUM(E2:E6)", Some("215.5"));
        formula(b, 2, "A1", "'报价'!E2", Some("88"));
        formula(b, 2, "B1", "SUM('报价'!$AA2:ab$2)+$A$1", Some("103"));
    };
    check(&mut book);
    store.checkpoint_workbook(Some(&slot), &book).unwrap();
    let fresh = dir.path().join("copy.xlsx");
    book.save_as(&fresh).unwrap();
    check(&mut Workbook::open(&fresh).unwrap());
    book.undo().unwrap();
    formula(
        &mut book,
        0,
        "D4",
        "ROUND($B4*C4*($H$1+'Rates Q''4'!B$2),2)",
        Some("33"),
    );
    book.redo().unwrap();
    check(&mut book);
    fs::write(&path, "external").unwrap();
    let mut restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut b) = restored.tabs[0].document else {
        panic!()
    };
    check(b);
    assert!(b.save().is_err());
    b.save_as(&dir.path().join("恢复.xlsx")).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"external");
}

#[test]
fn insert_column_preserves_filter_offsets_frozen_views_hidden_rows_and_print_titles() {
    use titora_core::TextFilter;
    let dir = tempdir().unwrap();
    let path = dir.path().join("filter.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut pkg = parts(&path);
    let wb = pkg.get_mut("xl/workbook.xml").unwrap();
    *wb=String::from_utf8(wb.clone()).unwrap().replace("</definedNames>",r#"<definedName name="_xlnm.Print_Titles" localSheetId="0">'Filtered quote'!$A:$C,'Filtered quote'!$1:$2</definedName></definedNames>"#).replace("$A$1:$D$6","$B$1:$D$6").into_bytes();
    let sheet = pkg.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = String::from_utf8(sheet.clone())
        .unwrap()
        .replace("autoFilter ref=\"A1:D6\"", "autoFilter ref=\"B1:D6\"")
        .replace("colId=\"2\"", "colId=\"1\"")
        .replace(
            "<pageMargins",
            r#"<mergeCells count="1"><mergeCell ref="F8:G8"/></mergeCells><pageMargins"#,
        )
        .into_bytes();
    write_parts(&path, pkg);
    let mut book = Workbook::open(&path).unwrap();
    book.set_rows_hidden(0, "D2".parse().unwrap(), true)
        .unwrap();
    book.insert_column_left(0, "C2".parse().unwrap()).unwrap();
    book.save().unwrap();
    let saved = parts(&path);
    let xml = String::from_utf8_lossy(&saved["xl/worksheets/sheet1.xml"]);
    assert!(
        xml.contains(r#"ref="B1:E6""#)
            && xml.contains(r#"colId="2""#)
            && xml.contains(r#"ref="G8:H8""#)
    );
    let main = String::from_utf8_lossy(&saved["xl/workbook.xml"]);
    assert!(main.contains("$A$1:$I$7") && main.contains("$A:$D") && main.contains("$1:$2"));
    let mut reopened = Workbook::open(&path).unwrap();
    let view = reopened.visibility(0).unwrap();
    assert!(view.columns.contains(3) && !view.columns.contains(2) && !view.columns.contains(7));
    assert!(!view.rows.contains(2) && !view.rows.contains(3) && !view.rows.contains(5));
    reopened
        .set_text_filter(0, 4, TextFilter::Clear, true)
        .unwrap();
    let view = reopened.visibility(0).unwrap();
    assert!(!view.rows.contains(2) && !view.rows.contains(5) && view.rows.contains(3));
    reopened
        .insert_column_left(0, "A1".parse().unwrap())
        .unwrap();
    let pane = reopened.frozen_pane(0).unwrap().unwrap();
    assert_eq!(
        (pane.columns, pane.rows, pane.first_column, pane.first_row),
        (2, 1, 3, 2)
    );
    assert_eq!(
        reopened.visibility(0).unwrap().filter.unwrap().to_string(),
        "C1:F6"
    );
}

#[test]
fn insert_column_splits_styled_runs_and_refuses_xfd_data_loss_atomically() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("列宽.xlsx");
    Workbook::create(&path).unwrap();
    let orig = parts(&path);
    let part = "xl/worksheets/sheet1.xml";
    let xml = r#"<s:worksheet xmlns:s="http://purl.oclc.org/ooxml/spreadsheetml/main"><s:sheetFormatPr defaultColWidth="0" defaultRowHeight="15"/><s:cols><s:col min="2" max="16384" width="21" style="0" outlineLevel="1" hidden="1"></s:col></s:cols><s:sheetData><s:row r="1"><s:c r="C1"><s:v>42</s:v></s:c></s:row></s:sheetData></s:worksheet>"#;
    let mut pkg = orig.clone();
    pkg.insert(part.into(), xml.as_bytes().into());
    write_parts(&path, pkg);
    let mut b = Workbook::open(&path).unwrap();
    b.insert_column_left(0, "D1".parse().unwrap()).unwrap();
    assert!(b.visibility(0).unwrap().columns.contains(4));
    assert!(!b.visibility(0).unwrap().columns.contains(5));
    b.save().unwrap();
    let pkg = parts(&path);
    let updated = String::from_utf8_lossy(&pkg[part]);
    for span in [r#"min="2" max="3""#, r#"min="5" max="16384""#] {
        assert!(updated.contains(span), "{updated}");
    }
    assert_eq!(updated.matches(r#"outlineLevel="1""#).count(), 2);
    for source in [
        xml.replace("C1", "XFD1"),
        xml.replace("<s:v>42</s:v>", "<s:f>$XFD$7+1</s:f><s:v>42</s:v>"),
    ] {
        let mut pkg = orig.clone();
        pkg.insert(part.into(), source.into_bytes());
        write_parts(&path, pkg);
        let bytes = fs::read(&path).unwrap();
        let mut b = Workbook::open(&path).unwrap();
        assert!(b.insert_column_left(0, "C1".parse().unwrap()).is_err());
        assert!(!b.can_undo());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independent XLSX, CSV and PDF readers for an edited quote"]
fn insert_column_exports_current_values_and_keeps_the_saved_print_boundary() -> std::io::Result<()>
{
    use titora_core::{CsvDelimiter, SheetPrintOptions, SheetScaling};
    let dir = tempdir()?;
    let src = dir.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&src)?;
    book.insert_column_left(0, "C2".parse()?)?;
    book.set_text(0, "C1", "Adjusted")?;
    book.set_formula(0, "C2", "E2*2")?;
    // An off-page note exercises the workbook's actual saved print area.
    book.set_text(0, "J2", "OFFPAGE")?;
    let pdf = dir.path().join("报价.pdf");
    let options = SheetPrintOptions {
        scaling: SheetScaling::FitWidth,
        ..Default::default()
    };
    book.sheet_print_revision(0).job(options)(&pdf, None, &|| false)?;
    book.csv_export(0)?
        .write(&dir.path().join("报价.csv"), CsvDelimiter::Comma, false)?;
    book.save_as(&dir.path().join("交付.xlsx"))?;
    let checked=Command::new("python3").current_dir(dir.path()).args(["-c",r#"
import csv,openpyxl,subprocess
from pathlib import Path
path=Path('交付.xlsx')
w=openpyxl.load_workbook(path)
s=w.active
assert s['C1'].value=='Adjusted' and s['C2'].value=='=E2*2' and s['I7'].value=='=SUM(E2:E6)'
assert s['J2'].value=='OFFPAGE' and '$A$1:$I$7' in str(s.print_area)
assert s.auto_filter.ref=='A1:E6' and s.auto_filter.filterColumn[0].colId==3 and s.freeze_panes=='B2'
v=openpyxl.load_workbook(path,data_only=True).active
assert v['C2'].value==14 and v['I7'].value==191
with open('报价.csv',encoding='utf-8',newline='') as stream:
    rows=list(csv.reader(stream))
assert rows[1][2:5]==['14','East','7'] and rows[1][9]=='OFFPAGE' and rows[6][8]=='191'
# Locate the two adjacent, unwrapped headings between Item and Qty.
# Poppler can return them as one word when there is no gap at the cell edge.
import xml.etree.ElementTree as ET
page=ET.fromstring(subprocess.check_output(['pdftotext','-bbox','报价.pdf','-']))
boxes=page.findall('.//{*}word')
words={box.text for box in boxes}
assert {'Valve','14','191'}<=words and not words & {'OFFPAGE','WestOnly','ManualOnly'},words
item=next(box for box in boxes if box.text=='Item')
qty=next(box for box in boxes if box.text=='Qty')
heading=sorted((box for box in boxes if float(item.get('xMax'))<float(box.get('xMin'))<float(qty.get('xMin'))
                and abs(float(box.get('yMin'))-float(item.get('yMin')))<1),
               key=lambda box: float(box.get('xMin')))
assert ''.join(box.text for box in heading)=='AdjustedRegion', [box.text for box in heading]
assert openpyxl.load_workbook('报价.xlsx').active['C2'].value=='East'
"#]).output()?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    Ok(())
}

#[test]
fn delete_columns_contracts_cross_sheet_ranges_and_recovers_the_source() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let dir = tempdir()?;
    let path = dir.path().join("报价.xlsx");
    let original = include_bytes!("fixtures/formula-sort-quote.xlsx");
    fs::write(&path, original)?;
    let mut book = Workbook::open(&path)?;
    book.set_number(0, "Z2", 4.)?;
    book.set_number(0, "AA2", 8.)?;
    book.set_number(0, "AC2", 16.)?;
    book.set_formula(2, "B1", "SUM('报价'!$Z$2:ab2)")?;
    book.set_formula(2, "B2", "SUM('报价'!AC2:$aa$2)")?;
    book.set_formula(2, "B3", "SUM('报价'!AA2:$ab$2)")?;
    book.set_formula(2, "B4", "'报价'!$AA$2+B1")?;
    book.delete_columns(0, "AA2:AB5".parse()?)?;
    let check = |book: &mut Workbook| {
        formula(book, 2, "B1", "SUM('报价'!$Z$2:z2)", Some("4"));
        formula(book, 2, "B2", "SUM('报价'!AA2:$aa$2)", Some("16"));
        formula(book, 2, "B3", "SUM('报价'!#REF!)", Some("#REF!"));
        formula(book, 2, "B4", "'报价'!#REF!+B1", Some("#REF!"));
        assert_eq!(book.cell(0, "AA2").unwrap(), CellValue::Number(16.));
    };
    check(&mut book);
    book.undo()?;
    formula(&mut book, 2, "B1", "SUM('报价'!$Z$2:ab2)", Some("12"));
    book.redo()?;
    check(&mut book);
    let store = DraftStore::new(dir.path().join("drafts"))?;
    store.checkpoint_workbook(None, &book)?;
    assert_eq!(fs::read(&path)?, original);
    fs::write(&path, b"external")?;
    let mut session = Session::default().restore_tabs(Some(&store));
    assert!(session.warnings.is_empty());
    let WorkspaceFile::Excel(ref mut restored) = session.tabs[0].document else {
        panic!()
    };
    check(restored);
    let out = dir.path().join("副本.xlsx");
    restored.save_as(&out)?;
    check(&mut Workbook::open(&out)?);
    assert_eq!(fs::read(&path)?, b"external");
    Ok(())
}

#[test]
fn delete_columns_releases_owned_rows_keeps_manual_hides_and_adjusts_frozen_views()
-> std::io::Result<()> {
    use titora_core::TextFilter;
    let dir = tempdir()?;
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut b = Workbook::open(&path)?;
    // Reapply explicitly resolves the imported ambiguous West row into filter ownership.
    b.set_text_filter(0, 3, TextFilter::Reapply, true)?;
    b.set_formula(0, "H8", "SUBTOTAL(109,D2:D6)")?;
    b.delete_columns(0, "A1:C2".parse()?)?;
    formula(&mut b, 0, "E7", "SUM(A2:A6)", Some("191"));
    formula(&mut b, 0, "E8", "SUBTOTAL(109,A2:A6)", Some("110"));
    let view = b.visibility(0)?;
    assert!(view.rows.contains(3) && !view.rows.contains(5));
    assert!(!view.columns.contains(3) && view.columns.contains(1));
    b.save()?;
    let x = parts(&path);
    let sheet = String::from_utf8_lossy(&x["xl/worksheets/sheet1.xml"]);
    assert!(sheet.contains(r#"autoFilter ref="A1:A6""#) && !sheet.contains("filterColumn"));
    assert!(sheet.contains(r#"topLeftCell="A2""#) && sheet.contains(r#"activePane="bottomLeft""#));
    assert!(!sheet.contains("xSplit") && !sheet.contains(r#"pane="topRight""#));
    assert!(String::from_utf8_lossy(&x["xl/workbook.xml"]).contains("$A$1:$E$7"));
    b.delete_columns(0, "A2".parse()?)?;
    b.save()?;
    let x = parts(&path);
    assert!(!String::from_utf8_lossy(&x["xl/workbook.xml"]).contains("_FilterDatabase"));
    assert!(!String::from_utf8_lossy(&x["xl/worksheets/sheet1.xml"]).contains("autoFilter"));
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "requires openpyxl and Poppler for independent deliverable checks"]
fn delete_columns_reopens_all_saved_stages_and_exports_uncommitted_values() -> std::io::Result<()> {
    use titora_core::{CsvDelimiter, SheetPrintOptions};
    let dir = tempdir()?;
    let path = dir.path().join("原件.xlsx");
    let bytes = include_bytes!("fixtures/filtered-quote.xlsx");
    fs::write(&path, bytes)?;
    let mut b = Workbook::open(&path)?;
    b.delete_columns(0, "C2".parse()?)?;
    b.save_as(&dir.path().join("删除地区列.xlsx"))?;
    b.undo()?;
    b.save_as(&dir.path().join("撤销删列.xlsx"))?;
    b.redo()?;
    b.csv_export(0)?.write(
        &dir.path().join("删列后报价.csv"),
        CsvDelimiter::Comma,
        false,
    )?;
    b.sheet_print_revision(0).job(SheetPrintOptions::default())(
        &dir.path().join("删列后报价.pdf"),
        None,
        &|| false,
    )?;
    b.save_as(&dir.path().join("重做删列.xlsx"))?;
    assert_eq!(fs::read(path)?, bytes);
    let script_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let check = Command::new("python3")
        .current_dir(dir.path())
        .args([
            "-c",
            r#"
import sys,openpyxl
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from build_desktop import verify_deleted_column_files
verify_deleted_column_files(Path.cwd())
for name,col in [('删除地区列','C'),('撤销删列','D'),('重做删列','C')]:
    path=Path(name+'.xlsx')
    s=openpyxl.load_workbook(path).active
    total='G7' if col=='C' else 'H7'
    assert s[total].value==f'=SUM({col}2:{col}6)' and s.freeze_panes=='B2'
    assert openpyxl.load_workbook(path,data_only=True).active[total].value==191
"#,
        ])
        .arg(script_dir)
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    Ok(())
}

#[test]
fn delete_columns_moves_surviving_filter_and_preserves_workbook_on_refused_clear()
-> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("filter.xlsx");
    let source = include_bytes!("fixtures/filtered-quote.xlsx");
    fs::write(&path, source)?;
    let mut book = Workbook::open(&path)?;
    book.delete_columns(0, "B1".parse()?)?;
    book.save()?;
    let saved = parts(&path);
    let xml = String::from_utf8_lossy(&saved["xl/worksheets/sheet1.xml"]);
    assert!(xml.contains(r#"autoFilter ref="A1:C6""#) && xml.contains(r#"colId="1""#));
    assert_eq!(book.cell(0, "B2")?, CellValue::Text("East".into()));
    assert!(!book.visibility(0)?.columns.contains(5));
    formula(&mut book, 0, "G7", "SUM(C2:C6)", Some("191"));

    // Imported custom filters have no supported rule for revealing previously excluded rows.
    let mut saved = saved;
    let part = saved.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *part = String::from_utf8_lossy(part)
        .replace(
            "<filters><filter val=\"East\"/></filters>",
            "<customFilters><customFilter operator=\"equal\" val=\"East*\"/></customFilters>",
        )
        .into_bytes();
    write_parts(&path, saved);
    let before = fs::read(&path)?;
    let mut book = Workbook::open(&path)?;
    book.set_number(0, "J3", 42.)?;
    assert!(book.delete_columns(0, "B2".parse()?).is_err());
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(book.cell(0, "B2")?, CellValue::Text("East".into()));
    assert_eq!(book.cell(0, "J3")?, CellValue::Number(42.));
    book.undo()?;
    assert_eq!(book.cell(0, "J3")?, CellValue::Blank);
    Ok(())
}

#[test]
fn conditional_quote_totals_follow_inputs_and_cross_sheet_structural_changes() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let path = dir.path().join("地区报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&path)?;
    book.set_text(1, "L1", "eaST")?;
    let amount = r#"SUMIF('Filtered quote'!$C$2:$C$6,L1,'Filtered quote'!D2)"#;
    let count = r#"COUNTIF('Filtered quote'!C2:C6,"e?S*")"#;
    book.set_formula(1, "L2", amount)?;
    book.set_formula(1, "L3", count)?;
    formula(&mut book, 1, "L2", amount, Some("100"));
    formula(&mut book, 1, "L3", count, Some("4"));
    book.set_number(0, "D2", 17.)?;
    formula(&mut book, 1, "L2", amount, Some("110"));
    book.set_text(1, "L1", "west")?;
    formula(&mut book, 1, "L2", amount, Some("91"));
    book.undo()?;
    formula(&mut book, 1, "L2", amount, Some("110"));
    book.insert_column_left(0, "C2".parse()?)?;
    let shifted = r#"SUMIF('Filtered quote'!$D$2:$D$6,L1,'Filtered quote'!E2)"#;
    formula(&mut book, 1, "L2", shifted, Some("110"));
    book.delete_rows(0, "E2".parse()?)?;
    // Removing a single-cell sum anchor invalidates it even though details remain.
    formula(
        &mut book,
        1,
        "L2",
        r#"SUMIF('Filtered quote'!$D$2:$D$5,L1,'Filtered quote'!#REF!)"#,
        Some("#REF!"),
    );
    book.undo()?;
    book.save()?;
    let mut reopened = Workbook::open(&path)?;
    formula(&mut reopened, 1, "L2", shifted, Some("110"));
    Ok(())
}

#[test]
fn conditional_numeric_text_and_sparse_blank_criteria() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("清单.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut b = Workbook::open(&path)?;
    b.set_text(0, "L1", "A*?")?;
    b.set_text(0, "L2", "A星?")?;
    b.set_text(0, "L3", r#"a"B"#)?;
    b.set_number(0, "M1", 5.)?;
    b.set_text(0, "L4", "005")?;
    b.set_formula(0, "M2", "M1+2")?;
    for (expr, expected) in [
        (r#"COUNTIF(L1:L5,"A~*~?")"#, "1"),
        (r#"COUNTIF(L1:L5,"a?~?")"#, "2"),
        (r#"COUNTIF(L1:L5,"A""B")"#, "1"),
        (r#"COUNTIF(L1:L5,5)"#, "1"),
        (r#"COUNTIF(L1:L5,">4")"#, "0"),
        (r#"SUMIF(M1:M9,">="&M1)"#, "12"),
        (r#"COUNTIF(M1:M9,">"&M1)"#, "1"),
        (r#"SUMIF(L1:L2,"a*",M1:M1)"#, "12"),
        (r#"COUNTIF(L1:L5,"")"#, "1"),
        (r#"COUNTIF(L1:L5,"<>")"#, "4"),
        (r#"COUNTIF(U1:XFD1048576,"")"#, "17158897664"),
        (r#"SUMIF(U1:U1048576,"",M1)"#, "12"),
    ] {
        b.set_formula(0, "S2", expr)?;
        formula(&mut b, 0, "S2", expr, Some(expected));
    }
    let kept = b.cell(0, "S2")?;
    for broken in [
        r#"COUNTIF(L1:L5,"abc)"#,
        r#"COUNTIF(L1:L5,"x",M1)"#,
        "SUMIF(L1:L5,,M1)",
    ] {
        assert!(b.set_formula(0, "S2", broken).is_err());
        assert_eq!(b.cell(0, "S2")?, kept);
    }
    Ok(())
}

#[test]
fn conditional_quote_strings_errors_and_uncomputed_amounts_stay_distinct() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let src = tmp.path().join("输入.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut b = Workbook::open(&src)?;
    b.set_text(0, "L2", "SUBTOTAL(A1)")?;
    b.set_formula(0, "M2", r#"COUNTIF(L2:L4,"SUBTOTAL(A1)")"#)?;
    b.set_formula(0, "M4", "SUBTOTAL(109,M2:M3)")?;
    formula(&mut b, 0, "M4", "SUBTOTAL(109,M2:M3)", Some("1"));
    b.set_formula(0, "N3", "#REF!")?;
    b.set_formula(0, "N2", "1+1")?;
    b.set_formula(0, "P1", r#"SUMIF(L2:L4,"SUBTOTAL(A1)",N2:N4)"#)?;
    formula(
        &mut b,
        0,
        "P1",
        r#"SUMIF(L2:L4,"SUBTOTAL(A1)",N2:N4)"#,
        Some("2"),
    );
    b.set_formula(0, "P2", r##"COUNTIF(N2:N4,"#REF!")"##)?;
    formula(&mut b, 0, "P2", r##"COUNTIF(N2:N4,"#REF!")"##, Some("1"));
    b.set_text(0, "L3", "SUBTOTAL(A1)")?;
    formula(
        &mut b,
        0,
        "P1",
        r#"SUMIF(L2:L4,"SUBTOTAL(A1)",N2:N4)"#,
        Some("#REF!"),
    );
    b.set_formula(0, "P3", "COUNTIF(D2:D6,N3)")?;
    formula(&mut b, 0, "P3", "COUNTIF(D2:D6,N3)", Some("#REF!"));
    b.set_formula(0, "N3", "1/0")?;
    formula(
        &mut b,
        0,
        "P1",
        r#"SUMIF(L2:L4,"SUBTOTAL(A1)",N2:N4)"#,
        Some("#DIV/0!"),
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independent openpyxl, CSV, and Poppler checks on the current quote revision"]
fn conditional_quote_file_deliverables_match_the_editor_revision() -> std::io::Result<()> {
    use titora_core::{CsvDelimiter, SheetPrintOptions};
    let dir = tempdir()?;
    let src = dir.path().join("原始报价.xlsx");
    let bytes = include_bytes!("fixtures/filtered-quote.xlsx");
    fs::write(&src, bytes)?;
    let mut b = Workbook::open(&src)?;
    b.set_formula(0, "E2", r#"SUMIF(C2:C6,"East",D2:D6)"#)?;
    b.set_formula(0, "G2", r#"COUNTIF(C2:C6,"e*")"#)?;
    b.save_as(&dir.path().join("东区统计.xlsx"))?;
    b.set_number(0, "D2", 17.)?;
    b.csv_export(0)?.write(
        &dir.path().join("改量后统计.csv"),
        CsvDelimiter::Comma,
        false,
    )?;
    b.sheet_print_revision(0).job(SheetPrintOptions::default())(
        &dir.path().join("改量后统计.pdf"),
        None,
        &|| false,
    )?;
    b.save_as(&dir.path().join("改量后统计.xlsx"))?;
    b.undo()?;
    b.save_as(&dir.path().join("撤销改量.xlsx"))?;
    assert_eq!(fs::read(src)?, bytes);
    let checks = Command::new("python3")
        .current_dir(dir.path())
        .args([
            "-c",
            r#"
import sys
from pathlib import Path
from openpyxl import load_workbook
sys.path.insert(0,sys.argv[1])
from build_desktop import verify_conditional_files
verify_conditional_files(Path.cwd())
for stage,amount,total in [('东区统计',100,191),('改量后统计',110,201),('撤销改量',100,191)]:
    p=Path(stage+'.xlsx')
    s=load_workbook(p,data_only=True).active
    lines=[(s[f'C{i}'].value,s[f'D{i}'].value) for i in range(2,7)]
    assert s['E2'].value==sum(n for region,n in lines if region=='East')==amount
    assert s['G2'].value==sum(region.lower().startswith('e') for region,_ in lines)==4
    assert s['H7'].value==sum(n for _,n in lines)==total
    assert load_workbook(p).active['E2'].value=='=SUMIF(C2:C6,"East",D2:D6)'
"#,
        ])
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts"))
        .output()?;
    assert!(
        checks.status.success(),
        "{}",
        String::from_utf8_lossy(&checks.stderr)
    );
    Ok(())
}

#[test]
fn one_cell_edit_session_undoes_the_entire_typed_amount() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&path)?;
    book.set_formula(0, "E2", r#"SUMIF(C2:C6,"East",D2:D6)"#)?;
    book.set_editor_input(0, "D2", "1", 12)?;
    book.set_editor_input(0, "D2", "17", 12)?;
    book.save()?;
    book.undo()?;
    assert_eq!(book.cell(0, "D2")?, CellValue::Number(7.0));
    book.redo()?;
    assert_eq!(book.cell(0, "D2")?, CellValue::Number(17.0));
    book.set_editor_input(0, "D2", "3", 13)?;
    book.set_editor_input(0, "D2", "32", 13)?;
    book.finish_cell_input();
    book.set_editor_input(0, "D2", "45", 13)?;
    book.undo()?;
    assert_eq!(book.cell(0, "D2")?, CellValue::Number(32.0));
    book.undo()?;
    assert_eq!(book.cell(0, "D2")?, CellValue::Number(17.0));
    book.set_editor_input(0, "D2", "12", 14)?;
    book.set_editor_input(0, "D2", "17", 14)?;
    book.undo()?;
    assert_eq!(book.cell(0, "D2")?, CellValue::Number(7.0));
    Ok(())
}

#[test]
fn alternating_detail_and_summary_sheets_refresh_after_edits_undo_and_save() {
    let d = tempdir().unwrap();
    let src = d.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/print-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&src).unwrap();
    let verify = |b: &mut Workbook, amount: &str, total: &str| {
        for _ in 0..2 {
            formula(b, 0, "G4", "E4*F4", Some(amount));
            formula(b, 1, "B1", "'华东, Q''4'!$G$29", Some(total));
            formula(b, 0, "G29", "SUM(G4:G28)", Some(total));
        }
    };
    verify(&mut book, "2700.5", "8100.5");
    book.set_number(0, "E4", 4.).unwrap();
    verify(&mut book, "5401", "10801");
    book.set_number(0, "F4", 1250.25).unwrap();
    verify(&mut book, "5001", "10401");
    book.undo().unwrap();
    verify(&mut book, "5401", "10801");
    book.redo().unwrap();
    verify(&mut book, "5001", "10401");
    book.save().unwrap();
    verify(&mut Workbook::open(&src).unwrap(), "5001", "10401");
}

#[test]
fn csv_review_tracks_nonempty_hidden_cells_across_edit_undo_and_visibility_changes() {
    let d = tempdir().unwrap();
    let path = d.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&path).unwrap();
    assert_eq!(
        book.csv_visibility(0, || true).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    let initial = book.csv_visibility(0, || false).unwrap();
    assert_eq!(initial.hidden_values(), 20);
    let notes = initial.describe("Filtered quote");
    for detail in [
        "仅行隐藏 8 格",
        "仅列隐藏 8 格",
        "行列均隐藏 4 格",
        "筛选条件",
    ] {
        assert!(notes.contains(detail), "{notes}");
    }
    book.paste_values(0, "B3".parse().unwrap(), "").unwrap();
    assert_eq!(
        book.csv_visibility(0, || false).unwrap().hidden_values(),
        19
    );
    book.set_text(0, "B20", "新增").unwrap();
    assert_eq!(
        book.csv_visibility(0, || false).unwrap().hidden_values(),
        20
    );
    book.undo().unwrap();
    assert_eq!(
        book.csv_visibility(0, || false).unwrap().hidden_values(),
        19
    );
    book.undo().unwrap();
    assert_eq!(book.csv_visibility(0, || false).unwrap(), initial);
    book.set_columns_hidden(0, "B1:B1".parse().unwrap(), false)
        .unwrap();
    assert_eq!(
        book.csv_visibility(0, || false).unwrap().hidden_values(),
        16
    );
    book.undo().unwrap();
    assert_eq!(book.csv_visibility(0, || false).unwrap(), initial);
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn print_review_deduplicates_overlapping_areas_and_repeating_title_cells() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("分区报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut package = parts(&path);
    let xml = String::from_utf8(package["xl/workbook.xml"].clone()).unwrap()
        .replace("$A$1:$H$7", "$A$2:$D$4,'Filtered quote'!$A$3:$D$6")
        .replace("</definedNames>", r#"<definedName name="_xlnm.Print_Titles" localSheetId="0">'Filtered quote'!$1:$1</definedName></definedNames>"#);
    package.insert("xl/workbook.xml".into(), xml.into_bytes());
    write_parts(&path, package);
    let book = Workbook::open(&path)?;
    let (pages, scope) = book.sheet_print_revision(0).write(
        Default::default(),
        &dir.path().join("分区.pdf"),
        None,
        &|| false,
    )?;
    assert!(pages >= 2 && scope.needs_review);
    for expected in [
        "A2:D4、A3:D6",
        "重复标题行 1–1",
        "隐藏行列中有 12 个有值单元格",
        "范围外另有 12 个有值单元格",
    ] {
        assert!(
            scope.description.contains(expected),
            "{}",
            scope.description
        );
    }
    Ok(())
}

#[test]
fn multi_criteria_ranges_align_by_offset_and_follow_structural_edits() -> std::io::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut b = Workbook::open(&src)?;
    b.set_text(1, "K7", "open")?;
    b.set_text(1, "K8", "Open")?;
    b.set_text(1, "K9", "closed")?;
    b.set_text(1, "K10", "open")?;
    b.set_formula(0, "M2", "D2*10")?;
    b.set_formula(0, "M5", "D5*10")?;
    let expr = r#"SUMIFS('Filtered quote'!M2:M6,'Filtered quote'!C2:C6,"e?st",K7:K11,"op*")"#;
    b.set_formula(1, "M7", expr)?;
    formula(&mut b, 1, "M7", expr, Some("880"));
    b.set_input(1, "K10", "closed")?;
    formula(&mut b, 1, "M7", expr, Some("70"));
    b.set_number(0, "D2", 17.)?;
    formula(&mut b, 1, "M7", expr, Some("170"));
    b.insert_column_left(0, "C2".parse()?)?;
    let shifted = expr.replace("M2:M6", "N2:N6").replace("C2:C6", "D2:D6");
    formula(&mut b, 1, "M7", &shifted, Some("170"));
    b.undo()?;
    b.save()?;
    formula(&mut Workbook::open(&src)?, 1, "M7", expr, Some("170"));
    Ok(())
}

#[test]
fn multi_criteria_rectangles_count_sparse_blanks_once_and_validate_dimensions()
-> std::io::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("多条件.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut b = Workbook::open(&src)?;
    b.set_text(0, "L1", "x")?;
    b.set_text(0, "M2", "x")?;
    b.set_text(0, "O1", "x")?;
    b.set_number(0, "P2", 0.)?;
    b.set_number(0, "Q1", 19.)?;
    b.set_formula(0, "R2", "Q1+1")?;
    for (expr, expected) in [
        (r#"COUNTIFS(L1:M2,"x",O1:P2,"x")"#, "1"),
        (r#"SUMIFS(Q1:R2,L1:M2,"x",O1:P2,U1)"#, "20"),
        (r#"COUNTIFS(L1:M1048576,"",O1:P1048576,"")"#, "2097150"),
        (r#"COUNTIFS(L1:M2,"x",O1:P2,"missing")"#, "0"),
        (r#"SUMIFS(Q1:R2,L1:M2,"x",O1:P2,">"&Q1)"#, "0"),
    ] {
        b.set_formula(0, "S2", expr)?;
        formula(&mut b, 0, "S2", expr, Some(expected));
    }
    b.set_text(0, "P1", "also occupied")?;
    let blanks = r#"COUNTIFS(L1:M1048576,"",O1:P1048576,"")"#;
    b.set_formula(0, "S2", blanks)?;
    formula(&mut b, 0, "S2", blanks, Some("2097149"));
    let pairs = vec![r#"L1,"x""#; 127].join(",");
    let limit = format!("COUNTIFS({pairs})");
    b.set_formula(0, "S2", &limit)?;
    formula(&mut b, 0, "S2", &limit, Some("1"));
    for bad in [
        "COUNTIFS()",
        "COUNTIFS(L1)",
        "SUMIFS(Q1)",
        "COUNTIFS(L1,1,M1)",
        "COUNTIFS(L1:M1,1,O1:O2,2)",
        "SUMIFS(Q1:R2,L1,1)",
        &format!("COUNTIFS({pairs},L1,1)"),
    ] {
        assert!(b.set_formula(0, "S2", bad).is_err(), "{bad}");
        formula(&mut b, 0, "S2", &limit, Some("1"));
    }
    Ok(())
}

#[test]
fn multi_criteria_quote_draft_preserves_booleans_and_forwards_matched_reference_errors()
-> std::io::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("项目报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut package = parts(&src);
    let sheet = package.get_mut("xl/worksheets/sheet1.xml").unwrap();
    let xml = std::str::from_utf8(sheet).unwrap().replace(
        r#"<c r="D2"><v>7</v></c>"#,
        r#"<c r="D2" t="b"><v>1</v></c>"#,
    );
    *sheet = xml.into_bytes();
    write_parts(&src, package);
    let mut b = Workbook::open(&src)?;
    assert_eq!(b.cell(0, "D2")?, CellValue::Boolean(true));
    b.set_formula(0, "D3", "#REF!")?;
    let sum = r#"SUMIFS(D2:D6,C2:C6,"East",A2:A6,"<>Bolt")"#;
    b.set_formula(0, "M2", sum)?;
    formula(&mut b, 0, "M2", sum, Some("91"));
    let mean = r#"ROUND(AVERAGEIFS(D2:D6,C2:C6,"East",A2:A6,"<>Bolt"),2)"#;
    b.set_formula(0, "O2", mean)?;
    formula(&mut b, 0, "O2", mean, Some("30.33"));
    let single = r#"AVERAGEIF(C2:C6,"East",D2)"#;
    b.set_formula(0, "P2", single)?;
    formula(&mut b, 0, "P2", single, Some("31"));
    let store = titora_core::DraftStore::new(dir.path().join("草稿"))?;
    let draft = store.checkpoint_workbook(None, &b)?;
    let session = titora_core::Session {
        tabs: vec![titora_core::SavedTab {
            path: b.path().to_owned(),
            draft: Some(draft),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    assert_eq!(restored.tabs.len(), 1);
    assert!(restored.tabs[0].draft.is_some());
    let titora_core::WorkspaceFile::Excel(book) = &mut restored.tabs[0].document else {
        panic!("expected a workbook draft")
    };
    formula(book, 0, "M2", sum, Some("91"));
    formula(book, 0, "O2", mean, Some("30.33"));
    book.set_text(0, "C3", "East")?;
    formula(book, 0, "M2", sum, Some("#REF!"));
    formula(book, 0, "O2", mean, Some("#REF!"));
    book.undo()?;
    formula(book, 0, "M2", sum, Some("91"));
    formula(book, 0, "P2", single, Some("31"));
    book.delete_columns(0, "C2".parse()?)?;
    let deleted = r#"SUMIFS(C2:C6,#REF!,"East",A2:A6,"<>Bolt")"#;
    formula(book, 0, "L2", deleted, Some("#REF!"));
    Ok(())
}

#[test]
fn stacked_column_filters_preserve_other_fields_drafts_and_manual_rows() -> std::io::Result<()> {
    use titora_core::{DraftStore, SavedTab, Session, TextFilter, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("项目报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&src)?;
    let rows = |b: &mut Workbook| -> std::io::Result<Vec<usize>> {
        let v = b.visibility(0)?;
        Ok((2..=6).filter(|r| v.rows.contains(*r)).collect())
    };
    for (addr, value) in [
        ("A1", "Status"),
        ("A2", "Open"),
        ("A3", "Open"),
        ("A4", "Review"),
        ("A5", "Open"),
        ("A6", "Review"),
    ] {
        book.set_text(0, addr, value)?;
    }
    book.set_formula(0, "H8", "SUBTOTAL(109,D2:D6)")?;
    book.set_text_filter(0, 1, TextFilter::Equals("open".into()), true)?;
    assert_eq!(rows(&mut book)?, [2]);
    assert_eq!(
        book.text_filter_options(0, 3)?
            .selected
            .into_iter()
            .collect::<Vec<_>>(),
        ["East"]
    );
    formula(&mut book, 0, "H8", "SUBTOTAL(109,D2:D6)", Some("7"));
    let store = DraftStore::new(dir.path().join("drafts"))?;
    let draft = store.checkpoint_workbook(None, &book)?;
    let session = Session {
        tabs: vec![SavedTab {
            path: book.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(
        restored.warnings.is_empty()
            && restored.tabs.len() == 1
            && restored.tabs[0].draft.is_some()
    );
    let WorkspaceFile::Excel(book) = &mut restored.tabs[0].document else {
        panic!("expected a workbook draft")
    };
    assert_eq!(rows(book)?, [2]);
    let saved = dir.path().join("两列.xlsx");
    book.save_as(&saved)?;
    let mut book = Workbook::open(&saved)?;
    book.set_text_filter(0, 3, TextFilter::Clear, false)?;
    assert_eq!(rows(&mut book)?, [2, 3]);
    book.undo()?;
    assert_eq!(rows(&mut book)?, [2]);
    // A row hidden both by the user and by the combined conditions stays filtered when shown.
    book.set_rows_hidden(0, "A4".parse()?, true)?;
    book.set_rows_hidden(0, "A4".parse()?, false)?;
    assert_eq!(rows(&mut book)?, [2]);
    book.set_text(0, "A4", "OPEN")?;
    book.set_text_filter(0, 1, TextFilter::Reapply, false)?;
    assert_eq!(rows(&mut book)?, [2, 4]);
    formula(&mut book, 0, "H8", "SUBTOTAL(109,D2:D6)", Some("10"));
    book.set_text_filter(0, 1, TextFilter::Clear, false)?;
    assert_eq!(rows(&mut book)?, [2, 4, 6]);
    // Removing two active fields in one edit must clear both before shifting column offsets.
    let mut structural = Workbook::open(&saved)?;
    structural.delete_columns(0, "A1:C1".parse()?)?;
    assert_eq!(rows(&mut structural)?, [2, 3, 4, 6]);
    assert!(!structural.visibility(0)?.filter_criteria);
    structural.undo()?;
    assert_eq!(rows(&mut structural)?, [2]);
    structural.delete_columns(0, "A1".parse()?)?;
    assert_eq!(rows(&mut structural)?, [2, 4, 6]);
    assert!(
        structural
            .text_filter_options(0, 2)?
            .selected
            .contains("East")
    );
    Ok(())
}

#[test]
fn imported_stacked_filters_keep_ambiguous_hides_and_reject_advanced_siblings_atomically()
-> std::io::Result<()> {
    use titora_core::TextFilter;
    let dir = tempdir()?;
    let src = dir.path().join("导入.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let part = "xl/worksheets/sheet1.xml";
    let mut files = parts(&src);
    let xml=String::from_utf8(files[part].clone()).unwrap().replace("</autoFilter>",r#"<filterColumn colId="0"><filters><filter val="Valve"/><filter val="Sensor"/></filters></filterColumn></autoFilter>"#)
      .replace(r#"<row r="4""#,r#"<row hidden="1" r="4""#);
    files.insert(part.into(), xml.as_bytes().to_vec());
    write_parts(&src, files.clone());
    let mut b = Workbook::open(&src)?;
    assert!(b.text_filter_options(0, 1)?.selected.contains("Sensor"));
    b.set_text_filter(0, 1, TextFilter::Clear, false)?;
    assert!(!b.visibility(0)?.rows.contains(4));
    b.set_text_filter(0, 3, TextFilter::Reapply, true)?;
    assert!(b.visibility(0)?.rows.contains(4));
    // A third advanced condition on the sheet must never be silently lost.
    for sibling in [
        r#"<filterColumn colId="1"><customFilters/></filterColumn>"#,
        r#"<filterColumn colId="0"><filters blank="1"/></filterColumn>"#,
    ] {
        files.insert(
            part.into(),
            xml.replace("</autoFilter>", &format!("{sibling}</autoFilter>"))
                .into_bytes(),
        );
        write_parts(&src, files.clone());
        let before = fs::read(&src)?;
        let mut b = Workbook::open(&src)?;
        assert!(b.set_text_filter(0, 3, TextFilter::Clear, true).is_err());
        assert!(!b.can_undo());
        assert_eq!(fs::read(&src)?, before);
    }
    Ok(())
}

#[test]
fn sparse_stacked_blank_filters_include_unsaved_cells_and_manual_row_ownership()
-> std::io::Result<()> {
    use titora_core::TextFilter;
    let dir = tempdir()?;
    let path = dir.path().join("稀疏.xlsx");
    Workbook::create(&path)?;
    let mut files = parts(&path);
    files.insert("xl/worksheets/sheet1.xml".into(),br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/><autoFilter ref="C2:D1048576"/></worksheet>"#.to_vec());
    write_parts(&path, files);
    let mut b = Workbook::open(&path)?;
    b.set_text(0, "D1000000", "Open")?;
    b.set_text(0, "C444", "East")?;
    b.set_rows_hidden(0, "C4000".parse()?, true)?;
    b.set_text_filter(0, 3, TextFilter::Blank, false)?;
    b.set_text_filter(0, 4, TextFilter::Blank, false)?;
    let v = b.visibility(0)?;
    for n in [444, 4000, 1000000] {
        assert!(!v.rows.contains(n));
    }
    assert!(v.rows.contains(1048576));
    b.set_text_filter(0, 3, TextFilter::Clear, false)?;
    assert!(b.visibility(0)?.rows.contains(444));
    b.save()?;
    let mut b = Workbook::open(&path)?;
    b.set_text_filter(0, 4, TextFilter::Clear, false)?;
    let v = b.visibility(0)?;
    assert!(v.rows.contains(1000000) && !v.rows.contains(4000));
    Ok(())
}

#[test]
fn column_filter_button_settings_survive_a_clear_and_can_be_reused_after_opening()
-> std::io::Result<()> {
    use titora_core::TextFilter;
    let dir = tempdir()?;
    let path = dir.path().join("筛选按钮.xlsx");
    fs::write(&path, include_bytes!("fixtures/project-filter-quote.xlsx"))?;
    let mut b = Workbook::open(&path)?;
    b.set_text_filter(0, 3, TextFilter::Clear, true)?;
    b.save()?;
    let mut b = Workbook::open(&path)?;
    assert!(!b.visibility(0)?.filter_criteria);
    b.set_text_filter(0, 3, TextFilter::Equals("West".into()), false)?;
    b.set_text_filter(0, 2, TextFilter::Equals("Open".into()), false)?;
    b.save()?;
    let contents = parts(&path);
    let sheet = std::str::from_utf8(&contents["xl/worksheets/sheet1.xml"]).unwrap();
    assert_eq!(sheet.matches("<filterColumn ").count(), 2);
    assert!(sheet.contains(r#"colId="2" hiddenButton="0" showButton="1""#));
    assert!(sheet.rfind("</filterColumn>").unwrap() < sheet.find("<sortState").unwrap());
    let mut b = Workbook::open(&path)?;
    b.delete_columns(0, "C1".parse()?)?;
    let v = b.visibility(0)?;
    assert_eq!(v.filter_columns.len(), 1);
    assert_eq!(v.filter_columns[0].0, Some(2));
    assert!(v.rows.contains(2) && v.rows.contains(3) && !v.rows.contains(4) && !v.rows.contains(5));
    Ok(())
}

#[test]
fn numeric_quote_filters_use_current_formulas_and_round_trip_boundaries() -> std::io::Result<()> {
    use titora_core::TextFilter;
    let dir = tempdir()?;
    let src = dir.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/project-filter-quote.xlsx"))?;
    let mut book = Workbook::open(&src)?;
    let rows = |book: &mut Workbook| -> std::io::Result<Vec<usize>> {
        let view = book.visibility(0)?;
        Ok((2..=6).filter(|r| view.rows.contains(*r)).collect())
    };
    assert!(book.text_filter_options(0, 4)?.numeric);
    book.set_number(0, "E2", -0.5)?;
    book.set_formula(0, "D2", "E2*2")?;
    book.set_number(0, "D4", 0.)?;
    for (condition, expected) in [
        ("<-1", vec![]),
        ("<=-1", vec![2]),
        ("0", vec![4]),
        ("<>0", vec![2, 6]),
        (">=0 && <9", vec![4]),
        (">0 || <=-1", vec![2, 6]),
    ] {
        book.set_text_filter(0, 4, TextFilter::Number(condition.into()), false)?;
        assert_eq!(rows(&mut book)?, expected, "{condition}");
    }
    let store = titora_core::DraftStore::new(dir.path().join("drafts"))?;
    let draft = store.checkpoint_workbook(None, &book)?;
    let session = titora_core::Session {
        tabs: vec![titora_core::SavedTab {
            path: book.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    };
    let mut recovered = session.restore_tabs(Some(&store));
    assert!(
        recovered.warnings.is_empty()
            && recovered.tabs.len() == 1
            && recovered.tabs[0].draft.is_some()
    );
    let titora_core::WorkspaceFile::Excel(book) = &mut recovered.tabs[0].document else {
        panic!("missing workbook draft")
    };
    assert_eq!(
        book.text_filter_options(0, 4)?.comparison.as_deref(),
        Some(">0 || <=-1")
    );
    assert_eq!(rows(book)?, [2, 6]);
    book.save()?;
    let mut book = Workbook::open(&src)?;
    assert_eq!(
        book.text_filter_options(0, 4)?.comparison.as_deref(),
        Some(">0 || <=-1")
    );
    assert!(
        book.visibility(0)?
            .filter_columns
            .contains(&(Some(4), ">0 || <=-1".into()))
    );
    for input in [
        "",
        ">=NaN",
        "<inf",
        "1e9999",
        ">0 &&",
        ">0 && <5 || =9",
        "0 || 1 || 2",
    ] {
        assert!(
            book.set_text_filter(0, 4, TextFilter::Number(input.into()), true)
                .is_err(),
            "{input}"
        );
        assert!(!book.can_undo());
    }
    book.set_number(0, "E2", 0.)?;
    assert_eq!(rows(&mut book)?, [2, 6]);
    book.set_text_filter(0, 4, TextFilter::Reapply, false)?;
    assert_eq!(rows(&mut book)?, [6]);
    book.undo()?;
    assert_eq!(rows(&mut book)?, [2, 6]);
    book.redo()?;
    book.set_text_filter(0, 4, TextFilter::Clear, true)?;
    assert_eq!(rows(&mut book)?, [2, 4, 6]);
    Ok(())
}

#[test]
fn number_filters_keep_text_numbers_and_unknown_formula_results_distinct() -> std::io::Result<()> {
    use titora_core::TextFilter;
    let dir = tempdir()?;
    let path = dir.path().join("混合.xlsx");
    Workbook::create(&path)?;
    let mut files = parts(&path);
    let part = "xl/worksheets/sheet1.xml";
    let xml = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
        <row r="2"><c r="C2"><v>0</v></c></row>
        <row r="3"><c r="C3" t="inlineStr"><is><t>0</t></is></c></row>
        <row r="4"><c r="C4" t="b"><v>0</v></c></row>
        <row r="5"><c r="C5" t="str"><f>TEXT(0,"0")</f><v>0</v></c></row>
        <row r="6"><c r="C6" t="e"><v>#VALUE!</v></c></row>
        </sheetData><autoFilter ref="B1:C7"><filterColumn colId="1" showButton="1"><customFilters><customFilter val="0"/></customFilters></filterColumn></autoFilter></worksheet>"#;
    files.insert(part.into(), xml.as_bytes().to_vec());
    write_parts(&path, files.clone());
    let mut b = Workbook::open(&path)?;
    b.set_text_filter(0, 3, TextFilter::Reapply, true)?;
    let v = b.visibility(0)?;
    assert_eq!(
        (2..=7).filter(|r| v.rows.contains(*r)).collect::<Vec<_>>(),
        [2]
    );
    b.save()?;
    assert!(String::from_utf8_lossy(&parts(&path)[part]).contains(r#"<customFilter val="0"/>"#));
    files.insert(
        part.into(),
        xml.replacen(
            "<c r=\"C2\"><v>0</v>",
            "<c r=\"C2\"><f>NOTSUPPORTED(1)</f><v>0</v>",
            1,
        )
        .into_bytes(),
    );
    write_parts(&path, files);
    let mut b = Workbook::open(&path)?;
    b.set_number(0, "B2", 4.)?;
    assert!(
        b.set_text_filter(0, 3, TextFilter::Reapply, true)
            .unwrap_err()
            .to_string()
            .contains("C2")
    );
    assert!(b.visibility(0)?.rows.contains(7));
    Ok(())
}

#[test]
fn creating_a_filter_area_keeps_untouched_parts_and_cached_foreign_formulas() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let src = dir.path().join("原始.xlsx");
    fs::write(&src, include_bytes!("fixtures/quote.xlsx"))?;
    let main = "xl/workbook.xml";
    let part = "xl/worksheets/sheet1.xml";
    let mut original = parts(&src);
    let xml = String::from_utf8(original[part].clone())
        .unwrap()
        .replace("SUM(D2:D3)", "FOREIGN_TOTAL(D2:D3)");
    original.insert(part.into(), xml.into_bytes());
    write_parts(&src, original.clone());
    let mut book = Workbook::open(&src)?;
    let area = "B1:D3".parse()?;
    assert!(book.create_filter_area(0, "B1:D1".parse()?).is_err());
    assert!(!book.can_undo());
    assert!(book.create_filter_area(0, area)?);
    assert!(!book.create_filter_area(0, area)?);
    assert!(book.create_filter_area(0, "A1:B3".parse()?).is_err());
    let out = dir.path().join("选区.xlsx");
    book.save_as(&out)?;
    let saved = parts(&out);
    assert_eq!(saved.len(), original.len());
    for (key, bytes) in &original {
        if key == main {
            let xml = std::str::from_utf8(&saved[key]).unwrap();
            assert_eq!(xml.matches("_xlnm._FilterDatabase").count(), 1);
            assert!(xml.contains("!$B$1:$D$3") && xml.contains("_xlnm.Print_Area"));
        } else if key == part {
            assert_eq!(
                String::from_utf8_lossy(&saved[key])
                    .replace(r#"<autoFilter ref="B1:D3"/>"#, "")
                    .as_bytes(),
                bytes
            );
        } else {
            assert_eq!(&saved[key], bytes, "{key}");
        }
    }
    assert_eq!(Workbook::open(&out)?.visibility(0)?.filter, Some(area));
    book.undo()?;
    assert!(book.visibility(0)?.filter.is_none());
    let undo = dir.path().join("撤销.xlsx");
    book.save_as(&undo)?;
    assert_eq!(parts(&undo), original);
    book.redo()?;
    assert_eq!(book.visibility(0)?.filter, Some(area));
    Ok(())
}

#[test]
fn new_filter_area_recovers_manual_bands_and_offsets_before_and_after_save() -> std::io::Result<()>
{
    use titora_core::{DraftStore, SavedTab, Session, TextFilter, WorkspaceFile};
    let dir = tempdir()?;
    let src = dir.path().join("手动显隐.xlsx");
    Workbook::create(&src)?;
    let mut book = Workbook::open(&src)?;
    for n in 3..=9 {
        book.set_number(0, &format!("E{n}"), n as f64)?;
    }
    book.set_rows_hidden(0, "A5:A7".parse()?, true)?;
    let area = "C2:E6".parse()?;
    book.create_filter_area(0, area)?;
    book.set_rows_hidden(0, "A5".parse()?, false)?;
    book.set_text_filter(0, 5, TextFilter::Number(">=4".into()), false)?;
    let store = DraftStore::new(dir.path().join("drafts"))?;
    let draft = store.checkpoint_workbook(None, &book)?;
    let session = Session {
        tabs: vec![SavedTab {
            path: book.path().into(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    };
    let mut restored = session.restore_tabs(Some(&store));
    assert!(
        restored.warnings.is_empty()
            && restored.tabs.len() == 1
            && restored.tabs[0].draft.is_some()
    );
    let WorkspaceFile::Excel(book) = &mut restored.tabs[0].document else {
        panic!()
    };
    let visible = |b: &mut Workbook| -> std::io::Result<Vec<usize>> {
        let v = b.visibility(0)?;
        Ok((3..=8).filter(|n| v.rows.contains(*n)).collect())
    };
    assert_eq!(visible(book)?, [4, 5, 8]);
    book.save()?;
    let mut book = Workbook::open(&src)?;
    assert_eq!(book.visibility(0)?.filter, Some(area));
    assert_eq!(visible(&mut book)?, [4, 5, 8]);
    book.set_text_filter(0, 5, TextFilter::Clear, true)?;
    assert_eq!(visible(&mut book)?, [3, 4, 5, 8]);
    book.insert_column_left(0, "C2".parse()?)?;
    book.save()?;
    let pkg = parts(&src);
    assert!(String::from_utf8_lossy(&pkg["xl/workbook.xml"]).contains("!$D$2:$F$6"));
    assert_eq!(
        Workbook::open(&src)?.visibility(0)?.filter,
        Some("D2:F6".parse()?)
    );
    Ok(())
}

#[test]
fn prefixed_filter_areas_respect_schema_order_and_existing_names() -> std::io::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("前缀.xlsx");
    fs::write(&src, include_bytes!("fixtures/quote.xlsx"))?;
    let mut pkg = parts(&src);
    let part = "xl/worksheets/sheet1.xml";
    let main = "xl/workbook.xml";
    let sheet = r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData/><x:scenarios/><x:mergeCells count="1"><x:mergeCell ref="F1:G1"/></x:mergeCells></x:worksheet>"#;
    pkg.insert(part.into(), sheet.as_bytes().into());
    let workbook = String::from_utf8(pkg[main].clone())
        .unwrap()
        .replace("客户报价", "Client O'Brien &amp; Co");
    let start = workbook.find("<definedNames>").unwrap();
    let end = workbook.find("</definedNames>").unwrap() + "</definedNames>".len();
    for block in [
        "",
        r#"<q:definedNames xmlns:q="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#,
        "<definedNames/>",
    ] {
        let mut xml = workbook.clone();
        xml.replace_range(start..end, block);
        pkg.insert(main.into(), xml.as_bytes().to_vec());
        write_parts(&src, pkg.clone());
        let mut b = Workbook::open(&src)?;
        let range = "AA2:AB9".parse()?;
        b.create_filter_area(0, range)?;
        b.create_filter_area(1, "B3:D4".parse()?)?;
        b.save()?;
        let result = parts(&src);
        let w = String::from_utf8_lossy(&result[main]);
        let s = String::from_utf8_lossy(&result[part]);
        assert!(s.contains(r#"<x:scenarios/><x:autoFilter ref="AA2:AB9"/><x:mergeCells"#));
        assert!(w.find("definedNames").unwrap() < w.find("<calcPr").unwrap());
        assert_eq!(w.matches("_xlnm._FilterDatabase").count(), 2);
        assert!(
            quick_xml::escape::unescape(&w)
                .unwrap()
                .contains("'Client O''Brien & Co'!$AA$2:$AB$9")
        );
        assert_eq!(
            Workbook::open(&src)?.visibility(1)?.filter,
            Some("B3:D4".parse()?)
        );
    }
    for suffix in [
        r#"<x:autoFilter ref="invalid"/>"#,
        r#"<x:tableParts count="1"/>"#,
        r#"<x:sheetProtection sheet="1"/>"#,
    ] {
        pkg.insert(
            part.into(),
            sheet.replace("<x:scenarios/>", suffix).into_bytes(),
        );
        write_parts(&src, pkg.clone());
        let mut b = Workbook::open(&src)?;
        assert!(b.create_filter_area(0, "A1:D3".parse()?).is_err());
        assert!(!b.can_undo());
    }
    pkg.insert(part.into(), sheet.as_bytes().to_vec());
    pkg.insert(
        main.into(),
        workbook
            .replace("_xlnm.Print_Area", "_xlnm._FilterDatabase")
            .into_bytes(),
    );
    write_parts(&src, pkg);
    let mut b = Workbook::open(&src)?;
    assert!(b.create_filter_area(0, "A1:D3".parse()?).is_err() && !b.can_undo());
    Ok(())
}

#[test]
fn conditional_averages_count_only_numeric_matches_and_repair_cached_errors() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let path = dir.path().join("附条件均价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&path)?;
    for row in [1, 2, 3, 4, 1048576] {
        book.set_text(0, &format!("P{row}"), "East")?;
    }
    book.set_number(0, "Q1", 0.)?;
    book.set_text(0, "Q2", "待报价")?;
    book.set_formula(0, "Q4", "4*5")?;
    book.set_number(0, "Q1048576", 10.)?;
    let single = r#"AVERAGEIF('Filtered quote'!$P$1:$P$1048576,"e*",'Filtered quote'!Q1)"#;
    let multi = r#"AVERAGEIFS('Filtered quote'!Q1:Q1048576,'Filtered quote'!P1:P1048576,"East",'Filtered quote'!R1:R1048576,0)"#;
    for expr in [single, multi] {
        book.set_formula(1, "J1", expr)?;
        formula(&mut book, 1, "J1", expr, Some("10"));
    }
    book.set_number(0, "R4", 7.)?;
    formula(&mut book, 1, "J1", multi, Some("5"));
    assert!(book.set_formula(1, "J1", "AVERAGEIFS(Q1:Q2,P1,0)").is_err());
    let missing = r#"AVERAGEIF('Filtered quote'!P1:P4,"North",'Filtered quote'!Q1)"#;
    book.set_formula(1, "K1", missing)?;
    book.set_formula(1, "L1", "K1*2")?;
    book.set_formula(1, "M1", r##"COUNTIF(K1:L1,"#DIV/0!")"##)?;
    book.save()?;
    let mut book = Workbook::open(&path)?;
    formula(&mut book, 1, "K1", missing, Some("#DIV/0!"));
    formula(&mut book, 1, "L1", "K1*2", Some("#DIV/0!"));
    formula(
        &mut book,
        1,
        "M1",
        r##"COUNTIF(K1:L1,"#DIV/0!")"##,
        Some("2"),
    );
    book.set_text(0, "P4", "North")?;
    formula(&mut book, 1, "L1", "K1*2", Some("40"));
    book.undo()?;
    formula(&mut book, 1, "L1", "K1*2", Some("#DIV/0!"));
    book.redo()?;
    book.save()?;
    let xml = parts(&path);
    let xml = std::str::from_utf8(&xml["xl/worksheets/sheet2.xml"]).unwrap();
    assert!(!xml.contains("#DIV/0!</v>"));
    formula(&mut Workbook::open(&path)?, 1, "L1", "K1*2", Some("40"));
    Ok(())
}

#[test]
fn clean_returned_quote_fills_missing_values_for_read_copy_and_direct_export() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let path = dir.path().join("外部报价.xlsx");
    let original = include_bytes!("fixtures/returned-uncached.xlsx");
    fs::write(&path, original)?;
    let mut book = Workbook::open(&path)?;
    for (addr, value) in [("H2", "31"), ("H4", "31"), ("H6", "107")] {
        assert_eq!(book.display_cell(0, addr)?.text, value);
    }
    assert_eq!(
        book.copy_visible_values(0, "H2:H6".parse()?)?,
        "31\r\n31\r\n107"
    );
    let csv = dir.path().join("报价.csv");
    Workbook::open(&path)?
        .csv_export(0)?
        .write(&csv, titora_core::CsvDelimiter::Comma, false)?;
    let text = fs::read_to_string(csv)?;
    for (row, amount) in [(1, "31"), (3, "31"), (5, "107")] {
        assert_eq!(
            text.lines().nth(row).unwrap().split(',').nth(7),
            Some(amount)
        );
    }
    book.set_number(0, "D2", 108.)?;
    assert_eq!(book.display_cell(0, "H6")?.text, "108");
    book.undo()?;
    assert_eq!(book.display_cell(0, "H6")?.text, "107");
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn missing_caches_use_saved_operand_types_and_keep_unsupported_cells_local() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let path = dir.path().join("混合缓存.xlsx");
    fs::write(&path, QUOTE)?;
    let mut package = parts(&path);
    let sheet = "xl/worksheets/sheet1.xml";
    let imported = r#"<row r="10">
       <c r="A10"><f>UNSUPPORTED()</f><v>25</v></c>
       <c r="B10" t="str"><f>UNSUPPORTED()</f><v>50</v></c>
       <c r="C10" t="b"><f>UNSUPPORTED()</f><v>1</v></c>
       <c r="D10" t="e"><f>UNSUPPORTED()</f><v>#DIV/0!</v></c>
       <c r="E10"><f>SUM(A10:C10)</f></c>
       <c r="F10"><f>A10+C10</f></c>
       <c r="G10"><f>COUNTIF(B10:C10,TRUE)</f></c>
       <c r="H10"><f>D10*2</f></c>
       <c r="I10"><f>SUBTOTAL(109,A10:A10)</f><v>25</v></c>
       <c r="J10"><f>SUBTOTAL(109,I10:I10)</f></c>
       <c r="K10"><f>UNSUPPORTED()</f></c>
       <c r="L10"><f>'交付说明'!B1+1</f></c>
       <c r="M10"><f>COUNT(A10:D10)</f></c>
       <c r="N10"><f>COUNTA(A10:D10)</f></c>
       <c r="O10"><f>COUNT(K10)</f></c></row>"#;
    *package.get_mut(sheet).unwrap() = String::from_utf8(package[sheet].clone())
        .unwrap()
        .replace("</sheetData>", &format!("{imported}</sheetData>"))
        .into_bytes();
    write_parts(&path, package);
    let mut book = Workbook::open(&path)?;
    for (addr, expected) in [
        ("E10", "25"),
        ("F10", "26"),
        ("G10", "1"),
        ("H10", "#DIV/0!"),
        ("I10", "25"),
        ("J10", "0"),
        ("K10", "待重算"),
        ("L10", "342"),
    ] {
        assert_eq!(book.display_cell(0, addr)?.text, expected, "{addr}");
    }
    assert_eq!(book.display_cell(0, "M10")?.text, "1");
    assert_eq!(book.display_cell(0, "N10")?.text, "4");
    assert_eq!(book.display_cell(0, "O10")?.text, "待重算");
    assert!(
        book.copy_values(0, "K10".parse()?)
            .unwrap_err()
            .to_string()
            .contains("K10")
    );
    let dest = dir.path().join("未知结果.csv");
    assert!(
        book.csv_export(0)?
            .write(&dest, titora_core::CsvDelimiter::Comma, false)
            .unwrap_err()
            .to_string()
            .contains("K10")
    );
    assert!(!dest.exists());
    book.set_number(0, "B2", 4.)?;
    assert_eq!(book.display_cell(0, "E10")?.text, "待重算");
    book.undo()?;
    assert_eq!(book.display_cell(0, "E10")?.text, "25");
    Ok(())
}

#[test]
fn clean_view_evaluates_only_requested_dependencies_and_retries_read_errors() -> std::io::Result<()>
{
    let dir = tempdir()?;
    let path = dir.path().join("未缓存.xlsx");
    fs::write(&path, QUOTE)?;
    let mut package = parts(&path);
    let first = "xl/worksheets/sheet1.xml";
    let imported =
        r#"<row r="10"><c r="A10"><f>'交付说明'!B1+2</f></c><c r="B10"><f>1+2</f></c></row>"#;
    *package.get_mut(first).unwrap() = String::from_utf8(package[first].clone())
        .unwrap()
        .replace("</sheetData>", &format!("{imported}</sheetData>"))
        .into_bytes();
    package.insert("xl/worksheets/sheet2.xml".into(), b"<invalid/>".to_vec());
    write_parts(&path, package);
    let mut book = Workbook::open(&path)?;
    for _ in 0..2 {
        assert_eq!(book.display_cell(0, "B10")?.text, "3");
        assert!(book.cell(0, "A10").is_err());
        assert_eq!(book.display_cell(0, "D4")?.text, "341.00");
    }
    Ok(())
}

#[test]
fn count_ranges_use_types_visibility_and_the_current_revision() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("计数.xlsx");
    fs::write(&path, QUOTE)?;
    let mut package = parts(&path);
    let key = "xl/worksheets/sheet1.xml";
    let data = r#"<row r="20" hidden="1">
        <c r="A20"><v>0</v></c><c r="B20" t="str"><v>12</v></c>
        <c r="C20" t="b"><v>0</v></c><c r="D20" t="e"><v>#N/A</v></c>
        <c r="E20" t="d"><v>2026-03-15</v></c><c r="F20"/>
        <c r="G20" t="str"><f>""</f><v></v></c><c r="H20"><f>1/0</f></c>
        <c r="I20"><f>2+3</f></c></row>
        <row r="21"><c r="A21"><v>1</v></c><c r="B21"><f>SUBTOTAL(102,A20:A21)</f></c></row>"#;
    package.insert(
        key.into(),
        String::from_utf8(package[key].clone())
            .unwrap()
            .replace("</sheetData>", &format!("{data}</sheetData>"))
            .into_bytes(),
    );
    write_parts(&path, package);
    let original = fs::read(&path)?;
    let mut w = Workbook::open(&path)?;
    let count = "COUNT('客户报价'!A20:I20)";
    let counta = "COUNTA('客户报价'!I20:A20)";
    w.set_formula(1, "E4", count)?;
    w.set_formula(1, "F4", counta)?;
    for (expr, expected) in [
        ("COUNT(A20:I21)", "5"),
        ("COUNTA(A20:I21)", "10"),
        ("SUBTOTAL(102,A20:I21)", "1"),
        ("SUBTOTAL(103,A20:I21)", "1"),
        (r##"COUNT("007",TRUE,"n/a","#REF!",#VALUE!,1/0+5,2)"##, "3"),
        (r#"COUNTA("",FALSE,"a""b",#DIV/0!,1/0+5,2)"#, "6"),
        ("COUNT(A20:A1048576)", "2"),
        ("COUNTA(K100:K1048576)", "0"),
    ] {
        w.set_formula(0, "J19", expr)?;
        formula(&mut w, 0, "J19", expr, Some(expected));
    }
    let range = "E4:F4".parse()?;
    assert_eq!(w.copy_values(1, range)?, "3\t8");
    w.set_number(0, "F20", 12.)?;
    assert_eq!(w.copy_values(1, range)?, "4\t9");
    w.undo()?;
    assert_eq!(w.copy_values(1, range)?, "3\t8");
    w.redo()?;
    let saved = dir.path().join("交付.xlsx");
    w.save_as(&saved)?;
    let mut reopened = Workbook::open(&saved)?;
    formula(&mut reopened, 1, "E4", count, Some("4"));
    formula(&mut reopened, 1, "F4", counta, Some("9"));
    w.set_formula(1, "J1", "COUNT(J1)")?;
    formula(&mut w, 1, "J1", "COUNT(J1)", None);
    assert_eq!(fs::read(path)?, original);
    Ok(())
}

#[test]
fn uncached_external_ifna_honors_saved_error_types_and_unavailable_recalculation()
-> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("合作方回传.xlsx");
    fs::write(&path, QUOTE)?;
    let mut files = parts(&path);
    let sheet = "xl/worksheets/sheet1.xml";
    let original = String::from_utf8(files[sheet].clone()).unwrap();
    let extra = r##"<row r="7">
        <c r="A7" t="e"><f>EXTERNAL()</f><v>#N/A</v></c>
        <c r="B7" t="str"><f>_xlfn.IFNA(A7,"待询价")</f></c>
        <c r="C7"><f>_xlfn.IFNA(B2,$A$7)</f></c>
        <c r="D7"><f>_xlfn.IFNA(1/0,"待询价")</f></c>
        <c r="E7" t="str"><f>_xlfn.IFNA(NA(),"_xlfn.IFNA(A1)")</f></c>
        <c r="F7" t="e"><v>#N/A</v></c><c r="G7"><f>_xlfn.IFNA(F7,0)</f></c>
        </row>"##;
    files.insert(
        sheet.into(),
        original
            .replace("</sheetData>", &format!("{extra}</sheetData>"))
            .into_bytes(),
    );
    write_parts(&path, files);
    let source = fs::read(&path)?;
    let mut book = Workbook::open(&path)?;
    assert_eq!(
        book.copy_values(0, "B7:E7".parse()?)?,
        "待询价\t2\t#DIV/0!\t_xlfn.IFNA(A1)"
    );
    assert!(book.display_cell(0, "G7")?.numeric);
    book.set_number(0, "B2", 8.)?;
    assert_eq!(book.display_cell(0, "B7")?.text, "待重算");
    assert_eq!(book.display_cell(0, "C7")?.text, "8");
    assert_eq!(book.display_cell(0, "G7")?.text, "0");
    let copy = dir.path().join("确认.xlsx");
    book.save_as(&copy)?;
    let mut reopened = Workbook::open(&copy)?;
    assert_eq!(reopened.display_cell(0, "B7")?.text, "待重算");
    assert_eq!(reopened.display_cell(0, "E7")?.text, "_xlfn.IFNA(A1)");
    assert_eq!(fs::read(&path)?, source);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn printing_a_selection_only_recalculates_formulas_it_depends_on() -> std::io::Result<()> {
    use titora_core::{SheetPrintArea, SheetPrintOptions};
    let dir = tempdir()?;
    let path = dir.path().join("独立明细.xlsx");
    fs::write(&path, QUOTE)?;
    let mut package = parts(&path);
    let summary = package.get_mut("xl/worksheets/sheet2.xml").unwrap();
    let xml = std::str::from_utf8(summary).unwrap();
    assert!(xml.contains("<f>"));
    *summary = xml
        .replace("<f>", r#"<f t="shared" si="0" ref="B1:B2">"#)
        .into_bytes();
    write_parts(&path, package);
    let original = fs::read(&path)?;
    let mut book = Workbook::open(&path)?;
    book.set_formula(0, "E2", "'交付说明'!B1")?;
    book.set_number(0, "B2", 5.)?;
    formula(&mut book, 0, "d2", "B2*$C$2", Some("402.5"));
    let revision = book.sheet_print_revision(0);
    let output = dir.path().join("所选明细.pdf");
    let print = |area: &str| -> std::io::Result<usize> {
        revision.job(SheetPrintOptions {
            area: SheetPrintArea::Selection(area.parse()?),
            ..Default::default()
        })(&output, None, &|| false)
    };
    assert!(print("D2:E2").unwrap_err().to_string().contains("组合公式"));
    assert!(!output.exists());
    assert_eq!(print("D2")?, 1);
    assert_eq!(fs::read(path)?, original);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn clipped_addresses_follow_visible_rows_selection_and_repeated_titles() -> std::io::Result<()> {
    use titora_core::{SheetPrintArea, SheetPrintOptions};
    let tmp = tempdir()?;
    let src = tmp.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/quote-wrap.xlsx"))?;
    let mut files = parts(&src);
    let xml = files.get_mut("xl/workbook.xml").unwrap();
    *xml = std::str::from_utf8(xml).unwrap().replace("<definedNames/>",
        r#"<definedNames><definedName name="_xlnm.Print_Titles" localSheetId="0">'明细'!$1:$1</definedName></definedNames>"#).into_bytes();
    write_parts(&src, files);
    let mut book = Workbook::open(&src)?;
    book.set_text(0, "A2", "OK")?;
    book.set_rows_hidden(0, "A4".parse()?, true)?;
    let revision = book.sheet_print_revision(0);
    let (pages, scope) = revision.write(
        Default::default(),
        &tmp.path().join("default.pdf"),
        None,
        &|| false,
    )?;
    assert!(pages > 1);
    assert_eq!(scope.clipped_ranges, ["A1", "A3", "A5:A60"]);
    assert!(scope.description.contains("58 个单元格的文字被裁切"));
    let mut options = SheetPrintOptions {
        area: SheetPrintArea::Selection("A2:C5".parse()?),
        ..Default::default()
    };
    let (_, selection) =
        revision.write(options, &tmp.path().join("selection.pdf"), None, &|| false)?;
    assert_eq!(selection.clipped_ranges, ["A3", "A5"]);
    options.wrap_text = true;
    let (_, wrapped) = revision.write(options, &tmp.path().join("wrapped.pdf"), None, &|| false)?;
    assert!(wrapped.clipped_ranges.is_empty() && !wrapped.description.contains("被裁切"));
    assert!(wrapped.needs_review && wrapped.description.contains("隐藏"));
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn selected_sheet_pages_count_across_areas_and_preserve_full_scope() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let src = tmp.path().join("parts.xlsx");
    fs::write(&src, include_bytes!("fixtures/quote-wrap.xlsx"))?;
    let mut files = parts(&src);
    let xml = files.get_mut("xl/workbook.xml").unwrap();
    *xml = std::str::from_utf8(xml).unwrap().replace("<definedNames/>",
        r#"<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">'明细'!$A$1:$C$2,'明细'!$A$56:$C$60</definedName></definedNames>"#).into_bytes();
    write_parts(&src, files);
    let mut book = Workbook::open(&src)?;
    book.set_text(0, "A1", "START")?;
    book.set_text(0, "A60", "FINISH")?;
    let revision = book.sheet_print_revision(0);
    let output = tmp.path().join("part.pdf");
    assert!(
        revision
            .write(Default::default(), &output, Some(3..=3), &|| false)
            .is_err()
    );
    assert!(!output.exists());
    let (n, scope) = revision.write(Default::default(), &output, Some(2..=2), &|| false)?;
    assert_eq!(n, 1);
    assert_eq!(scope.clipped_ranges, ["A2", "A56:A59"]);
    let page = titora_core::PdfDocument::open(&output)?;
    assert_eq!(page.page_count(), 1);
    let text = tmp.path().join("part.txt");
    page.export_text(1..=1, &text)?;
    let text = fs::read_to_string(text)?;
    assert!(text.contains("FINISH") && !text.contains("START"), "{text}");
    Ok(())
}

#[test]
fn table_filters_preserve_exclusions_across_manual_rows_drafts_and_save() -> std::io::Result<()> {
    use titora_core::{DraftStore, SavedTab, Session, WorkspaceFile};
    let tmp = tempdir()?;
    let src = tmp.path().join("quote.xlsx");
    fs::write(&src, include_bytes!("fixtures/table-filter-quote.xlsx"))?;
    let original = parts(&src);
    let mut book = Workbook::open(&src)?;
    let hidden = |b: &mut Workbook| -> std::io::Result<Vec<usize>> {
        let rows = b.visibility(0)?.rows;
        Ok((1..=10).filter(|r| !rows.contains(*r)).collect())
    };
    assert_eq!(hidden(&mut book)?, [3, 5]);
    assert!(book.set_rows_hidden(0, "A10".parse()?, true)?);
    assert!(book.set_rows_hidden(0, "A2:A4".parse()?, true)?);
    assert_eq!(hidden(&mut book)?, [2, 3, 4, 5, 10]);
    book.undo()?;
    assert_eq!(hidden(&mut book)?, [3, 5, 10]);
    book.redo()?;
    let store = DraftStore::new(tmp.path().join("drafts"))?;
    let draft = store.checkpoint_workbook(None, &book)?;
    let mut restored = Session {
        tabs: vec![SavedTab {
            path: book.path().to_owned(),
            draft: Some(draft),
            grid: None,
            text_position: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(
        restored.warnings.is_empty()
            && restored.tabs.len() == 1
            && restored.tabs[0].draft.is_some()
    );
    let WorkspaceFile::Excel(book) = &mut restored.tabs[0].document else {
        unreachable!()
    };
    assert_eq!(hidden(book)?, [2, 3, 4, 5, 10]);
    let saved = tmp.path().join("saved.xlsx");
    book.save_as(&saved)?;
    let mut book = Workbook::open(&saved)?;
    // A3 was manually hidden in A2:A4 and also excluded by the table.
    assert!(book.set_rows_hidden(0, "A3".parse()?, false)?);
    assert!(!book.visibility(0)?.rows.contains(3));
    assert!(!book.set_rows_hidden(0, "A3".parse()?, false)?);
    assert!(book.set_rows_hidden(0, "A2:A10".parse()?, false)?);
    assert_eq!(hidden(&mut book)?, [3, 5]);
    book.set_formula(0, "F8", "SUBTOTAL(109,D2:D6)")?;
    formula(&mut book, 0, "F8", "SUBTOTAL(109,D2:D6)", Some("270"));
    book.set_rows_hidden(0, "A2".parse()?, true)?;
    formula(&mut book, 0, "F8", "SUBTOTAL(109,D2:D6)", Some("165"));
    book.save()?;
    assert_eq!(hidden(&mut Workbook::open(&saved)?)?, [2, 3, 5]);
    for key in [
        "xl/tables/table1.xml",
        "xl/worksheets/_rels/sheet1.xml.rels",
    ] {
        assert_eq!(parts(&saved)[key], original[key]);
    }
    assert_eq!(
        fs::read(src)?,
        include_bytes!("fixtures/table-filter-quote.xlsx")
    );
    Ok(())
}

#[test]
fn table_filter_applies_only_to_its_data_rows_even_for_opaque_criteria() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("totals.xlsx");
    fs::write(&path, include_bytes!("fixtures/table-filter-quote.xlsx"))?;
    let mut files = parts(&path);
    let table = files.get_mut("xl/tables/table1.xml").unwrap();
    *table = std::str::from_utf8(table)
        .unwrap()
        .replace(
            "headerRowCount=\"1\"",
            "headerRowCount=\"1\" totalsRowCount=\"1\"",
        )
        .replace("<autoFilter ref=\"A1:D6\"", "<autoFilter ref=\"A1:D5\"")
        .replace(
            "<filters><filter val=\"East\"/></filters>",
            "<colorFilter dxfId=\"0\"/>",
        )
        .into_bytes();
    let sheet = files.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = std::str::from_utf8(sheet)
        .unwrap()
        .replace("<row r=\"6\">", "<row r=\"6\" hidden=\"1\">")
        .into_bytes();
    write_parts(&path, files);
    let mut book = Workbook::open(&path)?;
    assert!(book.set_rows_hidden(0, "A6".parse()?, false)?);
    assert!(book.set_rows_hidden(0, "A10".parse()?, true)?);
    let err = book
        .set_rows_hidden(0, "A3:A10".parse()?, false)
        .unwrap_err();
    assert!(err.to_string().contains("筛选"));
    assert!(!book.visibility(0)?.rows.contains(10));
    assert!(book.set_rows_hidden(0, "A10".parse()?, false)?);
    assert!(!book.visibility(0)?.rows.contains(3));
    Ok(())
}

#[test]
fn showing_rows_honors_filters_in_side_by_side_tables() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let src = tmp.path().join("stock.xlsx");
    fs::write(&src, include_bytes!("fixtures/two-filtered-tables.xlsx"))?;
    let original = parts(&src);
    let mut book = Workbook::open(&src)?;
    // East and stock > 5 are separate table filters on the same physical rows.
    // Editing West to East must not reapply the saved filter while showing rows.
    book.set_text(0, "B3", "East")?;
    assert!(book.set_rows_hidden(0, "A2:A10".parse()?, false)?);
    book.save()?;
    let rows = Workbook::open(&src)?.visibility(0)?.rows;
    assert_eq!(
        (1..=10).filter(|r| !rows.contains(*r)).collect::<Vec<_>>(),
        [3, 4, 5]
    );
    let saved = parts(&src);
    for part in [
        "xl/tables/table1.xml",
        "xl/tables/table2.xml",
        "xl/worksheets/_rels/sheet1.xml.rels",
    ] {
        assert_eq!(saved[part], original[part]);
    }
    Ok(())
}

#[test]
fn showing_rows_in_a_table_with_default_hidden_blank_rows() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let src = tmp.path().join("hidden.xlsx");
    fs::write(&src, include_bytes!("fixtures/table-filter-quote.xlsx"))?;
    let mut files = parts(&src);
    let part = files.get_mut("xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::from_utf8(part.clone())
        .unwrap()
        .replace("<sheetFormatPr ", "<sheetFormatPr zeroHeight=\"1\" ");
    let start = xml.find("<row r=\"3\"").unwrap();
    let end = start + xml[start..].find("</row>").unwrap() + "</row>".len();
    xml.replace_range(start..end, "");
    *part = xml.into_bytes();
    write_parts(&src, files);
    let mut book = Workbook::open(&src)?;
    assert!(!book.set_rows_hidden(0, "A3".parse()?, false)?);
    assert!(book.set_rows_hidden(0, "A2:A10".parse()?, false)?);
    book.save()?;
    let rows = Workbook::open(&src)?.visibility(0)?.rows;
    assert_eq!(
        (1..=10).filter(|r| !rows.contains(*r)).collect::<Vec<_>>(),
        [3, 5]
    );
    Ok(())
}

#[test]
fn structured_region_switch_clear_undo_and_reopen_preserve_manual_rows() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, TextFilter, WorkspaceFile};
    let tmp = tempdir()?;
    let src = tmp.path().join("original.xlsx");
    let bytes = include_bytes!("fixtures/table-filter-quote.xlsx");
    fs::write(&src, bytes)?;
    let mut b = Workbook::open(&src)?;
    let area = "A1:D6".parse()?;
    assert_eq!(
        b.table_filter_at(0, 2, 2)?.map(|t| (t.name, t.range)),
        Some(("ClientItems".into(), area))
    );
    assert!(b.table_filter_at(0, 10, 2)?.is_none());
    let options = b.table_filter_options(0, area, 2)?;
    assert_eq!(options.choices, ["East", "West"]);
    assert_eq!(options.selected.into_iter().collect::<Vec<_>>(), ["East"]);
    b.set_formula(0, "H8", "SUBTOTAL(109,D2:D6)")?;
    b.set_rows_hidden(0, "A10".parse()?, true)?;
    b.set_table_filter(0, area, 2, TextFilter::Equals("West".into()), true)?;
    let check = |b: &mut Workbook, rows: &[usize], sum: &str| -> std::io::Result<()> {
        let v = b.visibility(0)?;
        assert_eq!(
            (2..=6).filter(|r| v.rows.contains(*r)).collect::<Vec<_>>(),
            rows
        );
        assert!(!v.rows.contains(10));
        formula(b, 0, "H8", "SUBTOTAL(109,D2:D6)", Some(sum));
        Ok(())
    };
    check(&mut b, &[3, 5], "225")?;
    b.undo()?;
    check(&mut b, &[2, 4, 6], "270")?;
    b.redo()?;
    let store = DraftStore::new(tmp.path().join("draft"))?;
    store.checkpoint_workbook(None, &b)?;
    let recovered = Session::default().restore_tabs(Some(&store));
    assert!(recovered.warnings.is_empty() && recovered.tabs.len() == 1);
    let WorkspaceFile::Excel(mut b) = recovered.tabs.into_iter().next().unwrap().document else {
        panic!()
    };
    check(&mut b, &[3, 5], "225")?;
    let dst = tmp.path().join("west.xlsx");
    b.save_as(&dst)?;
    let mut b = Workbook::open(&dst)?;
    check(&mut b, &[3, 5], "225")?;
    assert!(
        b.table_filter_options(0, area, 2)?
            .selected
            .contains("West")
    );
    b.set_rows_hidden(0, "A3".parse()?, true)?;
    b.set_table_filter(0, area, 2, TextFilter::Equals("East".into()), true)?;
    check(&mut b, &[2, 4, 6], "270")?;
    b.save()?;
    let mut b = Workbook::open(&dst)?;
    b.set_table_filter(0, area, 2, TextFilter::Clear, true)?;
    check(&mut b, &[2, 4, 5, 6], "405")?;
    assert!(b.set_rows_hidden(0, "A3".parse()?, false)?);
    check(&mut b, &[2, 3, 4, 5, 6], "495")?;
    assert_eq!(fs::read(src)?, bytes);
    Ok(())
}

#[test]
fn editing_one_table_filter_keeps_parallel_stock_filter_and_manual_hidden_rows()
-> std::io::Result<()> {
    use titora_core::TextFilter;
    let tmp = tempdir()?;
    let path = tmp.path().join("stock.xlsx");
    fs::write(&path, include_bytes!("fixtures/two-filtered-tables.xlsx"))?;
    let original = parts(&path);
    let mut b = Workbook::open(&path)?;
    let region = b.table_filter_at(0, 1, 2)?.unwrap().range;
    let stock = b.table_filter_at(0, 1, 6)?.unwrap().range;
    b.set_table_filter(0, region, 2, TextFilter::Equals("West".into()), true)?;
    let visible = |b: &mut Workbook| -> std::io::Result<Vec<usize>> {
        let v = b.visibility(0)?;
        Ok((2..=6).filter(|r| v.rows.contains(*r)).collect())
    };
    assert_eq!(visible(&mut b)?, [3]);
    b.set_table_filter(0, region, 2, TextFilter::Clear, true)?;
    assert_eq!(visible(&mut b)?, [3, 6]);
    b.save()?;
    assert_eq!(
        parts(&path)["xl/tables/table2.xml"],
        original["xl/tables/table2.xml"]
    );
    let mut b = Workbook::open(&path)?;
    b.set_table_filter(0, stock, 6, TextFilter::Clear, true)?;
    assert_eq!(visible(&mut b)?, [3, 4, 5, 6]);
    Ok(())
}

#[test]
fn explicitly_showing_an_excluded_table_row_releases_only_manual_ownership() -> std::io::Result<()>
{
    use titora_core::TextFilter;
    let tmp = tempdir()?;
    let path = tmp.path().join("manual.xlsx");
    fs::write(&path, include_bytes!("fixtures/table-filter-quote.xlsx"))?;
    let mut b = Workbook::open(&path)?;
    let area = "A1:D6".parse()?;
    // Cable is already excluded by East. Manually hide it and make West active.
    assert!(b.set_rows_hidden(0, "A3".parse()?, true)?);
    assert!(!b.set_rows_hidden(0, "A3".parse()?, true)?);
    b.save()?;
    let mut b = Workbook::open(&path)?;
    b.set_table_filter(0, area, 2, TextFilter::Equals("West".into()), true)?;
    assert!(!b.visibility(0)?.rows.contains(3));
    b.set_table_filter(0, area, 2, TextFilter::Equals("East".into()), true)?;
    assert!(b.set_rows_hidden(0, "A3".parse()?, false)?);
    assert!(!b.visibility(0)?.rows.contains(3));
    b.save()?;
    let mut b = Workbook::open(&path)?;
    b.set_table_filter(0, area, 2, TextFilter::Clear, true)?;
    assert!(b.visibility(0)?.rows.contains(3));
    Ok(())
}

#[test]
fn advanced_neighbor_filter_aborts_shared_rows_but_not_separate_tables() -> std::io::Result<()> {
    use titora_core::TextFilter;
    let tmp = tempdir()?;
    for (name, from, to) in [("parallel", 1, 6), ("below", 11, 16)] {
        let path = tmp.path().join(format!("{name}.xlsx"));
        fs::write(&path, include_bytes!("fixtures/two-filtered-tables.xlsx"))?;
        let mut package = parts(&path);
        let part = package.get_mut("xl/tables/table2.xml").unwrap();
        let xml = std::str::from_utf8(part).unwrap();
        let start = xml.find("<customFilters").unwrap();
        let end = xml.find("</customFilters>").unwrap() + "</customFilters>".len();
        let mut xml = xml.to_owned();
        xml.replace_range(start..end, "<colorFilter dxfId=\"0\"/>");
        *part = xml.replace("E1:F6", &format!("E{from}:F{to}")).into_bytes();
        write_parts(&path, package);
        let original = fs::read(&path)?;
        let mut b = Workbook::open(&path)?;
        let area = b.table_filter_at(0, 2, 2)?.unwrap();
        assert_eq!(area.conditions.len(), 1);
        assert!(area.conditions[0].1.contains("East"));
        let other = b.table_filter_at(0, from, 6)?.unwrap();
        assert!(other.conditions[0].1.contains("颜色"));
        let result = b.set_table_filter(0, area.range, 2, TextFilter::Equals("West".into()), true);
        if name == "parallel" {
            assert!(result.unwrap_err().to_string().contains("筛选"));
            assert!(
                b.table_filter_options(0, area.range, 2)?
                    .selected
                    .contains("East")
            );
            assert!(b.undo()?.is_none());
        } else {
            assert!(result?);
            assert!(
                b.table_filter_options(0, area.range, 2)?
                    .selected
                    .contains("West")
            );
        }
        assert_eq!(fs::read(path)?, original);
    }
    Ok(())
}

#[test]
fn table_sort_moves_only_visible_records_reopens_and_recovers() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, TextFilter, WorkspaceFile};
    let tmp = tempdir()?;
    let src = tmp.path().join("west.xlsx");
    let original = include_bytes!("fixtures/west-table-quote.xlsx");
    fs::write(&src, original)?;
    let mut b = Workbook::open(&src)?;
    let area = b.table_filter_at(0, 3, 3)?.unwrap().range;
    let order = |b: &mut Workbook| -> std::io::Result<Vec<String>> {
        (2..=6)
            .map(|n| Ok(b.display_cell(0, &format!("A{n}"))?.text))
            .collect()
    };
    let before = ["Valve", "Cable", "Bolt", "Pipe", "Sensor"];
    let after = ["Valve", "Pipe", "Bolt", "Cable", "Sensor"];
    b.set_number(0, "D5", 145.)?;
    assert_eq!(b.sort_table_details(0, area, 3, true)?, 2);
    assert_eq!(order(&mut b)?, after);
    assert_eq!(b.sort_table_details(0, area, 3, true)?, 0);
    assert_eq!(b.display_cell(0, "D3")?.text, "145");
    assert_eq!(b.display_cell(0, "H8")?.text, "235");
    let hidden = |b: &mut Workbook| -> std::io::Result<Vec<usize>> {
        let rows = b.visibility(0)?.rows;
        Ok((1..=10).filter(|r| !rows.contains(*r)).collect())
    };
    assert_eq!(hidden(&mut b)?, [2, 4, 6, 10]);
    b.undo()?;
    assert_eq!(order(&mut b)?, before);
    assert_eq!(b.display_cell(0, "D5")?.text, "145");
    b.redo()?;
    let store = DraftStore::new(tmp.path().join("drafts"))?;
    store.checkpoint_workbook(None, &b)?;
    let session = Session::default().restore_tabs(Some(&store));
    assert!(session.warnings.is_empty() && session.tabs.len() == 1);
    let WorkspaceFile::Excel(mut b) = session.tabs.into_iter().next().unwrap().document else {
        panic!()
    };
    let out = tmp.path().join("sorted.xlsx");
    b.save_as(&out)?;
    let mut b = Workbook::open(&out)?;
    assert_eq!(order(&mut b)?, after);
    assert!(
        b.table_filter_options(0, area, 2)?
            .selected
            .contains("West")
    );
    assert_eq!(hidden(&mut b)?, [2, 4, 6, 10]);
    assert_eq!(b.sort_table_details(0, area, 3, false)?, 2);
    assert_eq!(order(&mut b)?, before);
    b.set_table_filter(0, area, 2, TextFilter::Clear, true)?;
    assert_eq!(hidden(&mut b)?, [10]);
    assert_eq!(b.display_cell(0, "H8")?.text, "505");
    assert_eq!(fs::read(&src)?, original);
    Ok(())
}

#[test]
fn table_sort_preserves_adjacent_table_while_relocating_formulas() -> std::io::Result<()> {
    use titora_core::TextFilter;
    let tmp = tempdir()?;
    let path = tmp.path().join("stock.xlsx");
    fs::write(&path, include_bytes!("fixtures/two-filtered-tables.xlsx"))?;
    let original = parts(&path);
    let mut b = Workbook::open(&path)?;
    let area = b.table_filter_at(0, 1, 2)?.unwrap().range;
    let stock = b.table_filter_at(0, 1, 6)?.unwrap().range;
    b.set_table_filter(0, stock, 6, TextFilter::Clear, true)?;
    b.set_rows_hidden(0, "A2".parse()?, false)?;
    for n in [2, 4, 6] {
        b.set_formula(0, &format!("D{n}"), &format!("C{n}*15"))?;
    }
    let adjacent = b.copy_values(0, "E1:F6".parse()?)?;
    assert_eq!(b.sort_table_details(0, area, 4, true)?, 2);
    assert_eq!(b.copy_values(0, "E1:F6".parse()?)?, adjacent);
    assert_eq!(b.display_cell(0, "A2")?.text, "Bolt");
    formula(&mut b, 0, "D2", "C2*15", Some("120"));
    b.save()?;
    let saved = parts(&path);
    assert_eq!(
        saved["xl/worksheets/_rels/sheet1.xml.rels"],
        original["xl/worksheets/_rels/sheet1.xml.rels"]
    );
    let mut b = Workbook::open(&path)?;
    assert_eq!(b.copy_values(0, "E1:F6".parse()?)?, adjacent);
    assert!(
        b.table_filter_options(0, area, 2)?
            .selected
            .contains("East")
    );
    Ok(())
}

#[test]
fn table_sort_replaces_nested_state_and_excludes_totals() -> std::io::Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("totals.xlsx");
    fs::write(&path, include_bytes!("fixtures/west-table-quote.xlsx"))?;
    let mut pkg = parts(&path);
    let table = pkg.get_mut("xl/tables/table1.xml").unwrap();
    let xml = std::str::from_utf8(table).unwrap().replacen(
        "ref=\"A1:D6\"",
        "ref=\"A1:D7\" totalsRowCount=\"1\"",
        1,
    );
    let old_sort = r#"<old:sortState xmlns:old="http://schemas.openxmlformats.org/spreadsheetml/2006/main" ref="A2:D6"><old:sortCondition ref="A2:A6"/></old:sortState>"#;
    *table = xml
        .replace("</autoFilter>", &format!("{old_sort}</autoFilter>"))
        .into_bytes();
    write_parts(&path, pkg);
    let mut b = Workbook::open(&path)?;
    b.set_text(0, "A7", "Quotes total")?;
    b.set_number(0, "C7", 999.)?;
    let area = b.table_filter_at(0, 3, 3)?.unwrap().range;
    assert_eq!(b.sort_table_details(0, area, 3, true)?, 2);
    b.save()?;
    let saved = parts(&path);
    let xml = std::str::from_utf8(&saved["xl/tables/table1.xml"]).unwrap();
    assert!(!xml.contains("old:"));
    assert!(xml.contains(r#"<sortState ref="A2:D6"><sortCondition descending="1" ref="C2:C6"/></sortState></autoFilter>"#));
    let mut b = Workbook::open(&path)?;
    assert_eq!(b.display_cell(0, "A7")?.text, "Quotes total");
    assert_eq!(b.display_cell(0, "C7")?.text, "999");
    assert_eq!(b.display_cell(0, "A3")?.text, "Pipe");
    Ok(())
}

#[test]
fn sorted_formats_travel_with_formulas_equal_values_and_sparse_blanks() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let tmp = tempdir()?;
    let source = tmp.path().join("marked.xlsx");
    fs::write(
        &source,
        include_bytes!("fixtures/styled-west-table-quote.xlsx"),
    )?;
    let base = parts(&source);
    let part = "xl/worksheets/sheet1.xml";
    for structured in [true, false] {
        let mut entries = base.clone();
        // Both records contain "West". The format still moves between them.
        // The third row has a styled blank where the fifth has no cell at all.
        let mut xml = String::from_utf8(entries[part].clone())
            .unwrap()
            .replace("r=\"B5\"", "r=\"B5\" s=\"1\"")
            .replace("<c r=\"C3\" t=\"n\"><v>6</v></c>", "<c r=\"C3\" s=\"1\"/>")
            .replace("<c r=\"C5\" t=\"n\"><v>9</v></c>", "");
        if !structured {
            let begin = xml.find("<tableParts").unwrap();
            let end = xml.find("</tableParts>").unwrap() + "</tableParts>".len();
            xml.replace_range(begin..end, "");
            xml = xml.replace("<pageMargins", "<autoFilter ref=\"A1:D6\"/><pageMargins");
            entries.remove("xl/worksheets/_rels/sheet1.xml.rels");
        }
        entries.insert(part.into(), xml.into_bytes());
        write_parts(&source, entries);
        let mut book = Workbook::open(&source)?;
        book.set_formula(0, "D5", "D4+15")?;
        let area = "A1:D6".parse()?;
        let sort = |book: &mut Workbook, desc| {
            if structured {
                book.sort_table_details(0, area, 4, desc)
            } else {
                book.sort_visible_details(0, 4, desc)
            }
        };
        assert_eq!(sort(&mut book, true)?, 2);
        formula(&mut book, 0, "D3", "D2+15", Some("120"));
        assert_eq!(book.display_cell(0, "D3")?.text, "120.00");
        assert_eq!(book.display_cell(0, "D5")?.text, "90");
        book.undo()?;
        assert_eq!(book.display_cell(0, "D5")?.text, "135.00");
        book.redo()?;
        let store = DraftStore::new(tmp.path().join(format!("draft-{structured}")))?;
        store.checkpoint_workbook(None, &book)?;
        let restored = Session::default().restore_tabs(Some(&store));
        assert!(restored.warnings.is_empty());
        let WorkspaceFile::Excel(mut book) = restored.tabs.into_iter().next().unwrap().document
        else {
            panic!()
        };
        let dest = tmp.path().join(format!("sorted-{structured}.xlsx"));
        book.save_as(&dest)?;
        let saved = parts(&dest);
        assert_eq!(saved["xl/styles.xml"], base["xl/styles.xml"]);
        let mut marked = Vec::new();
        let mut reader = quick_xml::Reader::from_reader(saved[part].as_slice());
        loop {
            use quick_xml::events::Event;
            match reader.read_event().unwrap() {
                Event::Start(c) | Event::Empty(c) if c.local_name().as_ref() == b"c" => {
                    if let Some(style) = c.try_get_attribute("s").unwrap() {
                        assert_eq!(style.value.as_ref(), b"1");
                        marked.push(
                            c.try_get_attribute("r")
                                .unwrap()
                                .unwrap()
                                .unescape_value()
                                .unwrap()
                                .into_owned(),
                        );
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        assert_eq!(marked, ["B3", "D3", "C5"]);
        assert_eq!(sort(&mut book, false)?, 2);
        assert_eq!(book.display_cell(0, "D5")?.text, "135.00");
        assert_eq!(Workbook::open(&dest)?.display_cell(0, "D3")?.text, "120.00");
    }
    Ok(())
}

#[test]
fn restores_plain_sort_entries_written_before_cell_format_transfers() -> std::io::Result<()> {
    use titora_core::{DraftStore, Session, WorkspaceFile};
    let tmp = tempdir()?;
    let source = tmp.path().join("legacy-sort.xlsx");
    fs::write(&source, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&source)?;
    book.sort_visible_details(0, 4, false)?;
    let store = DraftStore::new(tmp.path().join("drafts"))?;
    let checkpoint = store.checkpoint_workbook(None, &book)?;
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&checkpoint)?)?;
    let entries = old["sorts"]["0"].as_object_mut().unwrap();
    assert!(!entries.is_empty());
    for moved in entries.values_mut() {
        *moved = moved.as_object_mut().unwrap().remove("value").unwrap();
    }
    fs::write(&checkpoint, serde_json::to_vec(&old)?)?;
    let session = Session::default().restore_tabs(Some(&store));
    assert!(session.warnings.is_empty());
    let WorkspaceFile::Excel(mut recovered) = session.tabs.into_iter().next().unwrap().document
    else {
        panic!()
    };
    for addr in ["A2", "A4", "A6", "D2", "D4", "D6"] {
        assert_eq!(recovered.cell(0, addr)?, book.cell(0, addr)?);
    }
    assert_eq!(recovered.display_cell(0, "D2")?.text, "3");
    Ok(())
}

#[test]
fn grid_colors_follow_record_styles_and_leave_the_original_workbook_intact() -> std::io::Result<()>
{
    let temp = tempdir()?;
    let src = temp.path().join("颜色.xlsx");
    let original = include_bytes!("fixtures/grid-colors.xlsx");
    fs::write(&src, original)?;
    let mut book = Workbook::open(&src)?;
    let pair = |b: &mut Workbook, addr| -> std::io::Result<_> {
        let cell = b.display_cell(0, addr)?;
        Ok((cell.fill, cell.foreground, cell.text))
    };
    let marked = (Some(0xfff2cc), Some(0x762a12), "135.00".to_owned());
    assert_eq!(pair(&mut book, "D3")?, marked);
    assert_eq!(pair(&mut book, "C5")?, (None, Some(0x242424), "6".into()));
    assert_eq!(
        pair(&mut book, "B3")?,
        (Some(0x123653), None, "West".into())
    );
    let area = book.table_filter_at(0, 3, 4)?.unwrap().range;
    assert_eq!(book.sort_table_details(0, area, 4, false)?, 2);
    assert_eq!(pair(&mut book, "D5")?, marked);
    assert_eq!(pair(&mut book, "D3")?, (None, None, "90".into()));
    let sorted = temp.path().join("升序.xlsx");
    book.save_as(&sorted)?;
    assert_eq!(pair(&mut Workbook::open(&sorted)?, "D5")?, marked);
    assert_eq!(
        parts(&src)["xl/styles.xml"],
        parts(&sorted)["xl/styles.xml"]
    );
    book.undo()?;
    assert_eq!(pair(&mut book, "D3")?, marked);
    assert_eq!(fs::read(src)?, original);
    Ok(())
}

#[test]
fn workbook_theme_is_resolved_by_relationship_and_survives_sorted_delivery() -> std::io::Result<()>
{
    let tmp = tempdir()?;
    let src = tmp.path().join("客户主题.xlsx");
    fs::write(&src, include_bytes!("fixtures/theme-quote.xlsx"))?;
    let mut book = Workbook::open(&src)?;
    let price = book.display_cell(0, "D3")?;
    assert_eq!(
        (price.fill, price.foreground, price.text.as_str()),
        (Some(0x95b3d7), Some(0x762a12), "135.00")
    );
    let mut package = parts(&src);
    let theme = "xl/theme/客户配色.xml";
    let xml = String::from_utf8(package.remove("xl/theme/theme1.xml").unwrap())
        .unwrap()
        .replace("4F81BD", "386844")
        .replace(
            "http://schemas.openxmlformats.org/drawingml/2006/main",
            "http://purl.oclc.org/ooxml/drawingml/main",
        );
    package.insert(theme.into(), xml.into_bytes());
    for part in ["xl/_rels/workbook.xml.rels", "[Content_Types].xml"] {
        let xml = String::from_utf8(package[part].clone())
            .unwrap()
            .replace("theme/theme1.xml", "theme/客户配色.xml")
            .replace(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
                "http://purl.oclc.org/ooxml/officeDocument/relationships/theme",
            );
        package.insert(part.into(), xml.into_bytes());
    }
    write_parts(&src, package.clone());
    let mut changed = Workbook::open(&src)?;
    assert_eq!(changed.display_cell(0, "D3")?.fill, Some(0x77b686));
    assert_eq!(book.display_cell(0, "D3")?.fill, Some(0x95b3d7));
    let area = changed.table_filter_at(0, 3, 4)?.unwrap().range;
    assert_eq!(changed.sort_table_details(0, area, 4, false)?, 2);
    let dest = tmp.path().join("重新交付.xlsx");
    changed.save_as(&dest)?;
    let mut saved = Workbook::open(&dest)?;
    assert_eq!(saved.display_cell(0, "D5")?.fill, Some(0x77b686));
    assert_eq!(saved.display_cell(0, "D3")?.fill, None);
    for part in [theme, "xl/styles.xml", "xl/_rels/workbook.xml.rels"] {
        assert_eq!(parts(&dest)[part], package[part], "{part}");
    }
    changed.undo()?;
    assert_eq!(changed.display_cell(0, "D3")?.fill, Some(0x77b686));
    Ok(())
}

#[test]
fn csv_scopes_project_physical_cells_without_changing_formula_inputs() -> std::io::Result<()> {
    use titora_core::{CsvDelimiter, CsvScope};
    let d = tempdir()?;
    let src = d.path().join("source.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&src)?;
    let mut range = book
        .csv_export(0)?
        .with_scope(CsvScope::VisibleRange("A1:D6".parse()?));
    let info = range.preview(|| false)?;
    assert_eq!(
        (
            info.rows,
            info.columns,
            info.hidden_rows,
            info.hidden_columns
        ),
        (4, 3, 2, 1)
    );
    assert_eq!(info.sample[2], ["Bolt", "East", "3"]);
    book.set_number(0, "D2", 8.)?;
    let path = d.path().join("selected.csv");
    range.write(&path, CsvDelimiter::Comma, false)?;
    assert_eq!(
        fs::read_to_string(path)?,
        "Item,Region,Qty\r\nValve,East,7\r\nBolt,East,3\r\nSensor,East,9\r\n"
    );
    let out = d.path().join("visible.csv");
    book.csv_export(0)?
        .with_scope(CsvScope::Visible)
        .write(&out, CsvDelimiter::Comma, false)?;
    let csv = fs::read_to_string(out)?;
    assert!(
        csv.contains("Valve,East,8") && csv.ends_with("192\r\n"),
        "{csv}"
    );
    for item in ["PrivateCost", "HiddenNote", "WestOnly", "ManualOnly"] {
        assert!(!csv.contains(item));
    }
    let padded = d.path().join("padding.csv");
    book.csv_export(0)?
        .with_scope(CsvScope::VisibleRange("C4:G7".parse()?))
        .write(&padded, CsvDelimiter::Semicolon, true)?;
    assert_eq!(
        fs::read_to_string(padded)?,
        "\u{feff}East;3;;\r\nEast;9;;\r\n;;;\r\n"
    );
    Ok(())
}

#[test]
fn csv_visible_empty_range_collision_and_cancel_leave_no_partial_file() -> std::io::Result<()> {
    use titora_core::{CsvDelimiter, CsvScope};
    let d = tempdir()?;
    let src = d.path().join("source.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let book = Workbook::open(&src)?;
    let out = d.path().join("out.csv");
    for range in ["A3:D3", "B1:B6", "X10:X11", "A1:XFD1048576"] {
        let mut export = book
            .csv_export(0)?
            .with_scope(CsvScope::VisibleRange(range.parse()?));
        assert!(export.preview(|| false).is_err());
        assert!(export.write(&out, CsvDelimiter::Tab, false).is_err());
        assert!(!out.exists());
    }
    let job = || book.csv_export(0).unwrap().with_scope(CsvScope::Visible);
    assert_eq!(
        job().preview(|| true).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    let mut ticks = 0;
    let result = job().write_cancellable(&out, CsvDelimiter::Tab, false, || {
        ticks += 1;
        ticks > 4
    });
    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(fs::read_dir(d.path())?.count(), 1);
    fs::write(&out, "keep")?;
    assert!(job().write(&out, CsvDelimiter::Tab, false).is_err());
    assert_eq!(fs::read_to_string(&out)?, "keep");
    Ok(())
}

#[test]
fn fill_visible_formulas_prepares_one_reversible_revision() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut book = Workbook::open(&path)?;
    book.set_formula(0, "I2", "$D2+D$2+$D$2")?;
    book.set_number(0, "I3", 77.)?;
    book.set_number(0, "I4", 9.)?;
    let range = "I2:I6".parse()?;
    let plan = book.fill_request(0, range)?.prepare(|| false)?;
    assert_eq!(
        (plan.changes(), plan.overwritten(), plan.hidden()),
        (2, 1, 2)
    );
    assert_eq!(book.cell(0, "I4")?, CellValue::Number(9.));
    assert_eq!(plan.apply(&mut book)?, 2);
    formula(&mut book, 0, "I4", "$D4+D$2+$D$2", Some("17"));
    formula(&mut book, 0, "I6", "$D6+D$2+$D$2", Some("23"));
    assert_eq!(book.cell(0, "I3")?, CellValue::Number(77.));
    assert_eq!(book.undo()?, Some((0, range)));
    assert_eq!(book.cell(0, "I4")?, CellValue::Number(9.));
    assert_eq!(book.cell(0, "I6")?, CellValue::Blank);
    book.redo()?;
    let store = titora_core::DraftStore::new(dir.path().join("draft"))?;
    let draft = store.checkpoint_workbook(None, &book)?;
    let mut restored = titora_core::Session {
        tabs: vec![titora_core::SavedTab {
            path: book.path().to_owned(),
            draft: Some(draft),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    }
    .restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    let titora_core::WorkspaceFile::Excel(ref mut copy) = restored.tabs[0].document else {
        panic!()
    };
    let target = dir.path().join("filled.xlsx");
    copy.save_as(&target)?;
    let mut reopened = Workbook::open(&target)?;
    formula(&mut reopened, 0, "I6", "$D6+D$2+$D$2", Some("23"));
    assert_eq!(reopened.cell(0, "I5")?, CellValue::Blank);
    Ok(())
}

#[test]
fn fill_rejects_stale_cancelled_oversized_and_invalid_plans_atomically() -> std::io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("报价.xlsx");
    fs::write(&path, QUOTE)?;
    let mut book = Workbook::open(&path)?;
    book.set_formula(0, "H2", "B2*2")?;
    let range = "H2:H5".parse()?;
    let plan = book.fill_request(0, range)?.prepare(|| false)?;
    book.set_number(0, "H3", 99.)?;
    book.undo()?;
    assert!(plan.apply(&mut book).is_err());
    assert!(book.fill_request(0, range)?.prepare(|| true).is_err());
    assert!(
        book.fill_request(0, "H2:H30000".parse()?)?
            .prepare(|| false)
            .is_err()
    );
    book.set_text(0, "H5", "protected text")?;
    assert!(book.fill_request(0, range)?.prepare(|| false).is_err());
    assert_eq!(book.cell(0, "H3")?, CellValue::Blank);
    book.set_formula(0, "I2", "I$4")?;
    assert!(
        book.fill_request(0, "I2:I4".parse()?)?
            .prepare(|| false)
            .is_err()
    );
    assert_eq!(book.cell(0, "I3")?, CellValue::Blank);
    Ok(())
}

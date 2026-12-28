use std::{
    cell::Cell,
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::tempdir;
use titora_core::{
    Document, WorkspaceFile,
    batch::{self, BatchRevision, Collision, Entry, Inventory, Progress, Request, Route},
};
const MD: &str = include_str!("fixtures/markdown-quote.md");
const PNG: &[u8] = include_bytes!("fixtures/registration.png");
const XLSX: &[u8] = include_bytes!("fixtures/quote.xlsx");
fn request(p: &Path) -> Request {
    Request::new(p.canonicalize().unwrap()).unwrap()
}
fn tasks(entries: &[Entry], jobs: HashMap<PathBuf, io::Result<BatchRevision>>) -> Vec<Progress> {
    let mut states = vec![Progress::Cancelled; entries.len()];
    batch::execute(entries, jobs, || false, |i, p| states[i] = p, |_, _| false);
    states
}
fn quote(dir: &Path) {
    fs::write(dir.join("报价.md"), MD).unwrap();
    fs::write(dir.join("registration.png"), PNG).unwrap();
    Document::open(&dir.join("报价.md"))
        .unwrap()
        .0
        .export_docx(MD, &dir.join("报价.docx"), Default::default())
        .unwrap();
    fs::write(dir.join("金额.xlsx"), XLSX).unwrap();
}
#[test]
fn inventory_preserves_inputs_and_separates_duplicate_names_and_media() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    quote(dir);
    let out = dir.join("交付");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("已有.md"), "keep").unwrap();
    let nested = dir.join("补充");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("报价.md"), "另一个报价").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir, nested.join("循环")).unwrap();
    let inv = Inventory::scan(dir, Some(&out), || false).unwrap();
    assert!(inv.issues.is_empty());
    assert_eq!(inv.inputs.len(), 4);
    let beside = batch::preview(&inv.inputs, None, &[], || false).unwrap();
    assert!(
        beside
            .iter()
            .filter(
                |e| e.source().parent() == Some(dir.canonicalize().unwrap().as_path())
                    && e.route() != Route::SheetCsv
            )
            .all(|e| e
                .target()
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .ends_with(" (2)"))
    );
    fs::create_dir(out.join("报价.media")).unwrap();
    let plan = batch::preview(&inv.inputs, Some(&out), &[], || false).unwrap();
    assert!(
        tasks(&plan, HashMap::new())
            .iter()
            .all(|p| matches!(p, Progress::Written(_)))
    );
    for name in [
        "报价.docx",
        "报价 (2).docx",
        "报价.md",
        "金额.csv",
        "报价 (2).media/image-1.png",
    ] {
        assert!(out.join(name).is_file(), "{name}");
    }
    assert_eq!(
        fs::read(out.join("报价 (2).media/image-1.png")).unwrap(),
        PNG
    );
    assert_eq!(fs::read_to_string(out.join("已有.md")).unwrap(), "keep");
    let mut req = request(&dir.join("报价.md"));
    req.collision = Collision::Replace;
    let protected = batch::preview(
        &[req],
        None,
        &[dir.join("报价.docx").canonicalize().unwrap()],
        || false,
    )
    .unwrap();
    assert!(protected[0].skipped);
}
#[test]
fn replacement_is_explicit_and_checks_the_previewed_contents() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("报价.xlsx"), XLSX).unwrap();
    let mut req = request(&dir.join("报价.xlsx"));
    let target = dir.join("报价.csv");
    fs::write(&target, "old").unwrap();
    req.collision = Collision::Skip;
    let plan = batch::preview(&[req.clone()], None, &[], || false).unwrap();
    assert!(matches!(
        &tasks(&plan, HashMap::new())[0],
        Progress::Skipped(_)
    ));
    req.collision = Collision::Replace;
    let plan = batch::preview(&[req.clone()], None, &[], || false).unwrap();
    assert!(plan[0].replaces());
    fs::write(&target, "new").unwrap();
    assert!(matches!(&tasks(&plan,HashMap::new())[0],Progress::Failed(s) if s.contains("变化")));
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    let plan = batch::preview(&[req], None, &[], || false).unwrap();
    assert!(matches!(
        &tasks(&plan, HashMap::new())[0],
        Progress::Written(_)
    ));
    assert!(fs::read(&target).unwrap().starts_with(b"\xef\xbb\xbf"));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}
#[test]
fn failure_is_isolated_and_cancellation_preserves_completed_files() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let out = dir.join("归档");
    fs::create_dir(&out).unwrap();
    for f in ["1.docx", "2.md", "3.md"] {
        fs::write(dir.join(f), "# 当前交付\n").unwrap();
    }
    let inv = Inventory::scan(dir, Some(&out), || false).unwrap();
    let entries = batch::preview(&inv.inputs, Some(&out), &[], || false).unwrap();
    let cancel = Cell::new(false);
    let mut status = vec![];
    batch::execute(
        &entries,
        HashMap::new(),
        || cancel.get(),
        |i, p| {
            if i == 1 && matches!(p, Progress::Written(_)) {
                cancel.set(true);
            }
            if p != Progress::Started {
                status.push(p);
            }
        },
        |_, _| false,
    );
    assert!(matches!(
        &status[..],
        [
            Progress::Failed(_),
            Progress::Written(_),
            Progress::Cancelled
        ]
    ));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    assert!(out.join("2.docx").is_file());
}
#[test]
fn open_editor_and_sheet_revisions_survive_later_edits_and_external_replacement() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    quote(dir);
    let out = dir.join("交付");
    fs::create_dir(&out).unwrap();
    let inv = Inventory::scan(dir, Some(&out), || false).unwrap();
    let plan = batch::preview(&inv.inputs, Some(&out), &[], || false).unwrap();
    let mut jobs = HashMap::new();
    for e in &plan {
        let (mut doc, _) = WorkspaceFile::open(e.source()).unwrap();
        if let WorkspaceFile::Excel(w) = &mut doc {
            w.set_number(0, "B2", 4.).unwrap();
            w.set_number(0, "C2", 90.25).unwrap();
        }
        if let WorkspaceFile::Word(w) = &mut doc {
            w.set_text(0, "内部修订合同").unwrap();
        }
        let job = BatchRevision::capture(&doc, "# 未保存的新报价", Some(0), e.route());
        if let WorkspaceFile::Excel(w) = &mut doc {
            w.set_number(0, "B2", 7.).unwrap();
        }
        jobs.insert(e.source().to_owned(), job);
        fs::write(e.source(), "externally replaced").unwrap();
    }
    assert!(
        tasks(&plan, jobs)
            .iter()
            .all(|s| matches!(s, Progress::Written(_)))
    );
    assert!(
        fs::read_to_string(out.join("金额.csv"))
            .unwrap()
            .contains("合计,,,541")
    );
    assert!(
        fs::read_to_string(out.join("报价.md"))
            .unwrap()
            .contains("内部修订合同")
    );
    assert_eq!(
        titora_core::WordDocument::open(&out.join("报价.docx"))
            .unwrap()
            .text(0),
        Some("未保存的新报价")
    );
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "independent Pandoc, Poppler and Python CSV readers verify seven conversions"]
fn independently_reads_seven_outputs_from_one_mixed_directory() {
    use std::process::Command;
    let tmp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_BATCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| tmp.path().into());
    quote(&dir);
    fs::write(dir.join("送审.md"), "# 送审版\n\n项目号 S-024").unwrap();
    fs::write(dir.join("报价.md"), "# 通知\n\n请见[交付说明](送审.md)").unwrap();
    let src = dir.join("合同.docx");
    let doc = Document::open(&dir.join("报价.md")).unwrap().0;
    doc.export_docx("合同编号 C-024", &src, Default::default())
        .unwrap();
    fs::write(
        dir.join("打印报价.xlsx"),
        include_bytes!("fixtures/print-quote.xlsx"),
    )
    .unwrap();
    fs::write(
        dir.join("签收记录.pdf"),
        include_bytes!("fixtures/reader.pdf"),
    )
    .unwrap();
    let out = dir.join("交付成品");
    fs::create_dir(&out).unwrap();
    let mut inv = Inventory::scan(&dir, Some(&out), || false).unwrap();
    assert_eq!(inv.inputs.len(), 7);
    for r in &mut inv.inputs {
        r.route = match r.source.file_name().unwrap().to_str().unwrap() {
            "送审.md" => Route::MarkdownPdf,
            "合同.docx" => Route::WordPdf,
            "打印报价.xlsx" => Route::SheetPdf,
            _ => r.route,
        };
    }
    let plan = batch::preview(&inv.inputs, Some(&out), &[], || false).unwrap();
    let mut jobs = HashMap::new();
    for e in &plan {
        let (mut doc, text) = WorkspaceFile::open(e.source()).unwrap();
        match (&mut doc, e.route()) {
            (WorkspaceFile::Word(w), Route::WordPdf) => w.set_text(0, "合同编号 C-125").unwrap(),
            (WorkspaceFile::Excel(w), Route::SheetPdf) => w.set_number(0, "E4", 3.).unwrap(),
            (WorkspaceFile::Excel(w), Route::SheetCsv) => {
                w.set_number(0, "B2", 4.).unwrap();
                w.set_number(0, "C2", 90.25).unwrap();
            }
            (WorkspaceFile::Pdf(p), _) => p.move_page(2, 1).unwrap(),
            _ => continue,
        }
        jobs.insert(
            e.source().into(),
            BatchRevision::capture(&doc, &text, Some(0), e.route()),
        );
    }
    let mut states = vec![Progress::Cancelled; plan.len()];
    batch::execute(
        &plan,
        jobs,
        || false,
        |i, p| states[i] = p,
        |entry, notes| match entry.route() {
            Route::PdfText => notes.contains("第 3 页没有可提取文字"),
            Route::SheetPdf => notes.contains("B2:G29") && notes.contains("华东, Q'4"),
            _ => false,
        },
    );
    assert!(
        states.iter().all(|s| matches!(s, Progress::Written(_))),
        "{states:?}"
    );
    let read=Command::new("python3").arg("-c").arg(r#"
import csv, pathlib, subprocess, xml.etree.ElementTree as E, zipfile
from urllib.parse import urlparse,unquote
out=pathlib.Path.cwd()
assert len(list(out.iterdir()))==8
with (out/'金额.csv').open(encoding='utf-8-sig') as f:
    assert list(csv.reader(f))[-1]==['合计','','','541']
word=subprocess.check_output(['pandoc','报价.docx','-t','plain'],text=True)
assert '通知' in word
with zipfile.ZipFile('报价.docx') as z:
    links=E.fromstring(z.read('word/_rels/document.xml.rels'))
    relative=next(link.attrib['Target'] for link in links if link.attrib.get('TargetMode')=='External')
    assert (out/unquote(relative)).resolve()==out.parent/'送审.md', relative
doc=subprocess.check_output(['pandoc','报价.md','-t','json'],text=True)
assert '9,450.75' in doc and 'OrderedList' in doc and 'Image' in doc
assert (out/'报价.media/image-1.png').read_bytes()==(out.parent/'registration.png').read_bytes()
for file,expected in [('送审','S-024'),('合同','C-125'),('打印报价','9,450.75')]:
    text=subprocess.check_output(['pdftotext','-layout',file+'.pdf','-'],text=True)
    assert expected in text,(file,text)
pages=(out/'签收记录.txt').read_text().split('\f')
assert len(pages)==3 and '215.00' in pages[0] and not pages[2].strip()
"#).current_dir(&out).output().unwrap();
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
}
#[test]
#[ignore = "Pandoc creates a Word file with a footnote that needs a format-loss decision"]
fn format_review_keeps_old_markdown_and_media_until_confirmed() {
    use std::process::Command;
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let out = dir.join("published");
    fs::create_dir(&out).unwrap();
    fs::write(dir.join("registration.png"), PNG).unwrap();
    fs::write(
        dir.join("notes.txt"),
        "条款[^1]\n\n![登记](registration.png)\n\n[^1]: 出处",
    )
    .unwrap();
    assert!(
        Command::new("pandoc")
            .current_dir(dir)
            .args(["-f", "markdown", "notes.txt", "-o", "修订.docx"])
            .status()
            .unwrap()
            .success()
    );
    let mut r = request(&dir.join("修订.docx"));
    r.collision = Collision::Replace;
    fs::create_dir(out.join("修订.media")).unwrap();
    fs::write(out.join("修订.media/keep"), "old image").unwrap();
    let target = out.join("修订.md");
    fs::write(&target, "上版").unwrap();
    let plan = batch::preview(&[r], Some(&out), &[], || false).unwrap();
    let run = |accept: bool| {
        let mut state = Progress::Cancelled;
        batch::execute(
            &plan,
            HashMap::new(),
            || false,
            |_, p| state = p,
            |_, notes| {
                assert!(!notes.is_empty());
                assert_eq!(fs::read_to_string(&target).unwrap(), "上版");
                assert!(!out.join("修订 (2).media").exists());
                accept
            },
        );
        state
    };
    assert!(matches!(run(false), Progress::Skipped(_)));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 2);
    assert!(matches!(run(true), Progress::Written(_)));
    assert!(fs::read_to_string(target).unwrap().contains("条款"));
    assert_eq!(
        fs::read(out.join("修订 (2).media/image-1.png")).unwrap(),
        PNG
    );
    assert_eq!(
        fs::read_to_string(out.join("修订.media/keep")).unwrap(),
        "old image"
    );
}

#[test]
fn cancel_during_current_conversion_or_race_at_publication_keeps_other_data() {
    let dir = tempdir().unwrap();
    quote(dir.path());
    let out = dir.path().join("exports");
    fs::create_dir(&out).unwrap();
    let plan = batch::preview(
        &[request(&dir.path().join("报价.md"))],
        Some(&out),
        &[],
        || false,
    )
    .unwrap();
    let calls = Cell::new(0);
    let mut status = Progress::Started;
    batch::execute(
        &plan,
        HashMap::new(),
        || {
            calls.set(calls.get() + 1);
            calls.get() >= 14
        },
        |_, p| status = p,
        |_, _| false,
    );
    assert_eq!(status, Progress::Cancelled);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    fs::write(plan[0].target(), "另一进程已完成").unwrap();
    let result = tasks(&plan, HashMap::new());
    assert!(matches!(&result[..], [Progress::Failed(_)]));
    assert_eq!(
        fs::read_to_string(plan[0].target()).unwrap(),
        "另一进程已完成"
    );
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
}
#[cfg(unix)]
#[test]
fn protected_input_alias_and_locked_target_cannot_be_overwritten() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let src = dir.join("金额.xlsx");
    fs::write(&src, XLSX).unwrap();
    let mut req = request(&src);
    req.collision = Collision::Replace;
    let path = dir.join("金额.csv");
    for link in [false, true] {
        if link {
            symlink(&src, &path).unwrap();
        } else {
            fs::hard_link(&src, &path).unwrap();
        }
        let plan = batch::preview(&[req.clone()], None, &[], || false).unwrap();
        assert!(plan[0].skipped);
        fs::remove_file(&path).unwrap();
    }
    fs::write(&path, "协作中").unwrap();
    let plan = batch::preview(&[req], None, &[], || false).unwrap();
    let active = fs::File::open(&path).unwrap();
    active.try_lock().unwrap();
    assert!(
        matches!(&tasks(&plan,HashMap::new())[0],Progress::Failed(msg) if msg.contains("正在使用"))
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "协作中");
}

#[test]
fn filtered_csv_reviews_the_captured_revision_before_publication() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("客户报价.xlsx");
    fs::write(&path, include_bytes!("fixtures/filtered-quote.xlsx")).unwrap();
    let entries = batch::preview(&[request(&path)], None, &[], || false).unwrap();
    let target = entries[0].target();
    let skipped = tasks(&entries, HashMap::new());
    assert!(matches!(&skipped[0], Progress::Skipped(note) if note.contains("20 个隐藏单元格")));
    assert!(!target.exists());

    let (mut doc, _) = WorkspaceFile::open(&path).unwrap();
    let WorkspaceFile::Excel(book) = &mut doc else {
        panic!("expected workbook")
    };
    book.set_text(0, "B21", "未保存的单价").unwrap();
    let captured = BatchRevision::capture(&doc, "", Some(0), Route::SheetCsv).unwrap();
    let WorkspaceFile::Excel(book) = &mut doc else {
        unreachable!()
    };
    book.set_text(0, "B21", "后来修改").unwrap();

    let review_count = Cell::new(0);
    let mut result = Progress::Cancelled;
    batch::execute(
        &entries,
        [(entries[0].source().to_owned(), Ok(captured))].into(),
        || false,
        |_, state| result = state,
        |_, note| {
            assert!(
                note.contains("Filtered quote") && note.contains("21 个隐藏单元格"),
                "{note}"
            );
            assert!(!target.exists());
            review_count.set(review_count.get() + 1);
            true
        },
    );
    assert_eq!(review_count.get(), 1);
    assert!(matches!(result, Progress::Written(_)));
    let contents = fs::read_to_string(target).unwrap();
    assert!(contents.contains("未保存的单价") && contents.contains("WestOnly"));
    assert!(!contents.contains("后来修改"));
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn worksheet_pdf_review_tracks_filtered_cells_revision_and_target_collision() -> io::Result<()> {
    use batch::Conversion;
    let dir = tempdir()?;
    let input = dir.path().join("过滤报价.xlsx");
    fs::write(&input, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let mut req = request(&input);
    req.route = Route::SheetPdf;
    req.collision = Collision::Replace;
    let target = input.with_extension("pdf");
    fs::write(&target, "原文件")?;
    let plan = batch::preview(&[req], None, &[], || false)?;
    let (mut doc, _) = WorkspaceFile::open(&input)?;
    let WorkspaceFile::Excel(book) = &mut doc else {
        unreachable!()
    };
    book.set_text(0, "A2", "ConfirmedValue")?;
    book.set_text(0, "B20", "OutsidePrivate")?;
    let revision = BatchRevision::capture(&doc, "", Some(0), Route::SheetPdf)?;
    let WorkspaceFile::Excel(book) = &mut doc else {
        unreachable!()
    };
    book.set_text(0, "A2", "LaterEdit")?;
    let Conversion::Review(review) = plan[0].convert(Some(revision), || false)? else {
        panic!("expected a scope review");
    };
    for expected in [
        "Filtered quote",
        "文件打印区域 A1:H7",
        "20 个有值单元格",
        "范围外另有 1 个",
        "筛选结果",
        "其余 1 张工作表",
    ] {
        assert!(review.notes.contains(expected), "{}", review.notes);
    }
    assert_eq!(fs::read_to_string(&target)?, "原文件");
    fs::write(&target, "等待确认时修改")?;
    assert!(review.publish(|| false).is_err());
    assert_eq!(fs::read_to_string(&target)?, "等待确认时修改");
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn revised_contract_requires_per_file_consent_and_keeps_prior_delivery() -> io::Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("改价.docx");
    let original = include_bytes!("fixtures/revised-contract.docx");
    fs::write(&input, original)?;
    let target = input.with_extension("pdf");
    fs::write(&target, "已有合同")?;
    let mut req = request(&input);
    req.collision = Collision::Replace;
    req.route = Route::WordPdf;
    let entries = batch::preview(&[req], None, &[], || false)?;
    let (mut doc, _) = WorkspaceFile::open(&input)?;
    let WorkspaceFile::Word(word) = &mut doc else {
        unreachable!()
    };
    word.set_text(0, "未保存合同")?;
    for approve in [false, true] {
        let revisions = if approve {
            let revision = BatchRevision::capture(&doc, "", None, Route::WordPdf)?;
            HashMap::from([(entries[0].source().to_owned(), Ok(revision))])
        } else {
            HashMap::new()
        };
        let mut state = Progress::Started;
        let reviews = Cell::new(0);
        batch::execute(
            &entries,
            revisions,
            || false,
            |_, p| state = p,
            |_, note| {
                reviews.set(reviews.get() + 1);
                assert!(note.contains("2 处插入、2 处删除"), "{note}");
                assert_eq!(fs::read_to_string(&target).unwrap(), "已有合同");
                approve
            },
        );
        assert_eq!(reviews.get(), 1);
        if approve {
            assert!(matches!(state, Progress::Written(note) if note.contains("最终正文 · 2 页")));
            assert!(fs::read(&target)?.starts_with(b"%PDF-"));
        } else {
            assert!(matches!(state, Progress::Skipped(_)));
            assert_eq!(fs::read_to_string(&target)?, "已有合同");
        }
    }
    assert_eq!(fs::read(&input)?, original);
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "Poppler reads both outputs and checks tracked text and page breaks"]
fn preview_and_batch_share_the_frozen_final_contract_text() -> io::Result<()> {
    use std::process::Command;
    let dir = tempdir()?;
    let path = dir.path().join("条款.docx");
    fs::write(&path, include_bytes!("fixtures/revised-contract.docx"))?;
    let (mut doc, _) = WorkspaceFile::open(&path)?;
    let WorkspaceFile::Word(word) = &mut doc else {
        unreachable!()
    };
    word.set_text(0, "调整条款")?;
    let revision = word.word_print_revision()?;
    let batch_revision = BatchRevision::capture(&doc, "", None, Route::WordPdf)?;
    let WorkspaceFile::Word(word) = &mut doc else {
        unreachable!()
    };
    word.set_text(0, "稍后输入")?;
    let preview = dir.path().join("preview.pdf");
    assert!(revision.job(false)(&preview, None, &|| false).is_err());
    assert_eq!(revision.job(true)(&preview, None, &|| false)?, 2);
    let mut req = request(&path);
    req.route = Route::WordPdf;
    let plan = batch::preview(&[req], None, &[], || false)?;
    let batch::Conversion::Review(review) = plan[0].convert(Some(batch_revision), || false)? else {
        panic!("expected a review")
    };
    review.publish(|| false)?;
    for file in [&preview, plan[0].target()] {
        let text = Command::new("pdftotext")
            .args(["-layout", "-enc", "UTF-8"])
            .arg(file)
            .arg("-")
            .output()?;
        assert!(text.status.success());
        let text = String::from_utf8(text.stdout).unwrap();
        let pages: Vec<String> = text
            .trim_end_matches('\x0c')
            .split('\x0c')
            .map(|page| page.split_whitespace().collect())
            .collect();
        assert_eq!(
            pages,
            ["调整条款交付金额为7,250.50元。交付方式现场验收", "签署页"]
        );
    }
    Ok(())
}

#[test]
fn word_markdown_reviews_name_each_contract_location_before_replacing_delivery() -> io::Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("改价.docx");
    let original = include_bytes!("fixtures/revised-contract.docx");
    fs::write(&input, original)?;
    let output = input.with_extension("md");
    fs::write(&output, "已签交付稿")?;
    let mut req = request(&input);
    req.route = Route::WordMarkdown;
    req.collision = Collision::Replace;
    let entries = batch::preview(&[req], None, &[], || false)?;
    let (mut doc, _) = WorkspaceFile::open(&input)?;
    let WorkspaceFile::Word(word) = &mut doc else {
        unreachable!()
    };
    word.set_text(0, "编辑中合同")?;
    for accept in [false, true] {
        let revision = BatchRevision::capture(&doc, "", None, Route::WordMarkdown)?;
        let revisions = HashMap::from([(entries[0].source().to_owned(), Ok(revision))]);
        let mut state = Progress::Started;
        let mut reviews = 0;
        batch::execute(
            &entries,
            revisions,
            || false,
            |_, p| state = p,
            |entry, note| {
                reviews += 1;
                assert_eq!(entry.source(), input.canonicalize().unwrap());
                assert!(note.contains("按接受修订后的正文导出，修订记录省略 · 正文第 2 段、表 1 第 1 行第 2 个单元格"),"{note}");
                assert_eq!(fs::read_to_string(&output).unwrap(), "已签交付稿");
                accept
            },
        );
        assert_eq!(reviews, 1);
        if accept {
            assert!(matches!(state, Progress::Written(_)));
            let text = fs::read_to_string(&output)?;
            for required in ["编辑中合同", "7,250.50", "现场验收"] {
                assert!(text.contains(required));
            }
            for removed in ["6,800.00", "邮寄"] {
                assert!(!text.contains(removed));
            }
        } else {
            assert!(matches!(state, Progress::Skipped(_)));
            assert_eq!(fs::read_to_string(&output)?, "已签交付稿");
        }
    }
    assert_eq!(fs::read(&input)?, original);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "checks per-file Word comment disclosure decisions with Poppler"]
fn batch_word_comments_can_be_included_omitted_or_skipped_per_contract() -> io::Result<()> {
    use batch::ReviewChoice::*;
    let dir = tempdir()?;
    let mut requests = Vec::new();
    let original = include_bytes!("fixtures/illustrated-comments.docx");
    for name in ["审阅", "签发", "跳过"] {
        let src = dir.path().join(format!("{name}.docx"));
        fs::write(&src, original)?;
        let mut req = request(&src);
        req.route = Route::WordPdf;
        requests.push(req);
    }
    let plan = batch::preview(&requests, None, &[], || false)?;
    let mut decisions = 0;
    batch::execute_with_review(
        &plan,
        HashMap::new(),
        || false,
        |_, state| {
            assert!(
                !matches!(state, Progress::Failed(_) | Progress::Cancelled),
                "{state:?}"
            );
        },
        |e, review| {
            assert!(!e.target().exists() && review.offers_comments());
            assert!(review.notes.contains("批注"));
            decisions += 1;
            match e.source().file_stem().unwrap().to_str().unwrap() {
                "审阅" => IncludeComments,
                "签发" => Publish,
                _ => Skip,
            }
        },
    );
    assert_eq!(decisions, 3);
    for (name, include) in [("审阅", true), ("签发", false)] {
        let pdf = dir.path().join(format!("{name}.pdf"));
        let output = std::process::Command::new("pdftotext")
            .arg(&pdf)
            .arg("-")
            .output()?;
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success() && text.contains("十个工作日"));
        assert_eq!(text.contains("陈宁"), include);
        assert_eq!(text.contains("已同步签收安排"), include);
        let listing = std::process::Command::new("pdfimages")
            .arg("-list")
            .arg(&pdf)
            .output()?;
        assert!(listing.status.success());
        let rows = String::from_utf8(listing.stdout).unwrap();
        let images: Vec<_> = rows
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            .filter(|cols| cols.get(2) == Some(&"image"))
            .map(|cols| (cols[0], cols[3], cols[4]))
            .collect();
        let mut expected = vec![("2", "114", "30")];
        if include {
            expected.extend([("3", "126", "32"), ("3", "138", "32")]);
        }
        assert_eq!(images, expected);
        assert!(!text.contains("游离草稿"));
        assert_eq!(text.contains("以签收日为准"), include);
        assert_eq!(fs::read(dir.path().join(format!("{name}.docx")))?, original);
    }
    assert!(!dir.path().join("跳过.pdf").exists());
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "Poppler reopens a PDF delivered by the Word batch route"]
fn batch_delivers_page_local_footnotes_from_an_existing_contract() -> io::Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("协议.docx");
    let original = include_bytes!("fixtures/footnote-contract.docx");
    fs::write(&source, original)?;
    let mut req = request(&source);
    req.route = Route::WordPdf;
    let quote = dir.path().join("报价.docx");
    let table = include_bytes!("fixtures/table-footnotes.docx");
    fs::write(&quote, table)?;
    let mut quote_request = request(&quote);
    quote_request.route = Route::WordPdf;
    let plan = batch::preview(&[req, quote_request], None, &[], || false)?;
    batch::execute(
        &plan,
        Default::default(),
        || false,
        |_, state| {
            assert!(
                !matches!(state, Progress::Failed(_) | Progress::Cancelled),
                "{state:?}"
            )
        },
        |_, _| false,
    );
    let read = std::process::Command::new("pdftotext")
        .arg("-layout")
        .arg(dir.path().join("协议.pdf"))
        .arg("-")
        .output()?;
    assert!(read.status.success());
    let text = String::from_utf8(read.stdout).unwrap();
    assert_eq!(text.matches('\u{c}').count(), 1);
    assert_eq!(text.matches('¹').count(), 2);
    assert!(text.contains("税费按签约日的约定计算。"));
    assert_eq!(fs::read(source)?, original);
    let result = std::process::Command::new("pdftotext")
        .arg("-layout")
        .arg(dir.path().join("报价.pdf"))
        .arg("-")
        .output()?;
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    let layout: Vec<String> = text
        .trim_end_matches('\u{c}')
        .split('\u{c}')
        .map(|p| p.split_whitespace().collect())
        .collect();
    for (anchor, note) in [
        ("12,500元¹", "凭证A"),
        ("10天²", "凭证B"),
        ("查验项目17³", "凭证C"),
        ("交接项目08⁴", "凭证D"),
    ] {
        assert!(
            layout
                .iter()
                .any(|p| p.contains(anchor) && p.contains(note))
        );
    }
    assert_eq!(fs::read(quote)?, table);
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn clipped_sheets_keep_per_file_wrap_decisions_and_pending_edits() -> io::Result<()> {
    use batch::ReviewChoice::{Publish, Skip, WrapText};
    let dir = tempdir()?;
    let original = include_bytes!("fixtures/quote-wrap.xlsx");
    let mut requests = Vec::new();
    let mut revisions = HashMap::new();
    for stem in ["file-layout", "wrap", "skip", "cancel"] {
        let src = dir.path().join(format!("{stem}.xlsx"));
        fs::write(&src, original)?;
        let mut req = request(&src);
        req.route = Route::SheetPdf;
        req.collision = Collision::Replace;
        fs::write(src.with_extension("pdf"), b"previous delivery")?;
        let (mut doc, _) = WorkspaceFile::open(&src)?;
        let WorkspaceFile::Excel(book) = &mut doc else {
            unreachable!()
        };
        book.set_text(0, "A1", "OK")?;
        revisions.insert(
            req.source.clone(),
            BatchRevision::capture(&doc, "", Some(0), req.route),
        );
        requests.push(req);
    }
    let mut page_counts = Vec::new();
    for req in requests {
        let stem = req.source.file_stem().unwrap().to_str().unwrap().to_owned();
        let cancel = Cell::new(false);
        let output = req.source.with_extension("pdf");
        let source = req.source.clone();
        let plan = batch::preview(&[req], None, &[], || false)?;
        let mut state = Progress::Started;
        let mut reviewed = false;
        let job = revisions.remove(&source).unwrap();
        batch::execute_with_review(
            &plan,
            HashMap::from([(source.clone(), job)]),
            || cancel.get(),
            |_, p| state = p,
            |_, review| {
                assert_eq!(review.alternate_choice(), Some(WrapText));
                assert!(
                    review.notes.contains("59 个单元格的文字被裁切（A2:A60）"),
                    "{}",
                    review.notes
                );
                assert_eq!(fs::read(&output).unwrap(), b"previous delivery");
                reviewed = true;
                match stem.as_str() {
                    "wrap" => WrapText,
                    "skip" => Skip,
                    "cancel" => {
                        cancel.set(true);
                        WrapText
                    }
                    _ => Publish,
                }
            },
        );
        assert!(reviewed);
        if stem == "skip" || stem == "cancel" {
            assert!(matches!(state, Progress::Skipped(_) | Progress::Cancelled));
            assert_eq!(fs::read(output)?, b"previous delivery");
        } else {
            let Progress::Written(note) = state else {
                panic!("{state:?}")
            };
            assert_eq!(note.contains("被裁切"), stem == "file-layout");
            page_counts.push(titora_core::PdfDocument::open(&output)?.page_count());
        }
        assert_eq!(fs::read(source)?, original);
    }
    assert!(page_counts[0] < page_counts[1]);
    Ok(())
}

#[test]
fn visible_csv_batch_uses_the_reviewed_snapshot() -> io::Result<()> {
    use batch::ReviewChoice;
    let d = tempdir()?;
    let src = d.path().join("报价.xlsx");
    fs::write(&src, include_bytes!("fixtures/filtered-quote.xlsx"))?;
    let entries = batch::preview(&[request(&src)], None, &[], || false)?;
    let mut last = Progress::Cancelled;
    batch::execute_with_review(
        &entries,
        HashMap::new(),
        || false,
        |_, state| last = state,
        |_, review| {
            assert_eq!(review.alternate_choice(), Some(ReviewChoice::VisibleCsv));
            assert!(review.notes.contains("20 个隐藏单元格"));
            ReviewChoice::VisibleCsv
        },
    );
    assert!(matches!(last, Progress::Written(_)));
    let csv = fs::read_to_string(entries[0].target())?;
    assert!(csv.contains("Bolt,East,3") && csv.ends_with("191\r\n"));
    assert!(!csv.contains("PrivateCost") && !csv.contains("ManualOnly"));
    Ok(())
}

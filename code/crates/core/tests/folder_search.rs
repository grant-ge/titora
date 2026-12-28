use std::{cell::Cell, collections::BTreeMap, fs, io, path::PathBuf};
use titora_core::{
    Workbook, WorkspaceFile,
    folder_search::{Location, SearchDocument, search},
};

#[test]
fn normalizes_offsets_skips_unreadable_files_and_limits_by_location() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let files: Vec<PathBuf> = ["损坏.xlsx", "混合.md", "说明.MD", "同名.txt"]
        .map(Into::into)
        .into();
    fs::write(root.join(&files[0]), "无效")?;
    fs::write(root.join(&files[1]), "原价\r\n原价\n")?;
    fs::write(
        root.join(&files[2]),
        "\u{feff}标题\r\n😀原价与原价\r\n核对原价",
    )?;
    fs::write(root.join(&files[3]), "原价")?;
    let mut docs = BTreeMap::new();
    let found = search(root, &files, &mut docs, "原价", 2, || false)?;
    assert_eq!(
        (found.skipped, found.truncated, found.hits.len()),
        (2, true, 2)
    );
    let needle = "标题\n😀".len();
    assert_eq!(
        found.hits[0].location,
        Location::Markdown {
            line: 2,
            range: needle..needle + "原价".len()
        }
    );
    let found = search(root, &files, &mut docs, "原价", 1, || false)?;
    assert!(found.truncated && found.hits.len() == 1);
    let counter = Cell::new(0);
    let err = search(root, &files, &mut docs, "原价", 5, || {
        counter.set(counter.get() + 1);
        counter.get() > 3
    })
    .err()
    .unwrap();
    assert_eq!(err.kind(), io::ErrorKind::Interrupted);
    Ok(())
}

#[test]
fn sparse_sheet_uses_visible_display_values_and_working_copy() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let path = root.join("报价.xlsx");
    Workbook::create(&path)?;
    let mut book = Workbook::open(&path)?;
    book.set_text(0, "A1", "已签")?;
    book.save()?;
    book.set_text(0, "XFD1048576", "已签 · 草稿")?;
    book.set_columns_hidden(0, "A1".parse()?, true)?;
    let sheet = book.sheets()[0].name.clone();
    let file = WorkspaceFile::Excel(Box::new(book));
    let mut open = [(path, SearchDocument::snapshot(&file, String::new))].into();
    let files = ["报价.xlsx".into()];
    let found = search(&root, &files, &mut open, "已签", 10, || false)?;
    assert_eq!(found.hits.len(), 1);
    assert_eq!(
        found.hits[0].location,
        Location::Excel {
            sheet: sheet.clone(),
            address: "XFD1048576".into()
        }
    );
    let saved = search(&root, &files, &mut BTreeMap::new(), "已签", 10, || false)?;
    assert_eq!(
        saved.hits[0].location,
        Location::Excel {
            sheet,
            address: "A1".into()
        }
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn skips_symlink_files_and_replaced_directories() -> io::Result<()> {
    let outer = tempfile::tempdir()?;
    let root = outer.path().join("客户");
    fs::create_dir(&root)?;
    fs::write(outer.path().join("private.md"), "报价")?;
    std::os::unix::fs::symlink(outer.path(), root.join("旧目录"))?;
    std::os::unix::fs::symlink(outer.path().join("private.md"), root.join("链接.md"))?;
    let files = ["旧目录/private.md", "链接.md", "../private.md"].map(Into::into);
    let found = search(&root, &files, &mut BTreeMap::new(), "报价", 10, || false)?;
    assert_eq!((found.skipped, found.hits.len()), (3, 0));
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn pdf_search_uses_saved_page_identity_across_moves() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let path = root.join("附件.pdf");
    fs::write(&path, include_bytes!("fixtures/page-review.pdf"))?;
    let mut pdf = titora_core::PdfDocument::open(&path)?;
    let found = search(
        &root,
        &["附件.pdf".into()],
        &mut BTreeMap::new(),
        "215.00",
        1,
        || false,
    )?;
    assert_eq!(found.hits.len(), 1);
    let Location::Pdf {
        page,
        source_page,
        digest,
    } = &found.hits[0].location
    else {
        panic!("缺少 PDF 页位置")
    };
    assert_eq!(*page, 2);
    assert!(found.pages_without_text > 0);
    pdf.move_page(2, 1)?;
    assert_eq!(pdf.resolve_search_page(digest, *source_page), Some(1));
    assert_eq!(pdf.resolve_search_page(&[0; 32], *source_page), None);
    Ok(())
}

#[test]
fn cancelled_sheet_scan_can_retry_and_find_values_past_the_first_batch() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let path = root.join("复核.xlsx");
    Workbook::create(&path)?;
    let mut book = Workbook::open(&path)?;
    let text = (1..=700)
        .map(|row| format!("待核 {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    book.paste_visible_values(0, "A1".parse()?, &text)?;
    book.save()?;
    book.set_text(0, "XFD1048576", "待核 草稿")?;
    let file = WorkspaceFile::Excel(Box::new(book));
    let mut open = [(path, SearchDocument::snapshot(&file, String::new))].into();
    let paths = ["复核.xlsx".into()];
    let calls = Cell::new(0);
    let cancelled = search(&root, &paths, &mut open, "待核", 800, || {
        calls.set(calls.get() + 1);
        calls.get() >= 7
    });
    assert_eq!(cancelled.err().unwrap().kind(), io::ErrorKind::Interrupted);
    let found = search(&root, &paths, &mut open, "待核", 800, || false)?;
    assert_eq!(found.hits.len(), 701);
    assert_eq!(found.hits.last().unwrap().snippet, "待核 草稿");
    let limited = search(&root, &paths, &mut open, "待核", 300, || false)?;
    assert!(limited.truncated);
    assert_eq!(limited.hits.len(), 300);
    for (hit, expected) in limited.hits.iter().zip(&found.hits) {
        assert_eq!(hit.location, expected.location);
    }
    Ok(())
}

#[test]
fn a_parked_query_can_resume_or_cancel_without_losing_its_file_or_prior_hits() -> io::Result<()> {
    use std::{
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    use titora_core::folder_search::{SearchControl, search_controlled};

    let work = tempfile::tempdir()?;
    let root = work.path().canonicalize()?;
    fs::write(root.join("摘要.md"), "待核")?;
    let ledger = "报账明细\n".repeat(1_000_000) + "末行待核";
    fs::write(root.join("流水.md"), ledger)?;
    let paths: Vec<PathBuf> = ["摘要.md", "流水.md"].map(Into::into).into();
    for cancel in [false, true] {
        let control = Arc::new(SearchControl::default());
        let (task_root, task_paths, worker) = (root.clone(), paths.clone(), control.clone());
        let job = thread::spawn(move || {
            search_controlled(
                &task_root,
                &task_paths,
                &mut BTreeMap::new(),
                "待核",
                8,
                &worker,
            )
        });
        let until = Instant::now() + Duration::from_secs(10);
        while control.progress().current.as_ref() != Some(&paths[1]) {
            assert!(Instant::now() < until && !job.is_finished());
            thread::yield_now();
        }
        control.toggle_pause();
        while !control.progress().paused {
            assert!(Instant::now() < until && !job.is_finished());
            thread::sleep(Duration::from_millis(1));
        }
        let p = control.progress();
        assert_eq!(
            (p.completed, p.total, p.current.as_ref()),
            (1, 2, Some(&paths[1]))
        );
        thread::sleep(Duration::from_millis(30));
        assert_eq!(control.progress(), p);
        if cancel {
            control.cancel();
        } else {
            control.toggle_pause();
        }
        let result = job.join().unwrap();
        if cancel {
            assert_eq!(result.err().unwrap().kind(), io::ErrorKind::Interrupted);
        } else {
            let found = result?;
            assert_eq!(found.hits.len(), 2);
            assert!(matches!(
                found.hits[1].location,
                Location::Markdown {
                    line: 1_000_001,
                    ..
                }
            ));
            assert_eq!(control.progress().completed, 2);
        }
    }
    Ok(())
}

#[test]
fn checks_inside_long_markdown_lines_and_decodes_split_utf8() -> io::Result<()> {
    let work = tempfile::tempdir()?;
    let paths = ["报价.md".into()];
    let prefix = "a".repeat(65535);
    fs::write(
        work.path().join(&paths[0]),
        format!("{prefix}价{}\r\n", "b".repeat(65536 * 3)),
    )?;
    let mut docs = BTreeMap::new();
    let found = search(work.path(), &paths, &mut docs, "价", 10, || false)?;
    assert_eq!(
        found.hits[0].location,
        Location::Markdown {
            line: 1,
            range: 65535..65538
        }
    );
    let checks = Cell::new(0);
    let result = search(work.path(), &paths, &mut docs, "价", 10, || {
        checks.set(checks.get() + 1);
        checks.get() == 4
    });
    assert_eq!(result.err().unwrap().kind(), io::ErrorKind::Interrupted);
    Ok(())
}

#[test]
fn markdown_filter_checks_current_file_version_and_prefers_unsaved_edits() -> io::Result<()> {
    use titora_core::{FileIndex, folder_search::search_controlled};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let path = root.join("报价.md");
    let files = ["报价.md".into()];
    fs::write(&path, "Blue")?;
    let index = FileIndex::start(&root)?;
    let query = |q: &str, open: &mut BTreeMap<PathBuf, SearchDocument>| {
        search_controlled(&root, &files, open, q, 10, &index.search_control())
    };
    let mut open = BTreeMap::new();
    assert_eq!(query("缺货", &mut open)?.markdown_bytes_read, 4);
    let absent = query("交货", &mut open)?;
    assert_eq!(
        (absent.markdown_files_filtered, absent.markdown_bytes_read),
        (1, 0)
    );
    let draft = WorkspaceFile::open(&path)?.0;
    open.insert(
        path.clone(),
        SearchDocument::snapshot(&draft, || "交货".into()),
    );
    assert_eq!(query("交货", &mut open)?.hits.len(), 1);
    assert!(query("Blue", &mut open)?.hits.is_empty());
    open.clear();
    // Same-length write with the original modification time restored.
    let original_time = fs::metadata(&path)?.modified()?;
    std::thread::sleep(std::time::Duration::from_millis(10));
    fs::write(&path, "Gold")?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(original_time)?;
    assert_eq!(query("old", &mut open)?.hits.len(), 1);
    assert!(query("Blue", &mut open)?.hits.is_empty());
    let prior = index.search_control();
    index.clear_markdown_cache();
    assert_eq!(index.markdown_cache_usage(), (0, 0));
    let fresh = search_controlled(&root, &files, &mut open, "Gold", 10, &prior)?;
    assert_eq!((fresh.hits.len(), fresh.markdown_bytes_read), (1, 4));
    assert_eq!(index.markdown_cache_usage(), (0, 0));
    assert_eq!(query("Gold", &mut open)?.hits.len(), 1);
    assert_eq!(index.markdown_cache_usage().0, 1);
    fs::remove_file(&path)?;
    fs::write(path, "Sale")?;
    assert_eq!(query("Sale", &mut open)?.hits.len(), 1);
    Ok(())
}

#[test]
fn invalid_markdown_never_populates_cache_and_normalized_hits_keep_exact_offsets() -> io::Result<()>
{
    use titora_core::{FileIndex, folder_search::search_controlled};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("合同.md"), "\u{feff}审批\r\n😀合同\r\n")?;
    fs::write(root.join("错.md"), b"hit\n\xff")?;
    let index = FileIndex::start(root)?;
    for needle in ["缺", "合同", "😀", "hit", "审", "p", "😀合同", "合"] {
        let files = ["合同.md".into(), "错.md".into()];
        let result = search_controlled(
            root,
            &files,
            &mut BTreeMap::new(),
            needle,
            1,
            &index.search_control(),
        )?;
        let plain = search(root, &files, &mut BTreeMap::new(), needle, 1, || false)?;
        assert_eq!(
            (result.skipped, result.truncated),
            (plain.skipped, plain.truncated)
        );
        let coords = |r: titora_core::folder_search::Matches| {
            r.hits
                .into_iter()
                .map(|h| (h.relative, h.location, h.snippet))
                .collect::<Vec<_>>()
        };
        assert_eq!(coords(result), coords(plain));
        assert_eq!(index.markdown_cache_usage().0, 1);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn recognized_pages_are_borrowed_only_for_the_live_session() -> io::Result<()> {
    use std::sync::Arc;
    use titora_core::{PdfDocument, folder_search::OcrIndex};
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let path = root.join("scan.pdf");
    fs::write(&path, include_bytes!("fixtures/page-review.pdf"))?;
    let doc = PdfDocument::open(&path)?;
    let cache = Arc::new(OcrIndex::new(vec![
        (3, "扫描附表 12345".into()),
        (3, "扫描附表 12345".into()),
    ]));
    let mut docs = [(
        path,
        SearchDocument::RecognizedPdf(doc, Arc::downgrade(&cache)),
    )]
    .into();
    let files = ["scan.pdf".into()];
    let result = search(&root, &files, &mut docs, "扫描附表", 10, || false)?;
    assert_eq!(result.hits.len(), 1);
    assert_eq!(
        result.hits[0].location,
        Location::Recognized {
            page: 3,
            index: 0,
            session: cache.id()
        }
    );
    drop(cache);
    assert!(
        search(&root, &files, &mut docs, "扫描附表", 10, || false)?
            .hits
            .is_empty()
    );
    Ok(())
}

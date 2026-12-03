use docone_core::FileIndex;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use tempfile::tempdir;

fn wait_for_index(index: &FileIndex) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !index.search("", 0).finished {
        assert!(Instant::now() < deadline, "index did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn names_and_paths_include_collapsed_folders_and_use_stable_ranking() {
    let temp = tempdir().unwrap();
    for dir in ["上海/客户", "资料"] {
        fs::create_dir_all(temp.path().join(dir)).unwrap();
        fs::write(temp.path().join(dir).join("报价.MD"), [0xff, 0]).unwrap();
    }
    fs::write(temp.path().join("报价.MD.old"), "").unwrap();
    let index = FileIndex::start(temp.path()).unwrap();
    wait_for_index(&index);
    let hits = index.search("报价.md", 2);
    assert_eq!(hits.total, 3);
    assert_eq!(
        hits.paths,
        [
            PathBuf::from("资料/报价.MD"),
            PathBuf::from("上海/客户/报价.MD")
        ]
    );
    assert_eq!(
        index.search("客户\\报价", 8).paths,
        [PathBuf::from("上海/客户/报价.MD")]
    );
    assert_eq!(index.search("不存在", 8).total, 0);
}

#[test]
fn switching_roots_isolates_results_and_new_files_do_not_duplicate() {
    let old = tempdir().unwrap();
    let current = tempdir().unwrap();
    fs::write(old.path().join("旧文档.md"), "").unwrap();
    let one = FileIndex::start(old.path()).unwrap();
    let two = FileIndex::start(current.path()).unwrap();
    drop(one);
    wait_for_index(&two);
    let path = two.root().join("新建.md");
    fs::write(&path, "").unwrap();
    two.file_created(&path);
    two.file_created(&path);
    two.file_created(&old.path().join("旧文档.md"));
    assert_eq!(two.search("", 8).paths, [PathBuf::from("新建.md")]);
}

#[cfg(unix)]
#[test]
fn folder_links_do_not_recurse_outside_the_workspace_or_into_loops() {
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    fs::write(other.path().join("外部.md"), "").unwrap();
    std::os::unix::fs::symlink(other.path(), root.path().join("跳转")).unwrap();
    std::os::unix::fs::symlink(root.path(), root.path().join("循环")).unwrap();
    let index = FileIndex::start(root.path()).unwrap();
    wait_for_index(&index);
    assert_eq!(index.search("", 16).total, 0);
}

#[test]
#[ignore = "creates and removes 50,000 local files for the large-directory acceptance case"]
fn measure_fifty_thousand_files() {
    let dir = tempdir().unwrap();
    for folder in 0..100 {
        let subdir = dir.path().join(format!("客户-{folder:03}"));
        fs::create_dir(&subdir).unwrap();
        for file in 0..500 {
            fs::File::create(subdir.join(format!("报价-{file:03}.md"))).unwrap();
        }
    }
    let start = Instant::now();
    let index = FileIndex::start(dir.path()).unwrap();
    let mut first_batch = None;
    let ready = loop {
        let result = index.search("报价-499.md", 12);
        if result.total > 0 {
            first_batch.get_or_insert_with(|| start.elapsed());
        }
        if result.finished {
            break result;
        }
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(10));
    };
    let complete = start.elapsed();
    assert_eq!(ready.total, 100);
    assert_eq!(ready.paths.len(), 12);
    let query = Instant::now();
    let found = index.search("客户-087/报价-499.md", 12);
    let query_time = query.elapsed();
    assert_eq!(found.paths, [PathBuf::from("客户-087/报价-499.md")]);
    assert_eq!(index.search("", 0).total, 50_000);
    let old = index.root().join("客户-087/报价-499.md");
    let new = index.root().join("客户-088/修订金额.md");
    let rename = Instant::now();
    fs::rename(old, new).unwrap();
    while index.search("修订金额", 1).total == 0 {
        assert!(rename.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(index.search("客户-087/报价-499", 1).total, 0);
    assert_eq!(index.search("", 0).total, 50_000);
    let updated = rename.elapsed();
    let revision = index.revision();
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(index.revision(), revision);
    eprintln!(
        "first matching batch={:?}, complete={complete:?}, path query={query_time:?}, rename visible={updated:?}",
        first_batch.unwrap()
    );
}

#[test]
fn content_scope_survives_restart_and_preserves_filename_catalog() -> std::io::Result<()> {
    use docone_core::{folder_search, preferences::Settings};
    use std::path::Path;

    let temp = tempdir()?;
    let root = temp.path().canonicalize()?.join("合同");
    let other = temp.path().canonicalize()?.join("其他合同");
    let current = Path::new("归档待审/报价.md");
    let archived = Path::new("归档/去年/报价.md");
    for workspace in [&root, &other] {
        for file in [current, archived] {
            let path = workspace.join(file);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, "订单 215.00")?;
        }
    }
    let index = FileIndex::start(&root)?;
    wait_for_index(&index);
    let mut settings = Settings::default();
    for invalid in [&root, &other, &root.join(current)] {
        assert!(settings.exclude_search_directory(&root, invalid).is_err());
    }
    for _ in 0..2 {
        settings.exclude_search_directory(&root, &root.join("归档"))?;
    }
    settings.exclude_search_directory(&other, &other.join("归档待审"))?;
    settings.save(temp.path())?;
    let mut settings = Settings::load(temp.path())?;
    let excluded = settings.search_exclusions(&root).unwrap();
    assert_eq!(excluded.directories().len(), 1);
    let (paths, skipped) = index.document_paths_in(excluded).unwrap();
    assert_eq!(skipped, 0);
    assert_eq!(paths, [current]);
    let matches =
        folder_search::search(&root, &paths, &mut Default::default(), "215.00", 8, || {
            false
        })?;
    assert_eq!(matches.hits.len(), 1);
    assert_eq!(matches.hits[0].relative, current);
    assert_eq!(index.search("报价.md", 8).total, 2);
    settings.include_search_directory(&root, Path::new("归档"));
    settings.save(temp.path())?;
    let settings = Settings::load(temp.path())?;
    assert!(settings.search_exclusions(&root).is_none());
    assert_eq!(index.document_paths().unwrap().0.len(), 2);
    assert!(
        settings
            .search_exclusions(&other)
            .unwrap()
            .excludes_file(current)
    );
    Ok(())
}

#[test]
fn workspace_usage_counts_supported_paths_without_reading_or_sizing_the_documents()
-> std::io::Result<()> {
    use docone_core::preferences::Settings;
    let workspace = tempdir()?;
    let root = workspace.path().canonicalize()?;
    let archive = root.join("归档");
    fs::create_dir(&archive)?;
    fs::File::create_new(root.join("客户.md"))?;
    fs::File::create_new(root.join("附件.bin"))?;
    fs::write(archive.join("报价.XLSX"), b"malformed")?;
    let index = FileIndex::start(&root)?;
    wait_for_index(&index);
    let full = index.usage(&Default::default());
    assert!(full.finished);
    assert_eq!(
        (full.files, full.directories, full.candidates, full.skipped),
        (3, 2, 2, 0)
    );
    let mut prefs = Settings::default();
    prefs.exclude_search_directory(&root, &archive)?;
    let part = index.usage(prefs.search_exclusions(&root).unwrap());
    assert_eq!(part.candidates, 1);
    assert_eq!(full.estimated_catalog_bytes, part.estimated_catalog_bytes);
    fs::OpenOptions::new()
        .write(true)
        .open(root.join("附件.bin"))?
        .set_len(10_000_000)?;
    assert_eq!(
        index.usage(&Default::default()).estimated_catalog_bytes,
        full.estimated_catalog_bytes
    );
    assert_eq!(index.search_snapshot_bytes()?, 0);
    Ok(())
}

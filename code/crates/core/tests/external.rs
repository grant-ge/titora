use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;
use titora_core::{DiskContent, Document, DraftStore, FileIndex, Tree, WorkspaceFile};
fn eventually(mut test: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !test() {
        assert!(Instant::now() < deadline, "workspace did not converge");
        thread::sleep(Duration::from_millis(25));
    }
}
fn outside(dir: &Path, script: &str) {
    assert!(
        Command::new("python3")
            .current_dir(dir)
            .args(["-c", script])
            .status()
            .unwrap()
            .success()
    );
}
#[test]
fn tree_and_quick_open_converge_after_nested_moves_replacements_and_root_recreation() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("客户");
    fs::create_dir_all(root.join("甲/嵌套")).unwrap();
    fs::write(root.join("甲/嵌套/合同.md"), "初稿").unwrap();
    let mut tree = Tree::open(&root).unwrap();
    tree.toggle(&tree.root.join("甲")).unwrap();
    tree.toggle(&tree.root.join("甲/嵌套")).unwrap();
    let index = FileIndex::start(&root).unwrap();
    eventually(|| index.search("合同", 1).finished);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&root, root.join("目录别名")).unwrap();
    fs::rename(root.join("甲/嵌套"), root.join("乙")).unwrap();
    fs::write(root.join("甲/新报价.xlsx"), [0xff]).unwrap();
    fs::rename(root.join("乙/合同.md"), root.join("乙/最终.md")).unwrap();
    eventually(|| {
        index.sync_tree(&mut tree);
        index.search("合同", 1).total == 0
            && index.search("乙/最终", 1).total == 1
            && tree
                .visible()
                .iter()
                .any(|(e, _, _)| e.path.ends_with("甲/新报价.xlsx"))
    });
    assert!(!tree.expanded_paths().iter().any(|p| p.ends_with("嵌套")));
    assert!(tree.expanded_paths().iter().any(|p| p.ends_with("乙")));
    assert!(
        tree.visible()
            .iter()
            .any(|(e, _, _)| e.path.ends_with("乙/最终.md"))
    );
    fs::remove_file(root.join("乙/最终.md")).unwrap();
    fs::remove_dir(root.join("乙")).unwrap();
    fs::write(root.join("乙"), "同名文件").unwrap();
    eventually(|| {
        index.sync_tree(&mut tree);
        index.search("乙", 8).paths == [std::path::PathBuf::from("乙")]
            && tree
                .visible()
                .iter()
                .any(|(e, _, open)| e.path.ends_with("乙") && !e.directory && !open)
    });
    fs::remove_dir_all(&root).unwrap();
    eventually(|| {
        index.sync_tree(&mut tree);
        index.search("", 1).total == 0 && tree.visible().is_empty()
    });
    fs::create_dir(&root).unwrap();
    fs::write(root.join("重建.md"), "ok").unwrap();
    eventually(|| {
        index.sync_tree(&mut tree);
        index.search("重建", 1).total == 1 && tree.visible().len() == 1
    });
}
#[test]
fn file_moves_keep_working_revision_and_recovery_path() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("归档")).unwrap();
    let first = dir.join("报价.md");
    fs::write(&first, "原始报价").unwrap();
    let (mut doc, _) = WorkspaceFile::open(&first).unwrap();
    let mut watch = doc.watch_disk();
    assert_eq!(watch.poll().content, DiskContent::Current);
    let dest = dir.join("归档/报价修订.md");
    fs::rename(&first, &dest).unwrap();
    let report = watch.poll();
    assert!(report.moved());
    assert_eq!(report.content, DiskContent::Current);
    doc.follow_move(&report).unwrap();
    let WorkspaceFile::Markdown(md) = &doc else {
        unreachable!()
    };
    let store = DraftStore::new(dir.join("草稿")).unwrap();
    let draft = store.checkpoint(None, md, "本地修订").unwrap();
    assert_eq!(
        DraftStore::read(&draft).unwrap().document.path(),
        dest.canonicalize().unwrap()
    );
    doc.save("本地修订").unwrap();
    assert_eq!(fs::read_to_string(dest).unwrap(), "本地修订");
    assert!(!first.exists());
}
#[test]
fn atomic_replacement_deletion_and_reappearance_never_discard_local_text() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("合同.md");
    fs::write(&path, "base").unwrap();
    let (mut doc, _) = WorkspaceFile::open(&path).unwrap();
    let mut watch = doc.watch_disk();
    assert_eq!(watch.poll().content, DiskContent::Current);
    fs::rename(&path, dir.join("backup.md")).unwrap();
    fs::write(&path, "外部替换").unwrap();
    let report = watch.poll();
    assert_eq!(report.content, DiskContent::Modified);
    assert!(!report.moved());
    assert!(doc.save("草稿").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "外部替换");
    fs::remove_file(&path).unwrap();
    assert_eq!(watch.poll().content, DiskContent::Missing);
    fs::write(&path, "base").unwrap();
    assert_eq!(watch.poll().content, DiskContent::Current);
    doc.save_as(&dir.join("合同副本.md"), "草稿").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "base");
}
#[test]
#[ignore = "independent Python process changes a live workspace in two stages"]
fn another_process_edits_moves_and_deletes_an_open_document() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("客户.md"), "# 本地报价").unwrap();
    let mut tree = Tree::open(dir).unwrap();
    let index = FileIndex::start(dir).unwrap();
    let (mut doc, _) = WorkspaceFile::open(&dir.join("客户.md")).unwrap();
    let mut watch = doc.watch_disk();
    watch.poll();
    eventually(|| index.search("", 0).finished);
    outside(
        dir,
        "from pathlib import Path as P\np=P('客户.md');p.rename('客户终稿.md');P('客户终稿.md').write_text('# 外部报价',encoding='utf-8');P('附件').mkdir();P('附件/金额.xlsx').touch()",
    );
    eventually(|| {
        index.sync_tree(&mut tree);
        index.search("附件/金额", 1).total == 1
            && tree
                .visible()
                .iter()
                .any(|(e, _, _)| e.path.ends_with("客户终稿.md"))
    });
    let report = watch.poll();
    assert!(report.moved());
    assert_eq!(report.content, DiskContent::Modified);
    doc.follow_move(&report).unwrap();
    assert!(doc.save("# 私有改动").is_err());
    let (_, disk) = Document::open(doc.path()).unwrap();
    assert_eq!(disk, "# 外部报价");
    doc.save_as(&dir.join("另存.md"), "# 私有改动").unwrap();
    outside(
        dir,
        "from pathlib import Path as P\nP('客户终稿.md').unlink();P('附件/金额.xlsx').unlink();P('附件').rmdir()",
    );
    eventually(|| {
        index.sync_tree(&mut tree);
        index.search("", 3).total == 1 && tree.visible().len() == 1
    });
    assert_eq!(fs::read_to_string(doc.path()).unwrap(), "# 私有改动");
}

#[cfg(target_os = "macos")]
#[test]
fn office_edits_and_pdf_page_order_follow_renames_through_save_and_reopen() {
    use titora_core::CellValue;
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("归档")).unwrap();
    fs::write(dir.join("source.md"), "签署人 李先生").unwrap();
    let (md, text) = Document::open(&dir.join("source.md")).unwrap();
    md.export_docx(&text, &dir.join("合同.docx"), Default::default())
        .unwrap();
    fs::write(dir.join("报价.xlsx"), include_bytes!("fixtures/quote.xlsx")).unwrap();
    fs::write(dir.join("附件.pdf"), include_bytes!("fixtures/reader.pdf")).unwrap();
    for name in ["合同.docx", "报价.xlsx", "附件.pdf"] {
        let path = dir.join(name);
        let (mut file, _) = WorkspaceFile::open(&path).unwrap();
        match &mut file {
            WorkspaceFile::Word(w) => w.set_text(0, "签署人 陈女士").unwrap(),
            WorkspaceFile::Excel(w) => w.set_number(0, "B2", 4.).unwrap(),
            WorkspaceFile::Pdf(p) => p.move_page(2, 1).unwrap(),
            _ => unreachable!(),
        }
        let mut watch = file.watch_disk();
        assert_eq!(watch.poll().content, DiskContent::Current);
        let archive = dir.join("归档").join(name);
        fs::rename(&path, &archive).unwrap();
        let moved = watch.poll();
        assert!(moved.moved());
        file.follow_move(&moved).unwrap();
        fs::write(&path, "同名新文件").unwrap();
        file.save("").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "同名新文件");
        let (mut reopened, _) = WorkspaceFile::open(&archive).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| assert_eq!(reopened.watch_disk().poll().content, DiskContent::Current))
                .join()
                .unwrap();
        });
        match &mut reopened {
            WorkspaceFile::Word(w) => assert_eq!(w.text(0), Some("签署人 陈女士")),
            WorkspaceFile::Excel(w) => assert_eq!(w.cell(0, "B2").unwrap(), CellValue::Number(4.)),
            WorkspaceFile::Pdf(p) => {
                assert_eq!(p.search("215.00", 1, || false).unwrap().hits[0].page, 1)
            }
            _ => unreachable!(),
        }
    }
}
#[test]
fn stale_move_does_not_redirect_a_tab_to_a_replacement() {
    let temp = tempdir().unwrap();
    let orig = temp.path().join("old.md");
    let dest = temp.path().join("new.md");
    fs::write(&orig, "原稿").unwrap();
    let (mut doc, _) = WorkspaceFile::open(&orig).unwrap();
    let mut watch = doc.watch_disk();
    watch.poll();
    fs::rename(&orig, &dest).unwrap();
    let evidence = watch.poll();
    assert!(evidence.moved());
    fs::rename(&dest, temp.path().join("elsewhere.md")).unwrap();
    fs::write(&dest, "原稿").unwrap();
    assert!(doc.follow_move(&evidence).is_err());
    assert!(doc.path().ends_with("old.md"));
}
#[cfg(unix)]
#[test]
fn replacing_source_with_matching_symlink_offers_copy_and_preserves_link() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("合同.md");
    let target = tmp.path().join("原件.md");
    fs::write(&path, "same bytes").unwrap();
    let (mut doc, _) = WorkspaceFile::open(&path).unwrap();
    let mut watch = doc.watch_disk();
    watch.poll();
    fs::rename(&path, &target).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(matches!(watch.poll().content, DiskContent::Unavailable(_)));
    assert!(doc.save("edited").is_err());
    assert!(path.is_symlink());
    assert_eq!(fs::read(target).unwrap(), b"same bytes");
    doc.save_as(&tmp.path().join("修订.md"), "edited").unwrap();
}
#[cfg(target_os = "macos")]
#[test]
fn case_only_rename_keeps_the_spelling_shown_in_finder() {
    let temp = tempdir().unwrap();
    let old = temp.path().join("report.md");
    let new = temp.path().join("Report.md");
    fs::write(&old, "sample").unwrap();
    let (mut doc, _) = WorkspaceFile::open(&old).unwrap();
    let mut watch = doc.watch_disk();
    watch.poll();
    fs::rename(old, &new).unwrap();
    let report = watch.poll();
    assert!(report.moved(), "{report:?}");
    doc.follow_move(&report).unwrap();
    assert_eq!(doc.path().file_name(), new.file_name());
}

use docone_core::{Document, DraftStore, Tree};
use std::fs;
use tempfile::tempdir;

#[test]
fn tree_to_editor_to_disk_preserves_chinese_bom_and_windows_newlines() {
    let folder = tempdir().unwrap();
    let nested = folder.path().join("客户");
    fs::create_dir(&nested).unwrap();
    let path = nested.join("报价.MD");
    fs::write(&path, "\u{feff}# 上海\r\n原价\r\n").unwrap();
    fs::write(folder.path().join("合同.pdf"), "placeholder").unwrap();
    let mut tree = Tree::open(folder.path()).unwrap();
    assert_eq!(tree.visible().len(), 2);
    let dir = tree.visible()[0].0.path.clone();
    tree.toggle(&dir).unwrap();
    let (entry, depth, _) = tree.visible()[1];
    assert_eq!(depth, 1);
    let (mut doc, text) = Document::open(&entry.path).unwrap();
    doc.save(&text.replace("原价", "新价")).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "\u{feff}# 上海\r\n新价\r\n"
    );
    assert_eq!(Document::open(&path).unwrap().1, "# 上海\n新价\n");
    tree.toggle(&dir).unwrap();
    assert_eq!(tree.visible().len(), 2);
}

#[test]
fn restored_draft_detects_external_edit_and_can_be_saved_separately() {
    let home = tempdir().unwrap();
    let store = DraftStore::new(home.path().join("drafts")).unwrap();
    let path = home.path().join("note.md");
    fs::write(&path, "v1").unwrap();
    let (one, _) = Document::open(&path).unwrap();
    let slot = store.checkpoint(None, &one, "draft").unwrap();
    store.checkpoint(Some(&slot), &one, "我的修改").unwrap();
    assert_eq!(store.entries().unwrap(), vec![slot.clone()]);
    let mut recovered = DraftStore::read(&slot).unwrap();
    fs::write(&path, "别人的修改").unwrap();
    assert!(recovered.document.save(&recovered.text).is_err());
    assert!(recovered.document.save_as(&path, &recovered.text).is_err());
    let copy = home.path().join("另一份.md");
    let mut doc = recovered.document.save_as(&copy, &recovered.text).unwrap();
    doc.save("继续修改").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "别人的修改");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "继续修改");
}

#[test]
fn reject_unknown_encoding_mixed_endings_and_non_markdown_without_writing() {
    let dir = tempdir().unwrap();
    for (name, data) in [
        ("文本.md", b"\xff".as_slice()),
        ("mixed.md", b"a\r\nb\n"),
        ("doc.docx", b"PK"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, data).unwrap();
        assert!(Document::open(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), data);
    }
}

#[test]
fn missing_original_is_not_recreated_by_save() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "a").unwrap();
    let (mut doc, _) = Document::open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(doc.save("new").is_err());
    assert!(!path.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn separate_drafts_cannot_overwrite_each_other() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("notes.md");
    fs::write(&path, "original").unwrap();
    let (doc, _) = Document::open(&path).unwrap();
    let store = DraftStore::new(dir.path().join("drafts")).unwrap();
    let first = store.checkpoint(None, &doc, "甲").unwrap();
    let second = store.checkpoint(None, &doc, "乙").unwrap();
    store.checkpoint(Some(&first), &doc, "丙").unwrap();
    assert_eq!(store.entries().unwrap().len(), 2);
    assert_eq!(DraftStore::read(&first).unwrap().text, "丙");
    assert_eq!(DraftStore::read(&second).unwrap().text, "乙");
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
}

#[test]
fn saving_empty_or_lf_only_files_preserves_final_newline_choice() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("report.md");
    for content in ["", "正文", "正文\n", "\u{feff}标题\n\n"] {
        fs::write(&path, content).unwrap();
        let (mut doc, text) = Document::open(&path).unwrap();
        doc.save(&text).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
    }
}

#[test]
fn creating_markdown_never_overwrites_an_existing_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("笔记.md");
    let mut doc = Document::create(&path).unwrap();
    doc.save("初稿").unwrap();
    assert_eq!(
        Document::create(&path).err().unwrap().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(Document::open(&path).unwrap().1, "初稿");
    assert!(Document::create(&dir.path().join("错.docx")).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn new_document_shows_in_expanded_parent_and_collapsed_parent_stays_closed() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let sub = root.join("项目");
    fs::create_dir(&sub).unwrap();
    let mut tree = Tree::open(&root).unwrap();
    let doc = Document::create(&sub.join("笔记.md")).unwrap();
    tree.file_created(doc.path()).unwrap();
    assert_eq!(tree.visible().len(), 1);
    tree.toggle(&sub).unwrap();
    let copy = doc.save_as(&sub.join("副本.md"), "新版").unwrap();
    tree.file_created(copy.path()).unwrap();
    assert_eq!(tree.visible().len(), 3);
    assert!(
        tree.visible()
            .iter()
            .any(|(entry, _, _)| entry.path == copy.path())
    );
}

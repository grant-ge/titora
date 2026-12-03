use docone_core::{Document, DraftStore, SavedTab, Session, Tree};
use std::fs;
use tempfile::tempdir;

#[test]
fn restart_merges_clean_files_and_drafts_without_overwriting_external_edits() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let clean = root.join("说明.md");
    let dirty = root.join("修改.md");
    let gone = root.join("已删除.md");
    fs::write(&clean, "a").unwrap();
    fs::write(&dirty, "b").unwrap();
    let (doc, _) = Document::open(&dirty).unwrap();
    let store = DraftStore::new(root.join("drafts")).unwrap();
    let session = Session {
        tabs: vec![gone, clean.clone(), dirty.clone()]
            .into_iter()
            .map(|path| SavedTab {
                path,
                draft: None,
                text_position: None,
                grid: None,
            })
            .collect(),
        active: Some(2),
        pinned: Some(1),
        preview: true,
        ..Default::default()
    };
    session.save(&root).unwrap();
    let slot = store.checkpoint(None, &doc, "保留草稿").unwrap();
    fs::write(&clean, "最新版本").unwrap();
    fs::write(&dirty, "外部修改").unwrap();
    let session = Session::load(&root).unwrap();
    let mut restored = session.restore_tabs(Some(&store));
    assert!(session.preview);
    assert_eq!((restored.active, restored.pinned), (Some(1), Some(0)));
    assert_eq!(restored.warnings.len(), 1);
    assert_eq!(restored.tabs.len(), 2);
    assert_eq!(restored.tabs[0].text, "最新版本");
    assert_eq!(restored.tabs[1].draft, Some(slot));
    assert_eq!(restored.tabs[1].text, "保留草稿");
    assert!(restored.tabs[1].document.save("保留草稿").is_err());
    assert_eq!(fs::read_to_string(dirty).unwrap(), "外部修改");
}

#[test]
fn assigns_distinct_drafts_even_when_source_disappears() {
    let dir = tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("笔记.md");
    let doc = Document::create(&path).unwrap();
    let store = DraftStore::new(dir.path().join("drafts")).unwrap();
    let one = store.checkpoint(None, &doc, "一").unwrap();
    store.checkpoint(None, &doc, "二").unwrap();
    fs::remove_file(&path).unwrap();
    let session = Session {
        tabs: vec![
            SavedTab {
                path: path.clone(),
                draft: None,
                text_position: None,
                grid: None,
            },
            SavedTab {
                path,
                draft: Some(one),
                text_position: None,
                grid: None,
            },
        ],
        ..Default::default()
    };
    let restored = session.restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty());
    assert_eq!(
        restored
            .tabs
            .iter()
            .map(|tab| tab.text.as_str())
            .collect::<Vec<_>>(),
        ["二", "一"]
    );
    assert_eq!(Session::default().restore_tabs(Some(&store)).tabs.len(), 2);
    let reviewed = Session {
        review_unopened_drafts: true,
        ..session
    };
    reviewed.save(dir.path()).unwrap();
    let selected = Session::load(dir.path())
        .unwrap()
        .restore_tabs(Some(&store));
    assert_eq!(selected.tabs.len(), 1);
    assert_eq!(selected.tabs[0].text, "一");
    assert_eq!(selected.warnings.len(), 1);
    assert_eq!(store.entries().unwrap().len(), 2);
}

#[test]
fn tree_reopens_recorded_branches_and_skips_missing_directories() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("甲/乙")).unwrap();
    fs::create_dir(root.join("丙")).unwrap();
    fs::write(root.join("甲/乙/项目.md"), "").unwrap();
    let mut tree = Tree::open(&root).unwrap();
    for part in ["甲", "甲/乙", "丙"] {
        tree.toggle(&root.join(part)).unwrap();
    }
    let session = Session {
        root: Some(root.clone()),
        expanded: tree.expanded_paths(),
        ..Default::default()
    };
    session.save(&root).unwrap();
    fs::remove_dir(root.join("丙")).unwrap();
    let saved = Session::load(&root).unwrap();
    let mut reopened = Tree::open(saved.root.as_ref().unwrap()).unwrap();
    assert!(reopened.restore_expanded(&saved.expanded).is_empty());
    assert!(
        reopened
            .visible()
            .iter()
            .any(|(e, _, _)| e.path.ends_with("项目.md"))
    );
    assert_eq!(reopened.expanded_paths().len(), 2);
}

#[test]
fn temporary_tab_remaps_after_missing_files_and_cannot_replace_a_draft_or_reference() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("合同.md");
    let doc = Document::create(&path).unwrap();
    let tabs = vec![root.join("已删除.md"), path]
        .into_iter()
        .map(|path| SavedTab {
            path,
            draft: None,
            text_position: None,
            grid: None,
        })
        .collect();
    let mut session = Session {
        tabs,
        active: Some(1),
        temporary: Some(1),
        ..Default::default()
    };
    session.save(&root).unwrap();
    let restored = Session::load(&root).unwrap().restore_tabs(None);
    assert_eq!(restored.active, Some(0));
    assert_eq!(restored.temporary, Some(0));
    session.pinned = Some(1);
    assert!(session.restore_tabs(None).temporary.is_none());
    session.pinned = None;
    let store = DraftStore::new(root.join("drafts")).unwrap();
    store.checkpoint(None, &doc, "改动已保留").unwrap();
    let restored = session.restore_tabs(Some(&store));
    assert!(restored.temporary.is_none());
    assert_eq!(restored.tabs[0].text, "改动已保留");
}

#[test]
fn edit_groups_remap_surviving_documents_and_collapse_if_one_is_missing() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for name in ["contract.md", "quote.md", "notes.md"] {
        fs::write(root.join(name), name).unwrap();
    }
    let session = Session {
        tabs: ["gone.md", "notes.md", "contract.md", "quote.md"]
            .map(|name| SavedTab {
                path: root.join(name),
                draft: None,
                grid: None,
                text_position: None,
            })
            .into(),
        active: Some(3),
        editing_peer: Some(2),
        active_on_right: true,
        ..Default::default()
    };
    session.save(&root).unwrap();
    let saved = Session::load(&root).unwrap();
    assert!(saved.active_on_right);
    let both = saved.restore_tabs(None);
    assert_eq!((both.active, both.editing_peer), (Some(2), Some(1)));
    fs::remove_file(root.join("quote.md")).unwrap();
    let only_peer = saved.restore_tabs(None);
    assert_eq!((only_peer.active, only_peer.editing_peer), (Some(1), None));
    assert_eq!(only_peer.tabs[1].document.path(), root.join("contract.md"));
    fs::write(root.join("quote.md"), "external").unwrap();
    fs::remove_file(root.join("contract.md")).unwrap();
    let only_active = saved.restore_tabs(None);
    assert_eq!(
        (only_active.active, only_active.editing_peer),
        (Some(1), None)
    );
}

#[test]
fn shared_source_session_keeps_one_draft_and_two_byte_selections() {
    let d = tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let path = root.join("共享.md");
    fs::write(&path, "合同📄").unwrap();
    let (doc, _) = Document::open(&path).unwrap();
    let drafts = DraftStore::new(root.join("drafts")).unwrap();
    let text = "新合同📄";
    let id = drafts.checkpoint(None, &doc, text).unwrap();
    let mark = |anchor, caret| docone_core::TextBookmark {
        paragraph: None,
        bytes: text.len(),
        anchor,
        caret,
    };
    let session = Session {
        tabs: vec![
            SavedTab {
                path: root.join("gone.md"),
                draft: None,
                grid: None,
                text_position: None,
            },
            SavedTab {
                path: path.clone(),
                draft: Some(id.clone()),
                grid: None,
                text_position: Some(mark(0, 3)),
            },
        ],
        active: Some(1),
        editing_peer: Some(1),
        active_on_right: true,
        peer_selection: Some(mark(text.len(), 9)),
        source_scroll: Some([[0., 0.], [0., -200.]]),
        ..Default::default()
    };
    session.save(&root).unwrap();
    fs::write(&path, "外部合同").unwrap();
    let loaded = Session::load(&root).unwrap();
    let restored = loaded.restore_tabs(Some(&drafts));
    assert_eq!((restored.active, restored.editing_peer), (Some(0), Some(0)));
    assert_eq!(restored.tabs.len(), 1);
    assert_eq!(restored.tabs[0].draft.as_ref(), Some(&id));
    assert_eq!(restored.tabs[0].text, text);
    assert_eq!(restored.tabs[0].text_position.unwrap().caret, 3);
    assert_eq!(loaded.peer_selection.unwrap().anchor, text.len());
    assert_eq!(loaded.source_scroll.unwrap()[1][1], -200.);
}

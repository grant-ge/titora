use std::{fs, io, path::Path};
use tempfile::tempdir;
use titora_core::{Document, DraftStore, SavedTab, Session, Tree, WorkspaceFile};
fn tab(path: &Path) -> SavedTab {
    SavedTab {
        path: path.into(),
        draft: None,
        text_position: None,
        grid: None,
    }
}

#[test]
fn delayed_draft_never_loads_the_original_as_its_body() -> io::Result<()> {
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    let store = DraftStore::new(root.join("drafts"))?;
    let a = Document::create(&root.join("a.md"))?;
    let b = Document::create(&root.join("b.md"))?;
    let text = "字".repeat(100000);
    let slot = store.checkpoint(None, &b, &text)?;
    let session = Session {
        active: Some(0),
        tabs: vec![
            tab(a.path()),
            SavedTab {
                draft: Some(slot.clone()),
                ..tab(b.path())
            },
        ],
        ..Default::default()
    };
    fs::remove_file(b.path())?;
    let result = session.restore_visible(Some(&store));
    assert!(matches!(&result.tabs[1].document,WorkspaceFile::Text(d) if d.is_deferred()));
    assert!(result.tabs[1].text.is_empty());
    assert_eq!(result.tabs[1].draft.as_ref(), Some(&slot));
    assert_eq!(DraftStore::read_linked(&slot, b.path())?.1, text);
    assert!(DraftStore::read_linked(&slot, a.path()).is_err());
    assert_eq!(session.restore_tabs(Some(&store)).tabs[1].text, text);
    Ok(())
}
#[test]
fn batch_failure_preserves_first_slot_and_completed_retirement_is_replayable() -> io::Result<()> {
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    let drafts = root.join("drafts");
    let store = DraftStore::new(drafts.clone())?;
    let mut doc = Document::create(&root.join("a.md"))?;
    let slot = store.checkpoint(None, &doc, "old")?;
    let bad = drafts.join("bad.draft");
    fs::create_dir(&bad)?;
    assert!(DraftStore::retire(&[&slot, &bad]).is_err());
    assert_eq!(DraftStore::read(&slot)?.text, "old");
    fs::remove_dir(&bad)?;
    doc.save("new")?;
    let session = Session {
        tabs: vec![SavedTab {
            draft: Some(slot.clone()),
            ..tab(doc.path())
        }],
        ..Default::default()
    };
    let marker = drafts.join(".interrupted.retired");
    fs::write(
        &marker,
        serde_json::to_vec(&[slot.file_name().unwrap().to_str().unwrap()])?,
    )?;
    assert_eq!(session.restore_tabs(Some(&store)).tabs[0].text, "new");
    assert!(store.inventory(&Default::default())?.drafts.is_empty());
    let reopened = DraftStore::new(drafts)?;
    assert!(!slot.exists() && !marker.exists());
    assert!(reopened.entries()?.is_empty());
    Ok(())
}
#[test]
fn markdown_limit_includes_bom_and_crlf_and_preserves_original() -> io::Result<()> {
    let dir = tempdir()?;
    let file = dir.path().join("doc.md");
    fs::write(&file, "\u{feff}abc\r\n")?;
    let (mut doc, body) = Document::open(&file)?;
    assert_eq!(body, "abc\n");
    doc.save("甲\n乙\n")?;
    assert_eq!(fs::read_to_string(&file)?, "\u{feff}甲\r\n乙\r\n");
    let mut text = "x".repeat((32 << 20) - 4);
    text.push('\n');
    assert!(doc.save(&text).is_err());
    assert_eq!(fs::read_to_string(&file)?, "\u{feff}甲\r\n乙\r\n");
    let copy = dir.path().join("copy.md");
    doc.save_as(&copy, &text)?;
    assert!(Document::open(&copy)?.0.is_read_only());
    assert!(doc.save("bad\rtext").is_err());
    Ok(())
}

#[test]
fn folded_branch_keeps_only_expansion_choices_and_revalidates_children() -> io::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    let parent = root.join("branch");
    let nested = parent.join("child");
    fs::create_dir_all(&nested)?;
    fs::write(nested.join("a.md"), "a")?;
    let mut tree = Tree::open(&root)?;
    assert_eq!(
        tree.missing_listing(&nested.join("a.md")).as_ref(),
        Some(&parent)
    );
    tree.expand(&parent)?;
    tree.expand(&nested)?;
    assert_eq!(tree.missing_listing(&nested.join("a.md")), None);
    tree.toggle(&parent)?;
    assert!(!tree.is_expanded(&nested));
    assert!(tree.expanded_paths().is_empty());
    assert_eq!(
        tree.remembered_children(&parent).unwrap(),
        &[std::path::PathBuf::from("child")]
    );
    tree.expand(&parent)?;
    assert!(tree.is_expanded(&nested));
    tree.toggle(&parent)?;
    fs::rename(&nested, parent.join("moved"))?;
    fs::write(&nested, "replacement")?;
    tree.expand(&parent)?;
    assert!(!tree.is_expanded(&nested));
    assert!(tree.remembered_children(&parent).is_none());
    Ok(())
}
#[test]
fn cancelling_listing_interrupts_enumeration() -> io::Result<()> {
    let temp = tempdir()?;
    for i in 0..30 {
        fs::write(temp.path().join(i.to_string()), "")?;
    }
    let checks = std::cell::Cell::new(0);
    let res = Tree::open_checked(temp.path(), &|| {
        checks.set(checks.get() + 1);
        if checks.get() == 6 {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    });
    assert!(matches!(res,Err(e) if e.kind()==io::ErrorKind::Interrupted));
    assert_eq!(checks.get(), 6);
    Ok(())
}
#[test]
fn interruption_after_replacement_does_not_resurrect_old_draft() -> io::Result<()> {
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    let mut doc = Document::create(&root.join("note.md"))?;
    let store = DraftStore::new(root.join("recovery"))?;
    let slot = store.checkpoint(None, &doc, "old")?;
    let session = Session {
        tabs: vec![SavedTab {
            draft: Some(slot.clone()),
            ..tab(doc.path())
        }],
        ..Default::default()
    };
    doc.prepare_save("committed")?
        .commit_recoverable(&mut doc, Some(&slot))?;
    assert_eq!(
        session.restore_visible(Some(&store)).tabs[0].text,
        "committed"
    );
    store.checkpoint(Some(&slot), &doc, "subsequent edit")?;
    let store = DraftStore::new(root.join("recovery"))?;
    assert_eq!(
        session.restore_visible(Some(&store)).tabs[0].text,
        "subsequent edit"
    );
    let pending = doc.prepare_save("never committed")?;
    fs::write(doc.path(), "external")?;
    assert!(pending.commit_recoverable(&mut doc, Some(&slot)).is_err());
    assert_eq!(
        session.restore_visible(Some(&store)).tabs[0].text,
        "subsequent edit"
    );
    Ok(())
}
#[test]
fn cancelled_session_stage_cannot_replace_the_last_committed_snapshot() -> io::Result<()> {
    let dir = tempdir()?;
    let old = Session {
        active: Some(1),
        ..Default::default()
    };
    let new = Session {
        active: Some(2),
        ..Default::default()
    };
    let pending = old.prepare(dir.path())?;
    new.save(dir.path())?;
    drop(pending);
    assert_eq!(Session::load(dir.path())?.active, Some(2));
    let blocked = dir.path().join("blocked");
    fs::create_dir_all(blocked.join("session.json"))?;
    assert!(old.save(&blocked).is_err());
    assert!(blocked.join("session.json").is_dir());
    Ok(())
}
#[test]
fn abandoned_copy_or_competing_destination_cannot_publish() -> io::Result<()> {
    let dir = tempdir()?;
    let doc = Document::create(&dir.path().join("source.md"))?;
    let target = dir.path().join("target.md");
    drop(doc.prepare_copy(&target, "discarded")?);
    assert!(!target.exists());
    let pending = doc.prepare_copy(&target, "copy")?;
    fs::write(&target, "another writer")?;
    assert!(pending.publish().is_err());
    assert_eq!(fs::read_to_string(&target)?, "another writer");
    Ok(())
}

#[test]
fn corrupt_retirement_does_not_disable_healthy_drafts() -> io::Result<()> {
    let dir = tempdir()?;
    let drafts = dir.path().join("drafts");
    let store = DraftStore::new(drafts.clone())?;
    let doc = Document::create(&dir.path().join("one.md"))?;
    let slot = store.checkpoint(None, &doc, "survives")?;
    fs::write(drafts.join("incomplete.retired"), "[")?;
    fs::write(
        drafts.join("invalid.retired"),
        serde_json::to_vec(&[
            slot.file_name().unwrap().to_str().unwrap(),
            "../foreign.draft",
        ])?,
    )?;
    assert_eq!(DraftStore::new(drafts)?.entries()?, [slot]);
    Ok(())
}

#[test]
fn sibling_sort_matches_path_order_with_directories_first() -> io::Result<()> {
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    for name in ["草稿", "z", "a"] {
        fs::create_dir(root.join(name))?;
    }
    for name in ["a.md", "a-1.md", "正文.md", "a.md.bak", "01.md"] {
        fs::write(root.join(name), "")?;
    }
    let tree = Tree::open(&root)?;
    let actual: Vec<_> = tree
        .visible()
        .into_iter()
        .map(|(e, _, _)| (e.directory, &e.path))
        .collect();
    let mut expected = actual.clone();
    expected.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    assert_eq!(actual.len(), 8);
    assert_eq!(actual, expected);
    Ok(())
}

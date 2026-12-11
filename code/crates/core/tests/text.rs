use std::{collections::BTreeMap, fs, io, path::Path};
use titora_core::{
    DiskContent, Document, DraftStore, TEXT_PREVIEW_EXTENSIONS, WorkspaceFile,
    folder_search::{Location, SearchDocument, search},
    is_markdown, is_plain_text, is_text_preview,
};

#[test]
fn source_formats_open_literally_and_reject_writes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let drafts = DraftStore::new(dir.path().join("drafts"))?;
    let source = "# 身份\r\n\"001\", <img src='photo'>\n{invalid";
    for ext in [
        "JSON", "JSONL", "NDJSON", "YAML", "YML", "TOML", "CSV", "TSV", "LOG", "XML", "HTML",
        "HTM", "CSS",
    ] {
        let path = dir.path().join(format!("source.{ext}"));
        assert!(TEXT_PREVIEW_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()));
        assert!(is_text_preview(&path) && !is_plain_text(&path) && !is_markdown(&path));
        assert!(WorkspaceFile::create(&path).is_err());
        assert!(!path.exists());
        fs::write(&path, source)?;
        let (mut file, text) = WorkspaceFile::open_for_editing(&path, &|| Ok(()))?;
        assert_eq!(text, source.replace("\r\n", "\n"));
        let WorkspaceFile::Text(doc) = &file else {
            panic!("expected source view")
        };
        assert!(doc.review_markdown_references(&text, || false).is_err());
        assert!(drafts.checkpoint(None, doc, "edit").is_err());
        let copy = dir.path().join("copy.txt");
        assert_eq!(
            file.save_as(&copy, "edit").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            file.save("edit").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(!copy.exists());
        assert_eq!(fs::read_to_string(path)?, source);
    }
    assert!(drafts.entries()?.is_empty());
    Ok(())
}

#[test]
fn txt_save_as_and_recovery_retain_encoding_and_conflict_baseline() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let path = root.join("notes.TxT");
    assert!(is_plain_text(&path) && !is_markdown(&path) && !is_text_preview(&path));
    WorkspaceFile::create(&path)?;
    assert!(WorkspaceFile::create(&path).is_err());
    fs::write(&path, "\u{feff}# 标题\r\n001\r\n")?;
    let (mut file, text) = WorkspaceFile::open(&path)?;
    assert_eq!(text, "# 标题\n001\n");
    file.save("# 标题\n002")?;
    assert_eq!(fs::read_to_string(&path)?, "\u{feff}# 标题\r\n002");
    let mut watch = file.watch_disk();
    assert_eq!(watch.poll().content, DiskContent::Current);
    let WorkspaceFile::Text(doc) = &file else {
        panic!("expected TXT")
    };
    let drafts = DraftStore::new(root.join("drafts"))?;
    drafts.checkpoint(None, doc, "编辑\n")?;
    fs::write(&path, "external")?;
    assert_eq!(watch.poll().content, DiskContent::Modified);
    let mut tab = drafts.restore_selected(&drafts.inventory(&BTreeMap::new())?.drafts[0])?;
    assert!(matches!(tab.document, WorkspaceFile::Text(_)));
    assert_eq!(tab.text, "编辑\n");
    assert!(tab.document.save(&tab.text).is_err());
    assert!(tab.document.save_as(&path, &tab.text).is_err());
    assert!(
        tab.document
            .save_as(&path.with_extension("md"), &tab.text)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, "external");
    let copy = root.join("copy.txt");
    tab.document.save_as(&copy, &tab.text)?;
    assert_eq!(tab.document.path(), copy);
    assert_eq!(fs::read_to_string(copy)?, "\u{feff}编辑\r\n");
    Ok(())
}

#[test]
fn limits_and_invalid_text_are_checked_before_replacement() -> io::Result<()> {
    const LIMIT: usize = 8 * 1024 * 1024;
    let dir = tempfile::tempdir()?;
    for name in ["file.txt", "file.log"] {
        let path = dir.path().join(name);
        fs::File::create(&path)?.set_len(LIMIT as u64 + 1)?;
        assert!(WorkspaceFile::open(&path).is_err());
        for bytes in [b"bad\xff".as_slice(), b"nul\0"] {
            fs::write(&path, bytes)?;
            assert!(WorkspaceFile::open(&path).is_err());
        }
    }
    let path = dir.path().join("file.txt");
    fs::write(&path, "mixed\r\nline\n")?;
    assert!(WorkspaceFile::open(&path).is_err());
    fs::write(&path, "\u{feff}\r\n")?;
    let (mut file, _) = WorkspaceFile::open(&path)?;
    let boundary = "a".repeat(LIMIT - 5) + "\n";
    assert!(file.save(&(boundary.clone() + "x")).is_err());
    assert!(file.save("bad\0").is_err());
    assert_eq!(fs::read_to_string(&path)?, "\u{feff}\r\n");
    file.save(&boundary)?;
    assert_eq!(fs::metadata(&path)?.len(), LIMIT as u64);
    assert_eq!(WorkspaceFile::open(&path)?.1, boundary);
    Ok(())
}

#[test]
fn search_uses_displayed_byte_offsets_for_live_txt_and_disk_preview() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let path = root.join("notes.txt");
    fs::write(&path, "old")?;
    let mut files = vec!["notes.txt".into()];
    for name in ["data.jsonl", "index.HTML", "page.HtM", "style.CSS"] {
        fs::write(root.join(name), "\u{feff}{}\r\n😀needle")?;
        files.push(name.into());
    }
    let (file, _) = WorkspaceFile::open(&path)?;
    let mut open = [(
        path,
        SearchDocument::snapshot(&file, || "draft\n😀needle".into()),
    )]
    .into();
    let found = search(&root, &files, &mut open, "needle", 10, || false)?;
    assert_eq!(found.hits.len(), files.len());
    for (hit, path) in found.hits.iter().zip(&files) {
        assert_eq!(&hit.relative, path);
        let prefix = if path == Path::new("notes.txt") {
            "draft\n😀"
        } else {
            "{}\n😀"
        };
        assert_eq!(
            hit.location,
            Location::Text {
                line: 2,
                range: prefix.len()..prefix.len() + 6
            }
        );
    }
    Ok(())
}

#[test]
fn legacy_markdown_draft_without_kind_still_restores() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let drafts = DraftStore::new(dir.path().join("drafts"))?;
    let doc = Document::create(&dir.path().join("old.md"))?;
    let slot = drafts.checkpoint(None, &doc, "# draft")?;
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&slot)?)?;
    json["document"].as_object_mut().unwrap().remove("kind");
    fs::write(slot, serde_json::to_vec(&json)?)?;
    let tab = drafts.restore_selected(&drafts.inventory(&BTreeMap::new())?.drafts[0])?;
    assert!(matches!(tab.document, WorkspaceFile::Markdown(_)));
    assert_eq!(tab.text, "# draft");
    assert!(!is_text_preview(Path::new("old.md")));
    Ok(())
}

#[test]
fn tree_created_txt_and_preview_moves_keep_their_edit_permissions() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let tree = titora_core::Tree::open(&root)?;
    let parent = tree.target(&root)?;
    let txt = parent.create_plain_text("new.TXT")?;
    assert!(parent.create_plain_text("new.json").is_err());
    assert!(parent.create_markdown("other.txt").is_err());
    let (mut file, _) = WorkspaceFile::open(txt.path())?;
    let watch = file.watch_disk();
    let moved = root.join("moved.txt");
    fs::rename(txt.path(), &moved)?;
    file.follow_workspace_move(&watch, &moved)?;
    file.save("new revision")?;
    assert_eq!(fs::read_to_string(&moved)?, "new revision");

    let data = root.join("records.jsonl");
    fs::write(&data, "{}")?;
    let (mut preview, _) = WorkspaceFile::open(&data)?;
    let watch = preview.watch_disk();
    let renamed = data.with_extension("ndjson");
    fs::rename(data, &renamed)?;
    preview.follow_workspace_move(&watch, &renamed)?;
    let watch = preview.watch_disk();
    let changed_kind = renamed.with_extension("txt");
    fs::rename(renamed, &changed_kind)?;
    assert!(
        preview
            .follow_workspace_move(&watch, &changed_kind)
            .is_err()
    );
    assert!(preview.save("edit").is_err());
    assert_eq!(fs::read_to_string(changed_kind)?, "{}");
    Ok(())
}

#[test]
fn large_text_pages_preserve_utf8_and_refuse_stale_content() -> io::Result<()> {
    use titora_core::formats::Projection;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("large.txt");
    let text = "x".repeat(16383) + &"🌿中".repeat(1_210_000);
    fs::write(&path, text.as_bytes())?;
    let (mut opened, first) = WorkspaceFile::open(&path)?;
    let WorkspaceFile::Text(doc) = &opened else {
        panic!("expected read-only view")
    };
    assert!(doc.is_read_only());
    let Projection::PagedText(pages) = doc.projection().unwrap().as_ref() else {
        panic!("expected paged text")
    };
    assert!(first.ends_with('🌿'));
    let mut all = String::new();
    for i in 0..pages.count() {
        all.push_str(&pages.page(i)?);
    }
    assert_eq!(all, text);
    fs::write(&path, "replacement")?;
    assert!(pages.page(0).is_err());
    assert!(opened.save(&first).is_err());
    Ok(())
}

#[test]
fn staged_text_save_checks_the_disk_again_at_commit() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("edit.md");
    fs::write(&file, "one")?;
    let (mut doc, _) = titora_core::Document::open(&file)?;
    let prepared = doc.prepare_save("two")?;
    fs::write(&file, "concurrent edit")?;
    assert!(prepared.commit(&mut doc).is_err());
    assert_eq!(fs::read_to_string(file)?, "concurrent edit");
    Ok(())
}

#[test]
fn paged_folder_search_finds_terms_across_windows() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("long.txt");
    let offset = 8 * 1024 * 1024 - 2;
    fs::write(&path, "a".repeat(offset) + "跨页needle")?;
    for (needle, page) in [("跨页", 511), ("needle", 512)] {
        let found = search(
            dir.path(),
            &["long.txt".into()],
            &mut BTreeMap::new(),
            needle,
            5,
            || false,
        )?;
        assert_eq!(found.skipped, 0);
        assert_eq!(found.hits.len(), 1);
        assert_eq!(found.hits[0].location, Location::TextPage { page });
    }
    Ok(())
}

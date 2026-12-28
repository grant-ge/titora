use std::{
    fs, io,
    sync::{Arc, Barrier},
};
use tempfile::tempdir;
use titora_core::{Tree, WordDocument, WorkspaceFile};

#[test]
fn selected_container_creates_editable_documents_and_preserves_names() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let root = tree.target(&tree.root)?;
    let dir = root.create_directory("客户 甲")?;
    let folder = tree.target(&dir)?;
    let notes = folder.create_markdown("记录.md")?;
    let file_menu = tree.target(notes.path())?;
    let path = file_menu.create_word("合同.docx")?;
    let mut word = WordDocument::open(&path)?;
    assert_eq!(word.text(0), Some(""));
    word.set_text(0, "交付 42 台")?;
    word.save()?;
    let saved = fs::read(&path)?;
    assert_eq!(WordDocument::open(&path)?.text(0), Some("交付 42 台"));
    assert!(file_menu.create_word("合同.docx").is_err());
    assert_eq!(fs::read(path)?, saved);
    assert!(file_menu.create_markdown("记录.md").is_err());
    assert!(file_menu.create_directory("记录.md").is_err());
    for name in [
        "",
        ".",
        "..",
        "../外部",
        "A/B",
        "x\\y",
        "AUX.txt",
        "文件.",
        "COM¹.z",
        "a:b",
        "记录\0",
    ] {
        assert!(file_menu.create_directory(name).is_err(), "{name}");
    }
    assert!(root.rename("其他目录").is_err());
    assert!(
        root.trash_if_confirmed(|_| panic!("root must not prompt"))
            .is_err()
    );
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    Ok(())
}

#[test]
fn moving_an_open_branch_keeps_the_document_editable_at_its_new_path() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let root = tree.target(&tree.root)?;
    let old = root.create_directory("草稿")?;
    let dest = root.create_directory("交付")?;
    let folder = tree.target(&old)?;
    let file = folder.create_markdown("报价.md")?;
    let (mut tab, _) = WorkspaceFile::open(file.path())?;
    let watch = tab.watch_disk();
    assert!(folder.move_into(&old).is_err());
    assert!(folder.move_into(&folder.create_directory("附录")?).is_err());
    let new = folder.move_into(&dest)?;
    tab.follow_workspace_move(&watch, &new.join("报价.md"))?;
    let watch = tab.watch_disk();
    let renamed = tree.target(tab.path())?.rename("最终报价.md")?;
    tab.follow_workspace_move(&watch, &renamed)?;
    tab.save("本地编辑")?;
    assert_eq!(fs::read_to_string(tab.path())?, "本地编辑");
    assert_eq!(tab.path(), renamed);
    assert_eq!(renamed, new.join("最终报价.md"));
    Ok(())
}

#[test]
fn two_competing_moves_never_overwrite_a_destination() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let sync = Arc::new(Barrier::new(2));
    let mut threads = vec![];
    for value in ["报价甲", "报价乙"] {
        let path = tree.root.join(value);
        fs::write(&path, value)?;
        let target = tree.target(&path)?;
        let sync = sync.clone();
        threads.push(std::thread::spawn(move || {
            sync.wait();
            target.rename("交付")
        }));
    }
    let success = threads
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(Result::is_ok)
        .count();
    assert_eq!(success, 1);
    let winner = fs::read_to_string(tree.root.join("交付"))?;
    let other = if winner == "报价甲" {
        "报价乙"
    } else {
        "报价甲"
    };
    assert_eq!(fs::read_to_string(tree.root.join(other))?, other);
    assert!(!tree.root.join(winner).exists());
    Ok(())
}

#[test]
fn stale_selections_and_dismissed_menus_leave_live_files_untouched() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let path = tree.root.join("原件.md");
    fs::write(&path, "原件")?;
    let menu = tree.target(&path)?;
    assert!(!menu.trash_if_confirmed(|displayed| {
        assert_eq!(displayed, path);
        false
    })?);
    drop(menu);
    assert_eq!(fs::read_to_string(&path)?, "原件");
    let selected = tree.target(&path)?;
    assert!(
        selected
            .trash_if_confirmed(|_| {
                fs::rename(&path, tree.root.join("原件备份.md")).unwrap();
                fs::write(&path, "同名新文件").unwrap();
                true
            })
            .is_err()
    );
    assert!(selected.rename("改名.md").is_err());
    assert_eq!(fs::read_to_string(&path)?, "同名新文件");
    let outside = tempdir()?;
    assert!(tree.target(&path)?.move_into(outside.path()).is_err());
    #[cfg(unix)]
    {
        let alias = tree.root.join("别名");
        std::os::unix::fs::symlink(outside.path(), &alias)?;
        assert!(tree.target(&alias).is_err());
        assert!(tree.target(&path)?.move_into(&alias).is_err());
    }
    Ok(())
}

#[test]
fn case_only_rename_preserves_the_only_entry() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let source = tree.root.join("Report.md");
    fs::write(&source, "文件内容")?;
    let dest = tree.target(&source)?.rename("report.md")?;
    let names = fs::read_dir(&tree.root)?
        .map(|e| e.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(names, ["report.md"]);
    assert_eq!(fs::read_to_string(dest)?, "文件内容");
    Ok(())
}

#[test]
#[ignore = "independent Word reader: requires pandoc"]
fn pandoc_reads_a_new_contract_after_editing_and_moving_it() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let root = tree.target(&tree.root)?;
    let folder = root.create_directory("待签合同")?;
    let path = root.create_word("新合同.docx")?;
    let (mut file, _) = WorkspaceFile::open(&path)?;
    let watch = file.watch_disk();
    let WorkspaceFile::Word(word) = &mut file else {
        panic!("expected a Word document")
    };
    word.set_text(0, "本期交付 42 台，总额 9,450.75 元。")?;
    let moved = tree.target(&path)?.move_into(&folder)?;
    file.follow_workspace_move(&watch, &moved)?;
    file.save("")?;
    let check = std::process::Command::new("pandoc")
        .arg(&moved)
        .args(["-t", "plain"])
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&check.stdout).trim(),
        "本期交付 42 台，总额 9,450.75 元。"
    );
    assert!(!path.exists());
    Ok(())
}

#[test]
fn replacing_the_selected_parent_during_confirmation_preserves_both_trees() -> io::Result<()> {
    let temp = tempdir()?;
    let tree = Tree::open(temp.path())?;
    let parent = tree.root.join("待签");
    let moved_parent = tree.root.join("已归档");
    fs::create_dir(&parent)?;
    let path = parent.join("合同.md");
    fs::write(&path, "已审原稿")?;
    let target = tree.target(&path)?;
    assert!(
        target
            .trash_if_confirmed(|_| {
                fs::rename(&parent, &moved_parent).unwrap();
                fs::create_dir(&parent).unwrap();
                // Keep even the file identity constant. The selected directory changed.
                fs::hard_link(moved_parent.join("合同.md"), &path).unwrap();
                true
            })
            .is_err()
    );
    assert_eq!(fs::read_to_string(path)?, "已审原稿");
    assert_eq!(
        fs::read_to_string(moved_parent.join("合同.md"))?,
        "已审原稿"
    );
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "uses the current user's Windows Shell Recycle Bin and a disposable local directory"]
fn windows_recycle_and_restore() -> io::Result<()> {
    use std::{os::windows::fs::OpenOptionsExt, process::Command};
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
    let temp = tempfile::Builder::new()
        .prefix("DocOne-Recycle-")
        .tempdir()?;
    let tree = Tree::open(temp.path())?;
    let path = tree.root.join("报价, 二月.md");
    fs::write(&path, "原件 42")?;
    let target = tree.target(&path)?;
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(&path)?;
    assert!(target.trash_if_confirmed(|_| true).is_err());
    assert_eq!(fs::read_to_string(&path)?, "原件 42");
    drop(locked);
    let (mut tab, _) = titora_core::Document::open(&path)?;
    let folder = tree.root.join("客户 甲");
    fs::create_dir(&folder)?;
    fs::write(folder.join("签收.txt"), "签收 43")?;
    for entry in [&path, &folder] {
        assert!(tree.target(entry)?.trash_if_confirmed(|_| true)?);
        assert!(!entry.try_exists()?);
        if entry == &path {
            assert!(tab.save("未保存的改动").is_err());
            let copy = tab.save_as(&tree.root.join("编辑副本.md"), "未保存的改动")?;
            assert_eq!(fs::read_to_string(copy.path())?, "未保存的改动");
        }
        // Explorer selects by original directory. Only one entry from this unique directory
        // is ever in the bin at a time. The system restores it by its canonical verb.
        let script = r#"
$ErrorActionPreference = 'Stop'
$dir = $env:DOCONE_RECYCLE_TEST_DIR -replace '^\\\\\?\\', ''
$path = Join-Path $dir $env:DOCONE_RECYCLE_TEST_NAME
$bin = (New-Object -ComObject Shell.Application).NameSpace(10)
$limit = [DateTime]::UtcNow.AddSeconds(15)
do {
    $items = @($bin.Items() | Where-Object { $_.ExtendedProperty('System.Recycle.DeletedFrom') -eq $dir })
    if ($items.Count -eq 1) { break }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $limit)
if ($items.Count -ne 1) { throw 'Expected one recycled item from disposable directory' }
$items[0].InvokeVerb('undelete')
while (!(Test-Path -LiteralPath $path)) {
    if ([DateTime]::UtcNow -ge $limit) { throw 'Restore failed' }
    Start-Sleep -Milliseconds 100
}
"#;
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Sta", "-Command", script])
            .env("DOCONE_RECYCLE_TEST_DIR", &tree.root)
            .env("DOCONE_RECYCLE_TEST_NAME", entry.file_name().unwrap())
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(fs::read_to_string(&path)?, "原件 42");
    assert_eq!(fs::read_to_string(folder.join("签收.txt"))?, "签收 43");
    Ok(())
}

#[test]
fn attachments_are_listed_and_external_open_rejects_stale_selections() -> io::Result<()> {
    let temp = tempdir()?;
    let mut tree = Tree::open(temp.path())?;
    let root = tree.target(&tree.root)?;
    let path = tree.root.join("客户 报价, 签章.png");
    fs::write(&path, b"\x89PNG\r\n\x1a\n")?;
    tree.refresh_directory(&tree.root.clone())?;
    assert!(
        tree.visible()
            .iter()
            .any(|(entry, _, _)| entry.path == path)
    );
    assert!(root.is_directory());
    assert!(root.open_with_default_app().is_err());
    let selected = tree.target(&path)?;
    assert!(!selected.is_directory());
    assert_eq!(
        WorkspaceFile::open(&path).err().unwrap().kind(),
        io::ErrorKind::Unsupported
    );
    fs::rename(&path, tree.root.join("原附件.png"))?;
    fs::write(&path, b"replacement")?;
    assert!(selected.open_with_default_app().is_err());
    assert_eq!(fs::read(&path)?, b"replacement");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn linux_trash_can_be_cancelled_and_retains_the_original() -> io::Result<()> {
    // GIO honours XDG_DATA_HOME. Only use a disposable profile in a child.
    if let Some(dir) = std::env::var_os("TITORA_TEST_TRASH") {
        let tree = Tree::open(std::path::Path::new(&dir))?;
        let file = tree.root.join("草稿.md");
        fs::write(&file, "保留正文")?;
        let target = tree.target(&file)?;
        assert!(!target.trash_if_confirmed(|_| false)?);
        assert!(file.exists());
        assert!(target.trash_if_confirmed(|_| true)?);
        assert!(!file.exists());
        assert_eq!(
            fs::read_to_string(tree.root.join("Trash/files/草稿.md"))?,
            "保留正文"
        );
        return Ok(());
    }
    let dir = tempdir()?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "linux_trash_can_be_cancelled_and_retains_the_original",
        ])
        .env("TITORA_TEST_TRASH", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("HOME", dir.path())
        .status()?;
    assert!(status.success());
    Ok(())
}

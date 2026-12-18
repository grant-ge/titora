//! Exercise actual AppKit panels while the workspace watcher keeps updating.
use super::*;
use objc2::{class, msg_send, runtime::AnyObject};
use serde_json::json;

pub(crate) struct DialogsCheck {
    pub(crate) directory: PathBuf,
}

impl DialogsCheck {
    pub(crate) fn prepare(directory: PathBuf, initial: &mut Vec<PathBuf>) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let note = directory.join("对话框回归.md");
        fs::write(&note, "# 对话框回归\n")?;
        initial.push(note);
        Ok(Self { directory })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, w: &mut Window, cx: &mut App) {
        let probe = view.clone();
        view.update(cx, |_, c| {
            c.spawn_in(w, async move |_, c| {
                let result: io::Result<()> = async {
                    probe.update_in(c, |s, w, c| {
                        w.resize(size(px(390.), px(420.)));
                        s.focus_document(w, c);
                        w.dispatch_action(Box::new(crate::TogglePreview), c);
                    }).map_err(io::Error::other)?;
                    c.background_executor().timer(Duration::from_millis(200)).await;
                    probe.update_in(c, |s, w, c| -> io::Result<()> {
                        if w.is_action_available(&crate::FindWord, c) || w.is_action_available(&crate::WordReplaceField, c) || w.is_action_available(&crate::CancelOpen, c) { return Err(io::Error::other("Markdown 窗口出现了不可执行的系统命令")); }
                        let width = w.viewport_size().width;
                        if width > px(391.) || !s.preview {
                            return Err(io::Error::other(format!("窄窗预览未打开，视口宽 {width:?}")));
                        }
                        super::composition_check::native_click(point(width - px(32.), px(20.)), false, w)?;
                        Ok(())
                    }).map_err(io::Error::other)??;
                    c.background_executor().timer(Duration::from_millis(100)).await;
                    probe.update_in(c, |s, w, _| -> io::Result<()> {
                        if !s.markdown_reading() {
                            return Err(io::Error::other("窄窗阅读按钮不可点击"));
                        }
                        super::composition_check::native_click(point(px(98.), px(20.)), false, w)?;
                        Ok(())
                    }).map_err(io::Error::other)??;
                    c.background_executor().timer(Duration::from_millis(100)).await;
                    probe.update_in(c, |s, w, c| -> io::Result<()> {
                        if !s.narrow_tree {
                            return Err(io::Error::other("窄窗导航按钮不可点击"));
                        }
                        super::composition_check::native_click(point(px(98.), px(20.)), false, w)?;
                        w.dispatch_action(Box::new(crate::ToggleMarkdownReading), c);
                        w.dispatch_action(Box::new(crate::TogglePreview), c);
                        Ok(())
                    }).map_err(io::Error::other)??;
                    c.background_executor().timer(Duration::from_millis(100)).await;
                    let text_file = self.directory.join("关闭按钮.txt");
                    fs::write(&text_file, "关闭当前文件")?;
                    probe.update_in(c, |s, w, c| {
                        s.tabs[0].dirty = true;
                        s.open(text_file.clone(), w, c);
                    }).map_err(io::Error::other)?;
                    c.background_executor().timer(Duration::from_millis(200)).await;
                    probe.update_in(c, |s, w, _| -> io::Result<()> {
                        if s.tabs.len() != 2 || s.active.map(|i| s.tabs[i].doc.path()) != Some(text_file.as_path()) {
                            return Err(io::Error::other("待关闭的文件未激活"));
                        }
                        // Plain text has only the view menu to the right of Close Document.
                        super::composition_check::native_click(point(w.viewport_size().width - px(60.), px(20.)), false, w)
                    }).map_err(io::Error::other)??;
                    c.background_executor().timer(Duration::from_millis(200)).await;
                    probe.update(c, |s, _| -> io::Result<()> {
                        if s.active != Some(0) || s.tabs.len() != 1 || !s.tabs[0].dirty {
                            return Err(io::Error::other("点击关闭按钮后未保留原来的未保存文档"));
                        }
                        Ok(())
                    }).map_err(io::Error::other)??;
                    probe.update_in(c, |s, w, _| {
                        assert!(!s.preview, "再次执行视图菜单命令应收起预览");
                        w.resize(size(px(1140.), px(760.)));
                    }).map_err(io::Error::other)?;
                    verify_background_close(&probe, &text_file, c).await?;
                    // Wait for the active editor's key context to be mounted again.
                    c.background_executor().timer(Duration::from_millis(200)).await;
                    for stage in 0..5 {
                        probe.update_in(c, |s, w, c| {
                            s.focus_document(w, c);
                            match stage {
                                0 => w.dispatch_action(Box::new(crate::OpenFile), c),
                                1 => w.dispatch_action(Box::new(crate::OpenFolder), c),
                                2 => w.dispatch_action(Box::new(crate::SaveAs), c),
                                3 => {
                                    s.tabs[0].dirty = true;
                                    w.dispatch_action(Box::new(crate::CloseDocument), c);
                                }
                                _ => { assert!(!s.may_close(c)); }
                            }
                        }).map_err(io::Error::other)?;
                        let mut sheet = false;
                        for tick in 0..40 {
                            c.background_executor().timer(Duration::from_millis(50)).await;
                            sheet = c.update(|_, _| unsafe { sheet_parent().is_some() })
                                .map_err(io::Error::other)?;
                            if sheet && tick >= 25 { break; }
                        }
                        if !sheet {
                            return Err(io::Error::other(format!("第 {stage} 项没有显示系统面板")));
                        }
                        // This update must run with the panel still visible. The old
                        // synchronous picker kept AppCell borrowed throughout this period.
                        probe.update(c, |s, c| {
                            s.status = format!("面板 {stage} 显示时的异步工作区更新");
                            c.notify();
                        }).map_err(io::Error::other)?;
                        c.update(|_, _| unsafe {
                            let (parent, sheet) = sheet_parent().unwrap();
                            if stage < 3 {
                                let _: () = msg_send![sheet, cancel: std::ptr::null_mut::<AnyObject>()];
                            } else {
                                let code = if stage == 3 { 1002isize } else { 1001isize };
                                let _: () = msg_send![parent, endSheet: sheet, returnCode: code];
                            }
                        }).map_err(io::Error::other)?;
                        for _ in 0..40 {
                            c.background_executor().timer(Duration::from_millis(50)).await;
                            if c.update(|_, _| unsafe { sheet_parent().is_none() })
                                .map_err(io::Error::other)? { break; }
                        }
                        probe.update(c, |s, _| {
                            assert_eq!(s.tabs.len(), 1, "取消面板后原标签应保留");
                            assert!(!s.closing, "取消关闭后应恢复编辑");
                        }).map_err(io::Error::other)?;
                    }
                    if fs::read_to_string(self.directory.join("对话框回归.md"))? != "# 对话框回归\n" {
                        return Err(io::Error::other("取消对话框改变了磁盘原件"));
                    }
                    verify_folders(&probe,c).await
                }.await;
                let report = match result {
                    Ok(()) => json!({"status":"passed", "panels":["open-file","open-folder","save-as","close-document","close-window"],
                                    "backgroundCloseCancel":true, "asyncUpdateWhileVisible":true, "cancelPreservedDocument":true, "narrowPreviewAction":true, "narrowToolbarButtons":true, "folderNavigation":true, "closeFolderCancelSaveDiscard":true, "folderSaveFailurePreservedTabs":true}),
                    Err(error) => json!({"status":"failed","error":error.to_string()}),
                };
                let _ = fs::write(self.directory.join("native-dialogs.json"), report.to_string());
                let _ = c.update(|_, c| c.quit());
            }).detach();
        });
    }
}

// Used only by the explicit native acceptance entry point, on AppKit's main thread.
unsafe fn sheet_parent() -> Option<(*mut AnyObject, *mut AnyObject)> {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let windows: *mut AnyObject = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let parent: *mut AnyObject = msg_send![windows, objectAtIndex: index];
            let sheet: *mut AnyObject = msg_send![parent, attachedSheet];
            if !sheet.is_null() {
                return Some((parent, sheet));
            }
        }
        None
    }
}

// A real sheet must target the dirty first tab without activating it. Move
// first so the hover-only button has a frame to register its hitbox.
async fn verify_background_close(
    view: &Entity<Workspace>,
    other: &Path,
    c: &mut AsyncWindowContext,
) -> io::Result<()> {
    view.update_in(c, |s, w, c| {
        s.open(other.to_owned(), w, c);
        s.focus_document(w, c);
    })
    .map_err(io::Error::other)?;
    c.background_executor()
        .timer(Duration::from_millis(200))
        .await;
    // First tab is 对话框回归.md with a dirty indicator and a Back button.
    let position = point(px(281.), px(18.));
    c.update(|_, _| super::composition_check::native_hover(position))
        .map_err(io::Error::other)??;
    c.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    c.update(|w, _| super::composition_check::native_click(position, false, w))
        .map_err(io::Error::other)??;
    answer_close_dialog(1002, c).await?;
    view.update_in(c, |s, w, c| {
        if s.tabs.len() != 2
            || !s.tabs[0].dirty
            || s.active != Some(1)
            || !s.tabs[1].editor.focus_handle(c).is_focused(w)
        {
            return Err(io::Error::other(
                "取消关闭后台标签后，活动文件、编辑焦点或修改状态改变",
            ));
        }
        s.close_document(w, c);
        Ok(())
    })
    .map_err(io::Error::other)?
}

async fn verify_folders(view: &Entity<Workspace>, c: &mut AsyncWindowContext) -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let project = root.join("A");
    let other = root.join("B");
    let nested = project.join("子项目");
    for dir in [&project, &nested, &other] {
        fs::create_dir(dir)?;
    }
    let note = project.join("说明.txt");
    let quote = project.join("报价.txt");
    let reference = other.join("报价.txt");
    let inner = nested.join("明细.txt");
    let contract = other.join("合同.docx");
    fs::write(
        &contract,
        include_bytes!("../../../core/tests/fixtures/keep-contract.docx"),
    )?;
    for file in [&note, &quote, &reference, &inner] {
        fs::write(file, "original")?;
    }

    view.update_in(c, |s, w, c| {
        s.open(project.clone(), w, c);
        s.open(note.clone(), w, c);
        s.open(quote.clone(), w, c);
        let editor = s.tabs[s.active.unwrap()].editor.clone();
        editor.update(c, |f, c| f.restore_source_selection(1, 4, c));
        s.open_on_right(reference.clone(), w, c);
    })
    .map_err(io::Error::other)?;
    view.update_in(c, |s, w, c| -> io::Result<()> {
        let active_path = |s: &Workspace| s.active.map(|i| s.tabs[i].doc.path().to_owned());
        if active_path(s).as_ref() != Some(&reference)
            || s.tree().map(|t| &t.root) != Some(&other)
            || !s
                .edit_groups
                .is_some_and(|g| g.right && g.peer.is_some_and(|i| s.tabs[i].doc.path() == quote))
        {
            return Err(io::Error::other("右栏文件、左栏或目录范围错误"));
        }
        s.navigate(false, w, c);
        if active_path(s).as_ref() != Some(&quote)
            || s.tabs[s.active.unwrap()].editor.read(c).source_selection() != (1..4)
        {
            return Err(io::Error::other("未返回原文件和原选区"));
        }
        s.open_on_right(contract.clone(), w, c);
        Ok(())
    })
    .map_err(io::Error::other)??;
    for _ in 0..200 {
        if view
            .update(c, |s, _| s.opening.pending.is_empty())
            .map_err(io::Error::other)?
        {
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    view.update_in(c, |s, w, c| -> io::Result<()> {
        if !s.active.is_some_and(|i| s.tabs[i].doc.path() == contract)
            || !s
                .edit_groups
                .is_some_and(|g| g.right && g.peer.is_some_and(|i| s.tabs[i].doc.path() == quote))
        {
            return Err(io::Error::other("后台打开的合同未进入右栏"));
        }
        s.open(nested.clone(), w, c);
        s.open(inner.clone(), w, c);
        for path in [&note, &quote] {
            s.open(path.clone(), w, c);
            let t = &s.tabs[s.active.unwrap()];
            t.editor
                .clone()
                .update(c, |f, c| f.set_value("updated", w, c));
        }
        s.open(reference.clone(), w, c);
        let saved = Session::load(&s.data)?;
        let paths: Vec<_> = saved
            .folders
            .iter()
            .filter(|f| f.root.starts_with(&root))
            .map(|f| &f.root)
            .collect();
        if paths != vec![&project, &other, &nested] {
            return Err(io::Error::other("会话未保留多个目录顺序"));
        }
        Ok(())
    })
    .map_err(io::Error::other)??;

    // Cancel, fail one save, then successfully retry. Other folders stay open throughout.
    for stage in 0..3 {
        if stage == 1 {
            fs::write(&quote, "external revision")?;
        }
        if stage == 2 {
            fs::write(&quote, "original")?;
        }
        view.update_in(c, |s, w, c| s.close_folder(project.clone(), w, c))
            .map_err(io::Error::other)?;
        answer_close_dialog(if stage == 0 { 1002 } else { 1000 }, c).await?;
        view.update(c, |s, _| -> io::Result<()> {
            let open = |p: &Path| s.tabs.iter().any(|t| t.doc.path() == p);
            if open(&note) != (stage < 2)
                || open(&quote) != (stage < 2)
                || !open(&inner)
                || !open(&contract)
                || !s.active.is_some_and(|i| s.tabs[i].doc.path() == reference)
            {
                return Err(io::Error::other(format!(
                    "关闭目录第 {stage} 步影响了错误的标签"
                )));
            }
            Ok(())
        })
        .map_err(io::Error::other)??;
    }
    if fs::read_to_string(&quote)? != "updated" || fs::read_to_string(&note)? != "updated" {
        return Err(io::Error::other("保存并关闭未写入两份修改"));
    }
    view.update_in(c, |s, w, c| {
        s.open(inner.clone(), w, c);
        let tab = &s.tabs[s.active.unwrap()];
        tab.editor
            .clone()
            .update(c, |f, c| f.set_value("discard", w, c));
    })
    .map_err(io::Error::other)?;
    view.update_in(c, |s, w, c| s.close_folder(nested.clone(), w, c))
        .map_err(io::Error::other)?;
    answer_close_dialog(1001, c).await?;
    if fs::read_to_string(&inner)? != "original"
        || view
            .update(c, |s, _| s.tabs.iter().any(|t| t.doc.path() == inner))
            .map_err(io::Error::other)?
    {
        return Err(io::Error::other("放弃修改未正确关闭目录"));
    }
    Ok(())
}

async fn answer_close_dialog(code: isize, c: &mut AsyncWindowContext) -> io::Result<()> {
    for _ in 0..100 {
        let ended = c
            .update(|_, _| unsafe {
                let Some((parent, sheet)) = sheet_parent() else {
                    return false;
                };
                let _: () = msg_send![parent,endSheet:sheet,returnCode:code];
                true
            })
            .map_err(io::Error::other)?;
        if ended {
            c.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            return Ok(());
        }
        c.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
    Err(io::Error::other("没有出现关闭确认框"))
}

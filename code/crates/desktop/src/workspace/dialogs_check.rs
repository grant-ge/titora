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
                    for stage in 0..5 {
                        probe.update_in(c, |s, w, c| match stage {
                            0 => s.pick(false, w, c),
                            1 => s.pick(true, w, c),
                            2 => s.save(true, c),
                            3 => {
                                s.tabs[0].dirty = true;
                                s.close_active(c);
                            }
                            _ => { assert!(!s.may_close(c)); }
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
                    Ok(())
                }.await;
                let report = match result {
                    Ok(()) => json!({"status":"passed", "panels":["open-file","open-folder","save-as","close-document","close-window"],
                                    "asyncUpdateWhileVisible":true, "cancelPreservedDocument":true}),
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

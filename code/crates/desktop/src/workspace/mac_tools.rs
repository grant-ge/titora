mod update;
use super::*;
use std::{
    ffi::CString,
    os::unix::ffi::OsStrExt,
    process::{Command, Stdio},
};

const RELEASES: &str = "https://github.com/grant-ge/titora/releases/latest";
const ACTION: &str = "用 Titora 打开.workflow";
const FILES: [(&str, &[u8]); 2] = [
    (
        "Contents/Info.plist",
        include_bytes!("../../../../packaging/finder/Info.plist"),
    ),
    (
        "Contents/document.wflow",
        include_bytes!("../../../../packaging/finder/document.wflow"),
    ),
];

fn rename_exclusive(from: &Path, to: &Path, flags: u32) -> io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both strings remain NUL terminated and live throughout the syscall.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn install_action(services: &Path) -> io::Result<()> {
    fs::create_dir_all(services)?;
    let action = services.join(ACTION);
    if action.try_exists()? {
        if action.symlink_metadata()?.is_dir()
            && action.join("Contents").symlink_metadata()?.is_dir()
            && FILES.iter().all(|(name, content)| {
                let file = action.join(name);
                file.symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == content.len() as u64)
                    && fs::read(file).is_ok_and(|data| data == *content)
            })
        {
            return Ok(());
        }
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, ACTION));
    }
    let dir = tempfile::Builder::new()
        .prefix(".titora-")
        .tempdir_in(services)?;
    fs::create_dir(dir.path().join("Contents"))?;
    for (name, data) in FILES {
        fs::write(dir.path().join(name), data)?;
    }
    rename_exclusive(dir.path(), &action, libc::RENAME_EXCL)?;
    // The original temporary name is now free for reuse.
    let _ = dir.keep();
    Ok(())
}

impl Workspace {
    fn mac_notice(&self, text: String, c: &mut Context<Self>) {
        let dialog = self
            .message_dialog
            .clone()
            .set_title("Titora")
            .set_description(text)
            .show();
        dialogs::run(c, dialog, |_, _, _| {});
    }

    fn mac_confirm(
        &self,
        text: String,
        label: String,
        c: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
    ) {
        let dialog = self
            .message_dialog
            .clone()
            .set_title("Titora")
            .set_description(text)
            .set_buttons(MessageButtons::OkCancelCustom(
                label.clone(),
                crate::tr("取消").into(),
            ))
            .show();
        dialogs::run(c, dialog, move |s, result, c| {
            apply(
                s,
                result == MessageDialogResult::Ok || result == MessageDialogResult::Custom(label),
                c,
            )
        });
    }

    pub(super) fn kindle_reader(&self, c: &mut Context<Self>) {
        if titora_core::ebook::calibre_available() {
            self.mac_notice(
                ui_format!(
                    "已检测到 calibre，可在本机转换无 DRM 的 Kindle 图书。",
                    "calibre is available for local conversion of DRM-free Kindle books."
                ),
                c,
            );
        } else {
            self.mac_confirm(ui_format!(
                "阅读无 DRM 的 MOBI、AZW、AZW3 和 PRC 需要 calibre。请从官网下载，将 calibre 拖入“应用程序”，然后重新打开原书。图书只在本机转换。",
                "Reading DRM-free MOBI, AZW, AZW3 and PRC books requires calibre. Download it from the official site, drag calibre to Applications and reopen your book. Conversion stays on this Mac."
            ), ui_format!("前往官网下载","Download calibre"),c,|_,ok,c| if ok { c.open_url("https://calibre-ebook.com/download_osx"); });
        }
    }

    pub(super) fn enable_folder_action(&self, c: &mut Context<Self>) {
        if !Path::new(update::APP).is_dir() {
            return self.mac_notice(install_hint(), c);
        }
        let task = c.background_executor().spawn(async {
            let home = dirs::home_dir().ok_or_else(|| io::Error::other("HOME"))?;
            install_action(&home.join("Library/Services"))?;
            let _ = Command::new("/System/Library/CoreServices/pbs")
                .arg("-update")
                .output();
            Ok::<_, io::Error>(())
        });
        dialogs::run(c, task, |s, result, c| {
            let text = match result {
                Ok(()) => ui_format!(
                    "右键点按 Finder 中的文件夹，在“快速操作”或“服务”中选择“用 Titora 打开”。若未出现，请在系统设置的键盘快捷键中启用该服务。",
                    "Right-click a folder in Finder and choose “用 Titora 打开” under Quick Actions or Services. If hidden, enable the service under Keyboard Shortcuts in System Settings."
                ),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => ui_format!(
                    "已保留同名的自定义快速操作。请先在 ~/Library/Services 中将它改名。",
                    "An existing custom action was preserved. Rename it in ~/Library/Services first."
                ),
                Err(e) => ui_format!(
                    "无法安装快速操作。{e}",
                    "Could not install the Quick Action. {e}"
                ),
            };
            s.mac_notice(text, c);
        });
    }

    fn update_error(&mut self, e: io::Error, c: &mut Context<Self>) {
        self.updating = false;
        self.status = ui_format!("更新未完成", "Update incomplete");
        c.notify();
        let text = ui_format!(
            "无法完成更新。{e}\n可在 GitHub 下载签名包，手动替换“应用程序”中的 Titora。",
            "Could not update Titora. {e}\nDownload the signed DMG from GitHub and replace Titora in Applications."
        );
        self.mac_confirm(
            text,
            ui_format!("查看发布页", "View Release"),
            c,
            |_, ok, c| {
                if ok {
                    c.open_url(RELEASES);
                }
            },
        );
    }

    pub(super) fn check_updates(&mut self, c: &mut Context<Self>) {
        if self.updating {
            return;
        }
        self.updating = true;
        self.status = ui_format!("正在检查更新…", "Checking for updates…");
        c.notify();
        let task = c.background_executor().spawn(async { update::latest() });
        dialogs::run(c, task, |s, result, c| {
            s.status.clear();
            c.notify();
            match result {
                Err(e) => s.update_error(e, c),
                Ok(None) => {
                    s.updating = false;
                    let v = env!("CARGO_PKG_VERSION");
                    s.mac_notice(
                        ui_format!("Titora {v} 已是最新版本。", "Titora {v} is up to date."),
                        c,
                    );
                }
                Ok(Some(next)) => {
                    if std::env::current_exe().ok().as_deref()
                        != Some(&Path::new(update::APP).join("Contents/MacOS/Titora"))
                    {
                        s.updating = false;
                        return s.mac_notice(install_hint(), c);
                    }
                    let v = &next.version;
                    let mb = next.size as f64 / 1048576.;
                    let text = ui_format!(
                        "发现 Titora {v}（{mb:.1} MiB）。将从 GitHub 下载并验证签名，替换“应用程序”中的 Titora，然后重新启动。请先保存所有文档。",
                        "Titora {v} is available ({mb:.1} MiB). Download from GitHub, verify the signature, replace Titora in Applications and restart. Save all documents first."
                    );
                    let label = ui_format!("更新并重启", "Update and Restart");
                    s.mac_confirm(text, label, c, move |s, ok, c| {
                        s.updating = false;
                        if ok && s.ready_for_update(c) {
                            s.updating = true;
                            s.status = ui_format!(
                                "正在下载并验证更新…",
                                "Downloading and verifying update…"
                            );
                            c.notify();
                            let task = c
                                .background_executor()
                                .spawn(async move { next.download() });
                            dialogs::run(c, task, Self::finish_update);
                        }
                    });
                }
            }
        });
    }

    fn finish_update(&mut self, result: io::Result<update::Staged>, c: &mut Context<Self>) {
        self.updating = false;
        self.status.clear();
        c.notify();
        let staged = match result {
            Err(e) => return self.update_error(e, c),
            Ok(staged) => staged,
        };
        if !self.ready_for_update(c) || !self.may_close(c) {
            return;
        }
        if let Err(e) = staged.replace() {
            return self.update_error(e, c);
        }
        // Wait for our single-instance lock to be released before opening the new app.
        let relaunch = Command::new("/bin/sh").args(["-c",
            r#"while /bin/kill -0 "$1" 2>/dev/null; do /bin/sleep 0.2; done; exec /usr/bin/open -n "$2""#,
            "titora-update",&std::process::id().to_string(),update::APP])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if let Err(e) = relaunch {
            return self.update_error(staged.swap().err().unwrap_or(e), c);
        }
        drop(staged);
        c.quit();
    }

    fn ready_for_update(&self, c: &mut Context<Self>) -> bool {
        if self.closing
            || self.restoring.is_some()
            || !self.opening.pending.is_empty()
            || self
                .tabs
                .iter()
                .any(|t| t.dirty || t.editor.read(c).is_composing())
        {
            self.mac_notice(ui_format!("更新已暂停。请等待文档打开完毕，完成编辑并保存所有文档，再检查更新。","Update paused. Finish opening and editing documents, save all changes, then check again."),c);
            return false;
        }
        true
    }
}

fn install_hint() -> String {
    ui_format!(
        "请将 Titora 拖到“应用程序”，如有旧版请选择“替换”。推出安装磁盘后从“应用程序”重新打开 Titora。",
        "Drag Titora to Applications and choose Replace if prompted. Eject the disk image, then reopen Titora from Applications."
    )
}

#[cfg(test)]
mod tests {
    use super::{ACTION, install_action};
    use std::{fs, io};
    #[test]
    fn folder_action_reuses_existing_and_preserves_customizations() {
        let tmp = tempfile::tempdir().unwrap();
        let services = tmp.path().join("Services");
        install_action(&services).unwrap();
        install_action(&services).unwrap();
        assert_eq!(fs::read_dir(&services).unwrap().count(), 1);
        let workflow = services.join(ACTION).join("Contents/document.wflow");
        fs::write(&workflow, "custom").unwrap();
        assert_eq!(
            install_action(&services).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(workflow).unwrap(), "custom");
    }
}

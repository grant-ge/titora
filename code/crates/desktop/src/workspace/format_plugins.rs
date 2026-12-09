use super::*;
use titora_core::plugins::{self, Change};

impl Workspace {
    fn change_format_plugin(&mut self, action: Change, c: &mut Context<Self>) {
        let task = c
            .background_executor()
            .spawn(async move { plugins::change(action) });
        c.spawn(async move |ws, c| {
            let result = task.await;
            let _ = ws.update(c, |s, c| {
                match result {
                    Ok(()) => {
                        s.settings_error = None;
                        s.status = ui_format!("格式插件已更新", "Format plugins updated");
                    }
                    Err(e) => s.settings_error = Some(e.to_string()),
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn format_plugin_settings(&self, c: &Context<Self>) -> Div {
        use gpui_component::{Icon, IconName, Sizable};
        let install_label = div()
            .flex()
            .items_center()
            .gap_1()
            .child(Icon::new(IconName::Plus).small())
            .child(ui_format!("安装插件…", "Install plugin…"));
        let install = self.command_button(
            "install-format-plugin",
            install_label,
            Tone::Primary,
            true,
            c,
            |_, w, c| {
                let response = async {
                    FileDialog::new()
                        .add_filter("Titora format plugin", &["titoraplugin"])
                        .pick_file()
                        .await
                };
                dialogs::run_in(w, c, response, |s, file, _, c| {
                    if let Some(file) = file {
                        s.change_format_plugin(Change::Install(file.path().to_owned()), c);
                    }
                });
            },
        );
        let installed = plugins::installed();
        let mut panel = div().flex().flex_col().mt_2().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .pb_3()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(ui_format!("已安装", "Installed")),
                )
                .child(install),
        );
        if installed.is_empty() {
            return panel.child(
                div()
                    .border_1()
                    .border_color(c.theme().border)
                    .rounded_md()
                    .px_3()
                    .py_3()
                    .text_color(c.theme().muted_foreground)
                    .child(ui_format!(
                        "尚未安装格式插件",
                        "No format plugins installed"
                    )),
            );
        }
        for (index, (plugin, previous)) in installed.into_iter().enumerate() {
            let id = plugin.id;
            let details = format!(
                "v{}  ·  {}",
                plugin.version,
                plugin
                    .extensions
                    .iter()
                    .map(|e| format!(".{e}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let info = div()
                .flex_1()
                .min_w(px(128.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(plugin.name.localized().to_owned()),
                )
                .child(div().text_color(c.theme().muted_foreground).child(details));
            let mut actions = div().flex().flex_wrap().items_center().gap_2();
            if previous {
                let id = id.clone();
                actions = actions.child(self.command_button(
                    ("rollback-format-plugin", index),
                    ui_format!("回滚", "Rollback"),
                    Tone::Secondary,
                    true,
                    c,
                    move |s, _, c| s.change_format_plugin(Change::Rollback(id.clone()), c),
                ));
            }
            actions = actions.child(self.command_button(
                ("remove-format-plugin", index),
                ui_format!("卸载", "Uninstall"),
                Tone::Secondary,
                true,
                c,
                move |s, _, c| s.change_format_plugin(Change::Remove(id.clone()), c),
            ));
            panel = panel.child(
                div()
                    .border_t_1()
                    .border_color(c.theme().border)
                    .py_3()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(info)
                    .child(actions),
            );
        }
        panel
    }
}

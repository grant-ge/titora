use super::*;
use titora_core::TreeTarget;

fn trash_name() -> &'static str {
    if cfg!(any(windows, target_os = "linux")) {
        crate::tr("回收站")
    } else {
        crate::tr("废纸篓")
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Command {
    Markdown,
    Text,
    Word,
    Excel,
    Folder,
    Rename,
    Move,
    Reveal,
    OpenExternally,
    OpenRight,
    CloseFolder,
    Batch,
    Trash,
}
impl Command {
    fn extension(self) -> Option<&'static str> {
        match self {
            Self::Markdown => Some("md"),
            Self::Text => Some("txt"),
            Self::Word => Some("docx"),
            Self::Excel => Some("xlsx"),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Text => {
                if titora_core::i18n::english() {
                    "New TXT file…"
                } else {
                    "新建 TXT 文件…"
                }
            }
            Self::Markdown => crate::tr("新建 Markdown 文档…"),
            Self::Excel => crate::tr("新建 Excel 工作簿…"),
            Self::Word => crate::tr("新建 Word 文档…"),
            Self::Folder => crate::tr("新建文件夹…"),
            Self::Rename => crate::tr("重命名…"),
            Self::Move => crate::tr("移动到文件夹…"),
            Self::Reveal if cfg!(target_os = "macos") => crate::tr("在 Finder 中显示"),
            Self::Reveal => crate::tr("在文件资源管理器中显示"),
            Self::OpenRight => crate::tr("在右侧打开"),
            Self::CloseFolder => crate::tr("关闭目录"),
            Self::OpenExternally => crate::tr("用系统默认应用打开"),
            Self::Batch => crate::tr("批量转换…"),
            Self::Trash if cfg!(any(windows, target_os = "linux")) => crate::tr("移入回收站…"),
            Self::Trash => crate::tr("移入废纸篓…"),
        }
    }
}
pub(super) struct Menu {
    target: Option<Arc<TreeTarget>>,
    at: Point<Pixels>,
    input: Option<(Command, Entity<InputState>, Subscription)>,
    error: String,
    selected: usize,
}
impl Menu {
    fn new(target: Option<TreeTarget>, at: Point<Pixels>) -> Self {
        Self {
            target: target.map(Arc::new),
            at,
            input: None,
            error: String::new(),
            selected: 0,
        }
    }
    fn commands(&self) -> Vec<Command> {
        use Command::*;
        let mut items = vec![Markdown, Word, Excel, Text];
        let Some(target) = &self.target else {
            return items;
        };
        items.push(Folder);
        if !target.is_root() {
            items.extend([Rename, Move]);
        }
        if !target.is_directory() {
            items.insert(0, OpenRight);
            items.push(OpenExternally);
        }
        if target.is_root() {
            items.push(CloseFolder);
        }
        items.extend([Reveal, Batch]);
        if cfg!(any(windows, target_os = "macos", target_os = "linux")) && !target.is_root() {
            items.push(Trash);
        }
        items
    }
}
#[cfg(windows)]
pub(super) use titora_core::reveal_in_explorer as reveal;
#[cfg(not(windows))]
pub(super) fn reveal(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    result.map(|_| ())
}
impl Workspace {
    pub(super) fn new_document(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.quick_open = None;
        self.tree_menu = Some(Menu::new(None, point(px(12.), px(40.))));
        self.focus.focus(w);
        c.notify();
    }
    fn choose_new_path(&mut self, cmd: Command, w: &mut Window, c: &mut Context<Self>) {
        let Some(ext) = cmd.extension() else {
            return;
        };
        let mut dialog = FileDialog::new()
            .set_title(cmd.label().trim_end_matches('…'))
            .add_filter(ext.to_ascii_uppercase(), &[ext])
            .set_file_name(ui_format!("未命名.{ext}", "Untitled.{ext}"));
        if let Some(tree) = self.tree() {
            dialog = dialog.set_directory(&tree.root);
        }
        dialogs::run_in(w, c, dialog.save_file(), move |s, path, w, c| {
            let Some(path) = path else {
                s.close_tree_menu(w, c);
                return;
            };
            let mut path = path.path().to_owned();
            if path.extension().is_none() {
                path.set_extension(ext);
            }
            let result = if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
                || (cmd == Command::Markdown && titora_core::is_markdown(&path))
            {
                WorkspaceFile::create(&path)
            } else {
                Err(io::Error::other(ui_format!(
                    "请使用 .{ext} 扩展名",
                    "Use the .{ext} extension"
                )))
            };
            match result {
                Ok(()) => {
                    s.tree_changed(None, Some(&path), false, c);
                    s.open(path, w, c);
                }
                Err(e) => {
                    if let Some(menu) = &mut s.tree_menu {
                        menu.error = e.to_string();
                    }
                    c.notify();
                }
            }
        });
    }
    pub(super) fn show_tree_menu(
        &mut self,
        path: &Path,
        at: Point<Pixels>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.quick_open = None;
        self.tree_menu = None;
        if let Some(i) = self.owner(path) {
            self.scope_folder(i);
        }
        if let Some(tree) = self.tree() {
            match tree.target(path) {
                Ok(target) => {
                    self.tree_menu = Some(Menu::new(Some(target), at));
                    self.focus.focus(w);
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        c.notify();
    }
    fn close_tree_menu(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.tree_menu = None;
        self.focus.focus(w);
        c.notify();
    }
    fn tree_command(&mut self, cmd: Command, w: &mut Window, c: &mut Context<Self>) {
        let Some(menu) = &mut self.tree_menu else {
            return;
        };
        let Some(target) = &menu.target else {
            self.choose_new_path(cmd, w, c);
            return;
        };
        if let Err(e) = target.validate() {
            menu.error = e.to_string();
            c.notify();
            return;
        }
        match cmd {
            Command::Text
            | Command::Markdown
            | Command::Word
            | Command::Excel
            | Command::Folder
            | Command::Rename => {
                let initial = if let Some(ext) = cmd.extension() {
                    ui_format!("未命名.{ext}", "Untitled.{ext}")
                } else if cmd == Command::Rename {
                    name(target.path())
                } else {
                    crate::tr("新文件夹").into()
                };
                let input = c.new(|c| InputState::new(w, c).default_value(initial));
                input.focus_handle(c).focus(w);
                let events = c.subscribe_in(&input, w, |s, _, event: &InputEvent, w, c| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        s.submit_tree_name(w, c);
                    }
                });
                menu.input = Some((cmd, input, events));
                menu.error.clear();
            }
            Command::Move => {
                let target = target.clone();
                let response = FileDialog::new()
                    .set_title(crate::tr("移动到工作区文件夹"))
                    .set_directory(target.container())
                    .pick_folder();
                dialogs::run_in(w, c, response, move |s, destination, w, c| {
                    let Some(destination) = destination else {
                        s.close_tree_menu(w, c);
                        return;
                    };
                    let old = target.path().to_owned();
                    match target.move_into(destination.path()) {
                        Ok(new) => s.tree_changed(Some(&old), Some(&new), false, c),
                        Err(e) => {
                            s.status = ui_format!("无法移动：{e}", "Could not move: {e}");
                            c.notify();
                        }
                    }
                });
            }
            Command::OpenRight | Command::CloseFolder => {
                let path = target.path().to_owned();
                self.close_tree_menu(w, c);
                if cmd == Command::OpenRight {
                    self.open_on_right(path, w, c);
                } else {
                    self.close_folder(path, w, c);
                }
            }
            Command::OpenExternally => match target.open_with_default_app() {
                Ok(()) => self.close_tree_menu(w, c),
                Err(e) => {
                    menu.error = ui_format!(
                        "无法用默认应用打开：{e}",
                        "Could not open using the default app: {e}"
                    )
                }
            },
            Command::Reveal => match reveal(target.path()) {
                Ok(()) => self.close_tree_menu(w, c),
                Err(e) => menu.error = ui_format!("无法定位：{e}", "Could not locate file: {e}"),
            },
            Command::Batch => {
                let path = target.path().to_owned();
                self.close_tree_menu(w, c);
                self.begin_batch(path, c);
            }
            Command::Trash => {
                let path = target.path().to_owned();
                let dirty = self
                    .tabs
                    .iter()
                    .filter(|t| t.dirty && t.doc.path().starts_with(&path))
                    .count();
                let trash = trash_name();
                let mut body = ui_format!(
                    "将以下条目移入系统{trash}？\n{}",
                    "Move the following item to the {trash}?\n{}",
                    path.display()
                );
                if dirty > 0 {
                    body.push_str(&ui_format!("\n{dirty} 个打开的文档有未保存的修改，可在标签中另存。", "\n{dirty} open documents have unsaved edits. You can save copies from their tabs."
                    ));
                }
                let target = target.clone();
                let response = self
                    .message_dialog
                    .clone()
                    .set_title(ui_format!("移入{trash}", "Move to {trash}"))
                    .set_description(body)
                    .set_buttons(MessageButtons::OkCancel)
                    .show();
                dialogs::run_in(w, c, response, move |s, choice, w, c| {
                    match target.trash_if_confirmed(|_| choice == MessageDialogResult::Ok) {
                        Ok(true) => s.tree_changed(Some(&path), None, false, c),
                        Ok(false) => s.close_tree_menu(w, c),
                        Err(e) => {
                            s.status = ui_format!(
                                "无法移入{trash}：{e}",
                                "Could not move to {trash}: {e}"
                            );
                            c.notify();
                        }
                    }
                });
            }
        }
        c.notify();
    }

    fn submit_tree_name(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(menu) = &mut self.tree_menu else {
            return;
        };
        let Some((cmd, input, _)) = &menu.input else {
            return;
        };
        let Some(target) = &menu.target else {
            return;
        };
        let cmd = *cmd;
        let value = input.read(c).value();
        let old = target.path().to_owned();
        let result = match cmd {
            Command::Markdown => target
                .create_markdown(value.as_ref())
                .map(|d| d.path().to_owned()),
            Command::Text => target
                .create_plain_text(value.as_ref())
                .map(|d| d.path().to_owned()),
            Command::Excel => target.create_workbook(value.as_ref()),
            Command::Word => target.create_word(value.as_ref()),
            Command::Folder => target.create_directory(value.as_ref()),
            Command::Rename => target.rename(value.as_ref()),
            _ => return,
        };
        match result {
            Ok(new) => {
                self.tree_changed(
                    (cmd == Command::Rename).then_some(old.as_path()),
                    Some(&new),
                    cmd != Command::Rename,
                    c,
                );
                if matches!(
                    cmd,
                    Command::Text | Command::Markdown | Command::Word | Command::Excel
                ) {
                    self.open(new, w, c);
                } else {
                    self.focus.focus(w);
                }
            }
            Err(e) => menu.error = e.to_string(),
        }
        c.notify();
    }
    fn tree_changed(
        &mut self,
        old: Option<&Path>,
        new: Option<&Path>,
        expand: bool,
        c: &mut Context<Self>,
    ) {
        self.tree_menu = None;
        let trash = trash_name();
        self.status = new
            .map(|p| ui_format!("已更新 {}", "Updated {}", p.display()))
            .unwrap_or_else(|| ui_format!("已移入{trash}", "Moved to {trash}"));
        if let (Some(old), Some(new)) = (old, new) {
            self.follow_tree_move(old, new, c);
        } else if let (Some(old), None) = (old, new) {
            // Keep editors and drafts at their original paths even when the trash is inside the workspace.
            for tab in &mut self.tabs {
                if tab.doc.path().starts_with(old) {
                    tab.advance_document();
                }
            }
        }
        for folder in &mut self.folders {
            let tree = &mut folder.tree;
            for parent in [old.and_then(Path::parent), new.and_then(Path::parent)]
                .into_iter()
                .flatten()
            {
                if !parent.starts_with(&tree.root) {
                    continue;
                }
                let refreshed = if expand {
                    tree.expand(parent)
                } else {
                    tree.refresh_directory(parent)
                };
                if let Err(e) = refreshed {
                    self.status = ui_format!(
                        "操作已完成，目录刷新失败：{e}",
                        "Operation completed, but the folder could not be refreshed: {e}"
                    );
                }
            }
        }
        if let Some(index) = self.index() {
            if old.is_none()
                && let Some(new) = new
            {
                index.file_created(new);
            }
            index.refresh();
        }
        self.save_session(c);
        c.notify();
    }

    pub(super) fn tree_menu_panel(&self, menu: &Menu, w: &Window, c: &Context<Self>) -> Div {
        let commands = menu.commands();
        let size = w.viewport_size();
        let width = px(if menu.input.is_some() { 290. } else { 210. }).min(size.width);
        let height = px(if menu.input.is_some() {
            160.
        } else {
            72. + commands.len() as f32 * 28.
        });
        let mut panel = div()
            .id("tree-command-panel")
            .absolute()
            .left(menu.at.x.min(size.width - width).max(px(0.)))
            .top(menu.at.y.min(size.height - height).max(px(0.)))
            .w(width)
            .max_h_full()
            .overflow_y_scroll()
            .bg(c.theme().background)
            .rounded_md()
            .border_1()
            .border_color(c.theme().border)
            .shadow_lg()
            .p_2()
            .child(
                div()
                    .px_2()
                    .text_size(px(f32::from(self.settings.interface.size) - 1.))
                    .overflow_hidden()
                    .child(
                        menu.target
                            .as_ref()
                            .map(|t| name(t.path()))
                            .unwrap_or_else(|| crate::tr("新建文档").into()),
                    ),
            );
        if let Some((cmd, input, _)) = &menu.input {
            panel = panel
                .child(div().px_2().child(cmd.label().trim_end_matches('…')))
                .child(Input::new(input))
                .child(
                    div()
                        .flex()
                        .child(self.button("tree-submit", crate::tr("确定"), c, |s, w, c| {
                            s.submit_tree_name(w, c)
                        }))
                        .child(self.button("tree-cancel", crate::tr("取消"), c, |s, w, c| {
                            s.close_tree_menu(w, c)
                        })),
                );
        } else {
            for (i, cmd) in commands.into_iter().enumerate() {
                panel = panel.child(
                    self.button(("tree-command", i), cmd.label(), c, move |s, w, c| {
                        s.tree_command(cmd, w, c)
                    })
                    .when(i == menu.selected, |row| row.bg(c.theme().secondary)),
                );
            }
        }
        if !menu.error.is_empty() {
            panel = panel.child(
                div()
                    .px_2()
                    .text_size(px(f32::from(self.settings.interface.size) - 1.))
                    .child(menu.error.clone()),
            );
        }
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("tree-menu-dismiss")
                    .occlude()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        c.listener(|s, _, w, c| s.close_tree_menu(w, c)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        c.listener(|s, _, w, c| s.close_tree_menu(w, c)),
                    ),
            )
            .child(panel.occlude())
    }
    pub(super) fn tree_menu_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.tree_menu else {
            return;
        };
        let key = e.keystroke.key.as_str();
        if let Some((_, input, _)) = &menu.input
            && (key != "escape" || input.update(c, |s, c| s.marked_text_range(w, c).is_some()))
        {
            return;
        }
        let commands = menu.commands();
        match key {
            "escape" => self.close_tree_menu(w, c),
            "up" => menu.selected = menu.selected.saturating_sub(1),
            "down" => menu.selected = (menu.selected + 1).min(commands.len() - 1),
            "enter" => {
                let cmd = commands[menu.selected];
                self.tree_command(cmd, w, c);
            }
            _ => return,
        }
        c.stop_propagation();
        w.prevent_default();
        c.notify();
    }
}

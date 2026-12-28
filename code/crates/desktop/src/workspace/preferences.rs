use super::*;
use crate::settings::{Appearance, Typeface, apply_theme, font_family};

pub(super) use titora_core::preferences::SettingsPage as Page;

fn page_label(page: Page) -> &'static str {
    match page {
        Page::Appearance => crate::tr("外观"),
        Page::Layout => crate::tr("工作区布局"),
        Page::LocalData => crate::tr("本机数据"),
        Page::Files => crate::tr("文件与搜索"),
        Page::Plugins => crate::tr("格式插件"),
        Page::Writing => crate::tr("Markdown 写作"),
    }
}

pub(super) fn bundled_notices() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let directory = exe
        .parent()
        .ok_or_else(|| io::Error::other(crate::tr("找不到程序目录")))?;
    #[cfg(target_os = "macos")]
    let directory = directory
        .parent()
        .ok_or_else(|| io::Error::other(crate::tr("找不到应用资源")))?
        .join("Resources");
    #[cfg(target_os = "linux")]
    let directory = directory.join("../share/doc/titora");
    directory.join("licenses/index.html").canonicalize()
}

impl Workspace {
    pub(super) fn toggle_preferences(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        self.search_usage = None;
        self.local_data = Default::default();
        if self.show_settings {
            self.previous_focus = w.focused(cx);
            self.settings_first.focus(w);
        } else {
            self.previous_focus
                .take()
                .unwrap_or_else(|| self.focus.clone())
                .focus(w);
            self.refresh_folder_find_scope(w, cx);
            if self.startup_pending {
                self.show_recent(w, cx);
            }
        }
        cx.notify();
    }

    fn cycle_setting(&self, backwards: bool, w: &mut Window, c: &App) {
        if backwards && self.settings_first.is_focused(w) {
            self.settings_last.focus(w);
        } else if !backwards && self.settings_last.is_focused(w) {
            self.settings_first.focus(w);
        } else if backwards {
            w.focus_prev();
        } else {
            w.focus_next();
        }
        if let Some(row) = self
            .settings_rows
            .iter()
            .position(|r| r.contains_focused(w, c))
        {
            // The heading and hint precede the setting rows in the scrolling body.
            let item = if self.settings_page == Page::LocalData && row >= 3 {
                3 + (row - 3) / 2
            } else {
                row
            };
            self.settings_scroll.scroll_to_item(item + 2);
            w.refresh();
        }
    }

    pub(super) fn keyboard_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        c: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.command_button(id, label.into(), Tone::Quiet, true, c, action)
    }

    pub(super) fn command_button(
        &self,
        id: impl Into<ElementId>,
        content: impl IntoElement,
        tone: Tone,
        enabled: bool,
        c: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let face = controls::face(id, content, tone, enabled, c);
        if !enabled {
            return face;
        }
        controls::activate(face, c, action)
    }

    pub(super) fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let mut next = self.settings.clone();
        change(&mut next);
        self.save_settings(next, w, c);
    }

    fn save_settings(&mut self, next: Settings, w: &mut Window, c: &mut Context<Self>) {
        match next.save(&self.data) {
            Ok(()) => {
                if next.interface.theme != self.settings.interface.theme {
                    apply_theme(next.interface.theme, w, c);
                }
                if next.interface.size != self.settings.interface.size {
                    c.set_global(crate::settings::UiSize(next.interface.size));
                }
                if self.settings.interface.language != next.interface.language {
                    crate::settings::apply_language(next.interface.language, c);
                    for tab in &mut self.tabs {
                        if let Some(controls) = &mut tab.alignment {
                            controls.reset_picker();
                        }
                    }
                    w.refresh();
                }
                self.settings = next;
                self.settings_error = None;
            }
            Err(err) => {
                self.settings_error = Some(ui_format!(
                    "设置保存失败：{err}",
                    "Could not save settings: {err}"
                ))
            }
        }
        c.notify();
    }

    pub(super) fn exclude_search_directory(
        &mut self,
        directory: &Path,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree() else { return };
        let mut next = self.settings.clone();
        match next.exclude_search_directory(&tree.root, directory) {
            Ok(()) => self.save_settings(next, w, c),
            Err(e) => {
                self.settings_error = Some(e.to_string());
                c.notify();
            }
        }
    }

    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        row: usize,
        label: &'static str,
        selected: T,
        values: &[(T, &'static str)],
        update: fn(&mut Settings, T),
        stacked: bool,
        c: &Context<Self>,
    ) -> Div {
        let mut options = div().flex().flex_wrap().gap_1();
        for (i, &(value, title)) in values.iter().enumerate() {
            options = options.child(
                self.keyboard_button((label, i), title, c, move |s, w, c| {
                    s.change_settings(|settings| update(settings, value), w, c);
                })
                .border_1()
                .border_color(if value == selected {
                    c.theme().primary
                } else {
                    c.theme().border
                })
                .when(value == selected, |b| {
                    b.bg(c.theme().secondary).font_weight(FontWeight::SEMIBOLD)
                }),
            );
        }
        div()
            .track_focus(&self.settings_rows[row])
            .flex()
            .min_h(px(44.))
            .gap_2()
            .when(stacked, |r| r.flex_col().py_2())
            .when(!stacked, |r| r.items_center())
            .child(div().w(px(126.)).flex_shrink_0().child(label))
            .child(options)
    }

    pub(super) fn preferences(&mut self, w: &Window, c: &mut Context<Self>) -> Div {
        let size = f32::from(self.settings.interface.size);
        if self.settings_page != Page::Files {
            self.search_usage = None;
        }
        let viewport = w.viewport_size();
        let narrow = viewport.width < px(720.);
        let stacked = viewport.width < px(550.);
        let mut nav = div()
            .flex()
            .gap_1()
            .p_2()
            .bg(c.theme().sidebar)
            .when(narrow, |n| n.flex_wrap())
            .when(!narrow, |n| n.flex_col().w(px(164.)).flex_shrink_0());
        for (i, page) in [
            Page::Appearance,
            Page::Layout,
            Page::Files,
            Page::Writing,
            Page::LocalData,
            Page::Plugins,
        ]
        .into_iter()
        .filter(|p| *p != Page::Plugins || titora_core::plugins::SUPPORTED)
        .enumerate()
        {
            nav = nav.child(
                self.keyboard_button(("settings-page", i), page_label(page), c, move |s, _, c| {
                    s.local_data = Default::default();
                    s.settings_error = None;
                    s.settings_page = page;
                    s.settings_scroll.set_offset(Point::default());
                    c.notify();
                })
                .justify_start()
                .when(i == 0, |b| b.track_focus(&self.settings_first))
                .when(page == self.settings_page, |b| {
                    b.bg(c.theme().accent)
                        .text_color(c.theme().accent_foreground)
                        .border_color(c.theme().primary)
                        .font_weight(FontWeight::SEMIBOLD)
                }),
            );
        }
        let mut body = div()
            .id("settings-fields")
            .track_scroll(&self.settings_scroll)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .px_6()
            .py_4()
            .child(
                div()
                    .text_size(px(size + 5.))
                    .line_height(px(size + 13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(page_label(self.settings_page)),
            );
        let hint = match self.settings_page {
            Page::Plugins => crate::tr("打开匹配的文件时，Titora 会使用已安装的格式插件。"),
            Page::LocalData => crate::tr("磁盘占用按文件长度统计，草稿包含恢复所需的快照与图片。"),
            Page::Appearance => crate::tr("应用于目录、标签和工具栏。"),
            Page::Layout => crate::tr("应用于所有文件夹。拖动分隔线可单独调整当前工作区。"),
            Page::Files => {
                crate::tr("目录单击行为适用于所有工作区。正文搜索的排除目录随当前工作区保存。")
            }
            Page::Writing => crate::tr("写作和预览使用正文字体，源码模式使用等宽字体。"),
        };
        body = body.child(
            div()
                .pt_1()
                .pb_4()
                .text_size(px(size - 1.))
                .line_height(px(size + 5.))
                .child(hint),
        );
        let fonts = [
            (Typeface::System, crate::tr("系统")),
            (Typeface::Sans, crate::tr("黑体")),
            (Typeface::Serif, crate::tr("宋体")),
            (Typeface::Mono, crate::tr("等宽")),
        ];
        let example = div()
            .mt_3()
            .border_1()
            .border_color(c.theme().border)
            .rounded_md()
            .p_3();
        match self.settings_page {
            Page::Appearance => {
                let p = self.settings.interface;
                body = body
                    .child(self.choices(
                        0,
                        crate::tr("主题"),
                        p.theme,
                        &[
                            (Appearance::System, crate::tr("跟随系统")),
                            (Appearance::Light, crate::tr("浅色")),
                            (Appearance::Dark, crate::tr("深色")),
                        ],
                        |s, v| s.interface.theme = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        1,
                        crate::tr("界面字体"),
                        p.font,
                        &fonts[..3],
                        |s, v| s.interface.font = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        2,
                        crate::tr("界面字号"),
                        p.size,
                        &[(13, "13 px"), (14, "14 px"), (15, "15 px")],
                        |s, v| s.interface.size = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        3,
                        crate::tr("界面语言"),
                        p.language,
                        &[
                            (titora_core::preferences::Language::Chinese, "简体中文"),
                            (titora_core::preferences::Language::English, "English"),
                        ],
                        |s, v| s.interface.language = v,
                        stacked,
                        c,
                    ))
                    .child(example.child(crate::tr("客户资料 / 合同修订稿.docx")));
            }
            Page::Layout => {
                let p = self.settings.layout;
                body = body
                    .child(self.choices(
                        0,
                        crate::tr("侧栏位置"),
                        p.sidebar_right,
                        &[(false, crate::tr("左侧")), (true, crate::tr("右侧"))],
                        |s, v| s.layout.sidebar_right = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        1,
                        crate::tr("侧栏宽度"),
                        p.width,
                        &[(192, "192"), (240, "240"), (288, "288"), (336, "336")],
                        |s, v| s.layout.width = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        2,
                        crate::tr("目录行高"),
                        p.row_height,
                        &[
                            (24, crate::tr("紧凑")),
                            (28, crate::tr("标准")),
                            (34, crate::tr("宽松")),
                        ],
                        |s, v| s.layout.row_height = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        3,
                        crate::tr("默认分栏比例"),
                        p.split,
                        &[(50, "50:50"), (60, "60:40"), (40, "40:60")],
                        |s, v| s.layout.split = v,
                        stacked,
                        c,
                    ));
                if let Some(root) = self.tree().map(|t| t.root.clone())
                    && let Some(ratio) = self.settings.workspace_splits.get(&root)
                {
                    body = body.child(
                        example
                            .track_focus(&self.settings_rows[4])
                            .child(ui_format!(
                                "此文件夹 · {ratio}:{}",
                                "This folder · {ratio}:{}",
                                100 - ratio
                            ))
                            .child(self.keyboard_button(
                                "use-default-split",
                                crate::tr("当前工作区改用默认比例"),
                                c,
                                move |s, w, c| {
                                    s.change_settings(
                                        |settings| {
                                            settings.workspace_splits.remove(&root);
                                        },
                                        w,
                                        c,
                                    );
                                },
                            )),
                    );
                }
            }
            Page::Files => {
                body = body.child(self.choices(
                    0,
                    crate::tr("单击目录文件"),
                    self.settings.pin_tree_files,
                    &[
                        (false, crate::tr("临时预览")),
                        (true, crate::tr("固定标签")),
                    ],
                    |s, v| s.pin_tree_files = v,
                    stacked,
                    c,
                ));
                if let Some(folder) = self.tree().map(|t| t.root.clone()) {
                    let root = folder.clone();
                    body = body.child(
                        div()
                            .min_h(px(44.))
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(div().w(px(126.)).child(crate::tr("正文搜索范围")))
                            .child(
                                self.keyboard_button(
                                    "exclude-directory",
                                    crate::tr("排除子目录…"),
                                    c,
                                    move |_, w, c| {
                                        let response = FileDialog::new()
                                            .set_directory(&root)
                                            .set_title(crate::tr("选择正文搜索要排除的子目录"))
                                            .pick_folder();
                                        let root = root.clone();
                                        dialogs::run_in(w, c, response, move |s, path, w, c| {
                                            let Some(path) = path else { return };
                                            if s.tree().is_some_and(|t| t.root == root) {
                                                s.exclude_search_directory(path.path(), w, c);
                                            }
                                        });
                                    },
                                )
                                .track_focus(&self.settings_rows[1])
                                .tab_index(0),
                            ),
                    );
                    if let Some(scope) = self.settings.search_exclusions(&folder) {
                        self.settings_rows
                            .resize_with((scope.directories().len() + 4).max(5), || {
                                c.focus_handle()
                            });
                        for (i, relative) in scope.directories().iter().enumerate() {
                            let path = relative.clone();
                            let root = folder.clone();
                            body = body.child(
                                div()
                                    .flex()
                                    .min_h(px(36.))
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(relative.display().to_string()),
                                    )
                                    .child(
                                        self.keyboard_button(
                                            ("include-directory", i),
                                            crate::tr("移除排除"),
                                            c,
                                            move |s, w, c| {
                                                s.change_settings(
                                                    |settings| {
                                                        settings
                                                            .include_search_directory(&root, &path)
                                                    },
                                                    w,
                                                    c,
                                                );
                                                s.settings_rows[1].focus(w);
                                            },
                                        )
                                        .track_focus(&self.settings_rows[i + 2])
                                        .tab_index(0),
                                    ),
                            );
                        }
                    }
                }
                if let Some(index) = self.index() {
                    let scope = self.settings.search_exclusions(index.root());
                    if !self
                        .search_usage
                        .as_ref()
                        .is_some_and(|view| view.read(c).matches(index, scope))
                    {
                        self.search_usage = Some(c.new(|c| {
                            search_usage::SearchUsage::new(
                                index.clone(),
                                scope.cloned().unwrap_or_default(),
                                c,
                            )
                        }));
                    }
                    if let Some(view) = &self.search_usage {
                        let row = scope.map_or(0, |scope| scope.directories().len()) + 3;
                        self.settings_rows
                            .resize_with((row + 1).max(5), || c.focus_handle());
                        body = body.child(view.clone()).child(
                            div().flex().child(
                                self.keyboard_button(
                                    "clear-markdown-cache",
                                    crate::tr("清除 Markdown 搜索缓存"),
                                    c,
                                    |s, _, c| {
                                        s.clear_search_cache(c);
                                    },
                                )
                                .track_focus(&self.settings_rows[row]),
                            ),
                        );
                    }
                }
                let row = match self.index() {
                    Some(index) => {
                        self.settings
                            .search_exclusions(index.root())
                            .map_or(0, |s| s.directories().len())
                            + 4
                    }
                    None if self.tree().is_some() => 2,
                    None => 1,
                };
                if row >= self.settings_rows.len() {
                    self.settings_rows.resize_with(row + 1, || c.focus_handle());
                }
                body = body.child(self.choices(
                    row,
                    crate::tr("启动时"),
                    self.settings.choose_file_on_startup,
                    &[
                        (false, crate::tr("恢复上次工作区")),
                        (true, crate::tr("选择文件")),
                    ],
                    |s, v| s.choose_file_on_startup = v,
                    stacked,
                    c,
                ));
                if titora_core::plugins::SUPPORTED {
                    body = body.child(div().mt_3().flex().child(self.command_button(
                        "manage-format-plugins",
                        crate::tr("管理格式插件…"),
                        Tone::Secondary,
                        true,
                        c,
                        |s, _, c| {
                            s.settings_error = None;
                            s.settings_page = Page::Plugins;
                            s.settings_scroll.set_offset(Point::default());
                            c.notify();
                        },
                    )));
                }
            }
            Page::Plugins => {
                body = body.child(self.format_plugin_settings(c));
            }
            Page::LocalData => {
                body = self.local_data_body(body, stacked, c);
            }
            Page::Writing => {
                let p = self.settings.writing;
                body = body
                    .child(self.choices(
                        0,
                        crate::tr("正文字体"),
                        p.font,
                        &fonts,
                        |s, v| s.writing.font = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        1,
                        crate::tr("正文字号"),
                        p.size,
                        &[(14, "14"), (16, "16"), (18, "18"), (20, "20"), (24, "24")],
                        |s, v| s.writing.size = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        2,
                        crate::tr("正文行高"),
                        p.leading_percent,
                        &[
                            (150, crate::tr("1.5 倍")),
                            (175, crate::tr("1.75 倍")),
                            (200, crate::tr("2 倍")),
                        ],
                        |s, v| s.writing.leading_percent = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        3,
                        crate::tr("正文宽度"),
                        p.width,
                        &[(560, "560"), (680, "680"), (800, "800")],
                        |s, v| s.writing.width = v,
                        stacked,
                        c,
                    ))
                    .child(self.choices(
                        4,
                        crate::tr("编辑显示"),
                        p.inline_layout,
                        &[(true, crate::tr("即时排版")), (false, crate::tr("源码"))],
                        |s, v| s.writing.inline_layout = v,
                        stacked,
                        c,
                    ))
                    .child(
                        example
                            .max_w(px(p.width.into()))
                            .font_family(font_family(p.font))
                            .text_size(px(p.size.into()))
                            .line_height(
                                px(f32::from(p.size) * f32::from(p.leading_percent) / 100.),
                            )
                            .child(crate::tr("交付说明"))
                            .child(crate::tr("本次交付包括合同修订稿及最终报价单。")),
                    );
            }
        }
        let panel = div()
            .id("settings-panel")
            .tab_group()
            .key_context("TitoraSettings")
            .on_action(c.listener(|s, _: &crate::NextSetting, w, c| s.cycle_setting(false, w, c)))
            .on_action(
                c.listener(|s, _: &crate::PreviousSetting, w, c| s.cycle_setting(true, w, c)),
            )
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .w(viewport.width.min(px(748.)))
            .h(viewport.height.min(px(544.)))
            .bg(c.theme().background)
            .border_1()
            .border_color(c.theme().border)
            .rounded_md()
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .px_4()
                    .h(px(40.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(c.theme().border)
                    .text_size(px(size + 2.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::tr("设置")),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(narrow, |v| v.flex_col())
                    .child(nav)
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(c.theme().border)
                    .when(
                        !matches!(self.settings_page, Page::LocalData | Page::Plugins),
                        |bar| {
                            bar.child(self.keyboard_button(
                                "reset-page",
                                crate::tr("恢复本页默认值"),
                                c,
                                |s, w, c| {
                                    let page = s.settings_page;
                                    let root = s.tree().map(|t| t.root.clone());
                                    s.change_settings(
                                        |p| {
                                            p.reset(page);
                                            if page == Page::Files
                                                && let Some(root) = root
                                            {
                                                p.clear_search_exclusions(&root);
                                            }
                                        },
                                        w,
                                        c,
                                    );
                                },
                            ))
                        },
                    )
                    .child(
                        self.keyboard_button(
                            "third-party-notices",
                            crate::tr("第三方声明"),
                            c,
                            |s, _, c| {
                                s.settings_error = bundled_notices()
                                    .and_then(|path| titora_core::open_default(&path))
                                    .err()
                                    .map(|err| {
                                        ui_format!(
                                            "无法打开随包声明：{err}",
                                            "Could not open bundled notices: {err}"
                                        )
                                    });
                                c.notify();
                            },
                        )
                        .track_focus(&self.settings_notices),
                    )
                    .child(div().flex_1())
                    .when_some(self.settings_error.as_ref(), |b, e| b.child(e.clone()))
                    .child(
                        self.keyboard_button(
                            "finish-settings",
                            crate::tr("完成"),
                            c,
                            |s, w, c| s.toggle_preferences(w, c),
                        )
                        .track_focus(&self.settings_last),
                    ),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("settings-backdrop")
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::black().opacity(0.28)),
            )
            .child(panel)
    }
}

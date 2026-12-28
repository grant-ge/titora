use super::*;

impl Workspace {
    fn delivery_button(
        &self,
        id: &'static str,
        label: &'static str,
        c: &Context<Self>,
        open: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.toolbar_button(id, label, c, move |s, w, c| {
            if let Some(i) = s.active {
                s.show_delivery = false;
                s.narrow_preview = false;
                s.focus_document(w, c);
                open(s, i, w, c);
                c.notify();
            }
        })
    }

    pub(super) fn delivery_panel(&self, index: usize, c: &Context<Self>) -> Stateful<Div> {
        let tab = &self.tabs[index];
        let path = tab.doc.path();
        let mut buttons = div().flex().flex_wrap().items_center().gap_1();
        let mut source = name(path);
        match &tab.doc {
            WorkspaceFile::Text(_) => {}
            WorkspaceFile::Markdown(_) => {
                buttons = buttons.child(self.delivery_button(
                    "markdown-word",
                    crate::tr("Word 文档…"),
                    c,
                    |s, i, _, _| {
                        s.tabs[i].word_export.get_or_insert_with(Default::default);
                    },
                ));
            }
            WorkspaceFile::Word(_) => {
                buttons = buttons.child(self.delivery_button(
                    "word-to-md",
                    "Markdown…",
                    c,
                    |s, i, _, _| {
                        s.tabs[i]
                            .markdown_export
                            .get_or_insert_with(Default::default);
                    },
                ));
            }
            WorkspaceFile::Excel(book) => {
                if let Some(sheet) = tab
                    .grid
                    .as_ref()
                    .and_then(|g| book.sheets().get(g.sheet))
                    .filter(|s| !s.hidden)
                {
                    source = format!("{source} · {}", sheet.name);
                    buttons = buttons.child(self.delivery_button(
                        "sheet-csv",
                        crate::tr("工作表 CSV…"),
                        c,
                        |s, i, _, c| s.open_csv_options(i, c),
                    ));
                }
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            WorkspaceFile::Pdf(_) => {
                if let Some(pdf) = &tab.pdf {
                    let view = pdf.view.read(c);
                    if view.document.allows_text_export() {
                        buttons = buttons.child(self.delivery_button(
                            "pdf-text",
                            crate::tr("提取 TXT…"),
                            c,
                            |s, i, _, c| {
                                if let Some(pdf) = &s.tabs[i].pdf {
                                    pdf.view.update(c, |v, c| v.set_text_export(true, c));
                                }
                            },
                        ));
                    }
                }
            }
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if self.printable(index) {
            buttons = buttons.child(self.delivery_button(
                "print-proof",
                crate::tr("排印 PDF…"),
                c,
                |s, _, w, c| s.open_paper(w, c),
            ));
        }
        div()
            .id("export-panel")
            .track_focus(&self.delivery_focus)
            .on_key_down(c.listener(|s, e: &KeyDownEvent, w, c| {
                if e.keystroke.key == "escape" {
                    s.show_delivery = false;
                    s.focus_document(w, c);
                    c.stop_propagation();
                    c.notify();
                }
            }))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .bg(c.theme().sidebar)
            .border_b_1()
            .border_color(c.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(135.))
                    .truncate()
                    .child(ui_format!("导出 · {source}", "Export · {source}")),
            )
            .child(buttons)
    }
}

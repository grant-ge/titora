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

    pub(super) fn delivery_panel(&self, index: usize, c: &Context<Self>) -> Div {
        let tab = &self.tabs[index];
        let path = tab.doc.path();
        let mut buttons =
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(
                    self.delivery_button("delivery-copy", "另存为…", c, |s, _, _, c| {
                        s.save(true, c)
                    }),
                );
        let mut source = name(path);
        match &tab.doc {
            WorkspaceFile::Markdown(_) => {
                buttons = buttons.child(self.delivery_button(
                    "markdown-word",
                    "Word 文档…",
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
                        "工作表 CSV…",
                        c,
                        |s, i, _, c| s.open_csv_options(i, c),
                    ));
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            WorkspaceFile::Pdf(_) => {
                if let Some(pdf) = &tab.pdf {
                    let view = pdf.view.read(c);
                    if view.document.allows_text_export() {
                        buttons = buttons.child(self.delivery_button(
                            "pdf-text",
                            "提取 TXT…",
                            c,
                            |s, i, _, c| {
                                if let Some(pdf) = &s.tabs[i].pdf {
                                    pdf.view.update(c, |v, c| v.set_text_export(true, c));
                                }
                            },
                        ));
                    }
                    if view.document.allows_page_management() {
                        buttons = buttons.child(self.delivery_button(
                            "pdf-pages",
                            "整理 PDF 页面…",
                            c,
                            |s, i, _, c| {
                                if let Some(pdf) = &s.tabs[i].pdf {
                                    pdf.view.update(c, |v, c| v.set_page_tools(true, c));
                                }
                            },
                        ));
                    }
                }
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        if self.printable(index) {
            buttons = buttons.child(self.delivery_button(
                "print-proof",
                "排印 PDF…",
                c,
                |s, _, w, c| s.open_paper(w, c),
            ));
        }
        let full_path = path.display().to_string();
        div()
            .flex()
            .flex_col()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(c.theme().border)
            .child(div().truncate().child(format!("交付来源 · {source}")))
            .child(
                div()
                    .id("delivery-path")
                    .truncate()
                    .text_xs()
                    .text_color(c.theme().muted_foreground)
                    .child(full_path.clone())
                    .tooltip(move |_, c| {
                        c.new(|_| gpui_component::tooltip::Tooltip::new(full_path.clone()))
                            .into()
                    }),
            )
            .child(buttons)
    }
}

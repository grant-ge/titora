use super::*;
use std::ops::RangeInclusive;

fn parse_ranges(input: &str, pages: usize) -> io::Result<Vec<RangeInclusive<usize>>> {
    let mut ranges = Vec::new();
    let mut total = 0usize;
    for part in input.split([',', '，']) {
        let range = parse_page_range(part, pages)?;
        total = total.saturating_add(*range.end() - *range.start() + 1);
        if ranges.len() >= 128 || (!ranges.is_empty() && total > 100_000) {
            return Err(io::Error::other(ui_format!(
                "多段导出最多 128 段、10 万页",
                "Select at most 128 ranges and 100,000 pages"
            )));
        }
        ranges.push(range);
    }
    Ok(ranges)
}

impl PdfViewer {
    fn export_assembly(&mut self, c: &mut Context<Self>) {
        if self.editing.assembly_cancel.is_some() {
            return;
        }
        let input = self.text.export_range.read(c).value();
        let pages = self.document.page_count();
        let parsed = if OFFICE.ranges {
            parse_ranges(&input, pages)
        } else {
            parse_page_range(&input, pages).map(|range| vec![range])
        };
        let ranges = match parsed {
            Ok(range) => range,
            Err(err) => {
                self.message = err.to_string();
                c.notify();
                return;
            }
        };
        let stem = self
            .document
            .path()
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let source = self.document.clone();
        let attachments = self.editing.attachments.clone();
        let filename = if !attachments.is_empty() {
            ui_format!("{stem}-合订本.pdf", "{stem}-combined.pdf")
        } else if let [range] = ranges.as_slice() {
            ui_format!(
                "{stem}-第{}至{}页.pdf",
                "{stem}-pages-{}-{}.pdf",
                range.start(),
                range.end()
            )
        } else {
            ui_format!("{stem}-选页.pdf", "{stem}-selection.pdf")
        };
        let response = FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_directory(self.document.path().parent().unwrap_or(Path::new(".")))
            .set_file_name(filename)
            .save_file();
        dialogs::run(c, response, move |s, path, c| {
            if let Some(path) = path {
                if !source.same_revision(&s.document) || attachments != s.editing.attachments {
                    s.message = ui_format!(
                        "页序或附件已变，请重新导出",
                        "Pages or attachments changed. Start export again."
                    );
                    c.notify();
                    return;
                }
                s.start_assembly_export(ranges, path.path().into(), c);
            }
        });
    }

    fn start_assembly_export(
        &mut self,
        ranges: Vec<RangeInclusive<usize>>,
        path: PathBuf,
        c: &mut Context<Self>,
    ) {
        if self.editing.assembly_cancel.is_some() {
            return;
        }
        let doc = self.document.clone();
        let attachments = self.editing.attachments.clone();
        let token = Arc::new(AtomicBool::new(false));
        self.editing.assembly_cancel = Some(token.clone());
        self.message = crate::tr("正在生成 PDF…").into();
        c.notify();
        let task = c.background_executor().spawn(async move {
            (
                doc.export_ranges_cancellable(&ranges, &attachments, &path, || {
                    token.load(Ordering::Relaxed)
                }),
                path,
            )
        });
        c.spawn(async move |view, c| {
            let (result, path) = task.await;
            let _ = view.update(c, |v, c| {
                v.editing.assembly_cancel = None;
                v.message = match result {
                    Ok(count) => {
                        c.emit(PdfExported(path.clone()));
                        ui_format!(
                            "已导出 {count} 页到 {}",
                            "Exported {count} pages to {}",
                            path.display()
                        )
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => err.to_string(),
                    Err(err) => ui_format!("PDF 导出失败：{err}", "PDF export failed: {err}"),
                };
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn assembly_controls(&self, c: &Context<Self>) -> AnyElement {
        let mut panel = div().flex().flex_col().gap_1();
        let mut export = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(crate::tr("导出当前文件页码"))
            .child(div().w(px(145.)).child(Input::new(&self.text.export_range)))
            .when(OFFICE.ranges, |row| {
                row.child(ui_format!(
                    "例 3,1-2,3 · 重复页链接指向首份，未选目标会移除",
                    "e.g. 3,1-2,3 · First copy gets links, excluded targets are dropped"
                ))
            })
            .child(
                self.action("attach-pdf", crate::tr("追加 PDF…"), c, |_, c| {
                    let response = FileDialog::new().add_filter("PDF", &["pdf"]).pick_files();
                    dialogs::run(c, response, |v, files, c| {
                        if let Some(files) = files {
                            v.editing
                                .attachments
                                .extend(files.into_iter().map(|f| f.path().to_owned()));
                            c.notify();
                        }
                    });
                }),
            );
        if let Some(token) = self.editing.assembly_cancel.clone() {
            export = export.child(self.action(
                "cancel-assembly",
                crate::tr("取消导出"),
                c,
                move |v, c| {
                    token.store(true, Ordering::Relaxed);
                    v.message = crate::tr("正在取消导出…").into();
                    c.notify();
                },
            ));
        } else {
            export = export.child(self.action(
                "save-assembly",
                crate::tr("导出 PDF…"),
                c,
                Self::export_assembly,
            ));
        }
        panel = panel.child(export);
        let mut list = div()
            .id("pdf-attachments")
            .max_h(px(110.))
            .overflow_y_scroll();
        for (i, path) in self.editing.attachments.iter().enumerate() {
            let mut row =
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(format!("{}. {}", i + 1, path.display()));
            for (id, label, to) in [
                ("attach-up", crate::tr("上移"), i.checked_sub(1)),
                (
                    "attach-down",
                    crate::tr("下移"),
                    (i + 1 < self.editing.attachments.len()).then_some(i + 1),
                ),
            ] {
                if let Some(to) = to {
                    row = row.child(
                        controls::face((id, i), label, Tone::Secondary, true, c).on_click(
                            c.listener(move |v, _, _, c| {
                                if i < v.editing.attachments.len()
                                    && to < v.editing.attachments.len()
                                {
                                    v.editing.attachments.swap(i, to);
                                    c.notify();
                                }
                            }),
                        ),
                    );
                }
            }
            row = row.child(
                controls::face(
                    ("detach-pdf", i),
                    crate::tr("移除"),
                    Tone::Secondary,
                    true,
                    c,
                )
                .on_click(c.listener(move |v, _, _, c| {
                    if i < v.editing.attachments.len() {
                        v.editing.attachments.remove(i);
                        c.notify();
                    }
                })),
            );
            list = list.child(row);
        }
        panel.child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn page_ranges_preserve_input_order() {
        assert_eq!(
            super::parse_ranges("3， 1 - 2,3", 3).unwrap(),
            [3..=3, 1..=2, 3..=3]
        );
        for input in ["", "1,,2", "1,0", "3-2", "1,", "2,4"] {
            assert!(super::parse_ranges(input, 3).is_err())
        }
    }
}

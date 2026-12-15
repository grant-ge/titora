//! Capture the active sheet once, then review and publish that exact snapshot.
use super::*;
use titora_core::{CsvExport, CsvScope};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    All,
    Visible,
    Selection,
}

impl Mode {
    pub(super) fn label(self) -> &'static str {
        crate::tr(match self {
            Self::All => "整张工作表",
            Self::Visible => "仅可见行列",
            Self::Selection => "选区内可见行列",
        })
    }
    fn scope(self, range: Option<CellRange>) -> io::Result<CsvScope> {
        Ok(match self {
            Self::All => CsvScope::All,
            Self::Visible => CsvScope::Visible,
            Self::Selection => CsvScope::VisibleRange(
                range.ok_or_else(|| io::Error::other(crate::tr("请选择单元格或区域")))?,
            ),
        })
    }
}

struct Request {
    doc: DocumentId,
    revision: u64,
    sheet: usize,
    scope: CsvScope,
    filename: PathBuf,
    delimiter: CsvDelimiter,
    bom: bool,
    export: CsvExport,
}

impl Request {
    fn preview(&mut self, title: &str, cancel: impl Fn() -> bool) -> io::Result<String> {
        if self.scope == CsvScope::All {
            return self
                .export
                .hidden_summary(cancel)
                .map(|impact| impact.describe(title));
        }
        let p = self.export.preview(cancel)?;
        let sample = p
            .sample
            .iter()
            .take(5)
            .map(|row| {
                row.iter()
                    .take(5)
                    .map(|s| {
                        let mut chars = s.chars();
                        let mut text = chars
                            .by_ref()
                            .take(18)
                            .collect::<String>()
                            .replace(['\r', '\n', '\t'], " ");
                        if chars.next().is_some() {
                            text.push('…')
                        }
                        text
                    })
                    .collect::<Vec<_>>()
                    .join("   |   ")
            })
            .collect::<Vec<_>>()
            .join("\n");
        Ok(ui_format!(
            "{} 行 × {} 列 · 排除 {} 行、{} 列\n预览（最多 5 行、5 列）\n{sample}\n\n公式按原工作簿计算，可能包含未导出的数据。",
            "{} rows × {} columns · {} rows and {} columns excluded\nPreview (up to 5 rows and 5 columns)\n{sample}\n\nFormula results may include data outside the export.",
            p.rows,
            p.columns,
            p.hidden_rows,
            p.hidden_columns
        ))
    }
    fn current(&self, s: &Workspace, c: &App) -> bool {
        s.tabs.iter().any(|t| {
            t.document_id() == self.doc
                && t.local_edits == self.revision
                && t.check_formula_entry(c).is_ok()
                && t.grid.as_ref().is_some_and(|g| {
                    g.show_export
                        && g.sheet == self.sheet
                        && g.delimiter == self.delimiter
                        && g.bom == self.bom
                        && g.csv_mode.scope(g.range).ok() == Some(self.scope)
                })
        })
    }
    fn choose(self, s: &mut Workspace, c: &mut Context<Workspace>) {
        if !self.current(s, c) || s.csv_cancel.is_some() {
            s.status = crate::tr("表格或导出范围已变，请重新预览").into();
            c.notify();
            return;
        }
        let response = FileDialog::new()
            .set_title(crate::tr("导出当前工作表的值"))
            .set_directory(self.filename.parent().unwrap_or(Path::new(".")))
            .add_filter("CSV", &["csv"])
            .set_file_name(name(&self.filename))
            .save_file();
        dialogs::run(c, response, move |s, path, c| {
            if let Some(path) = path {
                if s.csv_cancel.is_some() || !s.tabs.iter().any(|t| t.document_id() == self.doc) {
                    s.status = crate::tr("表格或导出范围已变，请重新预览").into();
                    c.notify();
                    return;
                }
                s.start_csv_export(
                    self.doc,
                    path.path().into(),
                    self.export,
                    self.delimiter,
                    self.bom,
                    c,
                );
            }
        });
    }
}

pub(super) static CSV_JOBS: async_lock::Semaphore = async_lock::Semaphore::new(1);

impl Workspace {
    pub(super) fn export_sheet(&mut self, index: usize, c: &mut Context<Self>) {
        if self.csv_cancel.is_some() {
            return;
        }
        let ready = (|| -> io::Result<_> {
            let tab = &mut self.tabs[index];
            tab.sync_editor(c)?;
            let (WorkspaceFile::Excel(book), Some(grid)) = (&tab.doc, &tab.grid) else {
                return Err(io::Error::other(crate::tr("请选择工作表")));
            };
            let scope = grid.csv_mode.scope(grid.range)?;
            let request = Request {
                doc: tab.document_id(),
                revision: tab.local_edits,
                sheet: grid.sheet,
                filename: book.path().with_extension("csv"),
                delimiter: grid.delimiter,
                bom: grid.bom,
                export: book.csv_export(grid.sheet)?.with_scope(scope),
                scope,
            };
            let title = match scope {
                CsvScope::All => book.sheets()[grid.sheet].name.clone(),
                CsvScope::VisibleRange(range) => {
                    format!("{} · {range}", book.sheets()[grid.sheet].name)
                }
                _ => format!(
                    "{} · {}",
                    book.sheets()[grid.sheet].name,
                    grid.csv_mode.label()
                ),
            };
            Ok((request, title))
        })();
        let (mut request, title) = match ready {
            Ok(result) => result,
            Err(err) => {
                self.status = err.to_string();
                c.notify();
                return;
            }
        };
        let token = Arc::new(AtomicBool::new(false));
        self.csv_owner = Some(request.doc);
        self.csv_cancel = Some(token.clone());
        self.status = crate::tr("正在检查 CSV 导出范围…").into();
        let task = c.background_executor().spawn(async move {
            let _permit = CSV_JOBS.acquire().await;
            let result = request.preview(&title, || token.load(Ordering::Relaxed));
            (request, result, token, title)
        });
        c.spawn(async move |view, c| {
            let (request, result, token, title) = task.await;
            let _ = view.update(c, |s, c| {
                s.csv_cancel = None;
                s.csv_owner = None;
                if token.load(Ordering::Relaxed) {
                    s.status = crate::tr("CSV 导出已取消").into();
                } else if !request.current(s, c) {
                    s.status = crate::tr("表格或导出范围已变，请重新预览").into();
                } else {
                    match result {
                        Err(e) => s.status = e.to_string(),
                        Ok(note) => {
                            s.status = String::new();
                            let dialog = s
                                .message_dialog
                                .clone()
                                .set_title(title)
                                .set_description(note)
                                .set_buttons(MessageButtons::OkCancel)
                                .show();
                            dialogs::run(c, dialog, move |s, choice, c| {
                                if choice == MessageDialogResult::Ok {
                                    request.choose(s, c);
                                }
                            });
                        }
                    }
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }
}

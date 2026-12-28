use super::{Entry, ReviewChoice, Route, check};
use crate::{CsvDelimiter, Document, WorkspaceFile};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::{TempPath, tempdir_in};

struct StagedFile {
    path: TempPath,
    _directory: tempfile::TempDir,
}

impl StagedFile {
    fn publish(self, entry: &Entry, cancel: &dyn Fn() -> bool) -> io::Result<()> {
        entry.commit(self.path, cancel)
    }
}

pub enum Conversion {
    Written(String),
    Review(Box<FormatReview>),
}
type Publish = Box<dyn FnOnce(&dyn Fn() -> bool) -> io::Result<String> + Send>;
pub struct FormatReview {
    publish: Publish,
    alternate: Option<(ReviewChoice, Publish)>,
    pub notes: String,
}
impl FormatReview {
    pub fn offers_comments(&self) -> bool {
        self.alternate_choice() == Some(ReviewChoice::IncludeComments)
    }
    pub fn publish_with_comments(self, cancel: impl Fn() -> bool) -> io::Result<String> {
        self.publish_alternate(ReviewChoice::IncludeComments, &cancel)
    }
    pub fn alternate_choice(&self) -> Option<ReviewChoice> {
        self.alternate.as_ref().map(|(choice, _)| *choice)
    }
    pub(super) fn publish_alternate(
        self,
        choice: ReviewChoice,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<String> {
        check(cancel)?;
        let (_, publish) = self
            .alternate
            .filter(|(available, _)| *available == choice)
            .ok_or_else(|| crate::office::invalid(crate::i18n::tr("此项不支持所选排印方式")))?;
        publish(cancel)
    }
    pub fn publish(self, cancel: impl Fn() -> bool) -> io::Result<String> {
        check(&cancel)?;
        (self.publish)(&cancel)
    }
}
type Convert = Box<dyn FnOnce(&Entry, &dyn Fn() -> bool) -> io::Result<Conversion> + Send>;
/// Captured editor content does not borrow the tab and survives closing or further edits.
pub struct BatchRevision {
    source: PathBuf,
    route: Route,
    convert: Convert,
}
impl BatchRevision {
    pub fn capture(
        doc: &WorkspaceFile,
        markdown: &str,
        sheet: Option<usize>,
        route: Route,
    ) -> io::Result<Self> {
        let source = doc.path().to_owned();
        let convert: Convert = match (route, doc) {
            (Route::MarkdownWord | Route::MarkdownPdf, WorkspaceFile::Markdown(doc))
                if Route::choices(doc.path()).contains(&route) =>
            {
                let (doc, text) = (doc.clone(), markdown.to_owned());
                Box::new(move |e, c| e.convert_markdown(doc, text, c))
            }
            (Route::WordMarkdown, WorkspaceFile::Word(doc)) => {
                let job = doc.markdown_export()?;
                Box::new(move |e, c| {
                    let plan = job.prepare_at(
                        e.target(),
                        &Default::default(),
                        e.media(),
                        e.replaces(),
                        c,
                    )?;
                    let notes = plan.review_notes();
                    if !notes.is_empty() {
                        return Ok(Conversion::Review(Box::new(FormatReview {
                            alternate: None,
                            publish: {
                                let entry = e.clone();
                                let note = notes.clone();
                                Box::new(move |c| {
                                    plan.publish_with(c, |file, _| {
                                        entry.commit(file.into_temp_path(), c)
                                    })?;
                                    Ok(note)
                                })
                            },
                            notes,
                        })));
                    }
                    plan.publish_with(c, |file, _| e.commit(file.into_temp_path(), c))?;
                    Ok(Conversion::Written(notes))
                })
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            (Route::WordPdf, WorkspaceFile::Word(doc)) => {
                let revision = doc.word_print_revision()?;
                Box::new(move |entry, cancel| {
                    let mut note = revision.revision_notice();
                    let final_text = note.is_some();
                    let job = revision.job(final_text);
                    if revision.has_comments() {
                        let notes = note.get_or_insert_with(String::new);
                        notes.push_str(crate::i18n::tr(
                            "正文含批注。可仅导出正文，或在文末附上批注、作者和引用文字。",
                        ));
                    }
                    let (file, pages) =
                        entry.prepare_single(cancel, |stage| job(stage, None, cancel))?;
                    let entry = entry.clone();
                    if let Some(notes) = note {
                        let commented = revision.has_comments().then(|| {
                            let entry = entry.clone();
                            Box::new(move |cancel: &dyn Fn() -> bool| {
                                entry.stage_single(cancel, |path| {
                                    let count = revision.job_with_comments(final_text, true)(
                                        path, None, cancel,
                                    )?;
                                    Ok(crate::ui_format!(
                                        "正文及批注附录 · {count} 页",
                                        "Body and comment appendix · {count} pages"
                                    ))
                                })
                            }) as Publish
                        });
                        Ok(Conversion::Review(Box::new(FormatReview {
                            alternate: commented
                                .map(|write| (ReviewChoice::IncludeComments, write)),
                            notes,
                            publish: Box::new(move |cancel| {
                                file.publish(&entry, cancel)?;
                                Ok(crate::ui_format!(
                                    "{} · {pages} 页",
                                    "{} · {pages} pages",
                                    if final_text {
                                        crate::i18n::tr("最终正文")
                                    } else {
                                        crate::i18n::tr("仅正文")
                                    }
                                ))
                            }),
                        })))
                    } else {
                        file.publish(&entry, cancel)?;
                        Ok(Conversion::Written(crate::ui_format!(
                            "{pages} 页",
                            "{pages} pages"
                        )))
                    }
                })
            }
            (Route::SheetCsv | Route::SheetPdf, WorkspaceFile::Excel(book)) => {
                let i = sheet
                    .or_else(|| book.sheets().iter().position(|s| !s.hidden))
                    .ok_or_else(|| io::Error::other(crate::i18n::tr("没有可见工作表")))?;
                let name = book
                    .sheets()
                    .get(i)
                    .filter(|s| !s.hidden)
                    .ok_or_else(|| io::Error::other(crate::i18n::tr("所选工作表不可用")))?
                    .name
                    .clone();
                if route == Route::SheetCsv {
                    let mut job = book.csv_export(i)?;
                    Box::new(move |entry, cancel| {
                        let impact = job.hidden_summary(cancel)?;
                        let hidden = impact.hidden_values();
                        // Both actions consume the same decoded snapshot. Only the
                        // action selected by the reviewer may take it.
                        let snapshot = std::sync::Arc::new(std::sync::Mutex::new(Some(job)));
                        let action = |scope: crate::CsvScope| -> Publish {
                            let snapshot = snapshot.clone();
                            let entry = entry.clone();
                            let name = name.clone();
                            Box::new(move |c| {
                                let job = snapshot.lock().unwrap().take().ok_or_else(|| {
                                    crate::office::invalid("CSV job already consumed")
                                })?;
                                entry.stage_single(c, |stage| {
                                    job.with_scope(scope).write_cancellable(
                                        stage,
                                        CsvDelimiter::Comma,
                                        true,
                                        c,
                                    )?;
                                    Ok(if scope == crate::CsvScope::Visible {
                                        crate::ui_format!(
                                            "{name} · 仅可见行列",
                                            "{name} · visible rows and columns"
                                        )
                                    } else if hidden > 0 {
                                        crate::ui_format!(
                                            "{name} · 包含 {hidden} 个隐藏单元格的数据",
                                            "{name} · includes data from {hidden} hidden cells"
                                        )
                                    } else {
                                        name
                                    })
                                })
                            })
                        };
                        if impact.hidden_axes || hidden > 0 {
                            let notes = crate::ui_format!(
                                "{} 选择仅可见行列时，公式仍按原工作簿计算，可能包含隐藏数据。",
                                "{} Visible-only export keeps workbook formula results, which may include hidden data.",
                                impact.describe(&name)
                            );
                            Ok(Conversion::Review(Box::new(FormatReview {
                                alternate: Some((
                                    ReviewChoice::VisibleCsv,
                                    action(crate::CsvScope::Visible),
                                )),
                                notes,
                                publish: action(crate::CsvScope::All),
                            })))
                        } else {
                            action(crate::CsvScope::All)(cancel).map(Conversion::Written)
                        }
                    })
                } else {
                    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                    {
                        let revision = book.sheet_print_revision(i);
                        Box::new(move |entry, cancel| {
                            let (file, (pages, scope)) = entry.prepare_single(cancel, |path| {
                                revision.write(Default::default(), path, None, cancel)
                            })?;
                            let notes = crate::ui_format!(
                                "{}共 {pages} 页。",
                                "{}Total: {pages} pages.",
                                scope.description
                            );
                            let summary = notes.clone();
                            let entry = entry.clone();
                            let alternate = (!scope.clipped_ranges.is_empty()).then(|| {
                                let entry = entry.clone();
                                let write: Publish = Box::new(move |cancel| {
                                    entry.stage_single(cancel, |path| {
                                        let options = crate::SheetPrintOptions {
                                            wrap_text: true,
                                            ..Default::default()
                                        };
                                        let (pages, scope) =
                                            revision.write(options, path, None, cancel)?;
                                        Ok(crate::ui_format!(
                                            "{}按列宽换行，共 {pages} 页。",
                                            "{}Wrapped to column width, {pages} pages.",
                                            scope.description
                                        ))
                                    })
                                });
                                (ReviewChoice::WrapText, write)
                            });
                            let publish = move |c: &dyn Fn() -> bool| {
                                file.publish(&entry, c)?;
                                Ok(summary)
                            };
                            if scope.needs_review {
                                Ok(Conversion::Review(Box::new(FormatReview {
                                    alternate,
                                    notes,
                                    publish: Box::new(publish),
                                })))
                            } else {
                                publish(cancel).map(Conversion::Written)
                            }
                        })
                    }
                    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                    {
                        return Err(io::Error::other(crate::i18n::tr(
                            "此平台尚未接入工作表排印",
                        )));
                    }
                }
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            (Route::PdfText, WorkspaceFile::Pdf(doc)) => {
                let pdf = doc.clone();
                Box::new(move |e, c| {
                    let plan = pdf.prepare_text_export(1..=pdf.page_count(), e.target(), c)?;
                    let notes = plan.review_note();
                    let summary = crate::ui_format!(
                        "{} 页，其中 {} 页没有可提取文字",
                        "{} pages, including {} without extractable text",
                        pdf.page_count(),
                        plan.pages_without_text().len()
                    );
                    let entry = e.clone();
                    let publish = move |cancel: &dyn Fn() -> bool| {
                        entry.commit(plan.staged, cancel)?;
                        Ok(summary)
                    };
                    if let Some(notes) = notes {
                        Ok(Conversion::Review(Box::new(FormatReview {
                            alternate: None,
                            notes,
                            publish: Box::new(publish),
                        })))
                    } else {
                        publish(c).map(Conversion::Written)
                    }
                })
            }
            _ => {
                return Err(io::Error::other(crate::i18n::tr(
                    "输入文件与转换方向不匹配",
                )));
            }
        };
        Ok(Self {
            source,
            route,
            convert,
        })
    }
}
impl Entry {
    fn convert_markdown(
        &self,
        doc: Document,
        text: String,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<Conversion> {
        let issues = doc.review_markdown_references(&text, cancel)?;
        let entry = self.clone();
        let write = move |cancel: &dyn Fn() -> bool| {
            entry.stage_single(cancel, |stage| {
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                if entry.route() == Route::MarkdownPdf {
                    return Ok(crate::ui_format!(
                        "{} 页",
                        "{} pages",
                        doc.write_markdown_pdf_revision(
                            &text,
                            stage,
                            entry.target(),
                            Default::default(),
                            cancel
                        )?
                    ));
                }
                doc.write_docx_revision(&text, stage, entry.target(), Default::default(), cancel)?;
                Ok(String::new())
            })
        };
        if issues.is_empty() {
            return write(cancel).map(Conversion::Written);
        }
        let notes = issues
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        if issues.iter().any(|i| i.required) {
            return Err(io::Error::other(notes));
        }
        let description = notes.clone();
        Ok(Conversion::Review(Box::new(FormatReview {
            alternate: None,
            publish: Box::new(move |c| {
                let output = write(c)?;
                Ok(crate::ui_format!(
                    "{output} 已保留待核对链接：{description}",
                    "{output} kept links for review: {description}"
                )
                .trim_start()
                .to_owned())
            }),
            notes,
        })))
    }

    fn stage_single(
        &self,
        cancel: &dyn Fn() -> bool,
        write: impl FnOnce(&Path) -> io::Result<String>,
    ) -> io::Result<String> {
        let (file, description) = self.prepare_single(cancel, write)?;
        file.publish(self, cancel)?;
        Ok(description)
    }

    fn prepare_single<T>(
        &self,
        cancel: &dyn Fn() -> bool,
        write: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<(StagedFile, T)> {
        let dir = tempdir_in(
            self.target
                .parent()
                .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?,
        )?;
        let stage = dir.path().join(
            self.target
                .file_name()
                .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少文件名")))?,
        );
        check(cancel)?;
        let info = write(&stage)?;
        Ok((
            StagedFile {
                path: TempPath::try_from_path(stage)?,
                _directory: dir,
            },
            info,
        ))
    }
    pub fn convert(
        &self,
        revision: Option<BatchRevision>,
        cancel: impl Fn() -> bool,
    ) -> io::Result<Conversion> {
        check(&cancel)?;
        if self.skipped {
            return Err(io::Error::other(crate::i18n::tr("此项已跳过")));
        }
        let parent = self
            .target
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?;
        if parent.canonicalize()? != parent {
            return Err(io::Error::other(crate::i18n::tr(
                "输出目录位置已变化，请重新预览",
            )));
        }
        let job = if let Some(job) = revision {
            job
        } else {
            if !fs::symlink_metadata(self.source())?.is_file()
                || self.source().canonicalize()? != self.source()
            {
                return Err(io::Error::other(crate::i18n::tr(
                    "源文件位置已变化，请重新预览",
                )));
            }
            let (doc, text) = WorkspaceFile::open(self.source())?;
            check(&cancel)?;
            match (self.route, doc) {
                (Route::MarkdownWord | Route::MarkdownPdf, WorkspaceFile::Markdown(doc))
                    if Route::choices(doc.path()).contains(&self.route) =>
                {
                    return self.convert_markdown(doc, text, &cancel);
                }
                (_, doc) => BatchRevision::capture(&doc, &text, None, self.route)?,
            }
        };
        if job.source != self.source || job.route != self.route {
            return Err(io::Error::other(crate::i18n::tr(
                "编辑快照与预览的文件或格式不符",
            )));
        }
        (job.convert)(self, &cancel)
    }
}

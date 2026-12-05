use super::*;
use titora_core::{PdfDocument, PreparedPdfCopy};

impl Workspace {
    pub(super) fn start_pdf_copy(
        &mut self,
        index: usize,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let tab = &mut self.tabs[index];
        if tab.pdf_copy.is_some() {
            return Task::ready(());
        }
        let document = tab
            .pdf
            .as_ref()
            .expect("PDF reader")
            .view
            .read(cx)
            .document
            .clone();
        let owner = tab.watch.clone();
        tab.pdf_copy = Some(owner.clone());
        self.status = ui_format!("正在另存 {}", "Saving a copy of {}", name(&path));
        let executor = cx.background_executor().clone();
        let prepare = move |snapshot: PdfDocument| {
            let path = path.clone();
            executor.spawn(async move { snapshot.prepare_save_as(&path) })
        };
        let mut revision = document;
        let mut job = prepare(revision.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            loop {
                let prepared = job.await;
                let Ok(Some(latest)) = view.update(cx, |s, cx| {
                    s.finish_pdf_copy(&owner, &revision, prepared, cx)
                }) else {
                    break;
                };
                revision = latest;
                job = prepare(revision.clone());
            }
        })
    }

    fn finish_pdf_copy(
        &mut self,
        owner: &Watcher,
        revision: &PdfDocument,
        prepared: io::Result<PreparedPdfCopy>,
        cx: &mut Context<Self>,
    ) -> Option<PdfDocument> {
        // A closed or reloaded tab no longer owns the request. Dropping the stage
        // here also prevents an old request from publishing into a reopened tab.
        let index = self.tabs.iter().position(|t| {
            t.pdf_copy
                .as_ref()
                .is_some_and(|pending| Arc::ptr_eq(pending, owner))
        })?;
        let tab = &mut self.tabs[index];
        if !Arc::ptr_eq(owner, &tab.watch) {
            tab.pdf_copy = None;
            self.status = crate::tr("文件已移动或重载，请重新另存").into();
            cx.notify();
            return None;
        }
        if prepared.is_ok() {
            let current = &tab.pdf.as_ref().expect("PDF reader").view.read(cx).document;
            if !current.same_revision(revision) {
                return Some(current.clone());
            }
        }
        tab.pdf_copy = None;
        match prepared.and_then(PreparedPdfCopy::publish) {
            Ok(doc) => {
                tab.doc = WorkspaceFile::Pdf(doc);
                self.did_save(index, true, cx);
                self.save_session(cx);
            }
            Err(err) => {
                self.status = ui_format!("另存 PDF 失败：{err}", "Could not save PDF copy: {err}")
            }
        }
        cx.notify();
        None
    }
}

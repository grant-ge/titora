//! Exercise the actual foreground and background save callbacks without waiting for display frames.
use super::*;
use docone_core::{PagePoint, PdfDocument};
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::time::Instant;

pub(crate) struct PdfSaveCheck {
    pub(crate) directory: PathBuf,
}

impl PdfSaveCheck {
    pub(crate) fn prepare(
        directory: PathBuf,
        source: PathBuf,
        initial: &mut Vec<PathBuf>,
    ) -> io::Result<Self> {
        fs::create_dir(&directory)?;
        let directory = directory.canonicalize()?;
        let fixture = directory.join("original.pdf");
        fs::copy(source, &fixture)?;
        initial.push(fixture);
        Ok(Self { directory })
    }

    pub(crate) fn run(self, view: Entity<Workspace>, cx: &mut App) {
        cx.spawn(async move |cx| {
            let result = self
                .exercise(view, cx)
                .await
                .unwrap_or_else(|e| json!({"error": e.to_string()}));
            if let Err(e) = fs::write(self.directory.join("pdf-save.json"), result.to_string()) {
                eprintln!("{e}");
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    }

    async fn exercise(&self, view: Entity<Workspace>, cx: &mut AsyncApp) -> io::Result<Value> {
        let original = self.directory.join("original.pdf");
        let copy = self.directory.join("first.pdf");
        let retry = self.directory.join("retry.pdf");
        let closed = self.directory.join("closed.pdf");
        let deadline = Instant::now() + Duration::from_secs(30);
        while view
            .update(cx, |s, _| s.opening.pending.contains_key(&original))
            .map_err(io::Error::other)?
        {
            if Instant::now() >= deadline {
                return Err(io::Error::other("等待工作区打开 PDF 超时"));
            }
            cx.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        let (index, reader) = view
            .update(cx, |s, _| {
                let i = s.active.ok_or_else(|| io::Error::other("没有活动标签"))?;
                let tab = &s.tabs[i];
                let p = tab
                    .pdf
                    .as_ref()
                    .filter(|_| tab.doc.path() == original)
                    .ok_or_else(|| io::Error::other("未打开验收样本"))?;
                Ok::<_, io::Error>((i, p.view.clone()))
            })
            .map_err(io::Error::other)??;
        let mark = |v: &mut PdfViewer, label: &str, c: &mut Context<PdfViewer>| {
            v.place_note(PagePoint { x: 0.4, y: 0.6 }, label, c)
        };
        reader
            .update(cx, |v, c| mark(v, "first", c))
            .map_err(io::Error::other)?;
        let start = Instant::now();
        let job = view
            .update(cx, |s, c| s.start_pdf_copy(index, copy.clone(), c))
            .map_err(io::Error::other)?;
        let request_ms = start.elapsed().as_secs_f64() * 1000.;
        reader
            .update(cx, |v, c| mark(v, "second", c))
            .map_err(io::Error::other)?;
        let pending = view
            .update(cx, |s, _| s.tabs[index].pdf_copy.is_some())
            .map_err(io::Error::other)?;
        if !pending {
            return Err(io::Error::other("后续编辑未在另存期间执行"));
        }
        job.await;
        let completed_ms = start.elapsed().as_secs_f64() * 1000.;
        let has = |p: &Path, label: &str| -> io::Result<bool> {
            Ok(PdfDocument::open(p)?
                .annotations(1)?
                .iter()
                .any(|m| m.contents == label))
        };
        let switched_after_edit = view
            .update(cx, |s, _| {
                let tab = &s.tabs[index];
                tab.doc.path() == copy && !tab.dirty && tab.draft.is_none()
            })
            .map_err(io::Error::other)?;
        if !switched_after_edit
            || !has(&copy, "first")?
            || !has(&copy, "second")?
            || has(&original, "first")?
        {
            return Err(io::Error::other("并发修改、副本或原件内容错误"));
        }

        reader
            .update(cx, |v, c| mark(v, "third", c))
            .map_err(io::Error::other)?;
        let job = view
            .update(cx, |s, c| s.start_pdf_copy(index, retry.clone(), c))
            .map_err(io::Error::other)?;
        fs::write(&retry, b"existing")?;
        job.await;
        let failed_safely = view
            .update(cx, |s, _| {
                let tab = &s.tabs[index];
                tab.pdf_copy.is_none()
                    && tab.dirty
                    && tab.doc.path() == copy
                    && tab.draft.as_ref().is_some_and(|p| p.is_file())
            })
            .map_err(io::Error::other)?;
        if !failed_safely || fs::read(&retry)? != b"existing" {
            return Err(io::Error::other("目标冲突后未保留文件或草稿"));
        }
        fs::remove_file(&retry)?;
        view.update(cx, |s, c| s.start_pdf_copy(index, retry.clone(), c))
            .map_err(io::Error::other)?
            .await;
        let switched = view
            .update(cx, |s, _| {
                let t = &s.tabs[index];
                t.pdf_copy.is_none() && !t.dirty && t.draft.is_none() && t.doc.path() == retry
            })
            .map_err(io::Error::other)?;
        if !switched || !has(&retry, "first")? || !has(&retry, "second")? || !has(&retry, "third")?
        {
            return Err(io::Error::other("重试后保存内容或标签错误"));
        }

        let job = view
            .update(cx, |s, c| {
                let job = s.start_pdf_copy(index, closed.clone(), c);
                s.close_active(c);
                job
            })
            .map_err(io::Error::other)?;
        job.await;
        if closed.exists()
            || view
                .update(cx, |s, _| s.status.contains("正在另存"))
                .map_err(io::Error::other)?
        {
            return Err(io::Error::other("关闭标签后仍发布了副本"));
        }
        Ok(
            json!({"request_ms":request_ms, "first_copy_and_concurrent_edit_ms":completed_ms,
            "concurrent_edit":true,"conflict":true,"retry":true,"close":true}),
        )
    }
}

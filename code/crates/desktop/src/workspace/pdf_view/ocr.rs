//! macOS, opt-in recognition. No OCR data is persisted or placed in a PDF.
use super::*;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use titora_core::folder_search::{OcrIndex, SearchDocument};

const MAX_WIRE: u64 = 2 << 20;
#[derive(serde::Deserialize)]
struct Line {
    text: Arc<str>,
    rect: [f32; 4],
    confidence: f32,
}
fn decode(bytes: &[u8]) -> io::Result<Vec<Line>> {
    if bytes.len() as u64 > MAX_WIRE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut lines: Vec<Line> = serde_json::from_slice(bytes)?;
    if lines.len() > 4096 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for line in &mut lines {
        let [x, y, w, h] = line.rect;
        if !line.rect.iter().all(|x| x.is_finite())
            || x < -0.001
            || y < -0.001
            || w <= 0.
            || h <= 0.
            || x + w > 1.001
            || y + h > 1.001
            || !(0.0..=1.0).contains(&line.confidence)
            || line.text.len() > 16384
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        line.rect = [x.max(0.), y.max(0.), w.min(1.), h.min(1.)];
    }
    Ok(lines)
}

fn recognize(png: &[u8], cancel: &AtomicBool) -> io::Result<Vec<Line>> {
    if cancel.load(Ordering::Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut worker = Command::new(std::env::current_exe()?);
    worker.arg("--ocr-page-v1");
    run_worker(worker, png, cancel, Duration::from_secs(15))
}
fn run_worker(
    mut command: Command,
    png: &[u8],
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Vec<Line>> {
    let mut child = command
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let deadline = Instant::now() + timeout;
    thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(png));
        let reader = scope.spawn(move || -> io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            stdout.take(MAX_WIRE + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        let result = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            if Instant::now() >= deadline {
                break Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(()),
                Ok(Some(_)) => break Err(io::Error::other(crate::tr("本地文字识别失败"))),
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(e) => break Err(e),
            }
        };
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result?;
        writer.join().map_err(|_| io::ErrorKind::BrokenPipe)??;
        let bytes = reader.join().map_err(|_| io::ErrorKind::BrokenPipe)??;
        decode(&bytes)
    })
}

#[derive(Default)]
pub(super) struct Recognition {
    job: Option<Arc<AtomicBool>>,
    source: Option<PdfDocument>,
    lines: Vec<(usize, Line)>,
    selected: usize,
    lifetime: Arc<()>,
    cache: Option<Arc<OcrIndex>>,
    slot: Option<async_lock::SemaphoreGuard<'static>>,
    progress: Option<(usize, usize)>,
    summary: String,
}
impl Recognition {
    pub(super) fn evidence(&self, page: usize) -> Option<(String, std::sync::Weak<()>)> {
        let (p, line) = self.lines.get(self.selected)?;
        (*p == page && self.job.is_none())
            .then(|| (line.text.to_string(), Arc::downgrade(&self.lifetime)))
    }
    pub(super) fn clear(&mut self) {
        if let Some(token) = self.job.take() {
            token.store(true, Ordering::Relaxed);
        }
        *self = Self::default();
    }
    pub(super) fn evict_stale(&mut self, doc: &PdfDocument) {
        if self
            .source
            .as_ref()
            .is_some_and(|old| !doc.same_revision(old))
        {
            self.clear();
        }
    }
    pub(super) fn region(&self, page: usize) -> Option<[f32; 4]> {
        self.lines
            .get(self.selected)
            .filter(|(p, _)| *p == page)
            .map(|(_, line)| line.rect)
    }
}
impl Drop for Recognition {
    fn drop(&mut self) {
        if let Some(token) = self.job.take() {
            token.store(true, Ordering::Relaxed);
        }
    }
}

impl PdfViewer {
    #[cfg(feature = "native-checks")]
    pub(in crate::workspace) fn check_recognition(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.show_search = true;
        self.recognize_pages(false, c);
        self.open_form(w, c);
    }
    pub(in crate::workspace) fn recognized_snapshot(&self) -> Option<SearchDocument> {
        let session = self.ocr.cache.as_ref()?;
        if !self.document.allows_text_export()
            || !self.document.same_revision(self.ocr.source.as_ref()?)
        {
            return None;
        }
        Some(SearchDocument::RecognizedPdf(
            self.document.clone(),
            Arc::downgrade(session),
        ))
    }
    pub(in crate::workspace) fn reveal_recognized(
        &mut self,
        session: u64,
        index: usize,
        page: usize,
        query: &str,
        c: &mut Context<Self>,
    ) -> bool {
        if self
            .ocr
            .cache
            .as_ref()
            .is_none_or(|data| data.id() != session)
            || self
                .ocr
                .lines
                .get(index)
                .is_none_or(|(p, l)| *p != page || !l.text.contains(query))
            || !self.document.allows_text_export()
            || self
                .ocr
                .source
                .as_ref()
                .is_none_or(|d| !d.same_revision(&self.document))
        {
            return false;
        }
        self.show_search = true;
        self.ocr.selected = index;
        self.show_page(page, c);
        c.notify();
        true
    }
    pub(super) fn suspend_recognition(&mut self) {
        if self.ocr.job.is_some() {
            self.ocr.clear()
        }
    }

    fn recognize_pages(&mut self, all: bool, c: &mut Context<Self>) {
        if !self.document.allows_text_export() || self.budget == 0 {
            return;
        }
        self.cancel_search();
        self.text.results = None;
        self.ocr.clear();
        static SLOTS: async_lock::Semaphore = async_lock::Semaphore::new(4);
        let Some(permit) = SLOTS.try_acquire() else {
            self.message = ui_format!(
                "识别缓存已满，请先清除其他文件的识别结果",
                "OCR cache full. Clear another document’s results first."
            );
            c.notify();
            return;
        };
        self.ocr.slot = Some(permit);
        self.invalidate(c);
        self.message.clear();
        let query = self.text.query.read(c).value().trim().to_lowercase();
        let mut pages = if all {
            1..=self.document.page_count()
        } else {
            self.page..=self.page
        };
        let doc = self.document.clone();
        let token = Arc::new(AtomicBool::new(false));
        self.ocr.job = Some(token.clone());
        self.ocr.source = Some(doc.clone());

        self.ocr.progress = Some((*pages.start(), *pages.end()));
        let pool = c.background_executor().clone();
        let queue = resources::raster_queue(c);
        c.spawn(async move |view, c| {
            let mut failures = 0;
            let mut skipped = 0;
            let mut bytes = 0;
            let mut stopped = false;
            let mut failed_twice = false;
            let mut previous_failed = false;
            for page in pages.by_ref() {
                if token.load(Ordering::Relaxed) {
                    return;
                }
                let source = doc.clone();
                let check = token.clone();
                let gate = queue.clone();
                let result = pool
                    .spawn(async move {
                        static OCR: async_lock::Semaphore = async_lock::Semaphore::new(1);
                        let _permit = OCR.acquire().await;
                        let image = {
                            let _slot = gate.acquire().await;
                            source.render_cancellable(page, 2000, None, &check)?
                        };
                        if all && image.has_text {
                            return Ok(None);
                        }
                        recognize(&image.png, &check).map(Some)
                    })
                    .await;
                if token.load(Ordering::Relaxed) {
                    return;
                }
                if view
                    .update(c, |v, c| {
                        if !doc.same_revision(&v.document) || !v.show_search || v.budget == 0 {
                            v.ocr.clear();
                            return;
                        }
                        v.ocr.progress = Some((page, doc.page_count()));
                        match result {
                            Ok(None) => {
                                skipped += 1;
                                previous_failed = false;
                            }
                            Ok(Some(lines)) => {
                                previous_failed = false;
                                for line in lines {
                                    if !query.is_empty()
                                        && !line.text.to_lowercase().contains(&query)
                                    {
                                        continue;
                                    }
                                    bytes += line.text.len() + 160;
                                    if bytes > 8 << 20 || v.ocr.lines.len() >= 10000 {
                                        stopped = true;
                                        break;
                                    }
                                    v.ocr.lines.push((page, line));
                                }
                            }
                            Err(_) => {
                                failures += 1;
                                failed_twice = previous_failed;
                                previous_failed = true;
                            }
                        }
                        c.notify();
                    })
                    .is_err()
                {
                    return;
                }
                if stopped || failed_twice {
                    break;
                }
            }
            let _ = view.update(c, |v, c| {
                if token.load(Ordering::Relaxed) || !doc.same_revision(&v.document) {
                    return;
                }
                v.ocr.job = None;
                v.ocr.progress = None;
                let n = v.ocr.lines.len();
                if n == 0 {
                    v.ocr.slot = None
                } else {
                    v.ocr.cache = Some(Arc::new(OcrIndex::new(
                        v.ocr
                            .lines
                            .iter()
                            .map(|(page, line)| (*page, line.text.clone()))
                            .collect(),
                    )))
                }
                v.ocr.summary = ui_format!(
                    "识别匹配 {n} 行 · 跳过 {skipped} 页 · 失败 {failures} 页",
                    "OCR matched {n} lines · {skipped} skipped · {failures} failed"
                );
                if stopped || failed_twice {
                    v.ocr.summary.push_str(crate::tr(" · 未完成"));
                }
                if let Some((page, _)) = v.ocr.lines.first() {
                    v.show_page(*page, c);
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }
    fn ocr_move(&mut self, next: bool, c: &mut Context<Self>) {
        let n = self.ocr.lines.len();
        if n == 0 {
            return;
        }
        self.ocr.selected = (self.ocr.selected + if next { 1 } else { n - 1 }) % n;
        self.show_page(self.ocr.lines[self.ocr.selected].0, c);
        c.notify();
    }
    pub(super) fn ocr_bar(&self, c: &Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap_1().items_center();
        if !self.document.allows_text_export() {
            return row;
        }
        if let Some((page, total)) = self.ocr.progress {
            return row
                .child(ui_format!(
                    "正在识别第 {page} 页 / {total}",
                    "Recognizing page {page} / {total}"
                ))
                .child(self.action("stop-ocr", crate::tr("取消识别"), c, |v, c| {
                    v.ocr.clear();
                    c.notify();
                }));
        }
        row = row
            .child(self.action("ocr-page", crate::tr("识别本页"), c, |v, c| {
                v.recognize_pages(false, c)
            }))
            .child(
                self.action("ocr-scans", crate::tr("识别无文字页"), c, |v, c| {
                    v.recognize_pages(true, c)
                }),
            );
        if self.ocr.source.is_none() {
            return row;
        }
        row = row
            .child(
                self.action("ocr-clear", crate::tr("清除识别结果"), c, |v, c| {
                    v.ocr.clear();
                    c.notify();
                }),
            )
            .child(self.ocr.summary.clone());
        if let Some((page, line)) = self.ocr.lines.get(self.ocr.selected) {
            row = row
                .child(self.action("ocr-prev", crate::tr("上一处"), c, |v, c| {
                    v.ocr_move(false, c)
                }))
                .child(format!(
                    "{} / {}",
                    self.ocr.selected + 1,
                    self.ocr.lines.len()
                ))
                .child(self.action("ocr-next", crate::tr("下一处"), c, |v, c| {
                    v.ocr_move(true, c)
                }))
                .child(ui_format!(
                    "识别文字 · 第 {page} 页 · {}",
                    "OCR · Page {page} · {}",
                    line.text.chars().take(96).collect::<String>()
                ));
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AtomicBool, Command, Duration, Line, Ordering, Recognition, io, recognize, run_worker,
    };
    #[test]
    fn cancellation_timeout_and_result_lifetime() {
        let cancel = AtomicBool::new(true);
        assert_eq!(
            recognize(&[], &cancel).err().unwrap().kind(),
            io::ErrorKind::Interrupted
        );
        let sleeper = || {
            let mut cmd = Command::new("/bin/sleep");
            cmd.arg("5");
            cmd
        };
        assert_eq!(
            run_worker(sleeper(), &[], &cancel, Duration::from_secs(1))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        cancel.store(false, Ordering::Relaxed);
        assert_eq!(
            run_worker(sleeper(), &[], &cancel, Duration::from_millis(15))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::TimedOut
        );
        let mut data = Recognition::default();
        data.lines.push((
            3,
            Line {
                text: "128000".into(),
                rect: [0.1, 0.2, 0.3, 0.4],
                confidence: 0.8,
            },
        ));
        let (_, token) = data.evidence(3).unwrap();
        assert_eq!(data.region(3), Some([0.1, 0.2, 0.3, 0.4]));
        assert!(data.evidence(2).is_none() && data.region(2).is_none());
        data.clear();
        assert_eq!(token.strong_count(), 0);
        assert!(data.region(3).is_none());
    }
    #[test]
    fn validates_ocr_worker_output() {
        let valid = br#"[{"text":"Sheet 07","confidence":0.8,"rect":[0.2,0.4,0.5,0.3]}]"#;
        assert_eq!(super::decode(valid).unwrap()[0].text.as_ref(), "Sheet 07");
        assert!(super::decode(br#"[{"text":"bad","confidence":2,"rect":[0,0,3,1]}]"#).is_err());
        assert!(super::decode(&vec![0; 2_100_000]).is_err());
    }
}

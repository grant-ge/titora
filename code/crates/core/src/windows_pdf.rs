//! Shared PDFium reader. Windows also uses a WinRT apartment for rasterization.
//! Linux renders the same snapshot with PDFium, including uncommitted page edits.
#[cfg(target_os = "linux")]
#[path = "pdf/form.rs"]
mod form;
use crate::pdfium_text::{
    TextDocument,
    annotations::MarkEdit,
    page_edits::{Edit, PageEdits},
};
#[cfg(target_os = "linux")]
pub use form::PdfField;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
#[cfg(windows)]
use std::{os::windows::ffi::OsStrExt, sync::mpsc, thread};
use tempfile::{NamedTempFile, TempPath};
#[cfg(windows)]
use windows::{
    Data::Pdf::{PdfDocument as NativePdf, PdfPageRenderOptions},
    Graphics::Imaging::{BitmapDecoder, BitmapEncoder, BitmapRotation},
    Storage::{
        FileAccessMode,
        Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream},
    },
    Win32::System::WinRT::{
        CreateRandomAccessStreamOnFile, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
    },
    core::PCWSTR,
};

pub struct PdfRaster {
    #[cfg(target_os = "linux")]
    pub has_text: bool,
    pub png: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

#[cfg(windows)]
struct PageRequest {
    cancel: Arc<AtomicBool>,
    index: u32,
    edge: u32,
    turns: u8,
    preview: Option<Arc<TempPath>>,
    reply: mpsc::Sender<io::Result<PdfRaster>>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PdfDraft {
    path: PathBuf,
    source_digest: [u8; 32],
    edits: Vec<Edit>,
}

#[derive(Clone)]
pub struct PdfDocument {
    pub(crate) path: PathBuf,
    pub(crate) source_digest: [u8; 32],
    snapshot: Arc<TempPath>,
    pages: usize,
    copyable: bool,
    assemblable: bool,
    annotatable: bool,
    edits: PageEdits,
    form_preview: Arc<Mutex<Option<Arc<TempPath>>>>,
    #[cfg(windows)]
    requests: mpsc::Sender<PageRequest>,
}

impl PdfDocument {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_checked(path, &|| Ok(()), None)
    }

    pub(crate) fn open_checked(
        path: &Path,
        check: &dyn Fn() -> io::Result<()>,
        snapshot_directory: Option<&Path>,
    ) -> io::Result<Self> {
        let path = path.canonicalize()?;
        let (snapshot, source_digest) = crate::file_snapshot::capture_with_check(
            crate::external::open_regular(&path)?,
            check,
            snapshot_directory,
        )?;
        let snapshot = Arc::new(snapshot.into_temp_path());
        #[cfg(target_os = "linux")]
        let (pages, copyable, assemblable, annotatable) = {
            let reader = TextDocument::open(&snapshot)?;
            if reader.count == 0 {
                return Err(io::Error::other(crate::i18n::tr("无效的页面尺寸")));
            }
            (
                reader.count,
                reader.copyable,
                reader.allows_page_edits(),
                reader.allows_marks(),
            )
        };
        #[cfg(windows)]
        let (pages, copyable, assemblable, annotatable, requests) = {
            let (copyable, assemblable, annotatable) = TextDocument::open(&snapshot)
                .map_or((false, false, false), |d| {
                    (d.copyable, d.allows_page_edits(), d.allows_marks())
                });
            let source = snapshot.clone();
            let (requests, next) = mpsc::channel::<PageRequest>();
            let (ready, result) = mpsc::channel();
            thread::Builder::new()
                .name("Titora PDF".into())
                .spawn(move || {
                    if let Err(err) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
                        let _ = ready.send(Err(io::Error::other(err)));
                        return;
                    }
                    let opened = open_snapshot(&source);
                    match opened {
                        Ok((native, count)) => {
                            if ready.send(Ok(count)).is_ok() {
                                for request in next {
                                    let page = if let Some(path) = &request.preview {
                                        open_snapshot(path).and_then(|(reviewed, _)| {
                                            rasterize(
                                                &reviewed,
                                                request.index,
                                                request.edge,
                                                0,
                                                &request.cancel,
                                            )
                                        })
                                    } else {
                                        rasterize(
                                            &native,
                                            request.index,
                                            request.edge,
                                            request.turns,
                                            &request.cancel,
                                        )
                                    };
                                    let _ = request.reply.send(page);
                                }
                            }
                        }
                        Err(err) => {
                            let _ = ready.send(Err(err));
                        }
                    }
                    unsafe { RoUninitialize() };
                })?;
            let pages = result.recv().map_err(io::Error::other)??;
            (pages, copyable, assemblable, annotatable, requests)
        };
        Ok(Self {
            path,
            source_digest,
            snapshot,
            pages,
            copyable,
            assemblable,
            annotatable,
            edits: PageEdits::default(),
            form_preview: Arc::default(),
            #[cfg(windows)]
            requests,
        })
    }

    pub fn allows_text_export(&self) -> bool {
        self.copyable
    }
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<crate::PdfMatches> {
        self.ordered_reader()?.search(query, limit, cancelled)
    }
    pub(crate) fn search_pages(
        &self,
        query: &str,
        limit: usize,
        first_per_page: bool,
        monitor: &dyn crate::folder_search::Monitor,
    ) -> io::Result<crate::PdfMatches> {
        self.ordered_reader()?
            .search_pages(query, limit, first_per_page, monitor)
    }
    pub fn export_text(
        &self,
        pages: std::ops::RangeInclusive<usize>,
        path: &Path,
    ) -> io::Result<usize> {
        self.prepare_text_export(pages, path, || false)?.publish()
    }
    pub fn prepare_text_export(
        &self,
        pages: std::ops::RangeInclusive<usize>,
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<crate::PreparedPdfText> {
        self.ordered_reader()?
            .prepare_export(pages, path, cancelled)
    }
    pub fn same_revision(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.snapshot, &other.snapshot)
            && Arc::ptr_eq(&self.edits.history, &other.edits.history)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn page_count(&self) -> usize {
        self.pages
    }

    pub fn render(&self, page: usize, long_edge: usize) -> io::Result<PdfRaster> {
        self.render_cancellable(page, long_edge, Arc::default())
    }
    pub fn render_cancellable(
        &self,
        page: usize,
        long_edge: usize,
        cancel: Arc<AtomicBool>,
    ) -> io::Result<PdfRaster> {
        crate::check_pdf_render(&cancel)?;
        if !(1..=self.pages).contains(&page) || !(1..=4096).contains(&long_edge) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                crate::i18n::tr("页码或渲染尺寸超出范围"),
            ));
        }
        #[cfg(target_os = "linux")]
        {
            let (reader, source) = self.display_reader(page)?;
            crate::check_pdf_render(&cancel)?;
            let has_text = reader.has_text(source).unwrap_or(false);
            if reader.review_objects(source)?.1 {
                drop(reader);
                return self.render_widgets(page, long_edge, has_text, &cancel);
            }
            let (png, width, height) = reader.preview(source, long_edge)?;
            crate::check_pdf_render(&cancel)?;
            Ok(PdfRaster {
                png,
                width,
                height,
                has_text,
            })
        }
        #[cfg(windows)]
        {
            let (source, turns) = self.edits.source(page, self.pages)?;
            let changed = self.edits.touched_marks(source);
            let mut preview = None;
            // WinRT also paints interactive form controls. Keep their field tree and
            // current values by opening a full revision when a form page has pending marks.
            match TextDocument::open(&self.snapshot) {
                Ok(mut reader) => {
                    let (marks, widgets) = match reader.review_objects(source) {
                        Ok(types) => types,
                        Err(e) if changed => return Err(e),
                        Err(_) => (false, false),
                    };
                    if changed && widgets {
                        preview = Some(self.form_preview()?);
                    } else if (changed || marks) && !widgets {
                        reader.apply_display_page(source, turns, &self.edits)?;
                        crate::check_pdf_render(&cancel)?;
                        let (png, width, height) = reader.preview(source, long_edge)?;
                        return Ok(PdfRaster { png, width, height });
                    }
                }
                Err(e) if changed => return Err(e),
                Err(_) => {}
            }
            let raster_page = if preview.is_some() { page } else { source };
            let (reply, response) = mpsc::channel();
            self.requests
                .send(PageRequest {
                    cancel,
                    index: (raster_page - 1) as u32,
                    preview,
                    turns,
                    edge: long_edge as u32,
                    reply,
                })
                .map_err(|_| io::Error::other(crate::i18n::tr("PDF 阅读线程已退出")))?;
            response.recv().map_err(io::Error::other)?
        }
    }

    fn form_preview(&self) -> io::Result<Arc<TempPath>> {
        let mut cached = self
            .form_preview
            .lock()
            .map_err(|_| io::Error::other(crate::i18n::tr("无法读取表单预览")))?;
        if let Some(path) = cached.as_ref() {
            return Ok(path.clone());
        }
        let mut file = NamedTempFile::new()?;
        self.ordered_reader()?.write_copy(file.as_file_mut())?;
        let path = Arc::new(file.into_temp_path());
        *cached = Some(path.clone());
        Ok(path)
    }
    pub fn allows_annotations(&self) -> bool {
        self.annotatable
    }
    fn display_reader(&self, page: usize) -> io::Result<(TextDocument, usize)> {
        let (source, turns) = self.edits.source(page, self.pages)?;
        let mut reader = TextDocument::open(&self.snapshot)?;
        reader.apply_display_page(source, turns, &self.edits)?;
        Ok((reader, source))
    }
    pub fn annotations(&self, page: usize) -> io::Result<Vec<crate::PdfAnnotation>> {
        let (reader, source) = self.display_reader(page)?;
        reader.marks(source)
    }
    pub fn select_text(
        &self,
        page: usize,
        from: crate::PagePoint,
        to: crate::PagePoint,
    ) -> io::Result<crate::PdfHit> {
        let (reader, source) = self.display_reader(page)?;
        let mut hit = reader.select_text(source, from, to)?;
        hit.page = page;
        Ok(hit)
    }
    fn edit_mark(
        &mut self,
        page: usize,
        create: impl FnOnce(&TextDocument, usize) -> io::Result<MarkEdit>,
    ) -> io::Result<()> {
        let (mut reader, source) = self.display_reader(page)?;
        let edit = create(&reader, source)?;
        reader.apply_mark(source, &edit)?;
        self.edits.mark(source, self.pages, edit)?;
        self.form_preview = Arc::default();
        Ok(())
    }
    pub fn add_highlight(&mut self, hit: crate::PdfHit, text: &str) -> io::Result<()> {
        self.edit_mark(hit.page, |_, _| Ok(MarkEdit::highlight(hit, text)))
    }
    pub fn add_note(&mut self, page: usize, point: crate::PagePoint, text: &str) -> io::Result<()> {
        self.edit_mark(page, |reader, source| reader.note(source, point, text))
    }
    pub fn set_annotation_text(&mut self, page: usize, index: usize, text: &str) -> io::Result<()> {
        self.edit_mark(page, |_, _| {
            Ok(MarkEdit::Update {
                index,
                text: text.into(),
            })
        })
    }
    pub fn remove_annotation(&mut self, page: usize, index: usize) -> io::Result<()> {
        self.edit_mark(page, |_, _| Ok(MarkEdit::Remove { index }))
    }
    pub fn export_pages(
        &self,
        range: std::ops::RangeInclusive<usize>,
        attachments: &[PathBuf],
        path: &Path,
    ) -> io::Result<usize> {
        self.export_pages_cancellable(range, attachments, path, || false)
    }
    pub fn export_pages_cancellable(
        &self,
        range: std::ops::RangeInclusive<usize>,
        attachments: &[PathBuf],
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        self.export_ranges_cancellable(&[range], attachments, path, cancelled)
    }
    pub fn export_ranges_cancellable(
        &self,
        ranges: &[std::ops::RangeInclusive<usize>],
        attachments: &[PathBuf],
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                crate::i18n::tr("PDF 导出已取消"),
            ));
        }
        self.ordered_reader()?
            .export_ranges(ranges, attachments, path, cancelled)
    }
    pub fn source_page(&self, displayed: usize) -> io::Result<usize> {
        self.edits
            .source(displayed, self.pages)
            .map(|(page, _)| page)
    }
    pub fn display_page(&self, source: usize) -> Option<usize> {
        self.edits.display_page(source, self.pages)
    }
    pub fn allows_page_management(&self) -> bool {
        self.assemblable
    }
    pub fn has_changes(&self) -> bool {
        !self.edits.history.is_empty()
    }
    fn check_editable(&self) -> io::Result<()> {
        if !self.assemblable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::i18n::tr("此 PDF 的保护、签名或表单限制页面整理"),
            ));
        }
        Ok(())
    }
    pub fn move_page(&mut self, page: usize, to: usize) -> io::Result<()> {
        self.check_editable()?;
        self.edits.move_page(page, to, self.pages)?;
        self.form_preview = Arc::default();
        Ok(())
    }
    pub fn rotate_page(&mut self, page: usize, clockwise: bool) -> io::Result<()> {
        self.check_editable()?;
        self.edits.rotate(page, self.pages, clockwise)?;
        self.form_preview = Arc::default();
        Ok(())
    }
    pub fn undo_edit(&mut self) -> Option<usize> {
        let restored = self.edits.undo(self.pages);
        self.form_preview = Arc::default();
        restored
    }
    pub(crate) fn checkpoint(&self) -> PdfDraft {
        PdfDraft {
            path: self.path.clone(),
            source_digest: self.source_digest,
            edits: self.edits.history.as_ref().clone(),
        }
    }
    pub(crate) fn copy_snapshot(&self, out: &mut File) -> io::Result<()> {
        io::copy(&mut File::open(&*self.snapshot)?, out)?;
        Ok(())
    }
    pub(crate) fn from_checkpoint(base: &Path, draft: PdfDraft) -> io::Result<Self> {
        let mut doc = Self::open(base)?;
        if doc.source_digest != draft.source_digest {
            return Err(io::Error::other(crate::i18n::tr(
                "PDF 草稿与原始快照不一致",
            )));
        }
        doc.edits = PageEdits::restore(draft.edits, doc.pages)?;
        if doc.has_changes() {
            doc.ordered_reader()?;
        }
        doc.path = draft.path;
        Ok(doc)
    }
    pub fn outline(&self) -> io::Result<Vec<crate::PdfBookmark>> {
        let mut entries = TextDocument::open(&self.snapshot)?.outline()?;
        self.edits.remap_outline(&mut entries);
        Ok(entries)
    }
    fn ordered_reader(&self) -> io::Result<TextDocument> {
        let mut reader = TextDocument::open(&self.snapshot)?;
        reader.apply_pages(&self.edits)?;
        Ok(reader)
    }
    pub(crate) fn stage_pdf_edits(&self, mut out: NamedTempFile) -> io::Result<(TempPath, Self)> {
        let reader = self.ordered_reader()?;
        reader.write_copy(out.as_file_mut())?;
        out.as_file().sync_all()?;
        let saved = TextDocument::open(out.path())?;
        reader.verify_saved(&saved)?;
        for index in 1..=self.pages {
            let (source, _) = self.edits.source(index, self.pages)?;
            if self.edits.touched_marks(source) && saved.marks(index)? != reader.marks(index)? {
                return Err(io::Error::other(crate::i18n::tr(
                    "重新打开后批注内容发生变化",
                )));
            }
        }
        if saved.outline()? != self.outline()? {
            return Err(io::Error::other(crate::i18n::tr("重排后目录目标发生变化")));
        }
        drop(saved);
        let next = Self::open(out.path())?;
        if next.pages != self.pages {
            return Err(io::Error::other(crate::i18n::tr(
                "系统阅读器重新打开后的页数发生变化",
            )));
        }
        Ok((out.into_temp_path(), next))
    }
}

#[cfg(windows)]
fn open_snapshot(path: &Path) -> io::Result<(NativePdf, usize)> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let stream: IRandomAccessStream = unsafe {
        CreateRandomAccessStreamOnFile(PCWSTR(name.as_ptr()), FileAccessMode::Read.0 as u32)
    }
    .map_err(io::Error::other)?;
    let pdf = NativePdf::LoadFromStreamAsync(&stream)
        .and_then(|task| task.get())
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                crate::ui_format!("无法读取 PDF：{error}", "Could not read PDF: {error}"),
            )
        })?;
    let count = pdf.PageCount().map_err(io::Error::other)?;
    if count == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            crate::i18n::tr("PDF 没有页面"),
        ));
    }
    Ok((pdf, count as usize))
}

#[cfg(windows)]
fn rasterize(
    pdf: &NativePdf,
    index: u32,
    edge: u32,
    turns: u8,
    cancel: &AtomicBool,
) -> io::Result<PdfRaster> {
    crate::check_pdf_render(cancel)?;
    let page = pdf.GetPage(index).map_err(io::Error::other)?;
    let result = (|| -> io::Result<PdfRaster> {
        let size = page.Size()?;
        if !size.Width.is_finite()
            || !size.Height.is_finite()
            || size.Width <= 0.
            || size.Height <= 0.
        {
            return Err(io::Error::other(crate::i18n::tr("PDF 页面尺寸无效")));
        }
        let longest = size.Width.max(size.Height);
        let pixels = |n: f32| (n / longest * edge as f32).round().max(1.) as u32;
        let (width, height) = (pixels(size.Width), pixels(size.Height));
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width)?;
        options.SetDestinationHeight(height)?;
        options.SetBitmapEncoderId(BitmapEncoder::PngEncoderId()?)?;
        let output = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&output, &options)?
            .get()?;
        crate::check_pdf_render(cancel)?;
        let (output, width, height) = if turns != 0 {
            output.Seek(0)?;
            let decoder = BitmapDecoder::CreateAsync(&output)?.get()?;
            let rotated = InMemoryRandomAccessStream::new()?;
            let encoder = BitmapEncoder::CreateForTranscodingAsync(&rotated, &decoder)?.get()?;
            encoder
                .BitmapTransform()?
                .SetRotation(BitmapRotation(i32::from(turns)))?;
            encoder.FlushAsync()?.get()?;
            if turns % 2 == 1 {
                (rotated, height, width)
            } else {
                (rotated, width, height)
            }
        } else {
            (output, width, height)
        };
        let length = u32::try_from(output.Size()?).map_err(io::Error::other)?;
        if length == 0 || u64::from(length) > u64::from(width) * u64::from(height) * 5 + 65536 {
            return Err(io::Error::other(crate::i18n::tr("页面图像长度异常")));
        }
        let reader = DataReader::CreateDataReader(&output.GetInputStreamAt(0)?)?;
        if reader.LoadAsync(length)?.get()? != length {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                crate::i18n::tr("页面图像不完整"),
            ));
        }
        let mut png = vec![0; length as usize];
        reader.ReadBytes(&mut png)?;
        Ok(PdfRaster {
            png,
            width: width as usize,
            height: height as usize,
        })
    })();
    let closed = page.Close();
    let raster = result?;
    closed.map_err(io::Error::other)?;
    Ok(raster)
}

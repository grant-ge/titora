//! Snapshot-backed PDF reading. Page numbers in the public API start at one.
mod annotations;
mod form;
mod ocr;
use crate::PdfBookmark;
pub use form::PdfField;
pub use ocr::ocr_worker_main;
mod assembly;
use std::{
    ffi::{CString, c_char, c_void},
    fs, io,
    ops::RangeInclusive,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tempfile::NamedTempFile;

unsafe extern "C" {
    fn titora_reader_open(
        path: *const c_char,
        count: *mut usize,
        locked: *mut bool,
        copyable: *mut bool,
    ) -> *mut c_void;
    fn titora_reader_text(reader: *mut c_void, index: usize) -> *const c_void;
    fn titora_reader_png(
        reader: *mut c_void,
        index: usize,
        edge: usize,
        start: usize,
        len: usize,
        width: *mut usize,
        height: *mut usize,
        has_text: *mut bool,
        cancel: *const AtomicBool,
        cancelled: extern "C" fn(*const AtomicBool) -> bool,
    ) -> *const c_void;
    fn titora_reader_find(
        reader: *mut c_void,
        index: usize,
        query: *const u8,
        length: usize,
        has_text: *mut bool,
        context: *mut c_void,
        hit: extern "C" fn(*mut c_void, usize, usize) -> bool,
    ) -> bool;
    fn titora_reader_outline(
        reader: *mut c_void,
        ctx: *mut c_void,
        emit: extern "C" fn(*mut c_void, usize, usize, *const u8, usize),
    ) -> bool;
    fn CFRelease(obj: *const c_void);
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
}
struct Reader(NonNull<c_void>);
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0.as_ptr()) }
    }
}
impl Reader {
    fn open(path: &Path) -> io::Result<(Self, usize, bool)> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let (mut pages, mut locked, mut copy) = (0, false, false);
        let handle =
            unsafe { titora_reader_open(path.as_ptr(), &mut pages, &mut locked, &mut copy) };
        let handle = NonNull::new(handle).ok_or_else(|| {
            if locked {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    crate::i18n::tr("PDF 需要密码"),
                )
            } else {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    crate::i18n::tr("无法读取 PDF 页面"),
                )
            }
        })?;
        Ok((Self(handle), pages, copy))
    }
}
// Each native call returns an independently retained CFData object.
fn take_bytes(data: *const c_void) -> io::Result<Vec<u8>> {
    if data.is_null() {
        return Err(io::Error::other(crate::i18n::tr("PDF 页面处理失败")));
    }
    unsafe {
        let len = CFDataGetLength(data) as usize;
        let bytes = if len == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(CFDataGetBytePtr(data), len).to_vec()
        };
        CFRelease(data);
        Ok(bytes)
    }
}
#[derive(Clone)]
pub struct PdfDocument {
    pub(crate) path: PathBuf,
    source: Arc<NamedTempFile>,
    write_source: Arc<std::sync::OnceLock<Option<NamedTempFile>>>,
    pages: usize,
    copyable: bool,
    annotatable: bool,
    assemblable: bool,
    // One-based snapshot page identities in displayed order. Empty means identity order.
    order: Arc<Vec<usize>>,
    pub(crate) source_digest: [u8; 32],
    edits: Arc<Vec<annotations::Edit>>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PdfHit {
    pub page: usize,
    start: usize,
    length: usize,
}
pub struct PdfMatches {
    pub hits: Vec<PdfHit>,
    pub truncated: bool,
    pub pages_without_text: usize,
}
pub struct PdfRaster {
    pub png: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub has_text: bool,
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
        if !fs::metadata(&path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                crate::i18n::tr("请选择 PDF 文件"),
            ));
        }
        let (source, source_digest) = crate::file_snapshot::capture_with_check(
            fs::File::open(&path)?,
            check,
            snapshot_directory,
        )?;
        let (reader, pages, copyable) = Reader::open(source.path())?;
        let annotatable = unsafe { annotations::titora_annotations_allowed(reader.0.as_ptr()) };
        Ok(Self {
            path,
            source: source.into(),
            write_source: Arc::default(),
            pages,
            copyable,
            annotatable,
            assemblable: annotatable
                && unsafe { annotations::titora_assembly_allowed(reader.0.as_ptr()) },
            order: Arc::default(),
            source_digest,
            edits: Arc::default(),
        })
    }
    pub fn same_revision(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source)
            && Arc::ptr_eq(&self.edits, &other.edits)
            && Arc::ptr_eq(&self.order, &other.order)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn page_count(&self) -> usize {
        self.pages
    }
    pub fn allows_text_export(&self) -> bool {
        self.copyable
    }
    fn index(&self, page: usize) -> io::Result<usize> {
        if !(1..=self.pages).contains(&page) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                crate::i18n::tr("页码超出范围"),
            ));
        }
        Ok(page - 1)
    }
    pub fn render(
        &self,
        page: usize,
        long_edge: usize,
        highlight: Option<PdfHit>,
    ) -> io::Result<PdfRaster> {
        self.render_cancellable(page, long_edge, highlight, &AtomicBool::new(false))
    }
    pub fn render_cancellable(
        &self,
        page: usize,
        long_edge: usize,
        highlight: Option<PdfHit>,
        cancel: &AtomicBool,
    ) -> io::Result<PdfRaster> {
        extern "C" fn cancelled(flag: *const AtomicBool) -> bool {
            // The native call is synchronous and borrows the Rust flag until it returns.
            unsafe { (*flag).load(Ordering::Relaxed) }
        }
        crate::check_pdf_render(cancel)?;
        let source = self.source_page(page)?;
        let index = source - 1;
        if !(1..=4096).contains(&long_edge) {
            return Err(io::Error::other(crate::i18n::tr("页面渲染尺寸超出范围")));
        }
        let (start, length) = highlight
            .filter(|h| h.page == page)
            .map_or((0, 0), |h| (h.start, h.length));
        let r = self.annotated_reader(Some(source))?;
        let (mut width, mut height, mut has_text) = (0, 0, false);
        let data = unsafe {
            titora_reader_png(
                r.0.as_ptr(),
                index,
                long_edge,
                start,
                length,
                &mut width,
                &mut height,
                &mut has_text,
                cancel,
                cancelled,
            )
        };
        if data.is_null() {
            crate::check_pdf_render(cancel)?;
        }
        let png = take_bytes(data)?;
        Ok(PdfRaster {
            png,
            width,
            height,
            has_text,
        })
    }
    pub fn outline(&self) -> io::Result<Vec<PdfBookmark>> {
        let (reader, _, _) = Reader::open(self.source.path())?;
        let mut entries = reader.outline()?;
        if !self.order.is_empty() {
            let mut displayed = vec![0; self.pages];
            for (index, source) in self.order.iter().enumerate() {
                displayed[source - 1] = index + 1;
            }
            for entry in &mut entries {
                entry.page = entry
                    .page
                    .and_then(|source| displayed.get(source - 1).copied());
            }
        }
        Ok(entries)
    }
}
impl Reader {
    fn outline(&self) -> io::Result<Vec<PdfBookmark>> {
        extern "C" fn bookmark(
            ctx: *mut c_void,
            depth: usize,
            page: usize,
            bytes: *const u8,
            len: usize,
        ) {
            let entries = unsafe { &mut *ctx.cast::<Vec<PdfBookmark>>() };
            let title = if len == 0 {
                crate::i18n::tr("未命名书签").to_owned()
            } else {
                String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(bytes, len) })
                    .into_owned()
            };
            entries.push(PdfBookmark {
                title,
                depth,
                page: (page != 0).then_some(page),
            });
        }
        let mut entries = Vec::new();
        let ok =
            unsafe { titora_reader_outline(self.0.as_ptr(), (&raw mut entries).cast(), bookmark) };
        if !ok {
            return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 目录")));
        }
        Ok(entries)
    }
}
impl PdfDocument {
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<PdfMatches> {
        self.search_pages(query, limit, false, &cancelled)
    }
    pub(crate) fn search_pages(
        &self,
        query: &str,
        limit: usize,
        first_per_page: bool,
        monitor: &dyn crate::folder_search::Monitor,
    ) -> io::Result<PdfMatches> {
        struct PageHits<'a> {
            first_per_page: bool,
            page: usize,
            limit: usize,
            found: &'a mut PdfMatches,
        }
        extern "C" fn hit(ctx: *mut c_void, start: usize, length: usize) -> bool {
            let ctx = unsafe { &mut *ctx.cast::<PageHits>() };
            if ctx.found.hits.len() == ctx.limit {
                ctx.found.truncated = true;
                return false;
            }
            ctx.found.hits.push(PdfHit {
                page: ctx.page,
                start,
                length,
            });
            !ctx.first_per_page
        }
        let query = query.trim();
        if query.is_empty() || limit == 0 {
            return Err(io::Error::other(crate::i18n::tr(
                "请输入搜索文字并指定结果数",
            )));
        }
        let mut found = PdfMatches {
            hits: vec![],
            truncated: false,
            pages_without_text: 0,
        };
        let (r, _, _) = Reader::open(self.source.path())?;
        for page in 1..=self.pages {
            if monitor.checkpoint() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("PDF 搜索已取消"),
                ));
            }
            let mut has_text = false;
            let mut ctx = PageHits {
                first_per_page,
                page,
                limit,
                found: &mut found,
            };
            let ok = unsafe {
                titora_reader_find(
                    r.0.as_ptr(),
                    self.source_page(page)? - 1,
                    query.as_ptr(),
                    query.len(),
                    &mut has_text,
                    (&raw mut ctx).cast(),
                    hit,
                )
            };
            if !ok {
                return Err(io::Error::other(crate::ui_format!(
                    "无法搜索第 {page} 页",
                    "Could not search page {page}"
                )));
            }
            found.pages_without_text += usize::from(!has_text);
            if found.truncated {
                break;
            }
        }
        Ok(found)
    }
    /// Write one UTF-8 text file with form feeds between source pages. Returns
    /// the number of pages with no extractable text, preserving those positions.
    pub fn export_text(&self, pages: RangeInclusive<usize>, path: &Path) -> io::Result<usize> {
        self.prepare_text_export(pages, path, || false)?.publish()
    }
    pub fn prepare_text_export(
        &self,
        pages: RangeInclusive<usize>,
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<crate::PreparedPdfText> {
        let mut reader = None;
        crate::pdf_text_export::prepare(self.pages, self.copyable, pages, path, cancelled, |page| {
            if reader.is_none() {
                reader = Some(Reader::open(self.source.path())?.0);
            }
            let bytes = take_bytes(unsafe {
                titora_reader_text(
                    reader.as_ref().unwrap().0.as_ptr(),
                    self.source_page(page)? - 1,
                )
            })?;
            String::from_utf8(bytes).map_err(io::Error::other)
        })
    }
}

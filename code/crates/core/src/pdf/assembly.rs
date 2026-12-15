use super::{PdfDocument, Reader};
use crate::pdf_plan::{PagePlan, Span};
use std::{
    ffi::c_void,
    fs, io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    ptr::NonNull,
};
use tempfile::NamedTempFile;

unsafe extern "C" {
    fn titora_has_mapping_fonts(
        reader: *mut c_void,
        context: *const c_void,
        cancelled: extern "C" fn(*const c_void) -> bool,
    ) -> bool;
    fn titora_source_type1_fonts(
        reader: *mut c_void,
        context: *const c_void,
        cancelled: extern "C" fn(*const c_void) -> bool,
    ) -> *const c_void;
    fn titora_empty_pdf() -> *mut c_void;
    fn titora_append_pages(
        out: *mut c_void,
        source: *mut c_void,
        spans: *const Span,
        length: usize,
        ctx: *const c_void,
        cancelled: extern "C" fn(*const c_void) -> bool,
    ) -> i32;
}

extern "C" fn is_cancelled<F: Fn() -> bool>(context: *const c_void) -> bool {
    unsafe { (&*context.cast::<F>())() }
}

impl PdfDocument {
    // Never change the source snapshot used for conflict detection and recovery.
    pub(super) fn reader_for_writing<F: Fn() -> bool>(&self, cancelled: &F) -> io::Result<Reader> {
        let original = || Reader::open(self.source.path()).map(|v| v.0);
        if let Some(cached) = self.write_source.get() {
            return match cached {
                Some(file) => Reader::open(file.path()).map(|v| v.0),
                None => original(),
            };
        }
        let reader = original()?;
        let has_fonts = reader.has_mapping_fonts(cancelled);
        if cancelled() {
            return Err(cancel_error());
        }
        let prepared = if has_fonts {
            crate::quartz_subset::prepare_source(self.source.as_ref(), cancelled)?
        } else {
            None
        };
        // Other writers may have prepared the identical immutable snapshot concurrently.
        match self.write_source.get_or_init(|| prepared) {
            Some(file) => Reader::open(file.path()).map(|v| v.0),
            None => Ok(reader),
        }
    }

    /// Export the specified displayed pages followed by the complete attachments in list order.
    pub fn export_pages(
        &self,
        pages: RangeInclusive<usize>,
        attachments: &[PathBuf],
        path: &Path,
    ) -> io::Result<usize> {
        self.export_pages_cancellable(pages, attachments, path, || false)
    }
    pub fn export_pages_cancellable(
        &self,
        pages: RangeInclusive<usize>,
        attachments: &[PathBuf],
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        self.export_ranges_cancellable(&[pages], attachments, path, cancelled)
    }
    pub fn export_ranges_cancellable(
        &self,
        ranges: &[RangeInclusive<usize>],
        attachments: &[PathBuf],
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        let check = || {
            if cancelled() {
                Err(cancel_error())
            } else {
                Ok(())
            }
        };
        check()?;
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            return Err(io::Error::other(crate::i18n::tr("请使用 .pdf 扩展名")));
        }
        let plan = PagePlan::new(ranges, self.pages)?;
        let output = Reader(
            NonNull::new(unsafe { titora_empty_pdf() })
                .ok_or_else(|| io::Error::other(crate::i18n::tr("无法创建 PDF")))?,
        );
        let mut expected = plan.count;
        self.append_to(&output, &plan, &cancelled)?;
        for file in attachments {
            check()?;
            let attachment = Self::open(file)?;
            expected = expected
                .checked_add(attachment.pages)
                .ok_or_else(|| io::Error::other(crate::i18n::tr("总页数过大")))?;
            attachment.append_to(
                &output,
                &PagePlan::new(&[1..=attachment.pages], attachment.pages)?,
                &cancelled,
            )?;
        }
        let target = std::path::absolute(path)?;
        let parent = target
            .parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?;
        let staged = NamedTempFile::new_in(parent)?.into_temp_path();
        check()?;
        output.write_for_delivery(&staged, &cancelled)?;
        check()?;
        let (saved, count, _) = Reader::open(&staged)?;
        if count != expected || saved.outline()? != output.outline()? {
            return Err(io::Error::other(crate::i18n::tr(
                "输出 PDF 的页数或目录目标发生变化",
            )));
        }
        for index in 0..count {
            check()?;
            output.verify_page(&saved, index)?;
        }
        fs::File::open(&staged)?.sync_all()?;
        check()?;
        staged.persist_noclobber(target)?;
        Ok(count)
    }
    fn append_to<F: Fn() -> bool>(
        &self,
        output: &Reader,
        plan: &PagePlan,
        cancelled: &F,
    ) -> io::Result<()> {
        if !self.allows_page_management() || !self.allows_text_export() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::ui_format!(
                    "此文件限制页面提取：{}",
                    "Page extraction restricted: {}",
                    self.path.display()
                ),
            ));
        }
        let source = self.ordered_reader(cancelled)?;
        match unsafe {
            titora_append_pages(
                output.0.as_ptr(),
                source.0.as_ptr(),
                plan.spans.as_ptr(),
                plan.spans.len(),
                (cancelled as *const F).cast(),
                is_cancelled::<F>,
            )
        } {
            1 => Ok(()),
            -2 => Err(cancel_error()),
            -1 => Err(io::Error::other(crate::i18n::tr(
                "所选页面含交互表单，暂时无法保留字段关系",
            ))),
            _ => Err(io::Error::other(crate::i18n::tr("复制页面或批注失败"))),
        }
    }
}

fn cancel_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        crate::i18n::tr("PDF 导出已取消"),
    )
}

impl Reader {
    fn has_mapping_fonts<F: Fn() -> bool>(&self, cancelled: &F) -> bool {
        unsafe {
            titora_has_mapping_fonts(
                self.0.as_ptr(),
                (cancelled as *const F).cast(),
                is_cancelled::<F>,
            )
        }
    }
    pub(super) fn write_for_delivery<F: Fn() -> bool>(
        &self,
        path: &Path,
        cancelled: &F,
    ) -> io::Result<()> {
        let bytes = unsafe {
            titora_source_type1_fonts(
                self.0.as_ptr(),
                (cancelled as *const F).cast(),
                is_cancelled::<F>,
            )
        };
        let source = super::take_bytes(bytes);
        if cancelled() {
            return Err(cancel_error());
        }
        let type1 = crate::quartz_type1::Sources::from_json(&source?)?;
        self.write_to(path)?;
        let (reader, _, _) = Reader::open(path)?;
        let fonts = reader.has_mapping_fonts(cancelled);
        drop(reader);
        if cancelled() {
            return Err(cancel_error());
        }
        if fonts || !type1.is_empty() {
            let mut file = fs::OpenOptions::new().read(true).write(true).open(path)?;
            crate::quartz_subset::finish_copy(&mut file, fonts, &type1, cancelled)?;
        }
        Ok(())
    }
}

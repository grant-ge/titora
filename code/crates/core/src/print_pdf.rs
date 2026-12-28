use crate::{
    WordDocument,
    office::invalid,
    pagination::{FONT, Justification, Mark, Page, Shaped, Span},
};
use std::{collections::BTreeMap, ffi::c_void, io, ops::RangeInclusive, path::Path, rc::Rc};
use tempfile::NamedTempFile;

#[repr(C)]
struct NativeSpan {
    bytes: *const u8,
    len: usize,
    size: f64,
    rgb: u32,
    bold: bool,
    mono: bool,
    strike: bool,
    italic: bool,
    link: *const u8,
    link_length: usize,
    image: *mut c_void,
    width: f64,
    height: f64,
}
struct NativeLine(*mut c_void);
impl Drop for NativeLine {
    fn drop(&mut self) {
        unsafe {
            titora_line_release(self.0);
        }
    }
}
struct NativeImage(*mut c_void);
impl NativeImage {
    fn decode(bytes: &[u8]) -> io::Result<Self> {
        // Ubuntu 24.04 ships TurboJPEG 2. Use our existing Rust decoder for
        // JPEG input and pass lossless PNG data to Cairo on Linux.
        #[cfg(target_os = "linux")]
        let mut converted = io::Cursor::new(Vec::new());
        #[cfg(target_os = "linux")]
        let bytes = if bytes.starts_with(&[0xff, 0xd8]) {
            let jpg = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
                .map_err(invalid)?;
            jpg.write_to(&mut converted, image::ImageFormat::Png)
                .map_err(invalid)?;
            converted.get_ref().as_slice()
        } else {
            bytes
        };
        let image = unsafe { titora_image(bytes.as_ptr(), bytes.len()) };
        if image.is_null() {
            return Err(invalid(crate::i18n::tr("需要可读取的 PNG 或 JPEG 图片")));
        }
        Ok(Self(image))
    }
}
impl Drop for NativeImage {
    fn drop(&mut self) {
        unsafe { titora_image_release(self.0) }
    }
}
unsafe extern "C" {
    fn titora_image(bytes: *const u8, len: usize) -> *mut c_void;
    fn titora_image_release(image: *mut c_void);
    fn titora_image_width(image: *mut c_void) -> usize;
    fn titora_image_height(image: *mut c_void) -> usize;
    fn titora_shape(
        spans: *const NativeSpan,
        count: usize,
        width: f64,
        worksheet: bool,
        justify: Justification,
        output: *mut c_void,
        emit: extern "C" fn(*mut c_void, *mut c_void, f64, f64, f64, usize),
    ) -> i32;
    fn titora_line_release(line: *mut c_void);
    fn titora_pdf_create(
        output: *mut c_void,
        write: extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    ) -> *mut c_void;
    fn titora_pdf_page(pdf: *mut c_void, width: f64, height: f64, scale: f64);
    fn titora_pdf_fill(pdf: *mut c_void, x: f64, y: f64, w: f64, h: f64, rgb: u32);
    fn titora_pdf_cell(pdf: *mut c_void, x: f64, y: f64, w: f64, h: f64);
    fn titora_pdf_destination(pdf: *mut c_void, name: *const u8, length: usize, x: f64, y: f64);
    fn titora_pdf_text(
        pdf: *mut c_void,
        line: *mut c_void,
        x: f64,
        baseline: f64,
        clip_x: f64,
        clip_y: f64,
        clip_width: f64,
        clip_height: f64,
    );
    #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
    fn titora_pdf_cluster_labels(
        pdf: *mut c_void,
        context: *mut c_void,
        label: extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn titora_pdf_end_page(pdf: *mut c_void);
    #[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
    fn titora_pdf_has_tags(pdf: *mut c_void) -> bool;
    #[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
    fn titora_pdf_has_mapping_fonts(pdf: *mut c_void) -> bool;
    fn titora_pdf_close(pdf: *mut c_void) -> bool;
}

fn shape(
    spans: &[Span],
    width: f64,
    images: Option<&BTreeMap<String, Rc<NativeImage>>>,
    worksheet: bool,
    justify: Justification,
) -> io::Result<Vec<Shaped<Rc<NativeLine>>>> {
    extern "C" fn emit(
        out: *mut c_void,
        line: *mut c_void,
        width: f64,
        height: f64,
        ascent: f64,
        source_bytes: usize,
    ) {
        // Both backends transfer ownership of each shaped line to the page model.
        unsafe {
            let lines = &mut *out.cast::<Vec<Shaped<Rc<NativeLine>>>>();
            lines.push(Shaped {
                paint: Rc::new(NativeLine(line)),
                source_bytes,
                width,
                height,
                ascent,
            });
        }
    }
    let runs: Vec<_> = spans
        .iter()
        .map(|s| NativeSpan {
            image: s
                .image
                .zip(images)
                .map_or(std::ptr::null_mut(), |(i, loaded)| loaded[&i.id].0),
            width: s.image.map_or(0., |i| i.width),
            height: s.image.map_or(0., |i| i.height),
            bytes: s.text.as_ptr(),
            len: s.text.len(),
            size: s.font.size.unwrap_or(FONT),
            rgb: s.font.color.unwrap_or_default(),
            bold: s.font.bold.unwrap_or_default(),
            italic: s.font.italic.unwrap_or_default(),
            mono: s.font.mono,
            strike: s.font.strike.unwrap_or_default(),
            link: s.link.unwrap_or("").as_ptr(),
            link_length: s.link.unwrap_or("").len(),
        })
        .collect();
    let mut lines = Vec::new();
    let ok = unsafe {
        titora_shape(
            runs.as_ptr(),
            runs.len(),
            width,
            worksheet,
            justify,
            (&raw mut lines).cast(),
            emit,
        )
    };
    if ok == -1 {
        return Err(invalid(crate::i18n::tr(
            "系统字体缺少部分文字，请安装相应语言字体后重新导出",
        )));
    }
    if ok != 1 || lines.is_empty() {
        return Err(invalid(crate::i18n::tr("当前行宽无法排下文字或行内图片")));
    }
    Ok(lines)
}

/// Writes all pages or a one-based inclusive range from an immutable editor revision.
pub type PrintJob<T = usize> = std::sync::Arc<
    dyn Fn(&Path, Option<RangeInclusive<usize>>, &dyn Fn() -> bool) -> io::Result<T> + Send + Sync,
>;

/// Frozen document body and package used by both preview and batch conversion.
pub struct WordPrintRevision {
    package: crate::office::Package,
    xml: std::sync::Arc<str>,
    changes: crate::word::TextChanges,
    has_comments: bool,
}

impl WordPrintRevision {
    pub fn revision_notice(&self) -> Option<String> {
        let crate::word::TextChanges {
            insertions,
            deletions,
        } = self.changes;
        (insertions + deletions > 0).then(|| crate::ui_format!("正文有 {insertions} 处插入、{deletions} 处删除。最终正文显示新增内容，省略已删除内容。原合同保留修订记录。", "The body contains {insertions} insertions and {deletions} deletions. Final text shows insertions and omits deletions. The original retains its revision history."
        ))
    }

    pub fn has_comments(&self) -> bool {
        self.has_comments
    }

    pub fn job(self: &std::sync::Arc<Self>, final_text: bool) -> PrintJob {
        self.job_with_comments(final_text, false)
    }

    pub fn job_with_comments(
        self: &std::sync::Arc<Self>,
        final_text: bool,
        include_comments: bool,
    ) -> PrintJob {
        let revision = self.clone();
        std::sync::Arc::new(move |path, range, cancelled| {
            check_print(cancelled)?;
            let (xml, appendix) = if include_comments && revision.has_comments {
                crate::word::comments::with_appendix(&revision.package, &revision.xml, &|| {
                    check_print(cancelled)
                })?
            } else {
                (revision.xml.clone(), None)
            };
            let doc = WordDocument::parse_revision(
                revision.package.clone(),
                xml,
                final_text,
                true,
                &|| check_print(cancelled),
            )?;
            doc.export_body_pages(path, range, cancelled, appendix.as_ref())
        })
    }
}

impl WordDocument {
    /// Capture the revision before sending layout and PDF writing to a worker.
    pub fn body_pdf_export(
        &self,
    ) -> io::Result<impl FnOnce(&Path) -> io::Result<usize> + Send + 'static> {
        let job = self.body_pdf_range_export()?;
        Ok(move |path: &Path| job(path, None, &|| false))
    }

    /// Pin the editor revision so every requested range uses the same source.
    pub fn body_pdf_range_export(&self) -> io::Result<PrintJob> {
        Ok(self.word_print_revision()?.job(false))
    }

    pub fn word_print_revision(&self) -> io::Result<std::sync::Arc<WordPrintRevision>> {
        Ok(std::sync::Arc::new(WordPrintRevision {
            package: self.package.clone(),
            xml: self.body_revision()?.into_shared_xml(),
            changes: self.text_changes,
            has_comments: self.has_comments,
        }))
    }

    /// Typeset current body text, inline pictures and simple tables into a new, searchable PDF.
    /// Run size, bold, color, alignment and paragraph spacing use the resolved Word styles. Embedded objects and complex layouts require a richer renderer.
    pub fn export_body_pdf(&self, path: &Path) -> io::Result<usize> {
        self.body_pdf_range_export()?(path, None, &|| false)
    }

    fn export_body_pages(
        mut self,
        path: &Path,
        range: Option<RangeInclusive<usize>>,
        cancelled: &dyn Fn() -> bool,
        appendix: Option<&crate::word::comments::Appendix>,
    ) -> io::Result<usize> {
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .pdf 扩展名")));
        }
        if let Some(issue) = &self.print_issue {
            return Err(invalid(issue));
        }
        if let Some(index) = self.paragraphs().iter().position(|p| p.unresolved_list()) {
            return Err(invalid(crate::ui_format!(
                "正文第 {} 段使用了当前排印无法还原的编号格式",
                "Paragraph {} uses a numbering format that cannot be reproduced in print",
                index + 1
            )));
        }
        let check = || check_print(cancelled);
        check()?;
        let mut archive = zip::ZipArchive::new(self.package.open_snapshot()?)?;
        self.resolve_print_pictures(&mut archive, appendix)?;
        // Native shaped lines retain their pictures. Keep just the most recent
        // decoded member between paragraphs (adjacent stamps often share it).
        let mut recent: Option<(String, Rc<NativeImage>)> = None;
        let load = std::cell::RefCell::new(|member: &str| -> io::Result<Rc<NativeImage>> {
            if let Some((previous, image)) = &recent
                && *previous == member
            {
                return Ok(image.clone());
            }
            let bytes = crate::office::read_part_checked(
                self.package.open_part(&mut archive, member)?,
                &check,
            )?;
            check()?;
            let image = Rc::new(NativeImage::decode(&bytes)?);
            recent = Some((member.to_owned(), image.clone()));
            Ok(image)
        });
        write_pages(path, range, &check, |emit| {
            self.paginate(
                &check,
                |s, w, justify| {
                    check()?;
                    shape(s, w, None, false, justify)
                },
                |s, w, justify| {
                    check()?;
                    let mut images = BTreeMap::new();
                    for pic in s.iter().filter_map(|span| span.image) {
                        if !images.contains_key(&pic.id) {
                            images.insert(pic.id.clone(), load.borrow_mut()(&pic.id)?);
                        }
                    }
                    shape(s, w, Some(&images), false, justify)
                },
                |page| {
                    check()?;
                    emit(&page, 1.);
                    Ok(())
                },
            )
        })
    }
}

impl crate::Document {
    /// Typeset the supplied editor revision. Preview and final output share this entry point.
    pub fn export_markdown_pdf(
        &self,
        text: &str,
        path: &Path,
        options: crate::WordExportOptions,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        self.write_markdown_pdf_revision(text, path, path, options, cancelled)
    }

    pub(crate) fn write_markdown_pdf_revision(
        &self,
        text: &str,
        path: &Path,
        logical_path: &Path,
        options: crate::WordExportOptions,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        self.markdown_print_revision(text, options)
            .write(path, logical_path, None, &cancelled)
    }

    /// Pin the source and cache each embedded image on first layout. A new output
    /// location changes relative links but retains the reviewed text and images.
    pub fn markdown_print_revision<S: AsRef<str>>(
        &self,
        text: S,
        options: crate::WordExportOptions,
    ) -> MarkdownPrintRevision<S> {
        MarkdownPrintRevision {
            document: self.clone(),
            text,
            options,
            images: Default::default(),
            headings: Default::default(),
        }
    }
}

pub struct MarkdownPrintRevision<S> {
    document: crate::Document,
    text: S,
    options: crate::WordExportOptions,
    images: std::sync::Mutex<BTreeMap<std::path::PathBuf, std::sync::Arc<[u8]>>>,
    headings: std::sync::Mutex<Option<BTreeMap<String, usize>>>,
}

impl<S: AsRef<str>> MarkdownPrintRevision<S> {
    fn image_bytes(&self, path: std::path::PathBuf) -> io::Result<std::sync::Arc<[u8]>> {
        let mut cache = self.images.lock().unwrap();
        match cache.entry(path) {
            std::collections::btree_map::Entry::Occupied(e) => Ok(e.get().clone()),
            std::collections::btree_map::Entry::Vacant(e) => {
                let path = e.key();
                if !path.metadata()?.is_file() {
                    return Err(invalid(crate::i18n::tr("图片必须是普通文件")));
                }
                let data = std::fs::read(path).map_err(|err| {
                    invalid(crate::ui_format!(
                        "图片 {}：{err}",
                        "Image {}: {err}",
                        path.display()
                    ))
                })?;
                Ok(e.insert(data.into()).clone())
            }
        }
    }

    /// Write to a staging file using links relative to the eventual output path.
    /// Ranges reuse the heading positions and images from the first full layout.
    pub fn write(
        &self,
        path: &Path,
        logical_path: &Path,
        range: Option<RangeInclusive<usize>>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<usize> {
        self.document.require_markdown()?;
        use crate::pagination::markdown::{self, Resources};
        use std::cell::RefCell;
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .pdf 扩展名")));
        }
        let check = || {
            if cancelled() {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("Markdown 排印已取消"),
                ))
            } else {
                Ok(())
            }
        };
        check()?;
        let selected_anchors = range
            .as_ref()
            .map(|pages| {
                self.headings
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|headings| {
                        headings
                            .iter()
                            .filter(|(_, page)| pages.contains(page))
                            .map(|(name, _)| name.clone())
                            .collect::<std::collections::HashSet<_>>()
                    })
                    .ok_or_else(|| invalid(crate::i18n::tr("请先生成完整预览，再选择页码")))
            })
            .transpose()?;
        let mut headings = BTreeMap::new();
        let mut page_number = 0usize;
        let images = RefCell::new(BTreeMap::<String, Rc<NativeImage>>::new());
        let load = |url: &url::Url| -> io::Result<(u32, u32)> {
            let mut images = images.borrow_mut();
            let image = match images.entry(url.to_string()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let path = url
                        .to_file_path()
                        .map_err(|_| invalid(crate::i18n::tr("图片路径无效")))?;
                    let bytes = self.image_bytes(path)?;
                    check()?;
                    e.insert(Rc::new(NativeImage::decode(&bytes)?))
                }
            };
            Ok(unsafe {
                (
                    titora_image_width(image.0).try_into().map_err(invalid)?,
                    titora_image_height(image.0).try_into().map_err(invalid)?,
                )
            })
        };
        let resources = Resources {
            shape: &|s, w| shape(s, w, Some(&images.borrow()), false, Justification::None),
            image_size: &load,
            check: &check,
            selected_anchors: selected_anchors.as_ref(),
        };
        let destination = crate::markdown_references::output_file_url(logical_path)?;
        let full = range.is_none();
        let pages = write_pages(path, range, &check, |emit| {
            markdown::paginate(
                self.text.as_ref(),
                self.document.path(),
                destination,
                self.options,
                resources,
                &mut |page| {
                    page_number += 1;
                    if full {
                        for mark in &page.marks {
                            if let Mark::Destination { name, .. } = mark {
                                headings.insert(name.clone(), page_number);
                            }
                        }
                    }
                    emit(page, 1.);
                },
            )
        })?;
        if full {
            *self.headings.lock().unwrap() = Some(headings);
        }
        Ok(pages)
    }
}

impl crate::Workbook {
    pub fn export_sheet_pdf(&mut self, index: usize, path: &Path) -> io::Result<usize> {
        self.export_sheet_pages(index, path, Default::default(), None, &|| false)
            .map(|(pages, _)| pages)
    }

    pub(crate) fn export_sheet_pages(
        &mut self,
        index: usize,
        path: &Path,
        options: crate::SheetPrintOptions,
        range: Option<RangeInclusive<usize>>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<(usize, crate::SheetPrintScope)> {
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            return Err(invalid(crate::i18n::tr("请使用 .pdf 扩展名")));
        }
        let images = BTreeMap::new();
        let check = || check_print(cancelled);
        check()?;
        let mut sheet = self.print_sheet(index, options, &check)?;
        let pages = write_pages(path, range.clone(), &check, |emit| {
            sheet.paginate(
                range.as_ref(),
                &check,
                |s, w| {
                    check_print(cancelled)?;
                    shape(s, w, Some(&images), true, Justification::None)
                },
                emit,
            )
        })?;
        Ok((pages, sheet.scope))
    }
}

type EmitPage<'a> = dyn FnMut(&Page<Rc<NativeLine>>, f64) + 'a;

fn check_print(cancelled: &dyn Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("排印已取消"),
        ))
    } else {
        Ok(())
    }
}

fn write_pages(
    path: &Path,
    range: Option<RangeInclusive<usize>>,
    check: &dyn Fn() -> io::Result<()>,
    render: impl FnOnce(&mut EmitPage<'_>) -> io::Result<()>,
) -> io::Result<usize> {
    let mut output = NamedTempFile::new_in(
        std::path::absolute(path)?
            .parent()
            .ok_or_else(|| invalid(crate::i18n::tr("缺少输出目录")))?,
    )?;
    // Both backends synchronously borrow the Rust file until the surface closes.
    extern "C" fn write(output: *mut c_void, bytes: *const u8, size: usize) -> bool {
        use std::io::Write;
        if size == 0 {
            return true;
        }
        unsafe {
            let mut file = &*output.cast::<std::fs::File>();
            file.write_all(std::slice::from_raw_parts(bytes, size))
                .is_ok()
        }
    }
    unsafe {
        let pdf = titora_pdf_create(
            std::ptr::from_ref(output.as_file()).cast_mut().cast(),
            write,
        );
        if pdf.is_null() {
            return Err(io::Error::other(crate::i18n::tr("无法创建 PDF 输出")));
        }
        #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
        let mut labels = crate::cairo_tags::Labels::default();
        let mut pages = 0;
        let mut source_page = 0;
        let result = render(&mut |page, scale| {
            source_page += 1;
            if range.as_ref().is_some_and(|r| !r.contains(&source_page)) {
                return;
            }
            pages += 1;
            #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
            {
                labels.page = pages;
                titora_pdf_cluster_labels(
                    pdf,
                    std::ptr::from_mut(&mut labels).cast(),
                    crate::cairo_tags::record,
                );
            }
            let h = page.setup.height / scale;
            titora_pdf_page(pdf, page.setup.width, page.setup.height, scale);
            for mark in &page.marks {
                match mark {
                    Mark::Destination { name, x, top } => {
                        titora_pdf_destination(pdf, name.as_ptr(), name.len(), *x, h - top)
                    }
                    Mark::Fill {
                        x,
                        top,
                        width,
                        height,
                        rgb,
                    } => titora_pdf_fill(pdf, *x, h - top - height, *width, *height, *rgb),
                    Mark::Text {
                        x,
                        baseline,
                        paint,
                        clip,
                    } => {
                        let (left, y, width, height) = clip
                            .map(|rect| {
                                let (left, width) =
                                    rect.horizontal.unwrap_or((0., page.setup.width / scale));
                                (left, h - rect.top - rect.height, width, rect.height)
                            })
                            .unwrap_or_default();
                        titora_pdf_text(pdf, paint.0, *x, h - baseline, left, y, width, height)
                    }
                    Mark::Cell {
                        x,
                        top,
                        width,
                        height,
                    } => titora_pdf_cell(pdf, *x, h - top - height, *width, *height),
                }
            }
            titora_pdf_end_page(pdf);
        });
        #[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
        let (fonts, tagged) = (titora_pdf_has_mapping_fonts(pdf), titora_pdf_has_tags(pdf));
        if !titora_pdf_close(pdf) {
            return Err(io::Error::other(crate::i18n::tr("PDF 写入失败")));
        }
        result?;
        check()?;
        if range
            .as_ref()
            .is_some_and(|r| r.is_empty() || *r.start() == 0 || *r.end() > source_page)
        {
            return Err(invalid(crate::i18n::tr("无效的排印页码范围")));
        }
        #[cfg(all(target_os = "macos", not(feature = "cairo-print-validation")))]
        {
            crate::pdf_objects::Objects::repair_quartz_free_list(output.as_file_mut(), check)?;
            if fonts {
                crate::quartz_tags::index(output.as_file_mut(), tagged, check)?;
            }
        }
        #[cfg(any(windows, target_os = "linux", feature = "cairo-print-validation"))]
        labels.apply(output.as_file_mut(), check)?;
        output.as_file_mut().sync_all()?;
        check()?;
        output.persist_noclobber(path)?;
        Ok(pages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_worksheet_codes_use_only_source_glyphs() -> io::Result<()> {
        let layout = |text: &str, width| {
            let span = Span {
                text,
                font: crate::word_style::Font {
                    mono: true,
                    ..Default::default()
                },
                image: None,
                link: None,
            };
            shape(&[span], width, None, true, Justification::None)
        };
        for code in ["WWWWWWWWWWWW", "WWWW-WWWWWWWW"] {
            let wrapped = layout(code, 35.)?;
            assert!(wrapped.len() > 1);
            let mut rest = code;
            for line in wrapped {
                let (literal, tail) = rest.split_at(line.source_bytes);
                let reference = layout(literal, 256.)?;
                assert!(
                    (line.width - reference[0].width).abs() < 0.1,
                    "{literal}: {} != {}",
                    line.width,
                    reference[0].width
                );
                rest = tail;
            }
            assert!(rest.is_empty());
        }
        Ok(())
    }
}

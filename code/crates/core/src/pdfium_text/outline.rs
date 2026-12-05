use super::*;
use crate::PdfBookmark;
use std::collections::HashSet;

#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    fn FPDFBookmark_GetCount(item: Raw) -> c_int;
    fn FPDFBookmark_GetColor(item: Raw, r: *mut f32, g: *mut f32, b: *mut f32) -> c_int;
    fn FPDFBookmark_GetFirstChild(doc: Raw, parent: Raw) -> Raw;
    fn FPDFBookmark_GetNextSibling(doc: Raw, item: Raw) -> Raw;
    fn FPDFBookmark_GetTitle(item: Raw, buffer: *mut u16, bytes: c_ulong) -> c_ulong;
    fn FPDFBookmark_GetDest(doc: Raw, item: Raw) -> Raw;
    fn FPDFBookmark_GetAction(item: Raw) -> Raw;
}

impl TextDocument {
    pub(crate) fn outline(&self) -> io::Result<Vec<PdfBookmark>> {
        Ok(self
            .bookmarks()?
            .into_iter()
            .map(|b| PdfBookmark {
                page: b.target.page(),
                title: b.title,
                depth: b.depth,
            })
            .collect())
    }
    pub(super) fn bookmarks(&self) -> io::Result<Vec<navigation::Bookmark>> {
        let doc = self.raw.as_ptr();
        let root = {
            let _lock = engine();
            unsafe { FPDFBookmark_GetFirstChild(doc, ptr::null_mut()) }
        };
        let mut stack = vec![(root, 0)];
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        while let Some((item, depth)) = stack.pop() {
            if item.is_null() || !seen.insert(item) {
                continue;
            }
            let _lock = engine();
            let size = unsafe { FPDFBookmark_GetTitle(item, ptr::null_mut(), 0) };
            if size % 2 != 0 {
                return Err(io::Error::other(crate::i18n::tr("PDF 目录标题长度无效")));
            }
            let mut utf16 = Vec::new();
            utf16
                .try_reserve_exact(size as usize / 2)
                .map_err(io::Error::other)?;
            utf16.resize(size as usize / 2, 0);
            if size != 0 && unsafe { FPDFBookmark_GetTitle(item, utf16.as_mut_ptr(), size) } != size
            {
                return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 目录标题")));
            }
            if utf16.last() == Some(&0) {
                utf16.pop();
            }
            let title = if utf16.is_empty() {
                crate::i18n::tr("未命名书签").into()
            } else {
                String::from_utf16_lossy(&utf16)
            };
            let target = self.target(unsafe { FPDFBookmark_GetDest(doc, item) }, unsafe {
                FPDFBookmark_GetAction(item)
            })?;
            let (mut r, mut g, mut b) = (0., 0., 0.);
            unsafe { FPDFBookmark_GetColor(item, &mut r, &mut g, &mut b) };
            entries.push(navigation::Bookmark {
                collapsed: unsafe { FPDFBookmark_GetCount(item) } < 0,
                color: [r, g, b],
                title,
                depth,
                target,
            });
            stack.push((unsafe { FPDFBookmark_GetNextSibling(doc, item) }, depth));
            stack.push((unsafe { FPDFBookmark_GetFirstChild(doc, item) }, depth + 1));
        }
        Ok(entries)
    }
}

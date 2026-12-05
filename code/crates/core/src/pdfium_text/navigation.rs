//! Preserve local destinations (including zoom and view position) across page imports.
use super::*;
use std::ffi::c_char;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Page { number: usize, view: String },
    Uri(Vec<u8>),
    None,
    Other(c_ulong),
    MissingPage,
    UnknownView(usize),
}
impl Target {
    pub(super) fn page(&self) -> Option<usize> {
        if let Self::Page { number, .. } | Self::UnknownView(number) = self {
            Some(*number)
        } else {
            None
        }
    }
    pub(super) fn mapped(&self, range: &RangeInclusive<usize>, offset: usize) -> Option<Self> {
        match self {
            Self::Page { number, view } => range.contains(number).then(|| Self::Page {
                number: offset + (number - range.start()) + 1,
                view: view.clone(),
            }),
            Self::UnknownView(n) => range
                .contains(n)
                .then(|| Self::UnknownView(offset + (n - range.start()) + 1)),
            Self::MissingPage => None,
            _ => Some(self.clone()),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bookmark {
    pub title: String,
    pub depth: usize,
    pub target: Target,
    pub collapsed: bool,
    pub color: [f32; 3],
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PageInfo {
    pub size: [f32; 2],
    pub rotation: c_int,
    pub types: Vec<c_int>,
    pub links: Vec<(usize, Target)>,
}
#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    fn FPDFAction_GetType(action: Raw) -> c_ulong;
    fn FPDFAction_GetDest(doc: Raw, action: Raw) -> Raw;
    fn FPDFAction_GetURIPath(doc: Raw, action: Raw, buffer: *mut c_void, size: c_ulong) -> c_ulong;
    fn FPDFDest_GetDestPageIndex(doc: Raw, dest: Raw) -> c_int;
    fn FPDFDest_GetView(dest: Raw, count: *mut c_ulong, parameters: *mut f32) -> c_ulong;
    fn FPDFDest_GetLocationInPage(
        dest: Raw,
        has_x: *mut c_int,
        has_y: *mut c_int,
        has_zoom: *mut c_int,
        x: *mut f32,
        y: *mut f32,
        zoom: *mut f32,
    ) -> c_int;
    fn FPDFAnnot_GetLink(annot: Raw) -> Raw;
    fn FPDFLink_GetAction(link: Raw) -> Raw;
    fn FPDFLink_GetDest(doc: Raw, link: Raw) -> Raw;
    fn FPDFAnnot_HasKey(annot: Raw, key: *const c_char) -> c_int;
}
impl TextDocument {
    // The caller holds the PDFium lock for the lifetime of both borrowed handles.
    pub(super) fn target(&self, mut dest: Raw, action: Raw) -> io::Result<Target> {
        let doc = self.raw.as_ptr();
        if dest.is_null() {
            if action.is_null() {
                return Ok(Target::None);
            }
            match unsafe { FPDFAction_GetType(action) } {
                1 => {
                    dest = unsafe { FPDFAction_GetDest(doc, action) };
                    if dest.is_null() {
                        return Ok(Target::MissingPage);
                    }
                }
                3 => {
                    let size = unsafe { FPDFAction_GetURIPath(doc, action, ptr::null_mut(), 0) };
                    let mut bytes = vec![0u8; size as usize];
                    if size != 0
                        && unsafe {
                            FPDFAction_GetURIPath(doc, action, bytes.as_mut_ptr().cast(), size)
                        } != size
                    {
                        return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 网页链接")));
                    }
                    if bytes.last() == Some(&0) {
                        bytes.pop();
                    }
                    return Ok(Target::Uri(bytes));
                }
                kind => return Ok(Target::Other(kind)),
            }
        }
        let page = unsafe { FPDFDest_GetDestPageIndex(doc, dest) };
        if page < 0 || page as usize >= self.count {
            return Ok(Target::MissingPage);
        }
        let mut args = [0f32; 4];
        let mut count = 0;
        let mode = unsafe { FPDFDest_GetView(dest, &mut count, args.as_mut_ptr()) };
        let (name, length) = match mode {
            1 => ("XYZ", 3),
            2 => ("Fit", 0),
            3 => ("FitH", 1),
            4 => ("FitV", 1),
            5 => ("FitR", 4),
            6 => ("FitB", 0),
            7 => ("FitBH", 1),
            8 => ("FitBV", 1),
            _ => return Ok(Target::UnknownView(page as usize + 1)),
        };
        let mut view = format!("/{name}");
        if mode == 1 {
            let (mut x, mut y, mut zoom) = (0., 0., 0.);
            let (mut has_x, mut has_y, mut has_zoom) = (0, 0, 0);
            unsafe {
                FPDFDest_GetLocationInPage(
                    dest,
                    &mut has_x,
                    &mut has_y,
                    &mut has_zoom,
                    &mut x,
                    &mut y,
                    &mut zoom,
                )
            };
            for (set, value) in [(has_x, x), (has_y, y), (has_zoom, zoom)] {
                if set == 0 {
                    view.push_str(" null");
                } else {
                    append_number(&mut view, value)?;
                }
            }
        } else {
            for (i, &value) in args.iter().enumerate().take(length) {
                if i < count as usize {
                    append_number(&mut view, value)?;
                } else {
                    view.push_str(" null");
                }
            }
        }
        Ok(Target::Page {
            number: page as usize + 1,
            view,
        })
    }
    pub(super) fn page_info(&self, number: usize) -> io::Result<PageInfo> {
        self.read_page(number, |p| {
            let mut info = PageInfo {
                size: unsafe { [FPDF_GetPageWidthF(p), FPDF_GetPageHeightF(p)] },
                rotation: unsafe { FPDFPage_GetRotation(p) },
                types: vec![],
                links: vec![],
            };
            let count = unsafe { FPDFPage_GetAnnotCount(p) };
            if count < 0 {
                return Err(io::Error::other(crate::i18n::tr("无法读取页面批注")));
            }
            for i in 0..count {
                let a = Handle::new(unsafe { FPDFPage_GetAnnot(p, i) }, FPDFPage_CloseAnnot)?;
                let kind = unsafe { FPDFAnnot_GetSubtype(a.raw()) };
                info.types.push(kind);
                if kind == 2 {
                    let link = unsafe { FPDFAnnot_GetLink(a.raw()) };
                    if link.is_null() {
                        return Err(io::Error::other(crate::i18n::tr("无法读取 PDF 页内链接")));
                    }
                    let mut target = self.target(
                        unsafe { FPDFLink_GetDest(self.raw.as_ptr(), link) },
                        unsafe { FPDFLink_GetAction(link) },
                    )?;
                    if target == Target::None
                        && unsafe { FPDFAnnot_HasKey(a.raw(), c"Dest".as_ptr()) } != 0
                    {
                        target = Target::MissingPage;
                    }
                    info.links.push((i as usize, target));
                }
            }
            Ok(info)
        })
    }
}
fn append_number(out: &mut String, value: f32) -> io::Result<()> {
    if !value.is_finite() {
        return Err(io::Error::other(crate::i18n::tr("PDF 跳转坐标无效")));
    }
    use std::fmt::Write;
    write!(out, " {value}").unwrap();
    Ok(())
}

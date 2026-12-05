use super::{PdfDocument, PdfHit, Reader, take_bytes};
use crate::{PagePoint, PdfAnnotation};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{CString, c_char, c_void},
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::NamedTempFile;

unsafe extern "C" {
    pub(super) fn titora_annotations_allowed(reader: *mut c_void) -> bool;
    pub(super) fn titora_assembly_allowed(reader: *mut c_void) -> bool;
    fn titora_rotate_page(reader: *mut c_void, index: usize, clockwise: bool) -> bool;
    fn titora_page_rotation(reader: *mut c_void, index: usize) -> i32;
    fn titora_order_pages(reader: *mut c_void, order: *const usize, count: usize) -> bool;
    fn titora_range_at_points(
        reader: *mut c_void,
        page: usize,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        start: *mut usize,
        length: *mut usize,
    ) -> bool;
    fn titora_annotations_list(reader: *mut c_void, page: usize) -> *const c_void;
    fn titora_annotation_highlight(
        reader: *mut c_void,
        page: usize,
        start: usize,
        length: usize,
        text: *const u8,
        size: usize,
    ) -> bool;
    fn titora_annotation_note(
        reader: *mut c_void,
        page: usize,
        x: f64,
        y: f64,
        text: *const u8,
        size: usize,
    ) -> bool;
    fn titora_annotation_update(
        reader: *mut c_void,
        page: usize,
        index: usize,
        remove: bool,
        text: *const u8,
        size: usize,
    ) -> bool;
    fn titora_annotations_write(reader: *mut c_void, path: *const c_char) -> bool;
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Edit {
    page: usize,
    kind: Change,
}
#[derive(Clone, Serialize, Deserialize)]
enum Change {
    Rotate {
        clockwise: bool,
    },
    Move {
        to: usize,
    },
    Highlight {
        start: usize,
        length: usize,
        text: String,
    },
    Note {
        point: PagePoint,
        text: String,
    },
    Update {
        index: usize,
        text: String,
    },
    Delete {
        index: usize,
    },
}
impl Edit {
    fn apply(&self, r: &Reader, doc: &PdfDocument) -> io::Result<()> {
        let page = doc.index(self.page)?;
        let ptr = r.0.as_ptr();
        let ok = match &self.kind {
            Change::Move { to } => {
                doc.index(*to)?;
                doc.assemblable
            }
            Change::Rotate { clockwise } => {
                doc.assemblable && unsafe { titora_rotate_page(ptr, page, *clockwise) }
            }
            Change::Highlight {
                start,
                length,
                text,
            } => unsafe {
                titora_annotation_highlight(ptr, page, *start, *length, text.as_ptr(), text.len())
            },
            Change::Note { point, text } => {
                point.validate()?;
                if text.trim().is_empty() {
                    return Err(io::Error::other(crate::i18n::tr("请输入备注内容")));
                }
                unsafe {
                    titora_annotation_note(ptr, page, point.x, point.y, text.as_ptr(), text.len())
                }
            }
            Change::Update { index, text } => unsafe {
                titora_annotation_update(ptr, page, *index, false, text.as_ptr(), text.len())
            },
            Change::Delete { index } => unsafe {
                titora_annotation_update(ptr, page, *index, true, b"".as_ptr(), 0)
            },
        };
        if ok {
            Ok(())
        } else {
            Err(io::Error::other(crate::i18n::tr(
                "无法修改此批注，请检查选区、批注位置或锁定状态",
            )))
        }
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) struct PdfDraft {
    path: PathBuf,
    source_digest: [u8; 32],
    edits: Vec<Edit>,
}

impl PdfDocument {
    pub fn source_page(&self, displayed: usize) -> io::Result<usize> {
        let index = self.index(displayed)?;
        Ok(self.order.get(index).copied().unwrap_or(displayed))
    }
    /// Locate a page from the opened snapshot after a page move or undo.
    pub fn display_page(&self, source: usize) -> Option<usize> {
        if self.order.is_empty() {
            return (1..=self.pages).contains(&source).then_some(source);
        }
        self.order.iter().position(|&p| p == source).map(|i| i + 1)
    }
    pub fn allows_page_management(&self) -> bool {
        self.assemblable
    }
    pub fn rotate_page(&mut self, page: usize, clockwise: bool) -> io::Result<()> {
        self.add_edit(page, Change::Rotate { clockwise })
    }
    /// Move the page to its final one-based position.
    pub fn move_page(&mut self, from: usize, to: usize) -> io::Result<()> {
        self.index(to)?;
        if from == to {
            return Ok(());
        }
        self.add_edit(from, Change::Move { to })
    }
    fn apply_move(&mut self, source: usize, to: usize) -> io::Result<()> {
        let to = self.index(to)?;
        let order = Arc::make_mut(&mut self.order);
        if order.is_empty() {
            order.extend(1..=self.pages);
        }
        let from = order
            .iter()
            .position(|p| *p == source)
            .ok_or_else(|| io::Error::other(crate::i18n::tr("草稿中的 PDF 页码无效")))?;
        if from < to {
            order[from..=to].rotate_left(1);
        } else {
            order[to..=from].rotate_right(1);
        }
        Ok(())
    }
    pub fn allows_annotations(&self) -> bool {
        self.annotatable
    }
    pub fn has_changes(&self) -> bool {
        !self.edits.is_empty()
    }
    pub(super) fn annotated_reader(&self, page: Option<usize>) -> io::Result<Reader> {
        let (r, _, _) = Reader::open(self.source.path())?;
        self.apply_edits(&r, page)?;
        Ok(r)
    }
    fn apply_edits(&self, r: &Reader, page: Option<usize>) -> io::Result<()> {
        for edit in self
            .edits
            .iter()
            .filter(|e| page.is_none_or(|page| page == e.page))
        {
            edit.apply(r, self)?;
        }
        Ok(())
    }
    pub fn annotations(&self, page: usize) -> io::Result<Vec<PdfAnnotation>> {
        let source = self.source_page(page)?;
        let index = source - 1;
        let r = self.annotated_reader(Some(source))?;
        r.annotations(index)
    }
    fn add_edit(&mut self, page: usize, kind: Change) -> io::Result<()> {
        if !self.annotatable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::i18n::tr("此 PDF 的保护或签名限制批注写入"),
            ));
        }
        let page = self.source_page(page)?;
        let edit = Edit { page, kind };
        edit.apply(&self.annotated_reader(Some(page))?, self)?;
        if let Change::Move { to } = edit.kind {
            self.apply_move(page, to)?;
        }
        Arc::make_mut(&mut self.edits).push(edit);
        Ok(())
    }
    pub fn add_highlight(&mut self, hit: PdfHit, text: &str) -> io::Result<()> {
        self.add_edit(
            hit.page,
            Change::Highlight {
                start: hit.start,
                length: hit.length,
                text: text.into(),
            },
        )
    }
    pub fn select_text(&self, page: usize, from: PagePoint, to: PagePoint) -> io::Result<PdfHit> {
        from.validate()?;
        to.validate()?;
        let source = self.source_page(page)?;
        let index = source - 1;
        let r = self.annotated_reader(Some(source))?;
        let (mut start, mut length) = (0, 0);
        if !unsafe {
            titora_range_at_points(
                r.0.as_ptr(),
                index,
                from.x,
                from.y,
                to.x,
                to.y,
                &mut start,
                &mut length,
            )
        } {
            return Err(io::Error::other(crate::i18n::tr("拖选范围内没有连续文字")));
        }
        Ok(PdfHit {
            page,
            start,
            length,
        })
    }
    pub fn add_note(&mut self, page: usize, point: PagePoint, text: &str) -> io::Result<()> {
        self.add_edit(
            page,
            Change::Note {
                point,
                text: text.into(),
            },
        )
    }
    pub fn set_annotation_text(&mut self, page: usize, index: usize, text: &str) -> io::Result<()> {
        self.add_edit(
            page,
            Change::Update {
                index,
                text: text.into(),
            },
        )
    }
    pub fn remove_annotation(&mut self, page: usize, index: usize) -> io::Result<()> {
        self.add_edit(page, Change::Delete { index })
    }
    pub fn undo_annotation(&mut self) -> bool {
        if self
            .edits
            .last()
            .is_some_and(|e| matches!(e.kind, Change::Move { .. } | Change::Rotate { .. }))
        {
            return false;
        }
        self.undo_edit().is_some()
    }
    /// Undo one change and return the restored display position of the affected page.
    pub fn undo_edit(&mut self) -> Option<usize> {
        let edit = Arc::make_mut(&mut self.edits).pop()?;
        if matches!(edit.kind, Change::Move { .. }) {
            self.order = Arc::default();
            for prior in self.edits.clone().iter() {
                if let Change::Move { to } = prior.kind {
                    self.apply_move(prior.page, to).expect("validated PDF move");
                }
            }
        }
        Some(
            self.order
                .iter()
                .position(|p| *p == edit.page)
                .map_or(edit.page, |i| i + 1),
        )
    }
    pub(crate) fn checkpoint(&self) -> PdfDraft {
        PdfDraft {
            path: self.path.clone(),
            source_digest: self.source_digest,
            edits: self.edits.as_ref().clone(),
        }
    }
    pub(crate) fn copy_snapshot(&self, out: &mut fs::File) -> io::Result<()> {
        io::copy(&mut self.source.reopen()?, out)?;
        Ok(())
    }
    pub(crate) fn from_checkpoint(base: &Path, draft: PdfDraft) -> io::Result<Self> {
        let mut doc = Self::open(base)?;
        if doc.source_digest != draft.source_digest || (!draft.edits.is_empty() && !doc.annotatable)
        {
            return Err(io::Error::other(crate::i18n::tr(
                "PDF 草稿与原始快照不一致",
            )));
        }
        doc.path = draft.path;
        for edit in &draft.edits {
            if let Change::Move { to } = edit.kind {
                doc.apply_move(edit.page, to)?;
            }
        }
        doc.edits = Arc::new(draft.edits);
        doc.annotated_reader(None)?;
        Ok(doc)
    }
    pub(super) fn ordered_reader(&self, cancelled: &impl Fn() -> bool) -> io::Result<Reader> {
        let r = self.reader_for_writing(cancelled)?;
        self.apply_edits(&r, None)?;
        if !self.order.is_empty()
            && !unsafe { titora_order_pages(r.0.as_ptr(), self.order.as_ptr(), self.order.len()) }
        {
            return Err(io::Error::other(crate::i18n::tr("无法调整 PDF 页序")));
        }
        Ok(r)
    }
    pub(crate) fn stage_pdf_edits(
        &self,
        output: NamedTempFile,
    ) -> io::Result<(tempfile::TempPath, Self)> {
        let r = self.ordered_reader(&|| false)?;
        let staged = output.into_temp_path();
        r.write_for_delivery(&staged, &|| false)?;
        let next = Self::open(&staged)?;
        if next.pages != self.pages {
            return Err(io::Error::other(crate::i18n::tr("写入后 PDF 页数发生变化")));
        }
        let (check, _, _) = Reader::open(next.source.path())?;
        if self.order.is_empty() {
            let touched: std::collections::BTreeSet<_> =
                self.edits.iter().map(|e| e.page - 1).collect();
            for index in touched {
                r.verify_page(&check, index)?;
            }
        } else {
            let expected = self.outline()?;
            if r.outline()? != expected || check.outline()? != expected {
                return Err(io::Error::other(crate::i18n::tr("重排后目录目标发生变化")));
            }
            for index in 0..self.pages {
                r.verify_page(&check, index)?;
            }
        }
        fs::File::open(&staged)?.sync_all()?;
        Ok((staged, next))
    }
}

impl Reader {
    fn annotations(&self, index: usize) -> io::Result<Vec<PdfAnnotation>> {
        Ok(serde_json::from_slice(&take_bytes(unsafe {
            titora_annotations_list(self.0.as_ptr(), index)
        })?)?)
    }
    pub(super) fn verify_page(&self, reopened: &Reader, index: usize) -> io::Result<()> {
        if unsafe {
            titora_page_rotation(self.0.as_ptr(), index)
                != titora_page_rotation(reopened.0.as_ptr(), index)
        } {
            return Err(io::Error::other(crate::i18n::tr(
                "重新打开后页面方向发生变化",
            )));
        }
        if self.annotations(index)? != reopened.annotations(index)? {
            return Err(io::Error::other(crate::i18n::tr("重新打开后批注发生变化")));
        }
        Ok(())
    }
    pub(super) fn write_to(&self, path: &Path) -> io::Result<()> {
        let cpath = CString::new(path.as_os_str().as_bytes())?;
        if unsafe { titora_annotations_write(self.0.as_ptr(), cpath.as_ptr()) } {
            Ok(())
        } else {
            Err(io::Error::other(crate::i18n::tr("PDF 写入失败")))
        }
    }
}

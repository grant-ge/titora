//! Keep edits relative to stable, one-based identities in the opened snapshot.
//! Rendering uses the mapping directly. Writing edits the original page tree in place.
use super::annotations::MarkEdit;
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    sync::Arc,
};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Edit {
    page: usize,
    kind: Change,
}
#[derive(Clone, Serialize, Deserialize)]
enum Change {
    Rotate { clockwise: bool },
    Move { to: usize },
    Mark(MarkEdit),
}

#[derive(Default, Clone)]
pub(crate) struct PageEdits {
    pub(crate) history: Arc<Vec<Edit>>,
    order: Arc<Vec<usize>>,
    turns: Arc<BTreeMap<usize, u8>>,
    marked: Arc<BTreeSet<usize>>,
}
impl PageEdits {
    pub(crate) fn source(&self, page: usize, count: usize) -> io::Result<(usize, u8)> {
        if !(1..=count).contains(&page) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                crate::i18n::tr("页码超出范围"),
            ));
        }
        let source = self.order.get(page - 1).copied().unwrap_or(page);
        Ok((source, self.turns.get(&source).copied().unwrap_or(0)))
    }
    pub(crate) fn display_page(&self, source: usize, count: usize) -> Option<usize> {
        if self.order.is_empty() {
            return (1..=count).contains(&source).then_some(source);
        }
        self.order.iter().position(|&p| p == source).map(|i| i + 1)
    }
    pub(crate) fn rotate(&mut self, page: usize, count: usize, clockwise: bool) -> io::Result<()> {
        let (source, _) = self.source(page, count)?;
        self.push(
            Edit {
                page: source,
                kind: Change::Rotate { clockwise },
            },
            count,
        )
    }
    pub(crate) fn move_page(&mut self, page: usize, to: usize, count: usize) -> io::Result<()> {
        let (source, _) = self.source(page, count)?;
        if page != to {
            self.push(
                Edit {
                    page: source,
                    kind: Change::Move { to },
                },
                count,
            )?;
        }
        Ok(())
    }
    pub(crate) fn mark(&mut self, source: usize, count: usize, mark: MarkEdit) -> io::Result<()> {
        self.push(
            Edit {
                page: source,
                kind: Change::Mark(mark),
            },
            count,
        )
    }
    pub(crate) fn touched_marks(&self, source: usize) -> bool {
        self.marked.contains(&source)
    }
    fn push(&mut self, edit: Edit, count: usize) -> io::Result<()> {
        if !(1..=count).contains(&edit.page) {
            return Err(io::Error::other(crate::i18n::tr("PDF 草稿来源页无效")));
        }
        match edit.kind {
            Change::Mark(_) => {
                Arc::make_mut(&mut self.marked).insert(edit.page);
            }
            Change::Rotate { clockwise } => {
                let turns = Arc::make_mut(&mut self.turns);
                let next = (turns.get(&edit.page).copied().unwrap_or(0)
                    + if clockwise { 1 } else { 3 })
                    % 4;
                if next == 0 {
                    turns.remove(&edit.page);
                } else {
                    turns.insert(edit.page, next);
                }
            }
            Change::Move { to } => {
                if !(1..=count).contains(&to) {
                    return Err(io::Error::other(crate::i18n::tr("目标页码超出范围")));
                }
                let order = Arc::make_mut(&mut self.order);
                if order.is_empty() {
                    order.extend(1..=count);
                }
                let from = order
                    .iter()
                    .position(|&p| p == edit.page)
                    .ok_or_else(|| io::Error::other(crate::i18n::tr("找不到来源页")))?;
                let to = to - 1;
                if from < to {
                    order[from..=to].rotate_left(1);
                } else {
                    order[to..=from].rotate_right(1);
                }
            }
        }
        Arc::make_mut(&mut self.history).push(edit);
        Ok(())
    }
    pub(crate) fn remap_outline(&self, entries: &mut [crate::PdfBookmark]) {
        if self.order.is_empty() {
            return;
        }
        let mut positions = vec![0; self.order.len()];
        for (index, &source) in self.order.iter().enumerate() {
            positions[source - 1] = index + 1;
        }
        for entry in entries {
            entry.page = entry.page.map(|p| positions[p - 1]);
        }
    }
    pub(crate) fn restore(history: Vec<Edit>, count: usize) -> io::Result<Self> {
        let mut edits = Self::default();
        for edit in history {
            edits.push(edit, count)?;
        }
        Ok(edits)
    }
    pub(crate) fn undo(&mut self, count: usize) -> Option<usize> {
        let mut history = self.history.as_ref().clone();
        let page = history.pop()?.page;
        *self = Self::restore(history, count).expect("validated page history");
        Some(
            self.order
                .iter()
                .position(|&p| p == page)
                .map_or(page, |i| i + 1),
        )
    }
}

#[repr(C)]
struct FileWrite {
    version: c_int,
    write: unsafe extern "C" fn(*mut FileWrite, *const c_void, c_ulong) -> c_int,
}
#[repr(C)]
struct Sink {
    header: FileWrite,
    file: *mut File,
    error: Option<io::Error>,
}
unsafe extern "C" fn write_block(
    ctx: *mut FileWrite,
    bytes: *const c_void,
    size: c_ulong,
) -> c_int {
    let ctx = unsafe { &mut *ctx.cast::<Sink>() };
    if size == 0 {
        return 1;
    }
    if bytes.is_null() || size > isize::MAX as c_ulong || ctx.error.is_some() {
        return 0;
    }
    let data = unsafe { std::slice::from_raw_parts(bytes.cast::<u8>(), size as usize) };
    if let Err(e) = unsafe { &mut *ctx.file }.write_all(data) {
        ctx.error = Some(e);
        return 0;
    }
    1
}

#[cfg_attr(windows, link(name = "pdfium", kind = "raw-dylib"))]
#[cfg_attr(not(windows), link(name = "pdfium"))]
unsafe extern "system" {
    fn FPDF_MovePages(doc: Raw, order: *const c_int, count: c_ulong, to: c_int) -> c_int;
    fn FPDFPage_SetRotation(page: Raw, rotation: c_int);
    fn FPDF_GetSignatureCount(doc: Raw) -> c_int;
    fn FPDF_GetSecurityHandlerRevision(doc: Raw) -> c_int;
    fn FPDF_GetFormType(doc: Raw) -> c_int;
    fn FPDF_SaveAsCopy(doc: Raw, writer: *mut FileWrite, flags: c_ulong) -> c_int;
}
impl TextDocument {
    pub(crate) fn allows_page_edits(&self) -> bool {
        self.permits(0x400)
    }
    pub(crate) fn allows_marks(&self) -> bool {
        self.permits(0x20)
    }
    fn permits(&self, permission: c_ulong) -> bool {
        let _lock = engine();
        let doc = self.raw.as_ptr();
        unsafe {
            FPDF_GetSecurityHandlerRevision(doc) == -1
                && FPDF_GetSignatureCount(doc) == 0
                && matches!(FPDF_GetFormType(doc), 0 | 1)
                && FPDF_GetDocUserPermissions(doc) & permission != 0
        }
    }
    pub(crate) fn apply_pages(&mut self, edits: &PageEdits) -> io::Result<()> {
        if edits.history.is_empty() {
            return Ok(());
        }
        let has_page_edits = edits
            .history
            .iter()
            .any(|e| !matches!(e.kind, Change::Mark(_)));
        if has_page_edits && !self.allows_page_edits() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::i18n::tr("此 PDF 限制页面整理"),
            ));
        }
        for edit in edits.history.iter() {
            if let Change::Mark(mark) = &edit.kind {
                self.apply_mark(edit.page, mark)?;
            }
        }
        for (&source, &turns) in edits.turns.iter() {
            self.turn_page(source, turns)?;
        }
        let doc = self.raw.as_ptr();
        let _lock = engine();
        if !edits.order.is_empty() {
            let order: Vec<c_int> = edits.order.iter().map(|p| (p - 1) as c_int).collect();
            if unsafe { FPDF_MovePages(doc, order.as_ptr(), order.len() as c_ulong, 0) } == 0 {
                return Err(io::Error::other(crate::i18n::tr("无法调整 PDF 页序")));
            }
        }
        Ok(())
    }
    fn turn_page(&mut self, source: usize, turns: u8) -> io::Result<()> {
        if turns == 0 {
            return Ok(());
        }
        self.read_page(source, |p| {
            let old = unsafe { FPDFPage_GetRotation(p) };
            if !(0..=3).contains(&old) {
                return Err(io::Error::other(crate::i18n::tr("无法读取页面方向")));
            }
            let rotation = (old + i32::from(turns)) % 4;
            unsafe { FPDFPage_SetRotation(p, rotation) };
            if unsafe { FPDFPage_GetRotation(p) } != rotation {
                return Err(io::Error::other(crate::i18n::tr("无法旋转 PDF 页面")));
            }
            Ok(())
        })
    }
    pub(crate) fn apply_mark(&mut self, page: usize, mark: &MarkEdit) -> io::Result<()> {
        if !self.allows_marks() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::i18n::tr("此 PDF 限制批注写入"),
            ));
        }
        self.read_page(page, |p| mark.apply(p))
    }
    pub(crate) fn apply_display_page(
        &mut self,
        source: usize,
        turns: u8,
        edits: &PageEdits,
    ) -> io::Result<()> {
        for edit in edits.history.iter().filter(|e| e.page == source) {
            if let Change::Mark(mark) = &edit.kind {
                self.apply_mark(source, mark)?;
            }
        }
        self.turn_page(source, turns)
    }
    pub(crate) fn verify_saved(&self, reopened: &Self) -> io::Result<()> {
        if self.count != reopened.count {
            return Err(io::Error::other(crate::i18n::tr("写入后 PDF 页数发生变化")));
        }
        for page in 0..self.count {
            let _lock = engine();
            let inspect = |doc: &Self| -> io::Result<_> {
                let p = Handle::new(
                    unsafe { FPDF_LoadPage(doc.raw.as_ptr(), page as c_int) },
                    FPDF_ClosePage,
                )?;
                let p = p.raw();
                Ok(unsafe {
                    (
                        FPDFPage_GetRotation(p),
                        FPDF_GetPageWidthF(p),
                        FPDF_GetPageHeightF(p),
                        FPDFPage_GetAnnotCount(p),
                    )
                })
            };
            if inspect(self)? != inspect(reopened)? {
                return Err(io::Error::other(crate::i18n::tr(
                    "重新打开后页面方向、尺寸或批注数量发生变化",
                )));
            }
        }
        Ok(())
    }
    pub(crate) fn write_copy(&self, file: &mut File) -> io::Result<()> {
        let mut writer = Sink {
            header: FileWrite {
                version: 1,
                write: write_block,
            },
            file,
            error: None,
        };
        let _lock = engine();
        let ok = unsafe { FPDF_SaveAsCopy(self.raw.as_ptr(), &raw mut writer.header, 0) };
        if let Some(e) = writer.error {
            return Err(e);
        }
        if ok == 0 {
            return Err(io::Error::other(crate::i18n::tr("无法写入 PDF")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn rotations_moves_and_recovery_preserve_page_identities() -> io::Result<()> {
        let mut edits = PageEdits::default();
        assert!(edits.move_page(3, 4, 3).is_err());
        edits.move_page(2, 2, 3)?;
        assert!(edits.history.is_empty());
        edits.rotate(2, 3, false)?;
        let first = edits.clone();
        edits.move_page(2, 1, 3)?;
        edits.move_page(3, 2, 3)?;
        edits.rotate(1, 3, true)?;
        assert_eq!(edits.source(1, 3)?, (2, 0));
        let json = serde_json::to_vec(edits.history.as_ref())?;
        let mut restored = PageEdits::restore(serde_json::from_slice(&json)?, 3)?;
        assert_eq!(restored.undo(3), Some(1));
        assert_eq!(restored.source(1, 3)?, (2, 3));
        assert_eq!(restored.undo(3), Some(3));
        assert_eq!(restored.undo(3), Some(2));
        assert_eq!(restored.undo(3), Some(2));
        assert_eq!(restored.undo(3), None);
        assert_eq!(first.source(2, 3)?, (2, 3));
        Ok(())
    }

    #[test]
    fn saved_copy_keeps_rotated_text_bookmarks_links_and_notes() -> io::Result<()> {
        let temp = tempdir()?;
        let source = temp.path().join("合同 附件.pdf");
        fs::write(
            &source,
            include_bytes!("../../tests/fixtures/page-review.pdf"),
        )?;
        let mut doc = TextDocument::open(&source)?;
        assert!(doc.allows_page_edits());
        let mut edits = PageEdits::default();
        edits.rotate(2, 3, false)?;
        edits.move_page(2, 1, 3)?;
        edits.move_page(3, 2, 3)?;
        let mut expected = doc.outline()?;
        assert_eq!(
            expected
                .iter()
                .map(|b| (&*b.title, b.depth, b.page))
                .collect::<Vec<_>>(),
            [
                ("Contract", 0, Some(1)),
                ("Revisions", 1, Some(2)),
                ("Scanned appendix", 0, Some(3))
            ]
        );
        edits.remap_outline(&mut expected);
        doc.apply_pages(&edits)?;
        let path = temp.path().join("交付.pdf");
        doc.write_copy(&mut File::create_new(&path)?)?;
        let saved = TextDocument::open(&path)?;
        doc.verify_saved(&saved)?;
        assert_eq!(saved.outline()?, expected);
        assert_eq!(saved.search("215.00", 2, || false)?.hits[0].page, 1);
        assert_eq!(saved.search("Contract", 2, || false)?.hits[0].page, 3);
        #[cfg(target_os = "macos")]
        {
            // Read with a second implementation, including bookmark destinations and the note text.
            let pdf = crate::PdfDocument::open(&path)?;
            assert_eq!(
                pdf.outline()?.iter().map(|e| e.page).collect::<Vec<_>>(),
                [Some(3), Some(1), Some(2)]
            );
            assert_eq!(pdf.annotations(2)?[0].contents, "扫描附件备注");
            let (a, b) = (pdf.render(1, 280, None)?, pdf.render(2, 280, None)?);
            assert_eq!((a.width, a.height, b.width, b.height), (280, 170, 280, 210));
            let xml = temp.path().join("output.xml");
            assert!(
                std::process::Command::new("pdftohtml")
                    .args(["-q", "-i", "-xml"])
                    .arg(&path)
                    .arg(&xml)
                    .status()?
                    .success()
            );
            let data = fs::read_to_string(xml)?;
            assert!(
                data.contains("#2\">Contract One</a>"),
                "internal link changed: {data}"
            );
        }
        assert_eq!(
            fs::read(source)?,
            include_bytes!("../../tests/fixtures/page-review.pdf")
        );
        let protected = temp.path().join("限制编辑.pdf");
        fs::write(
            &protected,
            include_bytes!("../../tests/fixtures/text-no-copy.pdf"),
        )?;
        let mut denied = TextDocument::open(&protected)?;
        assert_eq!(
            denied.apply_pages(&edits).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        Ok(())
    }
}

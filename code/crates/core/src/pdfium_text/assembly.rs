//! Import just the selected page content. Rebuild navigation from source page
//! identities, since PDFium page import omits outlines and forward destinations.
use super::{
    navigation::{Bookmark, PageInfo, Target},
    *,
};
use crate::PdfAnnotation;
use crate::pdf_objects::{Objects, Value};
use std::{io::Write, path::PathBuf};
use tempfile::NamedTempFile;

struct Expected {
    info: PageInfo,
    marks: Vec<PdfAnnotation>,
    structure: Vec<structure::Element>,
}
struct Assembly {
    output: TextDocument,
    pages: Vec<Expected>,
    bookmarks: Vec<Bookmark>,
}
fn check(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            crate::i18n::tr("PDF 导出已取消"),
        ))
    } else {
        Ok(())
    }
}
impl TextDocument {
    #[cfg(test)]
    pub(crate) fn export_pages(
        &self,
        range: RangeInclusive<usize>,
        attachments: &[PathBuf],
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        self.export_ranges(&[range], attachments, path, cancelled)
    }
    pub(crate) fn export_ranges(
        &self,
        ranges: &[RangeInclusive<usize>],
        attachments: &[PathBuf],
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<usize> {
        check(&cancelled)?;
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            return Err(io::Error::other(crate::i18n::tr("请使用 .pdf 扩展名")));
        }
        let out = std::path::absolute(path)?;
        let mut staged = NamedTempFile::new_in(
            out.parent()
                .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?,
        )?;
        let mut assembly = Assembly::new()?;
        assembly.append(self, ranges, &cancelled)?;
        for path in attachments {
            check(&cancelled)?;
            let (snapshot, _) = crate::file_snapshot::capture_with_check(
                crate::external::open_regular(path)?,
                || check(&cancelled),
                None,
            )?;
            let source = TextDocument::open(snapshot.path())?;
            assembly.append(&source, &[1..=source.count], &cancelled)?;
        }
        check(&cancelled)?;
        assembly.output.write_copy(staged.as_file_mut())?;
        assembly.write_document_metadata(staged.as_file_mut(), &cancelled)?;
        staged.as_file().sync_all()?;
        let saved = TextDocument::open(staged.path())?;
        if saved.count != assembly.pages.len() || saved.bookmarks()? != assembly.bookmarks {
            return Err(io::Error::other(crate::i18n::tr(
                "输出 PDF 的页数或书签目标发生变化",
            )));
        }
        for (i, expected) in assembly.pages.iter().enumerate() {
            check(&cancelled)?;
            if !expected.structure.is_empty()
                && saved.read_page(i + 1, |page| structure::read(page, &cancelled))?
                    != expected.structure
            {
                return Err(io::Error::other(crate::ui_format!(
                    "第 {} 页的结构文字未能完整保存",
                    "Structure text on page {} was not fully preserved",
                    i + 1
                )));
            }
            if saved.page_info(i + 1)? != expected.info || saved.marks(i + 1)? != expected.marks {
                return Err(io::Error::other(crate::ui_format!(
                    "第 {} 页的尺寸、批注或链接未能完整保存",
                    "Dimensions, annotations or links on page {} were not fully preserved",
                    i + 1
                )));
            }
        }
        drop(saved);
        check(&cancelled)?;
        staged.persist_noclobber(out)?;
        Ok(assembly.pages.len())
    }
}
impl Assembly {
    fn new() -> io::Result<Self> {
        let _lock = engine();
        let raw = NonNull::new(unsafe { FPDF_CreateNewDocument() })
            .ok_or_else(|| io::Error::other(crate::i18n::tr("无法创建 PDF")))?;
        Ok(Self {
            output: TextDocument {
                raw,
                _source: None,
                count: 0,
                copyable: true,
            },
            pages: vec![],
            bookmarks: vec![],
        })
    }
    fn append(
        &mut self,
        source: &TextDocument,
        ranges: &[RangeInclusive<usize>],
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<()> {
        check(cancelled)?;
        let plan = crate::pdf_plan::PagePlan::new(ranges, source.count)?;
        if !source.copyable || !source.allows_page_edits() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::i18n::tr("此 PDF 限制页面提取"),
            ));
        }
        let offset = self.pages.len();
        let total = offset
            .checked_add(plan.count)
            .filter(|&n| n <= c_int::MAX as usize)
            .ok_or_else(|| io::Error::other(crate::i18n::tr("总页数过大")))?;
        let mut removals = vec![];
        for page in plan.pages() {
            check(cancelled)?;
            let mut info = source.page_info(page)?;
            if info.types.contains(&20) {
                return Err(io::Error::other(crate::i18n::tr(
                    "所选页面含交互表单，暂时无法保留字段关系",
                )));
            }
            let mut dropped = vec![];
            let mut retained = vec![];
            for (index, target) in info.links {
                if let Some(mapped) = target.mapped(&plan, offset) {
                    retained.push((index - dropped.len(), mapped));
                } else {
                    dropped.push(index);
                }
            }
            for &index in dropped.iter().rev() {
                info.types.remove(index);
            }
            info.links = retained;
            removals.push(dropped);
            self.pages.push(Expected {
                info,
                marks: source.marks(page)?,
                structure: source.read_page(page, |p| structure::read(p, cancelled))?,
            });
        }
        let first_bookmark = self.bookmarks.len();
        let mut depth_for_children = vec![0];
        for mut entry in source.bookmarks()? {
            check(cancelled)?;
            depth_for_children.truncate(entry.depth + 1);
            let depth = *depth_for_children
                .last()
                .ok_or_else(|| io::Error::other(crate::i18n::tr("PDF 目录层级无效")))?;
            if let Some(target) = entry.target.mapped(&plan, offset) {
                if matches!(target, Target::Other(_) | Target::UnknownView(_)) {
                    return Err(io::Error::other(crate::i18n::tr(
                        "此 PDF 含暂时无法保留的书签动作",
                    )));
                }
                entry.depth = depth;
                entry.target = target;
                self.bookmarks.push(entry);
                depth_for_children.push(depth + 1);
            } else {
                depth_for_children.push(depth);
            }
        }
        // A leaf created by a range selection has no collapsed state.
        for i in first_bookmark..self.bookmarks.len() {
            if self.bookmarks[i].collapsed
                && self
                    .bookmarks
                    .get(i + 1)
                    .is_none_or(|b| b.depth <= self.bookmarks[i].depth)
            {
                self.bookmarks[i].collapsed = false;
            }
        }
        let indices: Vec<_> = plan.pages().map(|p| (p - 1) as c_int).collect();
        {
            let _lock = engine();
            if unsafe {
                FPDF_ImportPagesByIndex(
                    self.output.raw.as_ptr(),
                    source.raw.as_ptr(),
                    indices.as_ptr(),
                    indices.len() as c_ulong,
                    offset as c_int,
                )
            } == 0
            {
                return Err(io::Error::other(crate::i18n::tr("无法导入所选 PDF 页面")));
            }
        }
        self.output.count = total;
        for (i, indices) in removals.iter().enumerate() {
            check(cancelled)?;
            if indices.is_empty() {
                continue;
            }
            self.output.read_page(offset + i + 1, |p| {
                for &index in indices.iter().rev() {
                    let annot = Handle::new(
                        unsafe { FPDFPage_GetAnnot(p, index as c_int) },
                        FPDFPage_CloseAnnot,
                    )?;
                    if unsafe { FPDFAnnot_GetSubtype(annot.raw()) } != 2
                        || unsafe { FPDFPage_RemoveAnnot(p, index as c_int) } == 0
                    {
                        return Err(io::Error::other(crate::i18n::tr(
                            "无法移除指向未选页面的链接",
                        )));
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    fn write_document_metadata(
        &self,
        file: &mut File,
        cancelled: &impl Fn() -> bool,
    ) -> io::Result<()> {
        let tagged = self.pages.iter().any(|p| !p.structure.is_empty());
        if !tagged
            && self.bookmarks.is_empty()
            && !self
                .pages
                .iter()
                .any(|p| p.info.links.iter().any(|(_, t)| t.page().is_some()))
        {
            return Ok(());
        }
        let mut objects = Objects::open(file)?;
        let pages = objects.pages(cancelled)?;
        if pages.len() != self.pages.len() {
            return Err(io::Error::other(crate::i18n::tr("导出页面树发生变化")));
        }
        for (&id, page) in pages.iter().zip(&self.pages) {
            check(cancelled)?;
            let mut local = page
                .info
                .links
                .iter()
                .filter(|(_, t)| t.page().is_some())
                .peekable();
            if local.peek().is_none() {
                continue;
            }
            let mut page = objects.read(id)?;
            let field = page.get(b"Annots")?;
            let Value::Array(mut annots) = objects.resolve(field)? else {
                return Err(io::Error::other(crate::i18n::tr("PDF 批注列表无效")));
            };
            for (index, target) in local {
                let entry = annots
                    .get_mut(*index)
                    .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少页内链接")))?;
                let mut link = objects.resolve(entry)?;
                if !matches!(link.get(b"Subtype")?,Value::Atom(t) if t==b"/Link") {
                    return Err(io::Error::other(crate::i18n::tr("页内链接类型发生变化")));
                }
                link.remove(b"A")?;
                link.set(b"Dest", destination(target, &pages)?)?;
                if let Value::Ref(n) = entry {
                    objects.replace(*n, link);
                } else {
                    *entry = link;
                }
            }
            if let Value::Ref(array) = field {
                objects.replace(*array, Value::Array(annots));
            } else {
                page.set(b"Annots", Value::Array(annots))?;
                objects.replace(id, page);
            }
        }
        if !self.bookmarks.is_empty() {
            write_bookmarks(&mut objects, &pages, &self.bookmarks, cancelled)?;
        }
        if tagged {
            structure::write(
                &mut objects,
                pages
                    .iter()
                    .copied()
                    .zip(self.pages.iter().map(|p| p.structure.as_slice())),
                cancelled,
            )?;
        }
        objects.finish(cancelled)
    }
}
fn destination(target: &Target, pages: &[u32]) -> io::Result<Value> {
    let Target::Page { number, view } = target else {
        return Err(io::Error::other(crate::i18n::tr("缺少书签目标")));
    };
    let id = pages
        .get(number - 1)
        .ok_or_else(|| io::Error::other(crate::i18n::tr("目标页码超出范围")))?;
    let mut values = vec![Value::Ref(*id)];
    values.extend(view.split_ascii_whitespace().map(Value::atom));
    Ok(Value::Array(values))
}
pub(super) fn hex(bytes: impl IntoIterator<Item = u8>) -> Value {
    let mut encoded = vec![b'<'];
    for byte in bytes {
        write!(encoded, "{byte:02X}").unwrap();
    }
    encoded.push(b'>');
    Value::Atom(encoded)
}
#[derive(Default)]
struct Node {
    parent: usize,
    first: Option<usize>,
    last: Option<usize>,
    prev: Option<usize>,
    next: Option<usize>,
    descendants: usize,
}
fn write_bookmarks(
    objects: &mut Objects<'_>,
    pages: &[u32],
    bookmarks: &[Bookmark],
    cancelled: &impl Fn() -> bool,
) -> io::Result<()> {
    let mut ids = vec![objects.allocate()?];
    let mut nodes = vec![Node::default()];
    let mut parents = vec![0];
    for b in bookmarks {
        check(cancelled)?;
        parents.truncate(b.depth + 1);
        let &parent = parents
            .last()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("目录层级无效")))?;
        let index = nodes.len();
        let prev = nodes[parent].last.replace(index);
        nodes[parent].first.get_or_insert(index);
        if let Some(sibling) = prev {
            nodes[sibling].next = Some(index);
        }
        nodes.push(Node {
            parent,
            prev,
            ..Default::default()
        });
        ids.push(objects.allocate()?);
        parents.push(index);
    }
    for i in (1..nodes.len()).rev() {
        let subtree = if bookmarks[i - 1].collapsed {
            1
        } else {
            nodes[i].descendants + 1
        };
        let parent = nodes[i].parent;
        nodes[parent].descendants += subtree;
    }
    for (index, node) in nodes.iter().enumerate() {
        check(cancelled)?;
        let mut value = Value::dict();
        if index == 0 {
            value.set(b"Type", Value::atom("/Outlines"))?;
        } else {
            let b = &bookmarks[index - 1];
            value.set(
                b"Title",
                hex(std::iter::once(0xfeff)
                    .chain(b.title.encode_utf16())
                    .flat_map(u16::to_be_bytes)),
            )?;
            value.set(b"Parent", Value::Ref(ids[node.parent]))?;
            if b.color != [0.; 3] {
                if !b
                    .color
                    .iter()
                    .all(|c| c.is_finite() && (0.0..=1.0).contains(c))
                {
                    return Err(io::Error::other(crate::i18n::tr("书签颜色无效")));
                }
                value.set(
                    b"C",
                    Value::Array(b.color.iter().map(|n| Value::atom(n.to_string())).collect()),
                )?;
            }
            match &b.target {
                Target::Page { .. } => value.set(b"Dest", destination(&b.target, pages)?)?,
                Target::Uri(uri) => {
                    let mut action = Value::dict();
                    action.set(b"S", Value::atom("/URI"))?;
                    action.set(b"URI", hex(uri.iter().copied()))?;
                    value.set(b"A", action)?;
                }
                Target::None => {}
                _ => return Err(io::Error::other(crate::i18n::tr("无法保留书签动作"))),
            }
        }
        for (key, id) in [
            (b"First".as_slice(), node.first),
            (b"Last", node.last),
            (b"Prev", node.prev),
            (b"Next", node.next),
        ] {
            if let Some(n) = id {
                value.set(key, Value::Ref(ids[n]))?;
            }
        }
        if node.descendants > 0 {
            let count = if index != 0 && bookmarks[index - 1].collapsed {
                format!("-{}", node.descendants)
            } else {
                node.descendants.to_string()
            };
            value.set(b"Count", Value::atom(count))?;
        }
        objects.replace(ids[index], value);
    }
    let root = objects.root()?;
    let mut catalog = objects.read(root)?;
    catalog.set(b"Outlines", Value::Ref(ids[0]))?;
    objects.replace(root, catalog);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdfium_text::{annotations::MarkEdit, page_edits::PageEdits};
    use std::{cell::Cell, fs};
    #[test]
    fn selected_pages_and_repeated_attachments_keep_their_own_destinations() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let original = tmp.path().join("合同 含附件.pdf");
        fs::write(
            &original,
            include_bytes!("../../tests/fixtures/page-review.pdf"),
        )?;
        let mut source = TextDocument::open(&original)?;
        let mut edits = PageEdits::default();
        edits.rotate(2, 3, false)?;
        edits.move_page(2, 1, 3)?;
        let mark = source.search("215.00", 1, || false)?.hits.remove(0);
        edits.mark(2, 3, MarkEdit::highlight(mark, "报价已复核"))?;
        source.apply_pages(&edits)?;
        let title = tmp.path().join("条款.pdf");
        source.export_pages(2..=2, &[], &title, || false)?;
        let split = TextDocument::open(&title)?;
        assert_eq!(split.count, 1);
        assert!(split.page_info(1)?.links.is_empty());
        assert_eq!(
            split
                .outline()?
                .iter()
                .map(|b| (&*b.title, b.depth, b.page))
                .collect::<Vec<_>>(),
            [("Contract", 0, Some(1))]
        );
        let dest = tmp.path().join("二份附件合订.pdf");
        assert_eq!(
            source.export_pages(1..=1, &[original.clone(), original.clone()], &dest, || {
                false
            })?,
            7
        );
        let merged = TextDocument::open(&dest)?;
        let expected = [
            ("Revisions", 0, Some(1)),
            ("Contract", 0, Some(2)),
            ("Revisions", 1, Some(3)),
            ("Scanned appendix", 0, Some(4)),
            ("Contract", 0, Some(5)),
            ("Revisions", 1, Some(6)),
            ("Scanned appendix", 0, Some(7)),
        ];
        assert_eq!(
            merged
                .outline()?
                .iter()
                .map(|b| (&*b.title, b.depth, b.page))
                .collect::<Vec<_>>(),
            expected
        );
        for (from, to) in [(2, 4), (5, 7)] {
            assert_eq!(merged.page_info(from)?.links[0].1.page(), Some(to));
        }
        assert_eq!(merged.marks(1)?[0].contents, "报价已复核");
        assert_eq!(merged.marks(7)?[0].contents, "扫描附件备注");
        #[cfg(target_os = "macos")]
        {
            let pdfkit = crate::PdfDocument::open(&dest)?;
            assert_eq!(pdfkit.outline()?, merged.outline()?);
            assert_eq!(pdfkit.annotations(1)?, merged.marks(1)?);
            let bitmap = pdfkit.render(1, 280, None)?;
            assert_eq!((bitmap.width, bitmap.height), (280, 170));
            let xml = tmp.path().join("out.xml");
            assert!(
                std::process::Command::new("pdftohtml")
                    .args(["-q", "-i", "-xml"])
                    .arg(&dest)
                    .arg(&xml)
                    .status()?
                    .success()
            );
            let text = fs::read_to_string(xml)?;
            assert!(
                text.contains("#4\">Contract One</a>") && text.contains("#7\">Contract One</a>"),
                "{text}"
            );
        }
        assert_eq!(
            fs::read(&original)?,
            include_bytes!("../../tests/fixtures/page-review.pdf")
        );
        Ok(())
    }
    #[test]
    fn navigation_keeps_unicode_titles_external_urls_and_partial_zoom_destinations()
    -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = std::env::var_os("DOCONE_QA_ASSEMBLY_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| tmp.path().into());
        let input = root.join("导航样本.pdf");
        fs::write(
            &input,
            include_bytes!("../../tests/fixtures/delivery-navigation.pdf"),
        )?;
        let doc = TextDocument::open(&input)?;
        let selected = root.join("报价与附件.pdf");
        doc.export_pages(2..=3, std::slice::from_ref(&input), &selected, || false)?;
        let result = TextDocument::open(&selected)?;
        let uri = Target::Uri(b"https://example.invalid/quote?rev=2".to_vec());
        let rectangle = |number| Target::Page {
            number,
            view: "/FitR 5 10 100 120".into(),
        };
        let zoom = |number| Target::Page {
            number,
            view: "/XYZ null 145.25 1.25".into(),
        };
        assert_eq!(
            result.page_info(1)?.links,
            [(0, uri.clone()), (1, rectangle(2)), (2, rectangle(2))]
        );
        assert_eq!(
            result.page_info(4)?.links,
            [
                (0, zoom(3)),
                (1, uri.clone()),
                (2, rectangle(5)),
                (3, rectangle(5))
            ]
        );
        let outline = result.bookmarks()?;
        assert!(
            outline
                .iter()
                .any(|b| b.title == "报价附件" && b.collapsed && b.color == [0.25, 0.5, 0.75])
        );
        assert_eq!(outline.iter().filter(|b| b.target == uri).count(), 2);
        assert!(
            outline
                .iter()
                .any(|b| b.title == "合同（修订）" && b.target == zoom(3))
        );
        assert!(
            outline
                .iter()
                .any(|b| b.title == "扫描图" && b.depth == 1 && b.target == rectangle(2))
        );
        assert!(
            outline
                .iter()
                .any(|b| b.title == "扫描图" && b.depth == 1 && b.target == rectangle(5))
        );
        Ok(())
    }
    #[test]
    fn cancellation_permissions_and_form_widgets_leave_no_partial_pdf() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let form = tmp.path().join("审批.pdf");
        fs::write(
            &form,
            include_bytes!("../../tests/fixtures/review-form.pdf"),
        )?;
        let source = TextDocument::open(&form)?;
        let out = tmp.path().join("交付.pdf");
        assert!(
            source
                .export_pages(1..=1, &[], &out, || false)
                .unwrap_err()
                .to_string()
                .contains("表单")
        );
        let denied = tmp.path().join("保护.pdf");
        fs::write(
            &denied,
            include_bytes!("../../tests/fixtures/text-no-copy.pdf"),
        )?;
        assert_eq!(
            source
                .export_pages(2..=2, &[denied], &out, || false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(source.export_pages(2..=3, &[], &out, || false).is_err());
        let calls = Cell::new(0);
        assert_eq!(
            source
                .export_pages(2..=2, &[], &out, || {
                    calls.set(calls.get() + 1);
                    calls.get() > 4
                })
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert!(!out.exists());
        assert_eq!(source.export_pages(2..=2, &[], &out, || false)?, 1);
        let bytes = fs::read(&out)?;
        assert!(source.export_pages(2..=2, &[], &out, || false).is_err());
        assert_eq!(fs::read(out)?, bytes);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn split_and_merge_keep_only_the_selected_pages_logical_text() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let input = tmp.path().join("原件.pdf");
    std::fs::write(
        &input,
        include_bytes!("../../tests/fixtures/tagged-flags.pdf"),
    )?;
    let source = TextDocument::open(&input)?;
    let merged_path = tmp.path().join("重复附件.pdf");
    source.export_pages(2..=3, &[input.clone(), input.clone()], &merged_path, || {
        false
    })?;
    let merged = TextDocument::open(&merged_path)?;
    let selection = tmp.path().join("再拆分.pdf");
    merged.export_pages(2..=4, &[], &selection, || false)?;
    let split = TextDocument::open(&selection)?;
    for (name, doc, order) in [
        ("合并", &merged, vec![2, 3, 1, 2, 3, 4, 1, 2, 3, 4]),
        ("拆分", &split, vec![3, 1, 2]),
    ] {
        for (n, &p) in order.iter().enumerate() {
            assert_eq!(
                source.read_page(p, |pg| structure::read(pg, &|| false))?,
                doc.read_page(n + 1, |pg| structure::read(pg, &|| false))?
            );
            let before = tmp.path().join(format!("{name}-原-{n}.txt"));
            let after = tmp.path().join(format!("{name}-新-{n}.txt"));
            source.export(p..=p, &before, || false)?;
            doc.export(n + 1..=n + 1, &after, || false)?;
            assert_eq!(std::fs::read(before)?, std::fs::read(after)?);
        }
        for q in ["🇨🇳", "🇳🇨", "🏳️‍🌈", "👍🏽", "4102"] {
            let original = source.search(q, 32, || false)?.hits;
            let hits = doc.search(q, 32, || false)?.hits;
            for (n, &p) in order.iter().enumerate() {
                let expected: Vec<_> = original
                    .iter()
                    .filter(|h| h.page == p)
                    .map(|h| &h.rectangles)
                    .collect();
                let actual: Vec<_> = hits
                    .iter()
                    .filter(|h| h.page == n + 1)
                    .map(|h| &h.rectangles)
                    .collect();
                assert_eq!(expected, actual, "{name} 第 {} 页 {q}", n + 1);
            }
        }
    }
    Ok(())
}

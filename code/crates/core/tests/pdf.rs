#![cfg(target_os = "macos")]
use std::{fs, io, path::Path, process::Command};
use tempfile::tempdir;
use titora_core::{PdfDocument, Workbook, WorkspaceFile};
const FIXTURE: &[u8] = include_bytes!("fixtures/reader.pdf");

#[test]
fn opens_from_workspace_and_searches_the_opened_revision() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("附件.PDF");
    fs::write(&path, FIXTURE).unwrap();
    let (mut file, _) = WorkspaceFile::open(&path).unwrap();
    let WorkspaceFile::Pdf(doc) = &file else {
        panic!("PDF expected")
    };
    assert_eq!(doc.page_count(), 3);
    fs::write(&path, b"external update").unwrap();
    let result = doc.search("total", 8, || false).unwrap();
    assert_eq!(
        result.hits.iter().map(|h| h.page).collect::<Vec<_>>(),
        [1, 2, 2]
    );
    assert_eq!(result.pages_without_text, 1);
    assert!(!result.truncated);
    assert!(doc.search("tOtAl", 1, || false).unwrap().truncated);
    assert_eq!(
        doc.search("term", 5, || true).err().unwrap().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(doc.render(0, 600, None).is_err() && doc.render(4, 600, None).is_err());
    let out = dir.path().join("文字.txt");
    assert_eq!(doc.export_text(2..=3, &out).unwrap(), 1);
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.contains("215.00") && text.ends_with("\n\u{c}\n") && !text.contains("Contract"));
    assert!(doc.export_text(1..=1, &out).is_err());
    let empty = dir.path().join("扫描.txt");
    assert!(doc.export_text(3..=3, &empty).is_err());
    assert!(!empty.exists());
    let copy = dir.path().join("归档.pdf");
    file.save_as(&copy, "").unwrap();
    assert_eq!(fs::read(&copy).unwrap(), FIXTURE);
    assert_eq!(fs::read(path).unwrap(), b"external update");
    assert!(file.save_as(&copy, "").is_err());
}

#[test]
fn searches_chinese_in_a_real_two_page_quotation() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("报价.xlsx");
    let pdf = dir.path().join("交付.pdf");
    fs::write(&src, include_bytes!("fixtures/print-quote.xlsx")).unwrap();
    let mut book = Workbook::open(&src).unwrap();
    book.set_number(0, "E4", 3.).unwrap();
    assert_eq!(book.export_sheet_pdf(0, &pdf).unwrap(), 2);
    let doc = PdfDocument::open(&pdf).unwrap();
    assert_eq!(
        doc.search("华东项目服务报价", 8, || false)
            .unwrap()
            .hits
            .iter()
            .map(|h| h.page)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let sum = doc.search("9,450.75", 8, || false).unwrap();
    assert_eq!(sum.hits.len(), 1);
    assert_eq!(sum.hits[0].page, 2);
    let out = dir.path().join("合计.txt");
    doc.export_text(2..=2, &out).unwrap();
    assert!(fs::read_to_string(out).unwrap().contains("9,450.75"));
}

#[test]
#[ignore = "compares page bitmap and highlighted glyph locations with Poppler and Pillow"]
fn renders_crop_rotation_and_highlights_only_the_selected_occurrence() {
    let temp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_PDF_READ_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| temp.path().into());
    let src = dir.join("reader.pdf");
    fs::write(&src, FIXTURE).unwrap();
    let doc = PdfDocument::open(&src).unwrap();
    let matches = doc.search("total", 8, || false).unwrap();
    for page in 1..=3 {
        let base = doc.render(page, 640, None).unwrap();
        assert_eq!(base.has_text, page != 3);
        assert_eq!(base.width > base.height, page != 2);
        fs::write(dir.join(format!("read-{page}.png")), base.png).unwrap();
    }
    for (i, h) in matches.hits.iter().enumerate() {
        let marked = doc.render(h.page, 640, Some(*h)).unwrap();
        fs::write(dir.join(format!("hit-{i}.png")), marked.png).unwrap();
    }
    for p in 1..=3 {
        // Poppler scales on the media box before cropping. Resize to the reader's
        // crop-box pixels in the comparison below.
        let status = Command::new("pdftoppm")
            .args([
                "-cropbox",
                "-r",
                "144",
                "-png",
                "-singlefile",
                "-f",
                &p.to_string(),
                "-l",
                &p.to_string(),
            ])
            .arg(&src)
            .arg(dir.join(format!("ref-{p}")))
            .status()
            .unwrap();
        assert!(status.success());
    }
    let script = r#"from PIL import Image,ImageChops,ImageStat
from pathlib import Path
import sys
p=Path(sys.argv[1])
def rgb(name): return Image.open(p/name).convert('RGB')
for n in [1,2,3]:
    image=rgb(f'read-{n}.png')
    ref=rgb(f'ref-{n}.png').resize(image.size)
    assert sum(ImageStat.Stat(ImageChops.difference(ref,image)).mean)/3<5, (n,image.size)
    # Colored registration marks locate the content even on a rotated crop box.
    def marker(im):
        mask=Image.new('1',im.size)
        mask.putdata([max(v)-min(v)>60 for v in im.getdata()])
        return mask.getbbox()
    a,b=marker(image),marker(ref)
    assert a and b and max(abs(x-y) for x,y in zip(a,b))<=4,(n,a,b)
boxes=[]
for i,n in enumerate([1,2,2]):
    base=rgb(f'read-{n}.png'); hi=rgb(f'hit-{i}.png')
    box=ImageChops.difference(base,hi).getbbox()
    assert box, (i,'no highlight')
    ink=base.crop(box).convert('L').point(lambda v: 255 if v<100 else 0)
    assert ink.histogram()[255]>25, (i,box,'highlight misses text')
    boxes.append(box)
assert boxes[1][2]<boxes[2][0] or boxes[2][2]<boxes[1][0],boxes
"#;
    let out = Command::new("python3")
        .args(["-c", script])
        .arg(Path::new(&dir))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn local_outline_and_saved_reading_position_survive_a_restart() {
    use titora_core::{SavedTab, Session};
    let dir = tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("合同.pdf");
    fs::write(&path, FIXTURE).unwrap();
    let session = Session {
        tabs: vec![SavedTab {
            path: path.clone(),
            draft: None,
            text_position: None,
            grid: None,
        }],
        active: Some(0),
        pinned: Some(0),
        preview: true,
        pdf_pages: [(path.clone(), 2)].into(),
        ..Default::default()
    };
    session.save(dir.path()).unwrap();
    let saved = Session::load(dir.path()).unwrap();
    let mut restored = saved.restore_tabs(None);
    assert!(restored.warnings.is_empty());
    assert_eq!((restored.active, restored.pinned), (Some(0), Some(0)));
    let WorkspaceFile::Pdf(document) = restored.tabs.pop().unwrap().document else {
        panic!("PDF expected")
    };
    let entries = document.outline().unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|e| (e.title.as_str(), e.depth, e.page))
            .collect::<Vec<_>>(),
        [
            ("Contract", 0, Some(1)),
            ("Revisions", 1, Some(2)),
            ("Scanned appendix", 0, Some(3))
        ]
    );
    assert_eq!(saved.pdf_pages[document.path()], entries[1].page.unwrap());
}

#[test]
fn saves_standard_annotations_and_recovers_pending_edits_after_an_external_change() {
    use titora_core::{DraftStore, PagePoint, Session};
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let src = dir.join("附件.pdf");
    let copy = dir.join("审阅.pdf");
    fs::write(&src, FIXTURE).unwrap();
    let mut doc = PdfDocument::open(&src).unwrap();
    assert!(doc.allows_annotations());
    let hit = doc.search("total", 8, || false).unwrap().hits[2];
    doc.add_highlight(hit, "复核金额").unwrap();
    let store = DraftStore::new(dir.join("恢复")).unwrap();
    let draft = store.checkpoint_pdf(None, &doc).unwrap();
    doc.add_note(3, PagePoint { x: 0.25, y: 0.6 }, "扫描附件备注")
        .unwrap();
    store.checkpoint_pdf(Some(&draft), &doc).unwrap();
    assert_eq!(fs::read(draft.with_extension("pdfbase")).unwrap(), FIXTURE);
    assert_eq!(fs::read(&src).unwrap(), FIXTURE);
    let ann = doc.annotations(2).unwrap();
    assert_eq!(ann.len(), 1);
    assert!(ann[0].highlight && !ann[0].locked);
    fs::write(&src, b"external revision").unwrap();
    let restored = Session::default().restore_tabs(Some(&store));
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let mut file = restored.tabs.into_iter().next().unwrap().document;
    assert!(file.save("").is_err());
    assert_eq!(fs::read(&src).unwrap(), b"external revision");
    file.save_as(&copy, "").unwrap();
    let (mut reopened, _) = WorkspaceFile::open(&copy).unwrap();
    let WorkspaceFile::Pdf(doc) = &mut reopened else {
        panic!()
    };
    assert!(!doc.has_changes());
    assert_eq!(doc.annotations(2).unwrap()[0].contents, "复核金额");
    let note = &doc.annotations(3).unwrap()[0];
    assert!(!note.highlight && note.contents == "扫描附件备注");
    assert_eq!(doc.outline().unwrap().len(), 3);
    assert_eq!(doc.search("total", 8, || false).unwrap().hits.len(), 3);
    doc.remove_annotation(2, 0).unwrap();
    assert!(doc.undo_annotation());
    assert!(!doc.has_changes());
    doc.set_annotation_text(2, 0, "金额已核对").unwrap();
    doc.remove_annotation(3, 0).unwrap();
    reopened.save("").unwrap();
    let saved = PdfDocument::open(&copy).unwrap();
    assert_eq!(saved.annotations(2).unwrap()[0].contents, "金额已核对");
    assert!(saved.annotations(3).unwrap().is_empty());
    DraftStore::remove(&draft).unwrap();
    assert!(store.entries().unwrap().is_empty() && !draft.with_extension("pdfbase").exists());
}

#[test]
#[ignore = "requires Poppler GLib, pdftoppm and Pillow"]
fn poppler_reopens_chinese_annotations_at_the_selected_locations() {
    use titora_core::PagePoint;
    let temp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_PDF_ANNOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| temp.path().into());
    let src = dir.join("original.pdf");
    let out = dir.join("annotated.pdf");
    fs::write(&src, FIXTURE).unwrap();
    let mut doc = PdfDocument::open(&src).unwrap();
    let hit = doc.search("total", 8, || false).unwrap().hits[2];
    for (name, mark) in [("base.png", None), ("selection.png", Some(hit))] {
        fs::write(dir.join(name), doc.render(2, 640, mark).unwrap().png).unwrap();
    }
    // The second "Total" runs downward after applying the crop and page rotation.
    let drag = doc
        .select_text(
            2,
            PagePoint { x: 0.48, y: 0.165 },
            PagePoint { x: 0.48, y: 0.282 },
        )
        .unwrap();
    assert_eq!(drag, hit);
    doc.add_highlight(drag, "金额待核对").unwrap();
    doc.add_note(3, PagePoint { x: 0.25, y: 0.6 }, "扫描附件备注")
        .unwrap();
    fs::write(dir.join("edit.png"), doc.render(2, 640, None).unwrap().png).unwrap();
    doc.save_as(&out).unwrap();
    for (name, path) in [("source", &src), ("output", &out)] {
        assert!(
            Command::new("pdftoppm")
                .args(["-cropbox", "-r", "144", "-png", "-f", "2", "-l", "3"])
                .arg(path)
                .arg(dir.join(name))
                .status()
                .unwrap()
                .success()
        );
    }
    let script = include_str!("fixtures/check_pdf_annotations.py");
    let output = Command::new("python3")
        .args(["-c", script])
        .arg(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn preserves_an_original_with_a_nested_signature_field() {
    use titora_core::PagePoint;
    let tmp = tempdir().unwrap();
    let bytes = revise_object(
        1,
        "<< /Type /Catalog /Pages 2 0 R /Outlines 11 0 R /AcroForm << /Fields [ << /T (Approval) /Kids [ << /FT /Sig /T (Sign) >> ] >> ] >> >>",
    );
    let source = tmp.path().join("签名字段.pdf");
    fs::write(&source, &bytes).unwrap();
    let mut doc = PdfDocument::open(&source).unwrap();
    assert!(!doc.allows_annotations());
    assert!(!doc.allows_page_management());
    assert!(doc.rotate_page(1, true).is_err());
    let extracted = tmp.path().join("extract.pdf");
    assert_eq!(
        doc.export_pages(1..=1, &[], &extracted).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(!extracted.exists());
    assert_eq!(
        doc.add_note(1, PagePoint { x: 0.5, y: 0.5 }, "注")
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    let copy = tmp.path().join("归档.pdf");
    doc.save_as(&copy).unwrap();
    assert_eq!(fs::read(copy).unwrap(), bytes);
}

fn revise_object(number: usize, dictionary: &str) -> Vec<u8> {
    use std::io::Write;
    let mut bytes = FIXTURE.to_vec();
    let object = bytes.len();
    writeln!(bytes, "{number} 0 obj\n{dictionary}\nendobj").unwrap();
    let tail = String::from_utf8_lossy(FIXTURE);
    let prev = tail
        .rsplit_once("startxref")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    let xref = bytes.len();
    writeln!(bytes,"xref\n{number} 1\n{object:010} 00000 n \ntrailer\n<< /Size 15 /Root 1 0 R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF").unwrap();
    bytes
}
fn annotated_contract(dir: &Path) -> PdfDocument {
    use titora_core::PagePoint;
    let path = dir.join("contract.pdf");
    // The contract title has an internal link to its scanned appendix on page three.
    let bytes = revise_object(
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 320 240] /Resources << /Font << /F1 9 0 R >> >> /Contents 4 0 R /Annots [ << /Type /Annot /Subtype /Link /Rect [35 169 137 188] /Border [0 0 0] /A << /S /GoTo /D [7 0 R /Fit] >> >> ] >>",
    );
    fs::write(&path, bytes).unwrap();
    let mut doc = PdfDocument::open(&path).unwrap();
    let hit = doc.search("Total", 4, || false).unwrap().hits[2];
    doc.add_highlight(hit, "复核金额").unwrap();
    doc.add_note(3, PagePoint { x: 0.25, y: 0.6 }, "扫描附件备注")
        .unwrap();
    doc.save().unwrap();
    doc
}

#[test]
fn page_edits_follow_the_same_sheet_through_moves_undo_recovery_and_save() {
    use titora_core::{DraftStore, PagePoint, Session};
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = annotated_contract(dir);
    assert!(doc.allows_page_management());
    assert!(doc.move_page(3, 4).is_err());
    doc.move_page(2, 2).unwrap();
    assert!(!doc.has_changes());
    let untouched = doc.clone();
    doc.rotate_page(2, false).unwrap();
    doc.move_page(2, 1).unwrap();
    doc.move_page(3, 2).unwrap();
    assert_eq!(
        doc.search("Total", 4, || false)
            .unwrap()
            .hits
            .iter()
            .map(|h| h.page)
            .collect::<Vec<_>>(),
        [1, 1, 3]
    );
    assert_eq!(
        doc.outline()
            .unwrap()
            .iter()
            .map(|e| e.page)
            .collect::<Vec<_>>(),
        [Some(3), Some(1), Some(2)]
    );
    assert_eq!(doc.annotations(1).unwrap()[0].contents, "复核金额");
    assert_eq!(doc.annotations(2).unwrap()[0].contents, "扫描附件备注");
    assert!(untouched.annotations(1).unwrap().is_empty());
    let drag = doc
        .select_text(
            1,
            PagePoint { x: 0.163, y: 0.52 },
            PagePoint { x: 0.282, y: 0.52 },
        )
        .unwrap();
    assert_eq!(drag, doc.search("Total", 4, || false).unwrap().hits[1]);
    doc.set_annotation_text(2, 0, "附件已核").unwrap();
    let text = dir.join("顺序.txt");
    doc.export_text(1..=3, &text).unwrap();
    let text = fs::read_to_string(text).unwrap();
    let pages: Vec<_> = text.split('\x0c').collect();
    assert!(
        pages[0].contains("215.00") && pages[1].trim().is_empty() && pages[2].contains("100.00")
    );
    let store = DraftStore::new(dir.join("drafts")).unwrap();
    store.checkpoint_pdf(None, &doc).unwrap();
    let mut tabs = Session::default().restore_tabs(Some(&store));
    assert!(tabs.warnings.is_empty(), "{:?}", tabs.warnings);
    let WorkspaceFile::Pdf(mut recovered) = tabs.tabs.pop().unwrap().document else {
        panic!()
    };
    assert_eq!(recovered.annotations(2).unwrap()[0].contents, "附件已核");
    assert_eq!(recovered.undo_edit(), Some(2));
    assert_eq!(recovered.undo_edit(), Some(3));
    assert_eq!(
        recovered.annotations(3).unwrap()[0].contents,
        "扫描附件备注"
    );
    let copy = dir.join("reviewed.pdf");
    doc.save_as(&copy).unwrap();
    let saved = PdfDocument::open(&copy).unwrap();
    assert_eq!(
        saved
            .outline()
            .unwrap()
            .iter()
            .map(|e| e.page)
            .collect::<Vec<_>>(),
        [Some(3), Some(1), Some(2)]
    );
    assert_eq!(saved.annotations(2).unwrap()[0].contents, "附件已核");
    assert_eq!(
        saved.search("Contract", 2, || false).unwrap().hits[0].page,
        3
    );
    assert!(saved.render(1, 400, None).unwrap().width > 300);
}

#[test]
#[ignore = "checks reordered PDF pages and outline destinations with Poppler and Pillow"]
fn poppler_checks_reordered_contract_pages_against_their_originals() {
    let tmp = tempdir().unwrap();
    let dir = std::env::var_os("DOCONE_QA_PDF_ORDER_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| tmp.path().into());
    let mut doc = annotated_contract(&dir);
    doc.rotate_page(2, false).unwrap();
    doc.move_page(2, 1).unwrap();
    doc.move_page(3, 2).unwrap();
    let out = dir.join("reordered.pdf");
    fs::write(
        dir.join("preview.png"),
        doc.render(1, 560, None).unwrap().png,
    )
    .unwrap();
    doc.export_pages(
        1..=2,
        &[dir.join("contract.pdf")],
        &dir.join("assembled.pdf"),
    )
    .unwrap();
    doc.export_ranges_cancellable(
        &[2..=2, 3..=3, 2..=2],
        &[],
        &dir.join("repeated.pdf"),
        || false,
    )
    .unwrap();
    doc.export_pages(3..=3, &[], &dir.join("title-only.pdf"))
        .unwrap();
    doc.save_as(&out).unwrap();
    for name in ["contract", "reordered", "assembled", "repeated"] {
        assert!(
            Command::new("pdftoppm")
                .args(["-r", "144", "-cropbox", "-png"])
                .arg(dir.join(format!("{name}.pdf")))
                .arg(dir.join(name))
                .status()
                .unwrap()
                .success()
        );
    }
    for name in [
        "contract",
        "reordered",
        "assembled",
        "title-only",
        "repeated",
    ] {
        assert!(
            Command::new("pdftohtml")
                .args(["-q", "-i", "-xml"])
                .arg(dir.join(format!("{name}.pdf")))
                .arg(dir.join(format!("{name}.xml")))
                .status()
                .unwrap()
                .success()
        );
    }
    let script = r#"from pathlib import Path
import sys, xml.etree.ElementTree as ET
from PIL import Image, ImageChops, ImageStat
p=Path(sys.argv[1])
def rgb(file): return Image.open(p/file).convert('RGB')
def compare(actual,expected,limit):
    assert actual.size==expected.size,(actual.size,expected.size)
    error=ImageStat.Stat(ImageChops.difference(actual,expected)).mean
    assert max(error)<limit,error
for new,old in enumerate([2,3,1],1):
    img=rgb(f'reordered-{new}.png')
    original=rgb(f'contract-{old}.png')
    if new==1:
        original=original.transpose(Image.Transpose.ROTATE_90)
        preview=rgb('preview.png')
        compare(preview,img.resize(preview.size),4)
    compare(img,original,1.5)
for new,(source,old) in enumerate([('reordered',1),('reordered',2),('contract',1),('contract',2),('contract',3)],1):
    compare(rgb(f'assembled-{new}.png'),rgb(f'{source}-{old}.png'),1.5)
for new,old in enumerate([3,1,3],1):
    compare(rgb(f'repeated-{new}.png'),rgb(f'contract-{old}.png'),1.5)
def inspect(name,destinations,link):
    root=ET.parse(p/f'{name}.xml')
    items=[(node.text,int(node.attrib['page'])) for node in root.iter('item')]
    assert items==destinations,(name,items)
    links=[int(a.attrib['href'].split('#')[-1]) for a in root.iter('a')]
    assert links==link,(name,links)
inspect('contract',[('Contract',1),('Revisions',2),('Scanned appendix',3)],[3])
inspect('reordered',[('Contract',3),('Revisions',1),('Scanned appendix',2)],[2])
inspect('assembled',[('Revisions',1),('Scanned appendix',2),('Contract',3),('Revisions',4),('Scanned appendix',5)],[5])
inspect('title-only',[('Contract',1)],[])
inspect('repeated',[('Contract',2),('Scanned appendix',1)],[1])
pages=ET.parse(p/'reordered.xml').findall('page')
text=[' '.join(page.itertext()) for page in pages]
assert '215.00' in text[0] and not text[1].strip() and '100.00' in text[2],text
"#;
    let output = Command::new("python3")
        .args(["-c", script])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn extracts_a_rotated_clause_and_merges_annotated_attachments_in_order() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = annotated_contract(dir);
    doc.rotate_page(2, false).unwrap();
    doc.move_page(2, 1).unwrap();
    doc.set_annotation_text(1, 0, "拆分时保留").unwrap();
    let split = dir.join("条款.pdf");
    assert_eq!(doc.export_pages(1..=1, &[], &split).unwrap(), 1);
    let clause = PdfDocument::open(&split).unwrap();
    assert_eq!(
        clause
            .outline()
            .unwrap()
            .iter()
            .map(|b| (&*b.title, b.depth, b.page))
            .collect::<Vec<_>>(),
        [("Revisions", 0, Some(1))]
    );
    assert_eq!(clause.annotations(1).unwrap()[0].contents, "拆分时保留");
    assert_eq!(clause.search("215.00", 4, || false).unwrap().hits.len(), 1);
    assert!(
        clause
            .search("Contract One", 4, || false)
            .unwrap()
            .hits
            .is_empty()
    );
    let merged = dir.join("合订本.pdf");
    assert_eq!(
        doc.export_pages(3..=3, &[split.clone(), doc.path().into()], &merged)
            .unwrap(),
        5
    );
    let mut book = PdfDocument::open(&merged).unwrap();
    let items = book.outline().unwrap();
    assert_eq!(
        items.iter().map(|b| b.page).collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3), Some(4), Some(5)]
    );
    for (page, contents) in [
        (1, "扫描附件备注"),
        (2, "拆分时保留"),
        (4, "复核金额"),
        (5, "扫描附件备注"),
    ] {
        assert_eq!(book.annotations(page).unwrap()[0].contents, contents);
    }
    book.set_annotation_text(2, 0, "新备注").unwrap();
    book.save().unwrap();
    assert_eq!(
        PdfDocument::open(&split).unwrap().annotations(1).unwrap()[0].contents,
        "拆分时保留"
    );
    let original = fs::read(&merged).unwrap();
    assert!(doc.export_pages(1..=1, &[], &merged).is_err());
    assert_eq!(fs::read(&merged).unwrap(), original);
    let bad = dir.join("failed.pdf");
    assert!(
        doc.export_pages(2..=2, &[dir.join("missing.pdf")], &bad)
            .is_err()
    );
    assert!(!bad.exists() && doc.has_changes());
    let calls = std::cell::Cell::new(0);
    let cancelled = doc.export_pages_cancellable(1..=3, &[], &bad, || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    });
    assert_eq!(cancelled.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert!(!bad.exists() && doc.has_changes());
}

#[test]
fn export_keeps_form_fields_out_of_incomplete_delivery_copies() {
    let tmp = tempdir().unwrap();
    // A selected widget needs its document-level field tree. Other pages may be extracted.
    let bytes = revise_object(
        7,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 320 240] /Resources << /XObject << /Im 10 0 R >> >> /Contents 8 0 R /Annots [ << /Type /Annot /Subtype /Widget /Rect [20 20 80 40] /FT /Tx /T (Name) /V (Alice) >> ] >>",
    );
    let path = tmp.path().join("form.pdf");
    fs::write(&path, &bytes).unwrap();
    let doc = PdfDocument::open(&path).unwrap();
    let output = tmp.path().join("selected.pdf");
    assert!(
        doc.export_pages(3..=3, &[], &output)
            .unwrap_err()
            .to_string()
            .contains("表单")
    );
    assert!(!output.exists());
    assert_eq!(doc.export_pages(1..=2, &[], &output).unwrap(), 2);
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn split_merge_and_resplit_preserve_legacy_flag_positions() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("原件.pdf");
    let original = include_bytes!("fixtures/tagged-flags.pdf");
    fs::write(&path, original)?;
    let mut source = PdfDocument::open(&path)?;
    let split = dir.path().join("节选.pdf");
    source.export_pages(2..=3, &[], &split)?;
    let mut selected = PdfDocument::open(&split)?;
    selected.add_note(1, titora_core::PagePoint { x: 0.8, y: 0.8 }, "验收坐标")?;
    source.move_page(3, 1)?;
    let merge = dir.path().join("合并.pdf");
    source.export_pages(1..=2, std::slice::from_ref(&split), &merge)?;
    let merged = PdfDocument::open(&merge)?;
    let twice = dir.path().join("再次拆分.pdf");
    selected.export_pages(1..=1, &[], &twice)?;
    let reopened = PdfDocument::open(&twice)?;
    assert!(
        reopened
            .annotations(1)?
            .iter()
            .any(|a| a.contents == "验收坐标")
    );
    for (doc, rainbows, country) in [
        (&selected, vec![1, 2, 2], vec![1]),
        (&merged, vec![1, 1, 3, 4, 4], vec![2, 3]),
        (&reopened, vec![1], vec![1]),
    ] {
        for (q, pages) in [("🏳️‍🌈", &rainbows), ("🇨🇳", &country), ("🇳🇨", &country)]
        {
            assert_eq!(
                &doc.search(q, 20, || false)?
                    .hits
                    .iter()
                    .map(|h| h.page)
                    .collect::<Vec<_>>(),
                pages,
                "{q}"
            );
        }
    }
    // Measure the actual highlighted pixels using the desktop renderer. A
    // matching hit count alone cannot distinguish the two reversed flags.
    fn center(doc: &PdfDocument, page: usize, query: &str) -> io::Result<f64> {
        let hit = doc
            .search(query, 10, || false)?
            .hits
            .into_iter()
            .find(|h| h.page == page)
            .unwrap();
        let image = |hit| -> io::Result<_> {
            let raster = doc.render(page, 792, hit)?;
            Ok(image::load_from_memory(&raster.png)
                .map_err(io::Error::other)?
                .into_rgb8())
        };
        let (plain, marked) = (image(None)?, image(Some(hit))?);
        let (mut sum, mut count) = (0u64, 0u64);
        for (x, y, px) in plain.enumerate_pixels() {
            if px != marked.get_pixel(x, y) {
                sum += u64::from(x);
                count += 1;
            }
        }
        assert!(count > 5, "{query}");
        Ok(sum as f64 / count as f64)
    }
    let original_reader = PdfDocument::open(&path)?;
    for query in ["🇳🇨", "🇨🇳", "🏳️‍🌈", "👍🏽"] {
        let expected = center(&original_reader, 2, query)?;
        for (doc, p) in [(&selected, 1), (&merged, 3), (&reopened, 1)] {
            let actual = center(doc, p, query)?;
            assert!(
                (expected - actual).abs() < 2.0,
                "{query}: {expected} vs {actual}"
            );
        }
    }
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn type1_text_survives_selection_merge_and_another_save() -> io::Result<()> {
    let dir = tempdir()?;
    let folder = dir.path();
    let original = include_bytes!("fixtures/type1-subset.pdf");
    let path = folder.join("合同.pdf");
    fs::write(&path, original)?;
    let mut doc = PdfDocument::open(&path)?;
    let page_text = |doc: &PdfDocument, page: usize| -> io::Result<String> {
        let tmp = tempdir()?;
        let out = tmp.path().join("正文.txt");
        doc.export_text(page..=page, &out)?;
        fs::read_to_string(out)
    };
    let expected = (1..=4)
        .map(|p| page_text(&doc, p))
        .collect::<io::Result<Vec<_>>>()?;
    assert!(expected[1].contains("Page 2") && expected[1].contains("plus"));
    let split = folder.join("节选.pdf");
    doc.export_pages(2..=3, &[], &split)?;
    let mut selected = PdfDocument::open(&split)?;
    let note = titora_core::PagePoint { x: 0.8, y: 0.7 };
    selected.add_note(1, note, "核对第二页")?;
    selected.save_as(&folder.join("批注.pdf"))?;
    let second = folder.join("再次节选.pdf");
    selected.export_pages(1..=1, &[], &second)?;
    let again = PdfDocument::open(&second)?;
    assert!(
        again
            .annotations(1)?
            .iter()
            .any(|a| a.contents == "核对第二页")
    );
    doc.move_page(3, 1)?;
    let merge = folder.join("合并.pdf");
    doc.export_pages(1..=2, &[split.clone(), split.clone()], &merge)?;
    let combined = PdfDocument::open(&merge)?;
    for (output, order) in [
        (PdfDocument::open(&split)?, vec![2, 3]),
        (selected, vec![2, 3]),
        (again, vec![2]),
        (combined, vec![3, 1, 2, 3, 2, 3]),
    ] {
        for (i, p) in order.into_iter().enumerate() {
            assert_eq!(
                page_text(&output, i + 1)?,
                expected[p - 1],
                "原第 {p} 页，输出第 {} 页",
                i + 1
            );
        }
    }
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn disjoint_pages_keep_independent_notes_and_first_destinations() {
    let tmp = tempdir().unwrap();
    let doc = annotated_contract(tmp.path());
    let path = tmp.path().join("ordered.pdf");
    let ranges = [3..=3, 1..=1, 3..=3];
    assert!(
        doc.export_ranges_cancellable(&ranges, &[], &path, || true)
            .is_err()
    );
    assert!(
        doc.export_ranges_cancellable(&[1..=1, 3..=4], &[], &path, || false)
            .is_err()
    );
    assert!(!path.exists());
    assert_eq!(
        doc.export_ranges_cancellable(&ranges, &[], &path, || false)
            .unwrap(),
        3
    );
    let mut copy = PdfDocument::open(&path).unwrap();
    assert_eq!(
        copy.outline()
            .unwrap()
            .iter()
            .map(|entry| entry.page)
            .collect::<Vec<_>>(),
        [Some(2), Some(1)]
    );
    assert_eq!(copy.annotations(1).unwrap()[0].contents, "扫描附件备注");
    copy.set_annotation_text(3, 0, "单独修改").unwrap();
    copy.save().unwrap();
    let copy = PdfDocument::open(&path).unwrap();
    assert_eq!(copy.annotations(1).unwrap()[0].contents, "扫描附件备注");
    assert_eq!(copy.annotations(3).unwrap()[0].contents, "单独修改");
}

#[test]
fn filled_form_reopens_with_new_value_and_new_appearance() -> io::Result<()> {
    let dir = tempdir()?;
    let original = dir.path().join("review.pdf");
    let bytes = include_bytes!("fixtures/review-form.pdf");
    fs::write(&original, bytes)?;
    let doc = PdfDocument::open(&original)?;
    let mut fields = doc.form_fields(|| false)?;
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].value, "42,150.75");
    let out = dir.path().join("filled.pdf");
    fields[0].value = "128000.00".into();
    assert!(doc.export_filled_form(&out, &fields, || true).is_err());
    assert!(!out.exists());
    doc.export_filled_form(&out, &fields, || false)?;
    let saved = PdfDocument::open(&out)?;
    assert_eq!(saved.form_fields(|| false)?, fields);
    let pixels = |doc: &PdfDocument| -> io::Result<Vec<u8>> {
        let data = doc.render(1, 320, None)?;
        let img = image::load_from_memory(&data.png)
            .map_err(io::Error::other)?
            .to_luma8();
        Ok(image::imageops::crop_imm(&img, 62, 82, 132, 26)
            .to_image()
            .into_raw())
    };
    let after = pixels(&saved)?;
    assert!(after.iter().filter(|&&b| b < 110).count() > 80);
    assert_ne!(pixels(&doc)?, after);
    let before = fs::read(&out)?;
    assert!(doc.export_filled_form(&out, &fields, || false).is_err());
    assert_eq!(fs::read(&out)?, before);
    assert_eq!(fs::read(original)?, bytes);
    Ok(())
}

#[test]
fn standard_button_fields_keep_the_selected_option() -> io::Result<()> {
    use std::io::Write;
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>",
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> /Annots [4 0 R 6 0 R 7 0 R] >>",
        "<< /FT /Btn /Type /Annot /Subtype /Widget /T (confirmed) /Rect [20 20 40 40] /F 4 /P 3 0 R /V /Off /AS /Off /AP << /N << /Off 8 0 R /Yes 9 0 R >> >> >>",
        "<< /FT /Btn /T (delivery) /Ff 32768 /Kids [6 0 R 7 0 R] /V /Post >>",
        "<< /Type /Annot /Subtype /Widget /Rect [20 60 40 80] /F 4 /P 3 0 R /Parent 5 0 R /AS /Post /AP << /N << /Off 8 0 R /Post 9 0 R >> >> >>",
        "<< /Type /Annot /Subtype /Widget /Rect [20 100 40 120] /F 4 /P 3 0 R /Parent 5 0 R /AS /Off /AP << /N << /Off 8 0 R /Site 9 0 R >> >> >>",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >> /Length 0 >>\nstream\n\nendstream",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >> /Length 15 >>\nstream\n0 0 20 20 re f\nendstream",
    ];
    let mut bytes = b"%PDF-1.5\n".to_vec();
    let mut xref = String::from("xref\n0 10\n0000000000 65535 f \n");
    for (i, obj) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", bytes.len()));
        writeln!(bytes, "{} 0 obj\n{obj}\nendobj", i + 1)?;
    }
    let offset = bytes.len();
    writeln!(
        bytes,
        "{xref}trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF"
    )?;
    let dir = tempdir()?;
    let src = dir.path().join("choices.pdf");
    fs::write(&src, bytes)?;
    let doc = PdfDocument::open(&src)?;
    let mut fields = doc.form_fields(|| false)?;
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[0].kind, "check");
    assert_eq!(fields[1].kind, "radio");
    assert_eq!(fields[2].kind, "radio");
    fields[0].value = "1".into();
    fields[2].value = "1".into();
    let out = dir.path().join("selected.pdf");
    assert!(doc.export_filled_form(&out, &fields, || false).is_err());
    assert!(!out.exists());
    fields[1].value = "0".into();
    doc.export_filled_form(&out, &fields, || false)?;
    assert_eq!(PdfDocument::open(&out)?.form_fields(|| false)?, fields);
    Ok(())
}

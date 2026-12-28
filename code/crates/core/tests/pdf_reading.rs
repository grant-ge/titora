//! Native PDF readers use the same immutable fixture and page coordinates.
#![cfg(any(windows, target_os = "macos", target_os = "linux"))]

use std::{fs, io, process::Command};
use tempfile::tempdir;
use titora_core::{PdfDocument, PdfRaster, SavedTab, Session, WorkspaceFile};

const SAMPLE: &[u8] = include_bytes!("fixtures/reader.pdf");

fn render(doc: &PdfDocument, page: usize, edge: usize) -> io::Result<PdfRaster> {
    #[cfg(any(windows, target_os = "linux"))]
    return doc.render(page, edge);
    #[cfg(target_os = "macos")]
    doc.render(page, edge, None)
}

#[test]
fn restored_pdf_reads_and_copies_the_open_snapshot() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().canonicalize()?.join("客户 甲, 合同.PDF");
    fs::write(&path, SAMPLE)?;
    Session {
        tabs: vec![SavedTab {
            path: path.clone(),
            draft: None,
            text_position: None,
            grid: None,
        }],
        active: Some(0),
        pdf_pages: [(path.clone(), 2)].into(),
        ..Default::default()
    }
    .save(dir.path())?;
    let session = Session::load(dir.path())?;
    let mut restored = session.restore_tabs(None);
    assert_eq!(restored.active, Some(0));
    let mut file = restored.tabs.pop().unwrap().document;
    let WorkspaceFile::Pdf(pdf) = &file else {
        panic!("expected PDF reader")
    };
    assert_eq!(pdf.page_count(), 3);
    fs::write(&path, b"replacement at original path")?;
    assert!(WorkspaceFile::open(&path).is_err());
    let copy = dir.path().join("交付副本.pdf");
    let doc = pdf.clone();
    let page = session.pdf_pages[&path];
    for (index, edge) in [(0, 280), (4, 280), (1, 0), (1, 4097)] {
        assert!(render(&doc, index, edge).is_err());
    }
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    #[cfg(any(windows, target_os = "linux"))]
    let stale = doc.render_cancellable(1, 280, cancelled);
    #[cfg(target_os = "macos")]
    let stale = doc.render_cancellable(1, 280, None, &cancelled);
    assert_eq!(stale.err().unwrap().kind(), io::ErrorKind::Interrupted);
    let portrait = std::thread::spawn(move || render(&doc, page, 280));
    let landscape = render(pdf, 3, 280)?;
    let portrait = portrait.join().unwrap()?;
    for (bitmap, width, height) in [(landscape, 280, 210), (portrait, 170, 280)] {
        assert_eq!((bitmap.width, bitmap.height), (width, height));
        assert_eq!(&bitmap.png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            u32::from_be_bytes(bitmap.png[16..20].try_into().unwrap()),
            width as u32
        );
        assert_eq!(
            u32::from_be_bytes(bitmap.png[20..24].try_into().unwrap()),
            height as u32
        );
    }
    fs::write(&copy, b"existing copy")?;
    assert!(file.save_as(&copy, "").is_err());
    assert_eq!(fs::read(&copy)?, b"existing copy");
    fs::remove_file(&copy)?;
    file.save_as(&copy, "")?;
    assert_eq!(file.path(), copy.canonicalize()?);
    assert_eq!(fs::read(copy)?, SAMPLE);
    assert_eq!(fs::read(path)?, b"replacement at original path");
    Ok(())
}

#[test]
#[ignore = "decodes the native PNGs with Pillow on macOS or Windows PowerShell System.Drawing"]
fn check_pdf_pixels() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("附件.pdf");
    fs::write(&path, SAMPLE)?;
    let mut pdf = PdfDocument::open(&path)?;
    // Interior colors in the independently rendered crop boxes, including the rotated page.
    for (edited, page, x, y, red, green, blue) in [
        (false, 1, 34, 184, 0, 102, 204),
        (false, 2, 19, 18, 255, 51, 25),
        (false, 3, 95, 81, 75, 97, 117),
        (true, 1, 18, 150, 255, 51, 25),
    ] {
        if edited {
            pdf.rotate_page(2, false)?;
            pdf.move_page(2, 1)?;
        }
        let png = dir.path().join(format!("read-{page}.png"));
        fs::write(&png, render(&pdf, page, 280)?.png)?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut cmd = {
            let mut cmd = Command::new("python3");
            cmd.args(["-c", "import os; from PIL import Image; print(*Image.open(os.environ['DOCONE_PNG']).convert('RGB').getpixel((int(os.environ['DOCONE_X']),int(os.environ['DOCONE_Y']))))"]);
            cmd
        };
        #[cfg(windows)]
        let mut cmd = {
            let mut cmd = Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command",
                "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Drawing; $b=[Drawing.Bitmap]::new($env:DOCONE_PNG); try { $c=$b.GetPixel([int]$env:DOCONE_X,[int]$env:DOCONE_Y); Write-Output \"$($c.R) $($c.G) $($c.B)\" } finally { $b.Dispose() }"]);
            cmd
        };
        let out = cmd
            .env("DOCONE_PNG", png)
            .env("DOCONE_X", x.to_string())
            .env("DOCONE_Y", y.to_string())
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let rgb: Vec<i32> = String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(rgb.len(), 3);
        for (actual, expected) in rgb.iter().zip([red, green, blue]) {
            assert!((actual - expected).abs() <= 12, "page {page}: {rgb:?}");
        }
    }
    Ok(())
}

#[test]
fn batch_pdf_text_preserves_scan_pages_and_checks_copy_permissions() -> io::Result<()> {
    use titora_core::batch::{self, Request, Route};
    let folder = tempdir()?;
    let dest = folder.path().join("交付");
    fs::create_dir(&dest)?;
    let quote = folder.path().join("报价.pdf");
    let restricted = folder.path().join("不可复制.pdf");
    fs::write(&quote, include_bytes!("fixtures/text-quote.pdf"))?;
    fs::write(&restricted, include_bytes!("fixtures/text-no-copy.pdf"))?;
    let mut entries = vec![];
    for path in [&quote, &restricted] {
        let request = Request::new(path.canonicalize()?).unwrap();
        entries.extend(batch::preview(&[request], Some(&dest), &[], || false)?);
    }
    assert_eq!(entries[0].route(), Route::PdfText);
    use batch::Conversion;
    for accept in [false, true] {
        let Conversion::Review(review) = entries[0].convert(None, || false)? else {
            panic!("mixed PDF needs page review before publication");
        };
        assert!(review.notes.contains("第 2 页没有可提取文字"));
        assert!(!entries[0].target().exists());
        if accept {
            review.publish(|| false)?;
        }
    }
    let text = fs::read_to_string(entries[0].target())?;
    assert!(
        text.contains("合同")
            && text.contains("9,450.75")
            && text.trim_end_matches('\n').ends_with('\x0c')
    );
    assert_eq!(
        entries[1].convert(None, || false).err().unwrap().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(!entries[1].target().exists());
    Ok(())
}

#[test]
fn reordered_review_survives_draft_conflict_save_as_and_overwrite() -> io::Result<()> {
    use titora_core::{DraftStore, Session};
    let dir = tempdir()?;
    let source = dir.path().join("客户审阅.pdf");
    let original = include_bytes!("fixtures/page-review.pdf");
    fs::write(&source, original)?;
    let (mut file, _) = WorkspaceFile::open(&source)?;
    let WorkspaceFile::Pdf(pdf) = &mut file else {
        unreachable!()
    };
    let hit = pdf.search("215.00", 1, || false)?.hits.remove(0);
    pdf.add_highlight(hit, "报价复核")?;
    pdf.set_annotation_text(3, 0, "扫描附件已核对")?;
    pdf.rotate_page(2, false)?;
    pdf.move_page(2, 1)?;
    pdf.move_page(3, 2)?;
    let bounds = render(pdf, 1, 280)?;
    assert_eq!((bounds.width, bounds.height), (280, 170));
    let store = DraftStore::new(dir.path().join("恢复"))?;
    let draft = store.checkpoint_pdf(None, pdf)?;
    fs::write(&source, b"external replacement")?;
    let session = Session {
        tabs: vec![SavedTab {
            path: source.clone(),
            draft: Some(draft),
            text_position: None,
            grid: None,
        }],
        ..Default::default()
    };
    let mut restored = session
        .restore_tabs(Some(&store))
        .tabs
        .pop()
        .unwrap()
        .document;
    assert!(restored.save("").is_err());
    assert_eq!(fs::read(&source)?, b"external replacement");
    let out = dir.path().join("交付.pdf");
    fs::write(&out, b"existing")?;
    assert!(restored.save_as(&out, "").is_err());
    assert_eq!(fs::read(&out)?, b"existing");
    fs::remove_file(&out)?;
    restored.save_as(&out, "")?;
    let WorkspaceFile::Pdf(doc) = &mut restored else {
        unreachable!()
    };
    assert!(!doc.has_changes());
    assert!(
        doc.annotations(1)?
            .iter()
            .any(|m| m.highlight && m.contents == "报价复核")
    );
    assert_eq!(doc.annotations(2)?[0].contents, "扫描附件已核对");
    assert_eq!(doc.search("215.00", 1, || false)?.hits[0].page, 1);
    doc.move_page(3, 1)?;
    doc.rotate_page(1, true)?;
    assert_eq!(doc.undo_edit(), Some(1));
    restored.save("")?;
    let saved = PdfDocument::open(&out)?;
    assert_eq!(saved.annotations(3)?[0].contents, "扫描附件已核对");
    assert_eq!(saved.search("Contract One", 1, || false)?.hits[0].page, 1);
    assert_eq!(fs::read(&source)?, b"external replacement");
    Ok(())
}

#[test]
fn reviewing_a_form_preserves_its_filled_amount_in_preview_and_after_save() -> io::Result<()> {
    use titora_core::PagePoint;
    fn amount_pixels(raster: PdfRaster) -> io::Result<Vec<bool>> {
        assert_eq!((raster.width, raster.height), (320, 240));
        let mut decoder = png::Decoder::new(std::io::Cursor::new(raster.png));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        let frame = reader.next_frame(&mut pixels)?;
        let stride = frame.color_type.samples();
        assert!(matches!(
            frame.color_type,
            png::ColorType::Rgb
                | png::ColorType::Rgba
                | png::ColorType::Grayscale
                | png::ColorType::GrayscaleAlpha
        ));
        let mut ink = vec![];
        for y in 82..108 {
            for x in 63..158 {
                ink.push(pixels[(y * 320 + x) * stride] < 110);
            }
        }
        Ok(ink)
    }
    let dir = tempdir()?;
    let original = dir.path().join("报价审批单.pdf");
    fs::write(&original, include_bytes!("fixtures/review-form.pdf"))?;
    let mut doc = PdfDocument::open(&original)?;
    let baseline = amount_pixels(render(&doc, 1, 320)?)?;
    assert!(
        baseline.iter().filter(|&&dark| dark).count() > 80,
        "金额字段没有可见文字"
    );
    doc.add_note(1, PagePoint { x: 0.8, y: 0.75 }, "客户确认金额")?;
    doc.move_page(1, 2)?;
    let copy = dir.path().join("审批完成.pdf");
    let preview = amount_pixels(render(&doc, 2, 320)?)?;
    doc.save_as(&copy)?;
    let reopened = PdfDocument::open(&copy)?;
    let saved = amount_pixels(render(&reopened, 2, 320)?)?;
    for mask in [preview, saved] {
        let mismatch = baseline.iter().zip(mask).filter(|(a, b)| **a != *b).count();
        assert!(mismatch < 30, "字段文字像素变化 {mismatch}");
    }
    assert_eq!(reopened.annotations(2)?[0].contents, "客户确认金额");
    Ok(())
}

#[test]
fn assembling_a_review_from_the_open_workspace_uses_edited_pages_and_attachment_order()
-> io::Result<()> {
    let tmp = tempdir()?;
    let source = tmp.path().join("已打开合同.pdf");
    let attachment = tmp.path().join("附件原件.pdf");
    let bytes = include_bytes!("fixtures/page-review.pdf");
    fs::write(&source, bytes)?;
    fs::write(&attachment, bytes)?;
    let (WorkspaceFile::Pdf(mut doc), _) = WorkspaceFile::open(&source)? else {
        unreachable!()
    };
    let hit = doc.search("215.00", 1, || false)?.hits.remove(0);
    doc.add_highlight(hit, "交付备注")?;
    doc.rotate_page(2, false)?;
    doc.move_page(2, 1)?;
    fs::write(&source, b"changed on disk")?;
    let output = tmp.path().join("交付成品.pdf");
    assert_eq!(doc.export_pages(1..=1, &[attachment], &output)?, 4);
    let (WorkspaceFile::Pdf(book), _) = WorkspaceFile::open(&output)? else {
        unreachable!()
    };
    assert_eq!(
        book.outline()?.iter().map(|b| b.page).collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3), Some(4)]
    );
    assert_eq!(book.annotations(1)?[0].contents, "交付备注");
    assert_eq!(book.annotations(4)?[0].contents, "扫描附件备注");
    assert_eq!(book.search("Contract", 1, || false)?.hits[0].page, 2);
    assert_eq!(render(&book, 1, 280)?.height, 170);
    assert!(doc.has_changes());
    assert_eq!(fs::read(source)?, b"changed on disk");
    Ok(())
}

#[test]
fn two_readers_keep_snapshot_page_identity_through_moves_and_undo() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("审阅.pdf");
    fs::write(&path, include_bytes!("fixtures/page-review.pdf"))?;
    let mut current = PdfDocument::open(&path)?;
    let before = current.clone();
    let tracked = before.source_page(2)?;
    current.move_page(2, 1)?;
    assert_eq!(current.display_page(tracked), Some(1));
    assert_eq!(current.source_page(2)?, before.source_page(1)?);
    assert_eq!(before.display_page(tracked), Some(2));
    current.move_page(3, 1)?;
    assert_eq!(current.display_page(tracked), Some(2));
    current.undo_edit();
    assert_eq!(current.display_page(tracked), Some(1));
    current.undo_edit();
    assert_eq!(current.display_page(tracked), Some(2));
    assert_eq!(current.display_page(0), None);
    assert_eq!(current.display_page(4), None);
    Ok(())
}

#[test]
fn staged_copy_can_be_discarded_or_published_without_losing_new_edits() -> io::Result<()> {
    use titora_core::PagePoint;
    let directory = tempdir()?;
    let root = directory.path().canonicalize()?;
    let source = root.join("original.pdf");
    let target = root.join("shared.pdf");
    fs::write(&source, include_bytes!("fixtures/page-review.pdf"))?;
    let mut doc = PdfDocument::open(&source)?;
    let point = PagePoint { x: 0.4, y: 0.6 };
    doc.add_note(1, point, "first")?;
    let snapshot = doc.clone();
    let destination = target.clone();
    let job = std::thread::spawn(move || snapshot.prepare_save_as(&destination));
    doc.add_note(1, point, "second")?;
    let staged = job.join().unwrap()?;
    assert!(!target.exists());
    fs::write(&target, b"newer file")?;
    assert!(staged.publish().is_err());
    assert_eq!(fs::read(&target)?, b"newer file");
    fs::remove_file(&target)?;
    let abandoned = doc.prepare_save_as(&target)?;
    drop(abandoned);
    assert_eq!(fs::read_dir(&root)?.count(), 1);
    let snapshot = doc.clone();
    let staged = snapshot.prepare_save_as(&target)?;
    doc.add_note(1, point, "third")?;
    let copy = staged.publish()?;
    assert_eq!(doc.path(), source);
    assert_eq!(copy.path(), target);
    let marks = PdfDocument::open(&target)?.annotations(1)?;
    assert!(marks.iter().any(|m| m.contents == "first"));
    assert!(marks.iter().any(|m| m.contents == "second"));
    assert!(!marks.iter().any(|m| m.contents == "third"));
    assert!(doc.annotations(1)?.iter().any(|m| m.contents == "third"));
    assert_eq!(
        fs::read(&source)?,
        include_bytes!("fixtures/page-review.pdf")
    );
    Ok(())
}

use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use titora_core::{WorkspaceFile, formats::Projection};
use zip::{ZipWriter, write::SimpleFileOptions};

fn publication(path: &Path, version: &str, layout: &str, encrypted: bool) -> io::Result<()> {
    let mut z = ZipWriter::new(fs::File::create(path)?);
    let mut add = |name: &str, xml: &str| -> io::Result<()> {
        z.start_file(name, SimpleFileOptions::default())?;
        z.write_all(xml.as_bytes())
    };
    add("mimetype", "application/epub+zip")?;
    add(
        "META-INF/container.xml",
        r#"<container><rootfiles><rootfile full-path="book/content.opf"/></rootfiles></container>"#,
    )?;
    let epub2 = version == "2.0";
    let nav = if epub2 {
        r#"<item id="toc" href="toc.ncx" media-type="application/x-dtbncx+xml"/>"#
    } else {
        r#"<item id="toc" href="toc.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#
    };
    add(
        "book/content.opf",
        &format!(
            r#"<package version="{version}"><metadata><title>书与笔记</title>{layout}</metadata><manifest>{nav}<item id="a" href="text/a%20file.xhtml" media-type="application/xhtml+xml"/><item id="b" href="text/b.xhtml" media-type="application/xhtml+xml"/></manifest><spine toc="toc"><itemref idref="b"/><itemref idref="a"/></spine></package>"#
        ),
    )?;
    if epub2 {
        add(
            "book/toc.ncx",
            r#"<ncx><navMap><navPoint><navLabel><text>开始阅读</text></navLabel><content src="text/b.xhtml#intro"/></navPoint></navMap></ncx>"#,
        )?;
    } else {
        add(
            "book/toc.xhtml",
            r#"<html xmlns:epub="http://www.idpf.org/2007/ops"><nav epub:type="toc"><ol><li><a href="text/b.xhtml#intro">开始阅读</a></li></ol></nav></html>"#,
        )?;
    }
    add(
        "book/text/b.xhtml",
        r#"<!DOCTYPE html><html><body><h1 id="intro">第一章</h1><p>中文 &amp; English&nbsp;text <a href="a%20file.xhtml#note">注一</a></p><script>hidden</script><img src="missing.png" alt="地图"/></body></html>"#,
    )?;
    add(
        "book/text/a file.xhtml",
        r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd"><html><body><h2>附注</h2><aside id="note"><p>脚注内容</p></aside></body></html>"#,
    )?;
    if encrypted {
        add(
            "META-INF/encryption.xml",
            r#"<encryption><EncryptedData><EncryptionMethod Algorithm="urn:drm"/></EncryptedData></encryption>"#,
        )?;
    }
    z.finish()?;
    Ok(())
}
#[test]
fn both_epub_versions_resolve_chapters_fragments_and_read_only_text() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("notes.EPUB");
    for v in ["2.0", "3.0"] {
        publication(&p, v, "", false)?;
        let bytes = fs::read(&p)?;
        let (mut doc, text) = WorkspaceFile::open_for_editing(&p, &|| Ok(()))?;
        assert_eq!(
            text,
            "第一章\n中文 & English text 注一\n地图\n附注\n脚注内容"
        );
        let WorkspaceFile::Text(d) = &doc else {
            panic!()
        };
        let Projection::Book(book) = d.projection().unwrap().as_ref() else {
            panic!()
        };
        assert_eq!(book.title, "书与笔记");
        assert_eq!(book.contents[0], ("开始阅读".into(), 0));
        assert_eq!(book.anchors[&book.rows[1].links[0].1], 4);
        assert_eq!(book.chapter(4), "附注");
        assert!(doc.save("changed").is_err());
        assert_eq!(bytes, fs::read(&p)?);
    }
    Ok(())
}
#[test]
fn protected_fixed_corrupt_and_cancelled_books_report_errors() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("test.epub");
    for (layout, drm) in [
        (
            r#"<meta property="rendition:layout">pre-paginated</meta>"#,
            false,
        ),
        ("", true),
    ] {
        publication(&p, "3.0", layout, drm)?;
        assert_eq!(
            WorkspaceFile::open(&p).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
    }
    fs::write(&p, b"not a zip")?;
    assert!(WorkspaceFile::open(&p).is_err());
    assert_eq!(
        WorkspaceFile::open_for_editing(&p, &|| Err(io::ErrorKind::Interrupted.into()))
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::Interrupted
    );
    Ok(())
}

#[test]
fn fictionbook_with_windows_encoding_and_zipped_variants() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let xml = r##"<?xml version="1.0" encoding="windows-1251"?><FictionBook xmlns:l="http://www.w3.org/1999/xlink"><description><title-info><book-title>Книга</book-title></title-info></description><body><section><title><p>Глава</p></title><p>Первый <a l:href="#note">абзац</a></p></section><section id="note"><p>Сноска</p></section></body></FictionBook>"##;
    let (encoded, _, _) = encoding_rs::WINDOWS_1251.encode(xml);
    for ext in ["fb2", "fbz", "FB2.ZIP"] {
        let path = dir.path().join(format!("book.{ext}"));
        if ext == "fb2" {
            fs::write(&path, &encoded)?;
        } else {
            let mut z = zip::ZipWriter::new(fs::File::create(&path)?);
            z.start_file("nested/book.fb2", zip::write::SimpleFileOptions::default())?;
            z.write_all(&encoded)?;
            z.finish()?;
        }
        let (doc, text) = WorkspaceFile::open(&path)?;
        let WorkspaceFile::Text(doc) = doc else {
            panic!("expected reader")
        };
        let Projection::Book(book) = doc.projection().unwrap().as_ref() else {
            panic!("missing book")
        };
        assert_eq!(book.title, "Книга");
        assert_eq!(text, "Глава\nПервый абзац\nСноска");
        assert_eq!(book.anchors[&book.rows[1].links[0].1], 2);
    }
    Ok(())
}

#[test]
fn comic_pages_use_numeric_order_and_retain_the_open_snapshot() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("book.cbz");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
    let mut images = Vec::new();
    for i in [10_u8, 2, 1] {
        let img = image::RgbImage::from_pixel(2, 2, image::Rgb([i, 0, 0]));
        let mut data = io::Cursor::new(Vec::new());
        img.write_to(&mut data, image::ImageFormat::Png)
            .map_err(io::Error::other)?;
        zip.start_file(
            format!("page{i}.png"),
            zip::write::SimpleFileOptions::default(),
        )?;
        zip.write_all(data.get_ref())?;
        images.push(data.into_inner());
    }
    zip.finish()?;
    let (doc, _) = WorkspaceFile::open(&path)?;
    fs::write(&path, b"replaced")?;
    let WorkspaceFile::Text(doc) = doc else {
        panic!("expected reader")
    };
    let Projection::Book(book) = doc.projection().unwrap().as_ref() else {
        panic!("missing book")
    };
    assert!(book.fixed_pages());
    assert_eq!(book.rows.len(), 3);
    assert_eq!(book.page_image(0)?, images[2]);
    assert_eq!(book.page_image(1)?, images[1]);
    assert_eq!(book.page_image(2)?, images[0]);
    assert!(book.page_image(3).is_err());
    Ok(())
}

#[test]
#[ignore = "requires real Book samples and their installed readers"]
fn opens_external_book_fixtures() -> io::Result<()> {
    let folder = std::env::var_os("TITORA_BOOK_FIXTURES").expect("sample directory");
    let mut count = 0;
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        if !titora_core::formats::resolve(&path).is_some_and(|f| f.is_ebook()) {
            continue;
        }
        eprintln!("Reading {}", path.display());
        let (doc, text) = WorkspaceFile::open(&path)?;
        let WorkspaceFile::Text(doc) = doc else {
            panic!("expected reader")
        };
        let Projection::Book(book) = doc.projection().unwrap().as_ref() else {
            panic!("missing book")
        };
        assert!(!book.title.is_empty());
        if book.fixed_pages() {
            assert!(!book.page_image(0)?.is_empty());
            assert!(!book.page_image(book.rows.len() - 1)?.is_empty());
        } else {
            assert!(
                !text.trim().is_empty(),
                "incorrect text: {}",
                path.display()
            );
        }
        count += 1;
    }
    assert!(count > 0);
    Ok(())
}

#[test]
fn plain_text_reading_uses_the_current_text_and_recognizes_chapters() -> io::Result<()> {
    let path = std::path::Path::new("novel.txt");
    let book = titora_core::ebook::Book::from_plain_text(
        path,
        "序\n\n第一章 春\n清晨出发。\nChapter II\nRest.",
    )?;
    assert_eq!(book.rows.len(), 5);
    assert_eq!(book.chapter(2), "第一章 春");
    assert_eq!(book.chapter(4), "Chapter II");
    assert_ne!(
        book.fingerprint,
        titora_core::ebook::Book::from_plain_text(path, "updated")?.fingerprint
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn print_replica_preserves_original_pdf_pages_and_rejects_encryption() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quotation.azw4");
    let pdf = include_bytes!("fixtures/text-quote.pdf");
    let mut container = vec![0; 96];
    container[60..68].copy_from_slice(b"BOOKMOBI");
    container[76..78].copy_from_slice(&2_u16.to_be_bytes());
    container[78..82].copy_from_slice(&96_u32.to_be_bytes());
    container[86..90].copy_from_slice(&112_u32.to_be_bytes());
    container.extend_from_slice(&[0; 16]);
    container.extend_from_slice(b"%MOP");
    for value in [1, 1, 20, pdf.len() as u32] {
        container.extend_from_slice(&u32::to_be_bytes(value));
    }
    container.extend_from_slice(pdf);
    fs::write(&path, &container)?;
    let (doc, _) = WorkspaceFile::open(&path)?;
    let WorkspaceFile::Text(doc) = doc else {
        panic!("expected reader")
    };
    let Projection::Book(book) = doc.projection().unwrap().as_ref() else {
        panic!("missing book")
    };
    assert!(book.fixed_pages());
    assert_eq!(book.rows.len(), 2);
    assert!(book.page_image(0)?.starts_with(b"\x89PNG"));
    container[109] = 2;
    fs::write(&path, container)?;
    assert_eq!(
        WorkspaceFile::open(&path).err().unwrap().kind(),
        io::ErrorKind::Unsupported
    );
    Ok(())
}

#[test]
fn kindle_install_prompt_is_specific_to_a_missing_converter() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let epub = tmp.path().join("broken.epub");
    fs::write(&epub, b"invalid")?;
    let error = WorkspaceFile::open(&epub).err().expect("broken epub");
    assert!(!titora_core::ebook::missing_calibre(&error));
    if !titora_core::ebook::calibre_available() {
        for extension in ["mobi", "azw", "azw3", "prc"] {
            let path = tmp.path().join(format!("book.{extension}"));
            fs::write(&path, b"test")?;
            let error = WorkspaceFile::open(&path).err().expect("no converter");
            assert!(
                titora_core::ebook::missing_calibre(&error),
                "{path:?} {error}"
            );
        }
    }
    Ok(())
}

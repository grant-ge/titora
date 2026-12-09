use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use titora_core::{
    Document, WorkspaceFile,
    formats::{self, Projection, View},
};

fn presentation(path: &Path) -> io::Result<()> {
    let mut zip = zip::ZipWriter::new(fs::File::create_new(path)?);
    let relationships = "http://schemas.openxmlformats.org/package/2006/relationships";
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    for (name, xml) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/slides/main.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#.into()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="{relationships}"><Relationship Id="root" Type="{office}/officeDocument" Target="slides/main.xml"/></Relationships>"#)),
        ("slides/main.xml", format!(r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:links="{office}"><p:sldIdLst><p:sldId id="500" links:id="b"/><p:sldId id="275" links:id="a"/></p:sldIdLst></p:presentation>"#)),
        ("slides/_rels/main.xml.rels", format!(r#"<Relationships xmlns="{relationships}"><Relationship Id="a" Type="{office}/slide" Target="a.xml"/><Relationship Id="b" Type="{office}/slide" Target="b.xml"/></Relationships>"#)),
        ("slides/a.xml", r#"<a:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:t>A &amp; B</a:t></a:p></a:sld>"#.into()),
        ("slides/b.xml", "<slide/>".into()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(xml.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

#[test]
fn slides_preserve_order_empty_pages_and_disk_snapshot() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.PpTx");
    assert_eq!(formats::resolve(&path).unwrap().view, View::Slides);
    assert!(Document::create(&path).is_err() && !path.exists());
    presentation(&path)?;
    let original = fs::read(&path)?;
    let (mut file, outline) = WorkspaceFile::open_for_editing(&path, &|| Ok(()))?;
    let WorkspaceFile::Text(doc) = &file else {
        panic!()
    };
    let Projection::Slides(slides) = doc.projection().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(slides.pages, ["", "A & B"]);
    assert!(outline.contains("A & B"));
    let lease = slides.snapshot.clone();
    assert!(file.save("change").is_err());
    assert!(
        file.save_as(&dir.path().join("copy.txt"), "change")
            .is_err()
    );
    assert_eq!(fs::read(&path)?, original);
    drop(file);
    fs::write(&path, "replacement")?;
    assert_eq!(fs::read(lease.path())?, original);
    assert!(WorkspaceFile::open(&path).is_err());
    Ok(())
}

#[test]
fn all_dialog_extensions_resolve_and_tabular_source_is_shared() -> io::Result<()> {
    for ext in formats::open_extensions() {
        assert!(formats::resolve(Path::new(&format!("document.{}", ext.to_uppercase()))).is_some());
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("table.tsv");
    fs::write(&path, "001\t二\n")?;
    let (file, source) = WorkspaceFile::open(&path)?;
    let WorkspaceFile::Text(doc) = file else {
        panic!()
    };
    let Projection::Table(table) = doc.projection().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(table.rows[0], ["001", "二"]);
    assert_eq!(source, "001\t二\n");
    Ok(())
}

#[test]
fn missing_provider_restores_portable_session_as_read_only_source() -> io::Result<()> {
    use titora_core::{SavedTab, Session, plugins::Binding};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("portable.srt");
    fs::write(&path, "1\r\n00:00:01,000 --> 00:00:02,000\r\nHello\r\n")?;
    let session = Session {
        tabs: vec![SavedTab {
            path: path.clone(),
            draft: None,
            text_position: None,
            grid: None,
        }],
        plugin_bindings: [(
            path.clone(),
            Binding {
                id: "app.titora.subtitles".into(),
                version: Some(2),
            },
        )]
        .into(),
        ..Default::default()
    };
    session.save(dir.path())?;
    let mut restored = Session::load(dir.path())?.restore_tabs(None);
    assert!(restored.warnings.is_empty());
    let tab = restored.tabs.first_mut().unwrap();
    assert!(tab.text.starts_with("1\n") && tab.text.contains("Hello"));
    assert!(tab.document.save("changed").is_err());
    Ok(())
}

#[test]
fn unregistered_files_open_as_read_only_unicode_text() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let sample = "参数 = 🌱\r\n\tsecond\n";
    let little: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(sample.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let big: Vec<u8> = [0xfe, 0xff]
        .into_iter()
        .chain(sample.encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    for (name, bytes) in [
        ("Dockerfile", sample.as_bytes().to_vec()),
        (".env", format!("\u{feff}{sample}").into_bytes()),
        ("settings.custom", little),
        ("sample.XYZ", big),
        ("EMPTY", vec![]),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, &bytes)?;
        let (mut file, text) = WorkspaceFile::open_for_editing(&path, &|| Ok(()))?;
        assert!(matches!(&file, WorkspaceFile::Text(doc) if doc.is_read_only()));
        assert_eq!(
            text,
            if bytes.is_empty() {
                String::new()
            } else {
                sample.replace("\r\n", "\n")
            }
        );
        assert_eq!(
            file.save("changed").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let copy = dir.path().join("copy.txt");
        assert!(file.save_as(&copy, "changed").is_err() && !copy.exists());
        assert_eq!(fs::read(path)?, bytes);
    }
    Ok(())
}

#[test]
fn text_fallback_rejects_binary_content_invalid_encoding_and_large_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("unknown.format");
    for bytes in [
        b"looks like text\0binary".as_slice(),
        b"\x89PNG\r\n\x1a\n",
        b"valid utf8\x01",
        b"%PDF-1.7\n",
        b"\xff\xfe\x41",
        b"\xfe\xff\xd8\x00",
    ] {
        fs::write(&path, bytes)?;
        assert_eq!(
            WorkspaceFile::open(&path).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
    }
    let mut f = fs::File::create(&path)?;
    f.write_all(&vec![b'x'; 32768])?;
    f.write_all(&[0xff])?;
    assert!(WorkspaceFile::open(&path).is_err());
    f.set_len(8 * 1024 * 1024 + 1)?;
    assert_eq!(
        WorkspaceFile::open(&path).err().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
    let registered = dir.path().join("broken.docx");
    fs::write(&registered, "ordinary text")?;
    assert!(WorkspaceFile::open(&registered).is_err());
    Ok(())
}

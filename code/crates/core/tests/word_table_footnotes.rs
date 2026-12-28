#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
use std::{fs, io, path::Path, process::Command};
use tempfile::tempdir;
use titora_core::WordDocument;

fn pages(path: &Path) -> io::Result<Vec<String>> {
    let result = Command::new("pdftotext")
        .arg("-layout")
        .arg(path)
        .arg("-")
        .output()?;
    assert!(result.status.success());
    Ok(String::from_utf8(result.stdout)
        .unwrap()
        .trim_end_matches('\u{c}')
        .split('\u{c}')
        .map(|p| p.split_whitespace().collect())
        .collect())
}

#[test]
#[ignore = "Poppler reopens each page to check table text and footnote anchors"]
fn notes_follow_both_cells_through_a_split_quote_row() -> io::Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("报价条款.docx");
    let original = include_bytes!("fixtures/table-footnotes.docx");
    fs::write(&input, original)?;
    let export = WordDocument::open(&input)?.body_pdf_range_export()?;
    let all = dir.path().join("交付.pdf");
    let count = export(&all, None, &|| false)?;
    let text = pages(&all)?;
    assert_eq!(text.len(), count);
    assert!(count >= 3);
    let mut anchors = Vec::new();
    for (anchor, note) in [
        ("12,500元¹", "凭证A"),
        ("10天²", "凭证B"),
        ("查验项目17³", "凭证C"),
        ("交接项目08⁴", "凭证D"),
    ] {
        let pos = text
            .iter()
            .position(|p| p.contains(anchor))
            .unwrap_or_else(|| panic!("missing {anchor}: {text:?}"));
        assert!(text[pos].contains(note), "{note} / {text:?}");
        assert_eq!(text.concat().matches(note).count(), 1);
        anchors.push(pos);
    }
    assert_eq!(anchors[0], anchors[1]);
    assert!(anchors[2] > anchors[3]);
    let joined = text.concat();
    for (prefix, last) in [("查验项目", 20), ("交接项目", 15)] {
        for n in 1..=last {
            assert_eq!(joined.matches(&format!("{prefix}{n:02}")).count(), 1);
        }
    }
    assert!(text.last().unwrap().contains("签署后生效"));
    for i in 1..=count {
        let output = dir.path().join(format!("第{i}页.pdf"));
        export(&output, Some(i..=i), &|| false)?;
        assert_eq!(pages(&output)?, text[i - 1..i]);
    }
    assert_eq!(fs::read(input)?, original);
    Ok(())
}

#[test]
#[ignore = "Poppler verifies continuation pages of an oversized cell note"]
fn long_note_in_second_cell_preserves_the_other_cell_and_signature() -> io::Result<()> {
    use std::io::{Cursor, Read, Write};
    use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
    let dir = tempdir()?;
    let input = dir.path().join("运输报价.docx");
    let mut original =
        ZipArchive::new(Cursor::new(include_bytes!("fixtures/table-footnotes.docx")))?;
    let mut out = ZipWriter::new(fs::File::create(&input)?);
    for i in 0..original.len() {
        let mut part = original.by_index(i)?;
        out.start_file(part.name(), SimpleFileOptions::default())?;
        if part.name() == "word/footnotes.xml" {
            let mut xml = String::new();
            part.read_to_string(&mut xml)?;
            let at = xml.find("凭证 B：").unwrap();
            let end = at + xml[at..].find("</w:footnote>").unwrap();
            let lines = (1..=40)
                .map(|i| format!("<w:p><w:r><w:t>WH-{i:02} receipt check</w:t></w:r></w:p>"))
                .collect::<String>();
            xml.insert_str(end, &lines);
            out.write_all(xml.as_bytes())?;
        } else {
            io::copy(&mut part, &mut out)?;
        }
    }
    drop(out.finish()?);
    let pdf = dir.path().join("交付.pdf");
    let job = WordDocument::open(&input)?.body_pdf_range_export()?;
    let count = job(&pdf, None, &|| false)?;
    assert!(count >= 5);
    let text = pages(&pdf)?;
    let price = text.iter().position(|p| p.contains("12,500元¹")).unwrap();
    let lead = text.iter().position(|p| p.contains("10天²")).unwrap();
    assert!(
        text[price].contains("凭证A")
            && text[lead].contains("凭证B")
            && text[lead].contains("WH-01")
    );
    let joined = text.concat();
    let mut remainder = joined.as_str();
    for n in 1..=40 {
        let tag = format!("WH-{n:02}");
        assert_eq!(joined.matches(&tag).count(), 1);
        remainder = remainder.split_once(&tag).unwrap().1;
    }
    assert!(text.iter().rposition(|p| p.contains("WH-40")).unwrap() > lead);
    assert!(text.last().unwrap().contains("签署后生效"));
    Ok(())
}

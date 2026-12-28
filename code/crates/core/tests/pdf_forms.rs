#![cfg(any(target_os = "macos", target_os = "linux"))]
use std::{fs, io};
use tempfile::tempdir;
use titora_core::PdfDocument;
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
        #[cfg(target_os = "macos")]
        let data = doc.render(1, 320, None)?;
        #[cfg(target_os = "linux")]
        let data = doc.render(1, 320)?;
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

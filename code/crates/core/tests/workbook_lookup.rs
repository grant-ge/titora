use std::{fs, io, path::Path};
use tempfile::tempdir;
use titora_core::{CsvDelimiter, Workbook};

const TEMPLATE: &[u8] = include_bytes!("fixtures/lookup-quote.xlsx");

fn open_quote(dir: &Path) -> io::Result<Workbook> {
    let source = dir.join("客户报价.xlsx");
    fs::write(&source, TEMPLATE)?;
    Workbook::open(&source)
}

#[test]
fn changing_price_and_quantity_updates_uncached_cross_sheet_lookups_and_typed_delivery()
-> io::Result<()> {
    let dir = tempdir()?;
    let mut book = open_quote(dir.path())?;
    let detail = "C2:F2".parse()?;
    assert_eq!(book.copy_values(0, detail)?, "12.5\t3\t186\t0012");
    assert!(!book.display_cell(0, "F2")?.numeric);
    book.set_number(1, "B2", 14.25)?;
    assert_eq!(book.copy_values(0, detail)?, "14.25\t3\t207\t0012");
    book.set_number(0, "B2", 50.)?;
    assert_eq!(book.copy_values(0, detail)?, "14.25\t1.5\t787.5\t0012");
    book.undo()?;
    assert_eq!(book.copy_values(0, detail)?, "14.25\t3\t207\t0012");
    book.set_formula(0, "G2", r#"VLOOKUP("a~*b",'产品价目'!A2:D5,3,FALSE)"#)?;
    book.set_formula(0, "H2", r#"VLOOKUP(A2,'产品价目'!A2:D5,4,FALSE)"#)?;
    book.set_formula(0, "I2", r#"VLOOKUP("missing",'产品价目'!A2:B5,2,FALSE)"#)?;
    let values = "14.25\t3\t207\t0012\t样品 & <A>\tTRUE\t#N/A";
    assert_eq!(book.copy_values(0, "C2:I2".parse()?)?, values);
    let delivered = dir.path().join("交付.xlsx");
    book.save_as(&delivered)?;
    let mut reopened = Workbook::open(&delivered)?;
    assert_eq!(reopened.copy_values(0, "C2:I2".parse()?)?, values);
    assert!(!reopened.display_cell(0, "F2")?.numeric);
    reopened.set_number(1, "B2", 10.)?;
    assert_eq!(reopened.copy_values(0, detail)?, "10\t3\t156\t0012");
    let csv = dir.path().join("报价.csv");
    reopened
        .csv_export(0)?
        .write(&csv, CsvDelimiter::Comma, false)?;
    assert!(fs::read_to_string(csv)?.contains("10,3,156,0012,样品 & <A>,TRUE,#N/A"));
    assert_eq!(fs::read(dir.path().join("客户报价.xlsx"))?, TEMPLATE);
    Ok(())
}

#[test]
fn lookups_follow_physical_rows_and_distinguish_misses_from_invalid_columns() -> io::Result<()> {
    let dir = tempdir()?;
    let mut book = open_quote(dir.path())?;
    for (expr, result) in [
        (
            r#"VLOOKUP("SKU-?",'产品价目'!$A$2:$D$1048576,2,FALSE)"#,
            "12.5",
        ),
        (r#"VLOOKUP("sku-*",'产品价目'!A2:D5,3,0)"#, "0012"),
        (r#"VLOOKUP("12",'产品价目'!F2:G4,2,0)"#, "#N/A"),
        ("VLOOKUP(0,'产品价目'!F2:G4,2)", "#N/A"),
        ("VLOOKUP(9,'产品价目'!F2:G4,2,TRUE)", "5"),
        ("VLOOKUP(10,'产品价目'!F2:G4,2,TRUE)", "3"),
        ("VLOOKUP(120,'产品价目'!F2:G4,2,TRUE)", "1.5"),
        ("VLOOKUP(A2,'产品价目'!A2:D5,0,FALSE)", "#VALUE!"),
        ("VLOOKUP(A2,'产品价目'!A2:D5,5,FALSE)", "#REF!"),
        ("COUNT(VLOOKUP(A2,'产品价目'!A2:D5,3,FALSE))", "1"),
        ("COUNTA(VLOOKUP(A2,'产品价目'!A2:D5,4,FALSE))", "1"),
        (
            "VLOOKUP(VLOOKUP(A2,'产品价目'!A2:D5,1,0),'产品价目'!A2:D5,2,0)*2",
            "25",
        ),
    ] {
        book.set_formula(0, "I2", expr)?;
        assert_eq!(book.display_cell(0, "I2")?.text, result, "{expr}");
    }
    Ok(())
}

#[test]
fn lookup_keys_and_returned_types_survive_row_changes_and_undo() -> io::Result<()> {
    let dir = tempdir()?;
    let mut book = open_quote(dir.path())?;
    book.set_formula(0, "G2", "SUM(C2:D2,F2)")?;
    assert_eq!(book.display_cell(0, "G2")?.text, "15.5");
    book.set_formula(0, "H2", "SUMIF(A2,A2,F2)")?;
    assert_eq!(book.display_cell(0, "H2")?.text, "0");
    book.insert_row_above(1, "A2".parse()?)?;
    assert_eq!(book.copy_values(0, "C2:F2".parse()?)?, "12.5\t3\t186\t0012");
    let cell = book.cell(0, "C2")?;
    assert!(
        matches!(cell,titora_core::CellValue::Formula{expression,..} if expression.contains("$A$3:$D$6"))
    );
    book.undo()?;
    book.set_formula(1, "F3", "F2+9")?;
    book.set_number(0, "B2", 10.)?;
    assert_eq!(book.display_cell(0, "D2")?.text, "3");
    book.set_number(1, "F2", 2.)?;
    assert_eq!(book.display_cell(0, "D2")?.text, "5");
    book.set_formula(0, "I2", "VLOOKUP(11,'产品价目'!F2:G4,2,0)")?;
    assert_eq!(book.display_cell(0, "I2")?.text, "3");
    book.set_formula(1, "F3", "F3+1")?;
    assert_eq!(book.display_cell(0, "I2")?.text, "待重算");
    Ok(())
}

#[test]
fn missing_prices_switch_between_text_zero_and_a_real_price_without_masking_errors()
-> io::Result<()> {
    use std::io::Read;
    use titora_core::CellValue;
    let dir = tempdir()?;
    let mut book = open_quote(dir.path())?;
    let price = r#"IFNA(VLOOKUP("NEW",'产品价目'!$A$2:$B$6,2,FALSE),"待询价")"#;
    book.set_formula(0, "G2", price)?;
    assert_eq!(book.display_cell(0, "G2")?.text, "待询价");
    book.set_input(1, "A6", "NEW")?;
    book.set_number(1, "B6", 0.)?;
    assert_eq!(book.display_cell(0, "G2")?.text, "0");
    assert!(book.display_cell(0, "G2")?.numeric);
    book.set_number(1, "B6", 19.75)?;
    assert_eq!(book.display_cell(0, "G2")?.text, "19.75");
    book.undo()?;
    assert_eq!(book.display_cell(0, "G2")?.text, "0");
    book.set_formula(
        0,
        "H2",
        r#"IFNA(VLOOKUP("NEW",'产品价目'!A2:B6,3,0),"待询价")"#,
    )?;
    book.set_formula(0, "I2", r#"IFNA(NA(),"IFNA(""A1"")")"#)?;
    assert_eq!(book.copy_values(0, "G2:H2".parse()?)?, "0\t#REF!");
    assert_eq!(book.display_cell(0, "I2")?.text, r#"IFNA("A1")"#);
    let output = dir.path().join("交付.xlsx");
    book.save_as(&output)?;
    let mut archive = zip::ZipArchive::new(fs::File::open(&output)?)?;
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")?
        .read_to_string(&mut xml)?;
    assert_eq!(xml.matches("_xlfn.IFNA(").count(), 3);
    let mut reopened = Workbook::open(&output)?;
    assert!(
        matches!(reopened.cell(0,"G2")?,CellValue::Formula{expression,..} if expression==price)
    );
    reopened.insert_row_above(1, "A2".parse()?)?;
    assert_eq!(reopened.display_cell(0, "G2")?.text, "0");
    reopened.set_number(1, "B7", 21.5)?;
    assert_eq!(reopened.display_cell(0, "G2")?.text, "21.5");
    reopened.save()?;
    assert_eq!(Workbook::open(&output)?.display_cell(0, "G2")?.text, "21.5");
    assert_eq!(fs::read(dir.path().join("客户报价.xlsx"))?, TEMPLATE);
    Ok(())
}

#[test]
fn ifna_selects_only_missing_value_errors_and_tracks_both_branches() -> io::Result<()> {
    let dir = tempdir()?;
    let mut book = open_quote(dir.path())?;
    for (expr, want) in [
        ("IFNA(1/0,9)", "#DIV/0!"),
        ("IFNA(0,1/0)", "0"),
        ("IFNA(#N/A,TRUE)", "TRUE"),
        ("IFNA(NA(),C70)", ""),
        ("IFNA(C70,20)", ""),
        (r##"IFNA("#N/A",3)"##, "#N/A"),
        ("IFNA(IFNA(NA(),NA())*12,5)+1", "6"),
        ("IFNA(NA(),1/0)", "#DIV/0!"),
        ("IFNA(NA(),NA())", "#N/A"),
        ("IFNA(#REF!,99)", "#REF!"),
        ("IFNA(#VALUE!,99)", "#VALUE!"),
        ("COUNT(IFNA(NA(),NA()),4)", "1"),
        (r#"IFNA(NA(),"待询价 <&>")"#, "待询价 <&>"),
    ] {
        book.set_formula(0, "I2", expr)?;
        assert_eq!(book.display_cell(0, "I2")?.text, want, "{expr}");
    }
    for expr in [
        "IFNA()",
        "IFNA(NA())",
        "IFNA(1,2,3)",
        "IFNA(NA()+UNKNOWN(),4)",
        "IFNA(1,UNKNOWN())",
    ] {
        assert!(book.set_formula(0, "I2", expr).is_err(), "{expr}");
    }
    book.set_formula(0, "I2", "IFNA(1,'产品价目'!B3)")?;
    book.insert_row_above(1, "A3".parse()?)?;
    assert!(
        matches!(book.cell(0,"I2")?,titora_core::CellValue::Formula{expression,..} if expression=="IFNA(1,'产品价目'!B4)")
    );
    Ok(())
}

#[test]
fn conditional_prices_support_lazy_branches_and_exact_cross_sheet_matches() -> io::Result<()> {
    let d = tempdir()?;
    let mut book = open_quote(d.path())?;
    for (expr, want) in [
        (r#"IF(Z100="",10,1/0)"#, "10"),
        ("IF(TRUE=FALSE,1/0,12)", "12"),
        ("IF(B2>=10,12,1/0)", "12"),
        ("IF(B2<10,1/0,FALSE)", "FALSE"),
        (r#"IF(A2="sku-a","在售","缺货")"#, "在售"),
        ("IFERROR(1/0,9)", "9"),
        ("IFERROR(#REF!,5)", "5"),
        ("IFERROR(12,1/0)", "12"),
        (
            r#"XLOOKUP(A2,'产品价目'!A2:A5,'产品价目'!B2:B5,1/0)"#,
            "12.5",
        ),
        (
            r#"XLOOKUP("SKU-*",'产品价目'!A2:A5,'产品价目'!B2:B5,"缺货",0,1)"#,
            "缺货",
        ),
        (
            r#"XLOOKUP("missing",'产品价目'!A2:A5,'产品价目'!B2:B5)"#,
            "#N/A",
        ),
        (
            r#"XLOOKUP("missing",'产品价目'!A2:A5,'产品价目'!B2:B4,"缺货")"#,
            "#VALUE!",
        ),
        (r#"XLOOKUP("产品编码",A1:F1,A2:F2)"#, "SKU-A"),
    ] {
        book.set_formula(0, "I2", expr)?;
        assert_eq!(book.display_cell(0, "I2")?.text, want, "{expr}");
    }
    for expr in [
        "IF(TRUE,1,UNKNOWN())",
        "IFERROR(UNKNOWN(),7)",
        "XLOOKUP(2,A2:A3,C2:C3,0,-1)",
    ] {
        assert!(book.set_formula(0, "I2", expr).is_err(), "{expr}");
    }
    let expr =
        r#"IFERROR(IF(B2>10,XLOOKUP(A2,'产品价目'!$A$2:$A$5,'产品价目'!$B$2:$B$5),1/0),"缺货")"#;
    book.set_formula(0, "I2", expr)?;
    let out = d.path().join("报价.xlsx");
    book.save_as(&out)?;
    let mut reopened = Workbook::open(&out)?;
    assert!(
        matches!(reopened.cell(0,"I2")?,titora_core::CellValue::Formula{expression,..} if expression==expr)
    );
    reopened.set_number(1, "B2", 42.)?;
    assert_eq!(reopened.display_cell(0, "I2")?.text, "42");
    reopened.set_number(0, "B2", 1.)?;
    assert_eq!(reopened.display_cell(0, "I2")?.text, "缺货");
    Ok(())
}

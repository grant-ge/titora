//! This integration test has its own process because the interface language is application-wide.
use std::fs;
use titora_core::{
    WordDocument, i18n,
    preferences::{Language, Settings},
};

#[test]
fn old_settings_and_open_documents_survive_a_language_change() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("settings.json"),
        r#"{"interface":{"size":15}}"#,
    )?;
    let mut settings = Settings::load(dir.path())?;
    assert_eq!(settings.interface.language, Language::Chinese);
    let file = dir.path().join("采购合同.docx");
    fs::write(&file, include_bytes!("fixtures/table-contract.docx"))?;
    let mut doc = WordDocument::open(&file)?;
    let paragraph = doc.insert_clause_after(1)?;
    doc.set_text(paragraph, "文件")?;

    settings.interface.language = Language::English;
    settings.save(dir.path())?;
    let loaded = Settings::load(dir.path())?;
    assert_eq!(loaded.interface.size, 15);
    i18n::set_language(loaded.interface.language);
    assert_eq!(i18n::tr("文件"), "File");
    assert_eq!(doc.text(paragraph), Some("文件"));
    doc.insert_table_row_after(7)?;
    assert_eq!(doc.clause_undo_info().unwrap().1, "Insert row");
    i18n::set_language(Language::Chinese);
    assert_eq!(doc.clause_undo_info().unwrap().1, "插入表格行");
    assert_eq!(doc.text(paragraph), Some("文件"));
    Ok(())
}

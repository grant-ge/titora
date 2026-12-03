use docone_core::preferences::*;
use std::{fs, path::Path};
use tempfile::tempdir;

#[test]
fn fresh_install_and_legacy_settings_preserve_their_appearance() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let defaults = Settings::load(dir.path()).unwrap();
    assert!(!file.exists());
    assert!(!defaults.choose_file_on_startup);
    assert_eq!(defaults.interface.size, 13);
    assert_eq!(defaults.layout.width, 240);
    assert_eq!(defaults.layout.row_height, 28);
    assert_eq!(
        (
            defaults.writing.size,
            defaults.writing.leading_percent,
            defaults.writing.width
        ),
        (16, 175, 680)
    );
    assert!(defaults.writing.inline_layout);
    fs::write(&file, r#"{"writing":{"font":"Serif","size":18}}"#).unwrap();
    let existing = Settings::load(dir.path()).unwrap();
    assert!(existing.writing.inline_layout);
    assert_eq!(existing.writing.font, Typeface::Serif);
    assert_eq!(existing.writing.size, 18);
    for (serif, font) in [(false, Typeface::System), (true, Typeface::Serif)] {
        let old = format!(r#"{{"theme":"Dark","sidebar_right":true,"serif":{serif}}}"#);
        fs::write(&file, &old).unwrap();
        let upgraded = Settings::load(dir.path()).unwrap();
        assert!(!upgraded.choose_file_on_startup);
        assert_eq!(upgraded.interface.theme, Appearance::Dark);
        assert!(upgraded.layout.sidebar_right);
        assert_eq!(upgraded.writing.font, font);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        upgraded.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), upgraded);
    }
}

#[test]
fn reset_pages_and_one_folder_independently_after_reopening() {
    let dir = tempdir().unwrap();
    let mut prefs = Settings::default();
    prefs.interface.size = 15;
    prefs.pin_tree_files = true;
    prefs.choose_file_on_startup = true;
    prefs.layout.split = 60;
    prefs.writing.font = Typeface::Serif;
    prefs.save(dir.path()).unwrap();
    assert!(Settings::load(dir.path()).unwrap().choose_file_on_startup);
    let a = dir.path().join("合同");
    let b = dir.path().join("报价");
    prefs.workspace_splits.insert(a.clone(), 43);
    prefs.workspace_splits.insert(b.clone(), 56);
    prefs.save(dir.path()).unwrap();
    let mut prefs = Settings::load(dir.path()).unwrap();
    let width = 1241.;
    assert_eq!(prefs.panes(width, true, None).left, Some(600.));
    assert_eq!(prefs.panes(width, true, Some(&a)).left, Some(430.));
    prefs.reset(SettingsPage::Layout);
    assert_eq!(prefs.panes(width, true, None).left, Some(500.));
    assert_eq!(prefs.panes(width, true, Some(&a)).left, Some(430.));
    assert_eq!(prefs.interface.size, 15);
    assert_eq!(prefs.writing.font, Typeface::Serif);
    prefs.workspace_splits.remove(&a);
    prefs.reset(SettingsPage::Appearance);
    assert_eq!(prefs.interface.size, 13);
    assert_eq!(prefs.writing.font, Typeface::Serif);
    assert!(prefs.pin_tree_files);
    prefs.reset(SettingsPage::Files);
    assert!(!prefs.pin_tree_files);
    prefs.reset(SettingsPage::Writing);
    prefs.save(dir.path()).unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!(loaded.panes(width, true, Some(&a)).left, Some(500.));
    assert_eq!(loaded.panes(width, true, Some(&b)).left, Some(560.));
    assert_eq!(loaded.writing, Writing::default());
}

#[test]
fn shrink_hide_and_restore_without_overwriting_folder_ratio() {
    let root = Path::new("合同");
    let mut s = Settings::default();
    s.workspace_splits.insert(root.into(), 75);
    for width in [320., 720., 721., 960., 961., 1241., 2000.] {
        let g = s.panes(width, true, Some(root));
        assert_eq!(g.sidebar, if width >= 961. { 240. } else { 0. });
        if width < 721. {
            assert!(g.left.is_none());
            assert!(g.dragged_ratio(500., false).is_none());
        } else {
            let left = g.left.unwrap();
            let available = g.content - SPLITTER;
            assert!(left >= MIN_PANE && available - left >= MIN_PANE);
            assert_eq!(left, (available * 0.75).min(available - MIN_PANE));
        }
    }
    let g = s.panes(1241., true, None);
    assert_eq!(g.dragged_ratio(640., false), Some(40));
    assert_eq!(g.dragged_ratio(400., true), Some(40));
    assert_eq!(g.dragged_ratio(0., true), Some(36));
    assert_eq!(g.dragged_ratio(2000., false), Some(64));
    assert_eq!(s.panes(600., false, None).sidebar, 240.);
    assert_eq!(s.panes(599., false, None).sidebar, 0.);
    assert_eq!(s.workspace_splits[root], 75);
}

#[test]
fn invalid_numeric_choices_fall_back_and_corrupt_files_report_an_error() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path,r#"{"layout":{"width":0,"row_height":0,"split":200},"interface":{"theme":"Light","size":0},"writing":{"leading_percent":0,"font":"Mono"},"workspace_splits":{"a":0,"b":85}}"#).unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert_eq!(s.interface.theme, Appearance::Light);
    assert_eq!(s.interface.size, 13);
    assert_eq!(s.layout, Layout::default());
    assert_eq!(s.writing.font, Typeface::Mono);
    assert_eq!(s.writing.leading_percent, 175);
    assert_eq!(s.workspace_splits.len(), 1);
    fs::write(&path, b"{").unwrap();
    assert!(Settings::load(dir.path()).is_err());
    assert_eq!(fs::read(path).unwrap(), b"{");
}

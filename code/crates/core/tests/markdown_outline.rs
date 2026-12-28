use titora_core::{Document, MarkdownOutline};

#[test]
fn recognizes_gfm_headings_and_uses_real_parents_when_levels_are_skipped() {
    let source = "前言\n\n## 合同 **修订**\n\n> ##### [甲方](a) 的 `编号`\n\n- #### 条款 ![附件](a.png)\n\n正文第一行\n及<i>第二行</i>\n====\n\n###\n";
    let outline = MarkdownOutline::parse(source).unwrap();
    let headings = outline
        .headings
        .iter()
        .map(|h| (h.title.as_str(), h.level, h.depth, h.row))
        .collect::<Vec<_>>();
    assert_eq!(
        headings,
        [
            ("合同 修订", 2, 0, 2),
            ("甲方 的 编号", 5, 1, 4),
            ("条款 附件", 4, 1, 6),
            ("正文第一行 及第二行", 1, 0, 8),
            ("", 3, 1, 12),
        ]
    );
    assert_eq!(outline.section_at(0), None);
    assert_eq!(outline.section_at(5), Some(1));
    assert_eq!(outline.section_at(10), Some(3));
    assert_eq!(outline.section_at(u32::MAX), Some(4));
}

#[test]
fn empty_atx_headings_keep_their_own_source_rows() {
    let outline = MarkdownOutline::parse("#\n\n##\n\n###\n").unwrap();
    assert_eq!(outline.headings.len(), 3);
    for (i, heading) in outline.headings.iter().enumerate() {
        assert_eq!(heading.row, 2 * i as u32);
        assert!(heading.title.is_empty());
    }
}

#[test]
fn ignores_literals_and_horizontal_rules_and_keeps_duplicate_destinations() {
    let source = "~~~md\n# 不是章节\n~~~\n\n    ## 代码\n\n\\# 普通文字\n\n---\n\n# 项目\n\n备注\n----\n\n# 项目\n\n## 备注\n";
    let outline = MarkdownOutline::parse(source).unwrap();
    assert_eq!(
        outline.headings.iter().map(|h| h.row).collect::<Vec<_>>(),
        [10, 12, 15, 17]
    );
    assert_eq!(outline.fragment_row("%E9%A1%B9%E7%9B%AE-1"), Some(15));
    assert_eq!(outline.fragment_row("备注"), Some(12));
    assert_eq!(outline.fragment_row("备注-1"), Some(17));
    assert_eq!(outline.fragment_row("备注-2"), None);
    assert_eq!(outline.section_at(13), Some(1));
    assert_eq!(outline.section_at(16), Some(2));
    assert_eq!(outline.headings[1].title, outline.headings[3].title);
    assert!(
        MarkdownOutline::parse("无标题\n")
            .unwrap()
            .headings
            .is_empty()
    );
}

#[test]
fn outlines_use_the_current_editor_revision_and_relocated_crlf_lines() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("合同.md");
    std::fs::write(&path, "\u{feff}# 中文🙂\r\n\r\n## 金额\r\n").unwrap();
    let (mut doc, source) = Document::open(&path).unwrap();
    let revision = source.replace("## 金额", "## 金额\n\n补充条款\n\n## 金额");
    let headings = MarkdownOutline::parse(&revision).unwrap().headings;
    assert_eq!(headings.len(), 3);
    assert_eq!(headings[2].row, 6);
    assert_eq!(
        revision.lines().nth(headings[2].row as usize),
        Some("## 金额")
    );
    assert_eq!(Document::open(&path).unwrap().1, source);
    doc.save(&revision).unwrap();
    assert_eq!(
        MarkdownOutline::parse(&Document::open(&path).unwrap().1)
            .unwrap()
            .headings,
        headings
    );
}

#[test]
fn setext_jump_skips_leading_link_definitions_even_in_a_quote() {
    let text = "[甲]:\n  资源.md\n  \"标题\"\n合同 [链接][甲]\n第二行\n===\n\n> [乙]: b.md\n> `签字\n> 日期`\n> ----\n> 后记\n";
    let outline = MarkdownOutline::parse(text).unwrap();
    assert_eq!(
        outline
            .headings
            .iter()
            .map(|h| (h.title.as_str(), h.row))
            .collect::<Vec<_>>(),
        [("合同 链接 第二行", 3), ("签字 日期", 8)]
    );
    assert_eq!(outline.section_at(7), Some(0));
}

#[test]
fn navigation_page_survives_restart_and_older_sessions_default_to_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    std::fs::write(&path, r#"{"tabs":[],"preview":true}"#).unwrap();
    let mut session = titora_core::Session::load(dir.path()).unwrap();
    assert!(!session.show_outline);
    session.show_outline = true;
    session.save(dir.path()).unwrap();
    let saved = titora_core::Session::load(dir.path()).unwrap();
    assert!(saved.show_outline && saved.preview);
}

#[test]
fn long_report_maps_every_repeated_heading_to_its_own_source_line() {
    use std::{fmt::Write, time::Instant};
    let mut source = String::from("# 项目汇总\n\n");
    for n in 0..6000 {
        writeln!(
            source,
            "## 项目 {n}\n\n### 签收\n\n签收说明 {n}\n\n~~~markdown\n## 代码示例\n~~~\n"
        )
        .unwrap();
    }
    let started = Instant::now();
    let outline = MarkdownOutline::parse(&source).unwrap();
    eprintln!(
        "{} bytes, {} headings in {:?}",
        source.len(),
        outline.headings.len(),
        started.elapsed()
    );
    assert_eq!(outline.headings.len(), 12001);
    for n in 0..6000usize {
        let i = 2 * n + 1;
        let row = (2 + n * 10) as u32;
        assert_eq!(outline.headings[i].title, format!("项目 {n}"));
        assert_eq!(outline.headings[i].row, row);
        assert_eq!(outline.headings[i + 1].title, "签收");
        assert_eq!(outline.headings[i + 1].row, row + 2);
        assert_eq!(outline.section_at(row + 8), Some(i + 1));
    }
}

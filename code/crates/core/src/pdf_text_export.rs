//! Preserve source page breaks and publish a complete, new text file atomically.
use std::{
    io::{self, Write},
    ops::RangeInclusive,
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

/// A fully extracted revision held in a private temporary file until publication.
#[derive(Debug)]
pub struct PreparedPdfText {
    pub(crate) staged: TempPath,
    target: PathBuf,
    missing: Vec<usize>,
}

impl PreparedPdfText {
    pub fn pages_without_text(&self) -> &[usize] {
        &self.missing
    }

    pub fn review_note(&self) -> Option<String> {
        if self.missing.is_empty() {
            return None;
        }
        let mut ranges = Vec::new();
        let mut pages = self.missing.iter().copied().peekable();
        while let Some(first) = pages.next() {
            let mut last = first;
            while pages.next_if_eq(&(last + 1)).is_some() {
                last += 1;
            }
            ranges.push(page_span(first, last));
        }
        Some(crate::ui_format!(
            "第 {} 页没有可提取文字。TXT 将保留这些页的分页位置。",
            "Pages {} contain no extractable text. The TXT file will keep their page breaks.",
            ranges.join("、")
        ))
    }

    pub fn publish(self) -> io::Result<usize> {
        self.staged.persist_noclobber(self.target)?;
        Ok(self.missing.len())
    }
}

fn page_span(first: usize, last: usize) -> String {
    if first == last {
        first.to_string()
    } else {
        format!("{first}–{last}")
    }
}

pub(crate) fn prepare(
    count: usize,
    copyable: bool,
    pages: RangeInclusive<usize>,
    path: &Path,
    cancelled: impl Fn() -> bool,
    mut text: impl FnMut(usize) -> io::Result<String>,
) -> io::Result<PreparedPdfText> {
    let check = || {
        if cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                crate::i18n::tr("文字提取已取消"),
            ))
        } else {
            Ok(())
        }
    };
    check()?;
    if !copyable {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            crate::i18n::tr("PDF 限制文字复制"),
        ));
    }
    if pages.is_empty() || *pages.start() == 0 || *pages.end() > count {
        return Err(io::Error::other(crate::i18n::tr("无效的导出页码范围")));
    }
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
    {
        return Err(io::Error::other(crate::i18n::tr("请使用 .txt 扩展名")));
    }
    let path = std::path::absolute(path)?;
    let mut out = NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?,
    )?;
    let (first, total) = (*pages.start(), pages.clone().count());
    let last = *pages.end();
    let mut missing = Vec::new();
    for page in pages {
        check()?;
        let s = text(page)?;
        if s.trim().is_empty() {
            missing.push(page);
        }
        if page != first {
            out.write_all(b"\n\x0c\n")?;
        }
        out.write_all(s.as_bytes())?;
    }
    check()?;
    if missing.len() == total {
        return Err(io::Error::other(crate::ui_format!(
            "第 {} 页没有可提取文字，无法生成 TXT。",
            "Pages {} contain no extractable text. Cannot generate TXT.",
            page_span(first, last)
        )));
    }
    out.as_file().sync_all()?;
    check()?;
    Ok(PreparedPdfText {
        staged: out.into_temp_path(),
        target: path,
        missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn reviewed_text_preserves_absolute_page_numbers_and_never_replaces_new_files() -> io::Result<()>
    {
        let dir = tempdir()?;
        let target = dir.path().join("节选.txt");
        let extract = || {
            prepare(
                9,
                true,
                2..=8,
                &target,
                || false,
                |page| {
                    Ok(if [3, 4, 7].contains(&page) {
                        " ".into()
                    } else {
                        format!("第{page}页")
                    })
                },
            )
        };
        let plan = extract()?;
        assert_eq!(plan.pages_without_text(), &[3, 4, 7]);
        assert!(plan.review_note().unwrap().contains("第 3–4、7 页"));
        drop(plan);
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        let plan = extract()?;
        fs::write(&target, "其他进程的结果")?;
        assert!(plan.publish().is_err());
        assert_eq!(fs::read_to_string(&target)?, "其他进程的结果");
        fs::remove_file(&target)?;
        assert_eq!(extract()?.publish()?, 3);
        let output = fs::read_to_string(target)?;
        let pages: Vec<_> = output.split('\x0c').map(str::trim).collect();
        assert_eq!(pages, ["第2页", "", "", "第5页", "第6页", "", "第8页"]);
        Ok(())
    }

    #[test]
    fn all_blank_and_cancelled_extractions_discard_staged_output() -> io::Result<()> {
        let dir = tempdir()?;
        let target = dir.path().join("无文字.txt");
        let err = prepare(9, true, 5..=7, &target, || false, |_| Ok(String::new())).unwrap_err();
        assert!(err.to_string().contains("第 5–7 页"));
        let cancel = std::cell::Cell::new(false);
        let err = prepare(
            9,
            true,
            5..=7,
            &target,
            || cancel.get(),
            |_| {
                cancel.set(true);
                Ok("已读第一页".into())
            },
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }
}

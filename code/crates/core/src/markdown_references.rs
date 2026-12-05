//! Review the actual Markdown revision before handing a document to another reader.
use crate::{
    Document, MarkdownOutline, is_markdown, markdown_preview::local_image_path,
    markdown_word::parser::Tree,
};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};
use url::Url;

/// The final location may not exist yet, and batch staging uses a different directory.
pub(crate) fn output_file_url(path: &Path) -> io::Result<Url> {
    let path = std::path::absolute(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少输出目录")))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other(crate::i18n::tr("缺少文件名")))?;
    Url::from_file_path(parent.canonicalize()?.join(name))
        .map_err(|_| io::Error::other(crate::i18n::tr("输出路径无效")))
}

/// Encode a local address relative to the delivered file when it can round-trip.
pub(crate) fn delivery_link(source: &Url, output: &Url, target: &str) -> io::Result<String> {
    let url = source.join(target).map_err(io::Error::other)?;
    if url.scheme() == "file"
        && let Some(relative) = output.make_relative(&url)
    {
        for candidate in [relative.clone(), format!("./{relative}")] {
            if output
                .join(&candidate)
                .is_ok_and(|resolved| resolved == url)
            {
                return Ok(candidate);
            }
        }
    }
    Ok(url.into())
}

pub struct MarkdownReferenceIssue {
    /// One-based source line of this occurrence.
    pub line: u32,
    pub target: String,
    pub reason: String,
    pub required: bool,
}

impl std::fmt::Display for MarkdownReferenceIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "第 {} 行 · {} · {}", self.line, self.target, self.reason)
    }
}

impl Document {
    /// Separate links that can travel unchanged from required embedded resources and bookmarks.
    pub fn review_markdown_references(
        &self,
        text: &str,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Vec<MarkdownReferenceIssue>> {
        let check = || {
            if cancelled() {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    crate::i18n::tr("引用检查已取消"),
                ))
            } else {
                Ok(())
            }
        };
        check()?;
        self.require_markdown()?;
        let tree = Tree::parse(text)?;
        let base = Url::from_file_path(self.path())
            .map_err(|_| io::Error::other(crate::i18n::tr("Markdown 路径无效")))?;
        let mut issues = Vec::new();
        let mut headings = HashMap::new();
        let mut pending = vec![tree.root()];
        let mut results = HashMap::new();
        while let Some(node) = pending.pop() {
            check()?;
            let start = pending.len();
            pending.extend(node.children());
            pending[start..].reverse();
            let kind = node.kind();
            if !matches!(kind, "link" | "image") {
                continue;
            }
            let target = node.url();
            let issue = results.entry((kind, target)).or_insert_with(|| {
                if kind == "image" {
                    return local_image_path(&base, target)
                        .and_then(|p| {
                            if p.metadata()?.is_file() {
                                Ok(())
                            } else {
                                Err(io::Error::other(crate::i18n::tr("图片必须是普通文件")))
                            }
                        })
                        .err()
                        .map(|e| (true, e.to_string()));
                }
                let url = match base.join(target) {
                    Ok(url) => url,
                    Err(e) => return Some((true, e.to_string())),
                };
                if url.scheme() != "file" || url.host_str().is_some() {
                    return None;
                }
                let path = match url.to_file_path() {
                    Ok(p) => p,
                    Err(()) => return Some((false, crate::i18n::tr("本地路径无效").into())),
                };
                let internal = target.starts_with('#');
                check_target(
                    self.path(),
                    || MarkdownOutline::from_tree(&tree, text),
                    &path,
                    url.fragment(),
                    internal,
                    &mut headings,
                )
                .err()
                .map(|e| (internal, e.to_string()))
            });
            if let Some((required, reason)) = issue {
                issues.push(MarkdownReferenceIssue {
                    line: u32::try_from(node.line()).unwrap_or(1).max(1),
                    target: target.to_owned(),
                    reason: reason.clone(),
                    required: *required,
                });
            }
        }
        check()?;
        Ok(issues)
    }
}

type HeadingCache = HashMap<PathBuf, Result<HashSet<String>, String>>;

fn check_target(
    source: &Path,
    current_outline: impl FnOnce() -> MarkdownOutline,
    path: &Path,
    fragment: Option<&str>,
    internal: bool,
    cache: &mut HeadingCache,
) -> io::Result<()> {
    // A draft may still be open after another program has removed the source file.
    let same = internal || path == source;
    if !same {
        fs::metadata(path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                io::Error::new(err.kind(), crate::i18n::tr("本地目标不存在"))
            } else {
                err
            }
        })?;
    }
    let Some(fragment) = fragment.filter(|s| !s.is_empty() || internal) else {
        return Ok(());
    };
    if !is_markdown(path) {
        return Ok(());
    }
    let key = if same {
        source.to_owned()
    } else {
        path.canonicalize()?
    };
    let anchors = cache
        .entry(key.clone())
        .or_insert_with(|| {
            let outline = if source == key {
                Ok(current_outline())
            } else {
                if !key.is_file() {
                    return Err(crate::i18n::tr("标题目标必须是普通文件").into());
                }
                let disk = fs::read_to_string(&key).map_err(|e| e.to_string())?;
                MarkdownOutline::parse(disk.strip_prefix('\u{feff}').unwrap_or(&disk))
            };
            outline
                .map(|outline| outline.headings.into_iter().map(|h| h.anchor).collect())
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|reason| io::Error::other(reason.clone()))?;
    let slug = percent_encoding::percent_decode_str(fragment)
        .decode_utf8()
        .map_err(io::Error::other)?;
    if anchors.contains(slug.as_ref()) {
        Ok(())
    } else {
        Err(io::Error::other(crate::ui_format!(
            "找不到标题「{slug}」",
            "Heading “{slug}” not found"
        )))
    }
}

//! Prepare the image resources for one local Markdown revision.
use crate::markdown_word::parser::Tree;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
};
use url::Url;

pub(crate) fn local_image_url(base: &Url, target: &str) -> io::Result<Url> {
    let url = base.join(target).map_err(io::Error::other)?;
    if url.scheme() != "file" || url.host_str().is_some() {
        return Err(io::Error::other(crate::ui_format!(
            "请先将图片保存到本地：{target}",
            "Save the image locally first: {target}"
        )));
    }
    Ok(url)
}

pub(crate) fn local_image_path(base: &Url, target: &str) -> io::Result<PathBuf> {
    local_image_url(base, target)?
        .to_file_path()
        .map_err(|_| io::Error::other(crate::i18n::tr("本地图片路径无效")))
}

#[derive(Default)]
pub struct PreviewImages {
    files: HashSet<PathBuf>,
    base: Option<Url>,
    pub issues: Vec<String>,
    /// Only populated when the native viewer needs expanded image references.
    pub markdown: Option<String>,
}

impl PreviewImages {
    /// A rendered image may use percent escapes where the GFM source used literal spaces.
    pub fn file_for(&self, destination: &str) -> Option<&Path> {
        let path = local_image_path(self.base.as_ref()?, destination).ok()?;
        self.files.get(&path).map(PathBuf::as_path)
    }

    pub fn same_files(&self, other: &Self) -> bool {
        self.files == other.files
    }

    pub fn has_images(&self) -> bool {
        !self.files.is_empty() || !self.issues.is_empty()
    }

    pub fn prepare(path: &Path, text: &str) -> io::Result<Self> {
        Self::collect(path, text, true)
    }

    /// Collect local resources for a viewer that renders image references from the original text.
    pub fn resources(path: &Path, text: &str) -> io::Result<Self> {
        Self::collect(path, text, false)
    }

    fn collect(path: &Path, text: &str, expand_references: bool) -> io::Result<Self> {
        let mut result = Self::default();
        if !text.contains("![") {
            return Ok(result);
        }
        let base = Url::from_file_path(path)
            .map_err(|_| io::Error::other(crate::i18n::tr("Markdown 路径无效")))?;
        let tree = Tree::parse(text)?;
        let mut line_starts = vec![0];
        line_starts.extend(text.match_indices('\n').map(|(offset, _)| offset + 1));
        let mut pending = vec![tree.root()];
        let mut replacements = Vec::new();
        let mut canonical = false;
        let mut resources = HashMap::new();
        while let Some(node) = pending.pop() {
            if node.kind() != "image" {
                let start = pending.len();
                pending.extend(node.children());
                pending[start..].reverse();
                continue;
            }
            let target = node.url();
            let resolved = resources.entry(target).or_insert_with(|| {
                local_image_path(&base, target).and_then(|file| {
                    if file.metadata()?.is_file() {
                        Ok(file)
                    } else {
                        Err(io::Error::other(crate::i18n::tr("图片必须是普通文件")))
                    }
                })
            });
            match resolved {
                Ok(file) => {
                    result.files.insert(file.clone());
                }
                Err(err) => result.issues.push(crate::ui_format!(
                    "第 {} 行 · {} · {target} · {err}",
                    "Line {} · {} · {target} · {err}",
                    node.line(),
                    node.plain()
                )),
            }

            if !expand_references {
                continue;
            }
            // For consumers that require inline image destinations.
            // Keep the surrounding Markdown (including extensions) byte-for-byte when possible.
            let span = node
                .byte_span(&line_starts)
                .filter(|r| text.get(r.clone()).is_some_and(|s| s.starts_with("![")));
            match span {
                Some(r) if text[r.clone()].ends_with(')') => {}
                Some(r) if text[r.clone()].ends_with(']') && !text[r.clone()].contains('\n') => {
                    replacements.push((r, node.commonmark()?.trim_end().to_owned()));
                }
                _ => canonical = true,
            }
        }
        result.base = Some(base);
        if canonical {
            result.markdown = Some(tree.root().commonmark()?);
        } else if !replacements.is_empty() {
            let mut expanded = String::with_capacity(text.len());
            let mut offset = 0;
            for (span, markup) in replacements {
                if span.start < offset {
                    result.markdown = Some(tree.root().commonmark()?);
                    return Ok(result);
                }
                expanded.push_str(&text[offset..span.start]);
                expanded.push_str(&markup);
                offset = span.end;
            }
            expanded.push_str(&text[offset..]);
            result.markdown = Some(expanded);
        }
        Ok(result)
    }
}

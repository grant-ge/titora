//! Host-side registry for signed, declarative format packages. A session keeps
//! its own projection when the installed provider changes.
mod registry;
mod worker;
use crate::{Document, WorkspaceFile};
pub use registry::{Change, change, configure, installed, refresh};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::Path,
};
pub use worker::worker_main;

const MAX_SOURCE: usize = 2 * 1024 * 1024;
pub const SUPPORTED: bool = cfg!(target_os = "macos");
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub en: String,
    pub zh: String,
}
impl Label {
    pub fn localized(&self) -> &str {
        if crate::i18n::english() {
            &self.en
        } else {
            &self.zh
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub api: u32,
    pub id: String,
    pub version: u32,
    pub name: Label,
    pub extensions: Vec<String>,
    pub view: Label,
    pub block_pattern: String,
}
fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
fn validate(m: &Manifest) -> io::Result<()> {
    if m.api != 1
        || m.version == 0
        || m.id.is_empty()
        || m.id.len() > 100
        || !m
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        || m.extensions.is_empty()
        || m.extensions.len() > 8
        || m.extensions.iter().any(|s| {
            s.is_empty()
                || s.len() > 16
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
        || [&m.name.en, &m.name.zh, &m.view.en, &m.view.zh]
            .iter()
            .any(|s| s.trim().is_empty() || s.len() > 160 || s.chars().any(char::is_control))
        || m.block_pattern.len() > 4096
    {
        return Err(invalid(crate::ui_format!(
            "插件声明或 API 版本不受支持",
            "Unsupported plugin manifest or API version"
        )));
    }
    worker::pattern(&m.block_pattern)?;
    Ok(())
}

pub(crate) fn known(path: &Path) -> bool {
    registry::lookup(path).is_some()
}
pub(crate) fn available(path: &Path) -> bool {
    matches!(registry::lookup(path), Some((_, Some(_))))
}
pub(crate) fn extensions() -> Vec<String> {
    installed()
        .into_iter()
        .flat_map(|(m, _)| m.extensions)
        .collect()
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Binding {
    pub id: String,
    pub version: Option<u32>,
}
#[derive(Clone)]
pub struct PluginView {
    pub binding: Binding,
    pub label: Label,
}

pub(crate) fn open(
    path: &Path,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<(WorkspaceFile, String)> {
    open_bound(path, None, check)
}

pub(crate) fn open_bound(
    path: &Path,
    saved: Option<&Binding>,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<(WorkspaceFile, String)> {
    check()?;
    let canonical = path.canonicalize()?;
    if !path
        .extension()
        .zip(canonical.extension())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        || crate::formats::resolve(&canonical).is_some()
    {
        return Err(invalid(crate::i18n::tr("Titora 暂不支持此文件格式")));
    }
    let path = canonical;
    let (binding, provider) = match registry::lookup(&path) {
        Some((id, m)) if saved.is_none_or(|s| s.id == id) => {
            let version = m
                .as_ref()
                .map(|p| p.version)
                .or_else(|| saved.and_then(|s| s.version));
            (Binding { id, version }, m)
        }
        _ => (
            saved
                .cloned()
                .ok_or_else(|| invalid(crate::i18n::tr("Titora 暂不支持此文件格式")))?,
            None,
        ),
    };
    let reader = crate::external::open_regular(&path)?;
    let mut bytes = Vec::new();
    reader.take(MAX_SOURCE as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SOURCE || bytes.contains(&0) {
        return Err(invalid(crate::ui_format!(
            "插件仅接收 2 MiB 内的 UTF-8 文本",
            "Plugin input must be UTF-8 text within 2 MiB"
        )));
    }
    let digest = Sha256::digest(&bytes).into();
    let source = std::str::from_utf8(&bytes)
        .map_err(invalid)?
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n");
    let (label, text) = match provider {
        Some(m) => (m.view.clone(), worker::project(&m, source, check)?),
        None => (
            Label {
                en: "Plugin unavailable · read-only source".into(),
                zh: "插件不可用 · 只读原文".into(),
            },
            source,
        ),
    };
    check()?;
    Ok((
        WorkspaceFile::Text(Document::plugin(
            path,
            digest,
            PluginView { binding, label },
        )),
        text,
    ))
}

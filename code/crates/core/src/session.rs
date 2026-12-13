use crate::{DraftStore, WorkspaceFile};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedFolder {
    pub root: PathBuf,
    pub expanded: Vec<PathBuf>,
    pub collapsed: bool,
    pub automatic: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub root: Option<PathBuf>,
    pub folders: Vec<SavedFolder>,
    pub expanded: Vec<PathBuf>,
    pub tabs: Vec<SavedTab>,
    /// Unselected recovery copies stay in the recovery list until explicitly opened.
    pub review_unopened_drafts: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pdf_pages: BTreeMap<PathBuf, usize>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin_bindings: BTreeMap<PathBuf, crate::plugins::Binding>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub format_views: BTreeMap<PathBuf, [crate::formats::ViewPosition; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_views: Option<[PdfViewPosition; 2]>,
    pub active: Option<usize>,
    pub preview: bool,
    pub active_on_right: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_selection: Option<TextBookmark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_grid: Option<GridBookmark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_scroll: Option<[[f32; 2]; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_scroll_rows: Option<[(usize, f32); 2]>,
    pub show_outline: bool,
    pub pinned: Option<usize>,
    pub editing_peer: Option<usize>,
    pub temporary: Option<usize>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct PdfViewPosition {
    pub page: usize,
    pub zoom: u8,
    pub offset: [f32; 2],
}

#[derive(Clone, Serialize, Deserialize)]
pub struct GridBookmark {
    pub sheet: String,
    pub first_row: usize,
    pub first_column: usize,
    pub selected: Option<String>,
}

/// Byte offsets refer to the committed Markdown text or one editable Word paragraph.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct TextBookmark {
    pub paragraph: Option<usize>,
    pub bytes: usize,
    pub anchor: usize,
    pub caret: usize,
}

#[derive(Serialize, Deserialize)]
pub struct SavedTab {
    pub path: PathBuf,
    #[serde(default)]
    pub draft: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridBookmark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_position: Option<TextBookmark>,
}

pub struct RestoredTab {
    pub document: WorkspaceFile,
    pub text: String,
    pub draft: Option<PathBuf>,
    pub grid: Option<GridBookmark>,
    pub text_position: Option<TextBookmark>,
}

#[derive(Default)]
pub struct RestoredTabs {
    pub tabs: Vec<RestoredTab>,
    pub active: Option<usize>,
    pub pinned: Option<usize>,
    pub editing_peer: Option<usize>,
    pub temporary: Option<usize>,
    pub warnings: Vec<String>,
}

pub struct PreparedSession {
    file: NamedTempFile,
    path: PathBuf,
}
impl PreparedSession {
    pub fn publish(self) -> io::Result<()> {
        self.file.persist(self.path)?;
        Ok(())
    }
}

impl Session {
    pub fn load(dir: &Path) -> io::Result<Self> {
        match File::open(dir.join("session.json")) {
            Ok(file) => Ok(serde_json::from_reader(io::BufReader::new(file))?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        self.prepare(dir)?.publish()
    }
    pub fn prepare(&self, dir: &Path) -> io::Result<PreparedSession> {
        let mut file = NamedTempFile::new_in(dir)?;
        let mut writer = io::BufWriter::new(file.as_file_mut());
        serde_json::to_writer(&mut writer, self)?;
        io::Write::flush(&mut writer)?;
        drop(writer);
        file.as_file().sync_all()?;
        Ok(PreparedSession {
            file,
            path: dir.join("session.json"),
        })
    }

    /// Restore session documents and warm the sheet caches needed to rebuild the window.
    pub fn restore_for_editing(&self, store: Option<&DraftStore>) -> RestoredTabs {
        self.prepare_restored(self.restore_tabs(store))
    }

    /// Keep the visible split ready. Background placeholders retain their
    /// bookmark and any bound large text draft until selected.
    pub fn restore_visible(&self, store: Option<&DraftStore>) -> RestoredTabs {
        self.prepare_restored(self.restore_selected(store, true))
    }
    fn prepare_restored(&self, mut restored: RestoredTabs) -> RestoredTabs {
        for (index, tab) in restored.tabs.iter_mut().enumerate() {
            let WorkspaceFile::Excel(book) = &mut tab.document else {
                continue;
            };
            let sheet = book.initial_sheet(tab.grid.as_ref().map(|grid| grid.sheet.as_str()));
            // A split workbook may show two different sheets. Both fit in the sheet cache.
            let peer_sheet = (restored.active == Some(index)
                && restored.editing_peer == Some(index))
            .then_some(self.peer_grid.as_ref())
            .flatten()
            .map(|peer| book.initial_sheet(Some(&peer.sheet)))
            .filter(|peer| *peer != sheet);
            for index in peer_sheet.into_iter().chain(std::iter::once(sheet)) {
                if let Err(error) = book.prepare_sheet(index, &|| Ok(())) {
                    restored
                        .warnings
                        .push(format!("{}：{error}", book.path().display()));
                }
            }
        }
        restored
    }

    pub fn restore_tabs(&self, store: Option<&DraftStore>) -> RestoredTabs {
        self.restore_selected(store, false)
    }

    fn restore_selected(&self, store: Option<&DraftStore>, lazy: bool) -> RestoredTabs {
        let mut result = RestoredTabs::default();
        let mut drafts = BTreeMap::new();
        if let Some(store) = store {
            match store.entries() {
                Ok(paths) => {
                    let linked: std::collections::BTreeSet<_> =
                        self.tabs.iter().filter_map(|t| t.draft.as_ref()).collect();
                    // Delay large, explicitly bound background drafts only. Orphans still
                    // need their real path for matching and must not be silently hidden.
                    let mut deferred = BTreeMap::new();
                    if lazy {
                        for (i, saved) in self.tabs.iter().enumerate() {
                            if let Some(slot) = &saved.draft
                                && ![self.active.or(Some(0)), self.pinned, self.editing_peer]
                                    .contains(&Some(i))
                                && slot.extension().is_some_and(|ext| ext == "draft")
                            {
                                deferred.insert(slot, &saved.path);
                            }
                        }
                    }
                    for path in paths {
                        if self.review_unopened_drafts && !linked.contains(&path) {
                            continue;
                        }
                        if let Some(original) = deferred.get(&path)
                            && path.metadata().is_ok_and(|m| m.len() >= 256 * 1024)
                        {
                            drafts.insert(
                                path.clone(),
                                RestoredTab {
                                    document: WorkspaceFile::Text(crate::Document::deferred(
                                        (*original).clone(),
                                    )),
                                    text: String::new(),
                                    draft: Some(path),
                                    text_position: None,
                                    grid: None,
                                },
                            );
                            continue;
                        }
                        match DraftStore::read_tab(&path) {
                            Ok(draft) => {
                                drafts.insert(path, draft);
                            }
                            Err(err) => result.warnings.push(format!("{}：{err}", path.display())),
                        }
                    }
                }
                Err(err) => result
                    .warnings
                    .push(crate::ui_format!("草稿目录：{err}", "Draft folder: {err}")),
            }
        }
        for (old_index, saved) in self.tabs.iter().enumerate() {
            // A crash may leave the first draft newer than the session index.
            // Reserve exact draft IDs for other tabs before matching by original path.
            let slot = saved
                .draft
                .as_ref()
                .filter(|id| {
                    drafts
                        .get(*id)
                        .is_some_and(|d| d.document.path() == saved.path)
                })
                .cloned()
                .or_else(|| {
                    drafts
                        .iter()
                        .find(|(id, d)| {
                            d.document.path() == saved.path
                                && !self.tabs.iter().any(|t| t.draft.as_ref() == Some(*id))
                        })
                        .map(|(id, _)| id.clone())
                });
            let mut tab = if let Some(draft) = slot.and_then(|id| drafts.remove(&id)) {
                draft
            } else {
                let visible = [self.active.or(Some(0)), self.pinned, self.editing_peer]
                    .contains(&Some(old_index));
                let opened = match self.plugin_bindings.get(&saved.path) {
                    None if lazy && !visible && saved.path.is_file() => Ok((
                        WorkspaceFile::Text(crate::Document::deferred(saved.path.clone())),
                        String::new(),
                    )),
                    Some(binding) if crate::formats::resolve(&saved.path).is_none() => {
                        crate::plugins::open_bound(&saved.path, Some(binding), &|| Ok(()))
                    }
                    _ => WorkspaceFile::open(&saved.path),
                };
                match opened {
                    Ok((document, text)) => RestoredTab {
                        document,
                        text,
                        draft: None,
                        text_position: None,
                        grid: None,
                    },
                    Err(err) => {
                        result
                            .warnings
                            .push(format!("{}：{err}", saved.path.display()));
                        continue;
                    }
                }
            };
            if self.active == Some(old_index) {
                result.active = Some(result.tabs.len());
            }
            if self.editing_peer == Some(old_index) {
                result.editing_peer = Some(result.tabs.len());
            }
            if self.pinned == Some(old_index) {
                result.pinned = Some(result.tabs.len());
            }
            if self.temporary == Some(old_index)
                && self.pinned != self.temporary
                && self.editing_peer != self.temporary
                && tab.draft.is_none()
            {
                result.temporary = Some(result.tabs.len());
            }
            tab.grid = saved.grid.clone();
            tab.text_position = saved.text_position;
            result.tabs.push(tab);
        }
        if !self.review_unopened_drafts {
            result.tabs.extend(drafts.into_values());
        }
        if result.active.is_none() && !result.tabs.is_empty() {
            result.active = result.editing_peer.take().or(Some(0));
        }
        result
    }
}

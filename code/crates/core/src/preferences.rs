//! Local user preferences. Document formatting is stored with the document.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Typeface {
    #[default]
    System,
    Sans,
    Serif,
    Mono,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Interface {
    pub language: Language,
    pub theme: Appearance,
    pub font: Typeface,
    pub size: u8,
}
impl Default for Interface {
    fn default() -> Self {
        Self {
            language: Language::Chinese,
            theme: Appearance::System,
            font: Typeface::System,
            size: 13,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub sidebar_right: bool,
    pub width: u16,
    pub row_height: u8,
    pub split: u8,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            sidebar_right: false,
            width: 240,
            row_height: 28,
            split: 50,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Writing {
    pub inline_layout: bool,
    pub font: Typeface,
    pub size: u8,
    pub leading_percent: u16,
    pub width: u16,
}
impl Default for Writing {
    fn default() -> Self {
        Self {
            inline_layout: true,
            font: Typeface::System,
            size: 16,
            leading_percent: 175,
            width: 680,
        }
    }
}

/// Paths are relative to one workspace. A rule covers every file below its directory.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SearchExclusions(BTreeSet<PathBuf>);

impl SearchExclusions {
    pub fn directories(&self) -> &BTreeSet<PathBuf> {
        &self.0
    }

    pub fn excludes_file(&self, relative: &Path) -> bool {
        !self.0.is_empty()
            && relative
                .ancestors()
                .skip(1)
                .take_while(|p| !p.as_os_str().is_empty())
                .any(|parent| self.0.contains(parent))
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub interface: Interface,
    pub layout: Layout,
    pub writing: Writing,
    pub pin_tree_files: bool,
    pub choose_file_on_startup: bool,
    pub workspace_splits: BTreeMap<PathBuf, u8>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    workspace_search_exclusions: BTreeMap<PathBuf, SearchExclusions>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    Appearance,
    Layout,
    Files,
    Writing,
    LocalData,
    Plugins,
}

pub const SPLITTER: f32 = 1.;
pub const MIN_PANE: f32 = 360.;

pub struct PaneLayout {
    pub sidebar: f32,
    pub content: f32,
    pub left: Option<f32>,
}

impl Settings {
    pub fn search_exclusions(&self, root: &Path) -> Option<&SearchExclusions> {
        self.workspace_search_exclusions.get(root)
    }

    /// Store the selected directory under its canonical workspace. Both come from the local filesystem.
    pub fn exclude_search_directory(&mut self, root: &Path, directory: &Path) -> io::Result<()> {
        let directory = directory.canonicalize()?;
        let relative = directory
            .strip_prefix(root)
            .ok()
            .filter(|path| !path.as_os_str().is_empty() && directory.is_dir())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    crate::i18n::tr("请选择当前工作区内的子目录"),
                )
            })?;
        self.workspace_search_exclusions
            .entry(root.to_owned())
            .or_default()
            .0
            .insert(relative.to_owned());
        Ok(())
    }

    pub fn clear_search_exclusions(&mut self, root: &Path) {
        self.workspace_search_exclusions.remove(root);
    }

    pub fn include_search_directory(&mut self, root: &Path, relative: &Path) {
        if let Some(scope) = self.workspace_search_exclusions.get_mut(root) {
            scope.0.remove(relative);
            if scope.0.is_empty() {
                self.workspace_search_exclusions.remove(root);
            }
        }
    }

    pub fn reset(&mut self, page: SettingsPage) {
        match page {
            SettingsPage::Appearance => self.interface = Interface::default(),
            SettingsPage::Layout => self.layout = Layout::default(),
            SettingsPage::Files => {
                self.pin_tree_files = false;
                self.choose_file_on_startup = false;
            }
            SettingsPage::LocalData | SettingsPage::Plugins => {}
            SettingsPage::Writing => self.writing = Writing::default(),
        }
    }

    pub fn load(dir: &Path) -> io::Result<Self> {
        let file = match File::open(dir.join("settings.json")) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err),
        };
        #[derive(Deserialize)]
        struct Stored {
            #[serde(flatten)]
            current: Settings,
            theme: Option<Appearance>,
            sidebar_right: Option<bool>,
            serif: Option<bool>,
        }
        let stored: Stored = serde_json::from_reader(file)?;
        let mut s = stored.current;
        if let Some(theme) = stored.theme {
            s.interface.theme = theme;
        }
        if let Some(right) = stored.sidebar_right {
            s.layout.sidebar_right = right;
        }
        if stored.serif == Some(true) {
            s.writing.font = Typeface::Serif;
        }
        fn validate<T: Eq + Copy>(v: &mut T, choices: &[T]) {
            if !choices.contains(v) {
                *v = choices[0];
            }
        }
        validate(&mut s.interface.size, &[13, 14, 15]);
        validate(
            &mut s.interface.font,
            &[Typeface::System, Typeface::Sans, Typeface::Serif],
        );
        validate(&mut s.layout.width, &[240, 192, 288, 336]);
        validate(&mut s.layout.row_height, &[28, 24, 34]);
        validate(&mut s.layout.split, &[50, 60, 40]);
        validate(&mut s.writing.size, &[16, 14, 18, 20, 24]);
        validate(&mut s.writing.leading_percent, &[175, 150, 200]);
        validate(&mut s.writing.width, &[680, 560, 800]);
        s.workspace_splits.retain(|_, p| (1..100).contains(p));
        Ok(s)
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let file = NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file(), self)?;
        file.as_file().sync_all()?;
        file.persist(dir.join("settings.json"))?;
        Ok(())
    }

    pub fn panes(&self, width: f32, split: bool, root: Option<&Path>) -> PaneLayout {
        self.panes_with_sidebar(width, split, root, true)
    }

    pub fn panes_with_sidebar(
        &self,
        width: f32,
        split: bool,
        root: Option<&Path>,
        show_sidebar: bool,
    ) -> PaneLayout {
        let sidebar_width = f32::from(self.layout.width);
        let required = if split {
            MIN_PANE * 2. + SPLITTER
        } else {
            MIN_PANE
        };
        let sidebar = if show_sidebar && width - sidebar_width >= required {
            sidebar_width
        } else {
            0.
        };
        let content = (width - sidebar).max(0.);
        let available = content - SPLITTER;
        let left = (split && available >= MIN_PANE * 2.).then(|| {
            let ratio = root
                .and_then(|p| self.workspace_splits.get(p))
                .copied()
                .unwrap_or(self.layout.split);
            (available * f32::from(ratio) / 100.).clamp(MIN_PANE, available - MIN_PANE)
        });
        PaneLayout {
            sidebar,
            content,
            left,
        }
    }
}

impl PaneLayout {
    pub fn dragged_ratio(&self, pointer_x: f32, sidebar_right: bool) -> Option<u8> {
        self.left?;
        let offset = if sidebar_right { 0. } else { self.sidebar };
        let available = self.content - SPLITTER;
        let x = (pointer_x - offset).clamp(MIN_PANE, available - MIN_PANE);
        Some((100. * x / available).round().clamp(1., 99.) as u8)
    }
}

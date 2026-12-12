#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use titora_core::i18n::tr;

#[macro_use]
extern crate titora_core;
mod dialogs;
mod folder_find;
mod instance;
mod quick_open;
mod settings;
#[cfg(target_os = "macos")]
mod web_preview;
mod workspace;
use gpui::{prelude::*, *};
use gpui_component::Root;
use gpui_component_assets::Assets;
use std::{borrow::Cow, io, path::PathBuf};
use workspace::Workspace;

const PRODUCT_NAME: &str = "Titora";
const PRODUCT_WEBSITE: &str = "https://titora.app";
const WORDMARK_ASSET: &str = "brand/titora-wordmark.svg";

struct DesktopAssets;

const APP_ASSETS: &[(&str, &[u8])] = &[
    (
        WORDMARK_ASSET,
        include_bytes!("../../../packaging/assets/titora-wordmark.svg"),
    ),
    (
        "brand/clipboard.svg",
        include_bytes!("../../../packaging/assets/clipboard.svg"),
    ),
    (
        "brand/align-left.svg",
        include_bytes!("../../../packaging/assets/align-left.svg"),
    ),
    (
        "brand/align-center.svg",
        include_bytes!("../../../packaging/assets/align-center.svg"),
    ),
    (
        "brand/align-right.svg",
        include_bytes!("../../../packaging/assets/align-right.svg"),
    ),
    (
        "brand/align-justify.svg",
        include_bytes!("../../../packaging/assets/align-justify.svg"),
    ),
    (
        "brand/paragraph.svg",
        include_bytes!("../../../packaging/assets/paragraph.svg"),
    ),
    (
        "brand/grid.svg",
        include_bytes!("../../../packaging/assets/grid.svg"),
    ),
    (
        "brand/filter.svg",
        include_bytes!("../../../packaging/assets/filter.svg"),
    ),
    (
        "brand/save.svg",
        include_bytes!("../../../packaging/assets/save.svg"),
    ),
];

impl AssetSource for DesktopAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = APP_ASSETS.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut assets = Assets.list(path)?;
        assets.extend(
            APP_ASSETS
                .iter()
                .filter(|(name, _)| name.starts_with(path))
                .map(|(name, _)| SharedString::from(*name)),
        );
        Ok(assets)
    }
}

actions!(
    titora,
    [
        Save,
        SaveAs,
        CloseDocument,
        NavigateBack,
        ReopenDocument,
        TogglePreview,
        PinPreview,
        NewDocument,
        FindFile,
        FindInFolder,
        FindWord,
        FindInBook,
        FindPagedText,
        GoToTextPage,
        BookControls,
        LeaveBookControls,
        NextWordMatch,
        PreviousWordMatch,
        ReplaceWordMatch,
        ReplaceAllWordMatches,
        NextFindField,
        PrevFindField,
        WordReplaceField,
        CloseWordFind,
        FocusStyles,
        FocusAlignment,
        UndoParagraph,
        RedoParagraph,
        UndoAlignment,
        RedoAlignment,
        LeaveAlignment,
        OpenFile,
        OpenRecent,
        CancelOpen,
        ShowRecovery,
        OpenFolder,
        Preferences,
        ActivateControl,
        NextSetting,
        PreviousSetting,
        ShowBatch,
        ShowOutline,
        SplitSource,
        ToggleEditGroups,
        SwitchEditGroup,
        ToggleExport,
        NextDocument,
        PreviousDocument,
        ToggleBold,
        ToggleTaskLine,
        ToggleMarkdownWriting,
        LocateMarkdownPreview,
        LocatePreviewSource,
        EditTableCell,
        SubmitTableCell,
        CancelTableCell,
        ToggleItalic,
        EditLink,
        NextLinkField,
        PreviousLinkField,
        ActivateLinkField,
        CancelLinkForm,
        ShowPrintPreview,
        PrintPrevious,
        PrintNext,
        ClosePrintPreview,
        PrintSettings,
        OpenProductWebsite,
        QuitTitora
    ]
);

enum NativeCheck {
    #[cfg(target_os = "macos")]
    Dialogs(workspace::DialogsCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Performance(workspace::PerformanceCheck),
    #[cfg(any(windows, target_os = "macos"))]
    WordPreview(workspace::WordPreviewCheck),
    #[cfg(any(windows, target_os = "macos"))]
    WordDelivery(workspace::WordDeliveryCheck),
    #[cfg(any(windows, target_os = "macos"))]
    OfficeReturn(workspace::OfficeReturnCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Scan(workspace::ScanCheck),
    #[cfg(any(windows, target_os = "macos"))]
    PdfSave(workspace::PdfSaveCheck),
    WordMarkdown(workspace::WordMarkdownCheck),
    Startup(workspace::StartupCheck),
    Files(workspace::StartupCheck),
    Preferences(workspace::PreferencesCheck),
    Groups(workspace::GroupsCheck),
    Source(workspace::SourceCheck),
    #[cfg(any(windows, target_os = "macos"))]
    MarkdownWriting(workspace::MarkdownWritingCheck),
    #[cfg(any(windows, target_os = "macos"))]
    MarkdownLocation(workspace::MarkdownLocationCheck),
    #[cfg(any(windows, target_os = "macos"))]
    MarkdownCells(workspace::MarkdownCellsCheck),
    #[cfg(any(windows, target_os = "macos"))]
    MarkdownTasks(workspace::MarkdownTasksCheck),
    #[cfg(any(windows, target_os = "macos"))]
    StartupChoice(workspace::StartupChoiceCheck),
    #[cfg(any(windows, target_os = "macos"))]
    RestoreBackground(workspace::RestoreCheck),
    #[cfg(any(windows, target_os = "macos"))]
    OfficeOpen(workspace::OpenCheck),
    #[cfg(any(windows, target_os = "macos"))]
    LocalData(workspace::LocalDataCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Recent(workspace::RecentCheck),
    #[cfg(any(windows, target_os = "macos"))]
    IndexUsage(workspace::IndexUsageCheck),
    #[cfg(any(windows, target_os = "macos"))]
    FolderSearch(workspace::FolderSearchCheck),
    #[cfg(any(windows, target_os = "macos"))]
    PdfViews(workspace::PdfViewsCheck),
    WordViews(workspace::WordViewsCheck),
    WorkbookViews(workspace::WorkbookViewsCheck),
    Composition(workspace::CompositionCheck),
    Frozen(workspace::FreezeCheck),
    #[cfg(any(target_os = "macos", windows))]
    Grid(workspace::GridCheck),
    #[cfg(any(windows, target_os = "macos"))]
    ColumnFilters(workspace::GridCheck),
    #[cfg(any(windows, target_os = "macos"))]
    MultiCriteria(workspace::MultiCriteriaCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Clause(workspace::ClauseCheck),
    #[cfg(any(windows, target_os = "macos"))]
    ImagePaste(workspace::ImagePasteCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Print(workspace::PrintCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Batch(workspace::BatchCheck),
    #[cfg(any(windows, target_os = "macos"))]
    Recovery(workspace::RecoveryCheck),
}

impl NativeCheck {
    fn directory(&self) -> &PathBuf {
        match self {
            #[cfg(target_os = "macos")]
            Self::Dialogs(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Performance(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::WordPreview(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::WordDelivery(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::OfficeReturn(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Scan(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::PdfSave(c) => &c.directory,
            Self::WordMarkdown(c) => &c.directory,
            Self::Startup(c) | Self::Files(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::MarkdownWriting(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::MarkdownLocation(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::MarkdownCells(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::MarkdownTasks(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::StartupChoice(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::RestoreBackground(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::OfficeOpen(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::LocalData(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Recent(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::IndexUsage(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::FolderSearch(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::PdfViews(c) => &c.directory,
            Self::WordViews(c) => &c.directory,
            Self::WorkbookViews(c) => &c.directory,
            Self::Source(c) => &c.directory,
            Self::Groups(c) => &c.directory,
            Self::Preferences(c) => &c.directory,
            Self::Composition(c) => &c.directory,
            Self::Frozen(c) => &c.directory,
            #[cfg(any(target_os = "macos", windows))]
            Self::Grid(c) | Self::ColumnFilters(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::MultiCriteria(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Clause(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::ImagePaste(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Print(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Batch(c) => &c.directory,
            #[cfg(any(windows, target_os = "macos"))]
            Self::Recovery(c) => &c.directory,
        }
    }
}

fn launch_args() -> io::Result<(Option<NativeCheck>, Vec<PathBuf>)> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let mode = first.as_ref().and_then(|s| s.to_str());
    if !matches!(
        mode,
        Some(
            "--verify-native-dialogs"
                | "--verify-startup"
                | "--measure-open"
                | "--verify-word-preview"
                | "--verify-word-delivery"
                | "--verify-office-return"
                | "--measure-scan"
                | "--verify-pdf-save"
                | "--verify-word-markdown"
                | "--verify-multi-criteria"
                | "--verify-csv-cancel"
                | "--verify-quote-preview"
                | "--verify-worksheet-layout"
                | "--verify-uncached-quote"
                | "--verify-open-files"
                | "--verify-finder"
                | "--verify-markdown-writing"
                | "--verify-markdown-location"
                | "--verify-markdown-cells"
                | "--verify-markdown-tasks"
                | "--verify-folder-search"
                | "--verify-index-usage"
                | "--verify-recent"
                | "--verify-startup-choice"
                | "--verify-office-open"
                | "--verify-restore-background"
                | "--verify-local-data"
                | "--verify-pdf-views"
                | "--verify-word-views"
                | "--verify-workbook-views"
                | "--verify-source-views"
                | "--verify-edit-groups"
                | "--verify-preferences"
                | "--verify-composition"
                | "--verify-image-paste"
                | "--verify-create-filter"
                | "--verify-column-filters"
                | "--verify-text-filter"
                | "--verify-row-visibility"
                | "--verify-table-rows"
                | "--verify-table-filter"
                | "--verify-table-sort"
                | "--verify-grid-colors"
                | "--verify-theme-colors"
                | "--verify-insert-column"
                | "--verify-delete-columns"
                | "--verify-conditional-formulas"
                | "--verify-clause"
                | "--verify-word-row"
                | "--verify-word-picture"
                | "--verify-delete-rows"
                | "--verify-insert-row"
                | "--verify-formula-sort"
                | "--verify-visible-grid"
                | "--verify-grid"
                | "--verify-frozen"
                | "--verify-formulas"
                | "--verify-recovery"
                | "--verify-batch"
                | "--verify-print-preview"
        )
    ) {
        return Ok((
            None,
            first.into_iter().chain(args).map(PathBuf::from).collect(),
        ));
    }
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            crate::tr("验收入口需要独立目录与有效的阶段参数"),
        )
    };
    let directory = args.next().map(PathBuf::from).ok_or_else(invalid)?;
    let mut initial = vec![];
    let check = match mode {
        #[cfg(target_os = "macos")]
        Some("--verify-native-dialogs") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Dialogs(workspace::DialogsCheck::prepare(directory, &mut initial)?)
        }
        Some("--verify-word-markdown") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::WordMarkdown(workspace::WordMarkdownCheck::prepare(
                directory,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some(mode @ ("--verify-column-filters" | "--verify-create-filter")) => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::ColumnFilters(workspace::GridCheck::prepare(
                directory,
                &mut initial,
                mode,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some(
            mode @ ("--verify-csv-cancel" | "--verify-quote-preview" | "--verify-worksheet-layout"),
        ) => {
            let source = PathBuf::from(args.next().ok_or_else(invalid)?);
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Grid(workspace::GridCheck::quote_export(
                mode,
                directory,
                source,
                &mut initial,
            )?)
        }
        #[cfg(any(target_os = "macos", windows))]
        Some("--verify-uncached-quote") => {
            let source = PathBuf::from(args.next().ok_or_else(invalid)?);
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::MultiCriteria(workspace::MultiCriteriaCheck::from_returned_file(
                directory,
                source,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-multi-criteria") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::MultiCriteria(workspace::MultiCriteriaCheck::prepare(
                directory,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-pdf-save") => {
            let source = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::PdfSave(workspace::PdfSaveCheck::prepare(
                directory,
                source,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-office-return") => {
            let quote = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let contract = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            initial.extend([quote.clone(), contract.clone()]);
            NativeCheck::OfficeReturn(workspace::OfficeReturnCheck::prepare(
                directory, quote, contract,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-word-delivery") => {
            let source = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let phase = args.next();
            let interrupt = phase.as_deref() == Some(std::ffi::OsStr::new("cancel"));
            if phase.is_some() && !interrupt || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::WordDelivery(workspace::WordDeliveryCheck::prepare(
                directory,
                source,
                interrupt,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-word-preview") => {
            let source = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            if !reopen {
                initial.push(directory.join("working.docx"));
            }
            NativeCheck::WordPreview(workspace::WordPreviewCheck::prepare(
                directory, source, reopen,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--measure-scan") => {
            let source = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Scan(workspace::ScanCheck::prepare(directory, source, reopen)?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--measure-open") => {
            let source = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if (phase.is_some() && !reopen) || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Performance(workspace::PerformanceCheck::prepare(
                directory, source, reopen,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some(mode @ ("--verify-clause" | "--verify-word-row" | "--verify-word-picture")) => {
            let phase = args.next();
            let recover = phase.as_deref() == Some(std::ffi::OsStr::new("recover"))
                && mode != "--verify-clause";
            if phase.is_some() && !recover || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Clause(workspace::ClauseCheck::prepare(
                directory,
                &mut initial,
                mode,
                recover,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-markdown-writing") => {
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::MarkdownWriting(workspace::MarkdownWritingCheck::prepare(
                directory,
                reopen,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-markdown-location") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::MarkdownLocation(workspace::MarkdownLocationCheck::prepare(
                directory,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-markdown-cells") => {
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::MarkdownCells(workspace::MarkdownCellsCheck::prepare(
                directory,
                reopen,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-markdown-tasks") => {
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::MarkdownTasks(workspace::MarkdownTasksCheck::prepare(
                directory,
                reopen,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-startup-choice") => {
            let phase = args
                .next()
                .and_then(|v| v.into_string().ok())
                .ok_or_else(invalid)?;
            let paths: Vec<_> = args.map(PathBuf::from).collect();
            if (phase == "explicit" && paths.len() != 1)
                || (phase != "explicit" && !paths.is_empty())
            {
                return Err(invalid());
            }
            initial.extend(paths);
            NativeCheck::StartupChoice(workspace::StartupChoiceCheck::prepare(
                directory,
                phase,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-restore-background") => {
            let mode = args.next().ok_or_else(invalid)?;
            let word = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let workbook = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let pdf = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            if (mode != "ordinary" && mode != "incoming") || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::RestoreBackground(workspace::RestoreCheck::prepare(
                directory,
                word,
                workbook,
                pdf,
                mode == "incoming",
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-office-open") => {
            let source = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let workbook = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            let pdf = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::OfficeOpen(workspace::OpenCheck::prepare(
                directory,
                source,
                workbook,
                pdf,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-local-data") => {
            let reopen = match args.next().as_deref().and_then(|s| s.to_str()) {
                Some("reopen") => true,
                Some("prepare") => false,
                _ => return Err(invalid()),
            };
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::LocalData(workspace::LocalDataCheck::prepare(
                directory,
                reopen,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-recent") => {
            let phase = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Recent(workspace::RecentCheck::prepare(
                directory,
                phase,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-index-usage") => {
            let workbook = args.next().map(PathBuf::from).ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::IndexUsage(workspace::IndexUsageCheck::prepare(
                directory,
                workbook,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-folder-search") => {
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::FolderSearch(workspace::FolderSearchCheck::prepare(
                directory,
                reopen,
                &mut initial,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-pdf-views") => {
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::PdfViews(workspace::PdfViewsCheck::prepare(
                directory,
                reopen,
                &mut initial,
            )?)
        }
        Some(
            mode @ ("--verify-edit-groups"
            | "--verify-source-views"
            | "--verify-workbook-views"
            | "--verify-word-views"),
        ) => {
            let phase = args.next();
            let reopen = phase.as_deref() == Some(std::ffi::OsStr::new("reopen"));
            if phase.is_some() && !reopen || args.next().is_some() {
                return Err(invalid());
            }
            if mode == "--verify-word-views" {
                NativeCheck::WordViews(workspace::WordViewsCheck::prepare(
                    directory,
                    reopen,
                    &mut initial,
                )?)
            } else if mode == "--verify-workbook-views" {
                NativeCheck::WorkbookViews(workspace::WorkbookViewsCheck::prepare(
                    directory,
                    reopen,
                    &mut initial,
                )?)
            } else if mode == "--verify-source-views" {
                NativeCheck::Source(workspace::SourceCheck::prepare(
                    directory,
                    reopen,
                    &mut initial,
                )?)
            } else {
                NativeCheck::Groups(workspace::GroupsCheck::prepare(
                    directory,
                    reopen,
                    &mut initial,
                )?)
            }
        }
        Some("--verify-frozen") => {
            let phase = args.next().ok_or_else(invalid)?;
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Frozen(workspace::FreezeCheck::prepare(
                directory,
                &phase.to_string_lossy(),
                &mut initial,
            )?)
        }
        Some("--verify-preferences") => {
            let phase = args.next().ok_or_else(invalid)?;
            if !(phase == "edit" || phase == "reopen") || args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Preferences(workspace::PreferencesCheck::prepare(
                directory,
                phase == "reopen",
                &mut initial,
            )?)
        }
        #[cfg(any(target_os = "macos", windows))]
        Some("--verify-image-paste") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::ImagePaste(workspace::ImagePasteCheck::prepare(
                directory,
                &mut initial,
            )?)
        }
        #[cfg(any(target_os = "macos", windows))]
        Some(
            mode @ ("--verify-grid"
            | "--verify-text-filter"
            | "--verify-row-visibility"
            | "--verify-table-rows"
            | "--verify-table-filter"
            | "--verify-table-sort"
            | "--verify-grid-colors"
            | "--verify-theme-colors"
            | "--verify-insert-column"
            | "--verify-delete-columns"
            | "--verify-conditional-formulas"
            | "--verify-delete-rows"
            | "--verify-insert-row"
            | "--verify-formula-sort"
            | "--verify-visible-grid"
            | "--verify-formulas"),
        ) => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Grid(workspace::GridCheck::prepare(
                directory,
                &mut initial,
                mode,
            )?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-print-preview") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Print(workspace::PrintCheck::prepare(directory, &mut initial)?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-batch") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Batch(workspace::BatchCheck::prepare(directory, &mut initial)?)
        }
        #[cfg(any(windows, target_os = "macos"))]
        Some("--verify-recovery") => {
            let phase = args.next().ok_or_else(invalid)?;
            let replay_from = match args.next() {
                Some(flag) if flag == "--replay-from" => {
                    Some(args.next().map(PathBuf::from).ok_or_else(invalid)?)
                }
                None => None,
                _ => return Err(invalid()),
            };
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Recovery(workspace::RecoveryCheck::prepare(
                directory,
                phase.to_str().ok_or_else(invalid)?,
                replay_from,
            )?)
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        Some(
            "--verify-image-paste"
            | "--verify-create-filter"
            | "--verify-column-filters"
            | "--verify-multi-criteria"
            | "--verify-csv-cancel"
            | "--verify-quote-preview"
            | "--verify-worksheet-layout"
            | "--verify-uncached-quote"
            | "--verify-text-filter"
            | "--verify-row-visibility"
            | "--verify-table-rows"
            | "--verify-table-filter"
            | "--verify-table-sort"
            | "--verify-grid-colors"
            | "--verify-theme-colors"
            | "--verify-insert-column"
            | "--verify-delete-columns"
            | "--verify-conditional-formulas"
            | "--verify-delete-rows"
            | "--verify-insert-row"
            | "--verify-formula-sort"
            | "--verify-visible-grid"
            | "--verify-grid"
            | "--verify-formulas"
            | "--verify-print-preview"
            | "--verify-batch"
            | "--verify-recovery",
        ) => {
            return Err(io::Error::other(crate::tr(
                "此验收需要 macOS 或 Windows 桌面",
            )));
        }
        Some("--verify-composition") => {
            let extension = args.next().unwrap_or_else(|| "md".into());
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::Composition(workspace::CompositionCheck::prepare(
                directory,
                extension.to_str().ok_or_else(invalid)?,
                &mut initial,
            )?)
        }
        _ => {
            initial.extend(args.map(PathBuf::from));
            if mode != Some("--verify-open-files") && !initial.is_empty() {
                return Err(invalid());
            }
            let check = workspace::StartupCheck::create(directory)?;
            if mode == Some("--verify-startup") {
                initial.push(check.document.clone());
                NativeCheck::Startup(check)
            } else {
                NativeCheck::Files(check)
            }
        }
    };
    Ok((Some(check), initial))
}

fn install_menus(cx: &mut App) {
    cx.set_menus(vec![
        Menu {
            name: PRODUCT_NAME.into(),
            items: vec![
                MenuItem::action(crate::tr("设置…"), Preferences),
                MenuItem::action(crate::tr("官方网站"), OpenProductWebsite),
                MenuItem::separator(),
                MenuItem::action(crate::tr("退出 Titora"), QuitTitora),
            ],
        },
        Menu {
            name: crate::tr("文件").into(),
            items: vec![
                MenuItem::action(crate::tr("新建…"), NewDocument),
                MenuItem::action(crate::tr("打开文件…"), OpenFile),
                MenuItem::action(crate::tr("打开文件夹…"), OpenFolder),
                MenuItem::action(crate::tr("最近打开…"), OpenRecent),
                MenuItem::action(crate::tr("快速打开…"), FindFile),
                MenuItem::action(crate::tr("在文件夹中查找…"), FindInFolder),
                MenuItem::separator(),
                MenuItem::action(crate::tr("重新打开关闭的文件"), ReopenDocument),
                MenuItem::action(crate::tr("关闭文档"), CloseDocument),
                MenuItem::action(crate::tr("保存"), Save),
                MenuItem::action(crate::tr("另存为…"), SaveAs),
                MenuItem::action(crate::tr("导出…"), ToggleExport),
                #[cfg(any(windows, target_os = "macos"))]
                MenuItem::action(crate::tr("排印预览…"), ShowPrintPreview),
                MenuItem::action(crate::tr("批量转换…"), ShowBatch),
                MenuItem::separator(),
                MenuItem::action(crate::tr("恢复草稿…"), ShowRecovery),
                MenuItem::action(crate::tr("取消正在打开的文件"), CancelOpen),
            ],
        },
        Menu {
            name: crate::tr("编辑").into(),
            items: vec![
                MenuItem::action(crate::tr("剪切"), gpui_component::input::Cut),
                MenuItem::action(crate::tr("复制"), gpui_component::input::Copy),
                MenuItem::action(crate::tr("粘贴"), gpui_component::input::Paste),
                MenuItem::action(crate::tr("全选"), gpui_component::input::SelectAll),
                MenuItem::separator(),
                MenuItem::action(crate::tr("切换即时排版与源码"), ToggleMarkdownWriting),
                MenuItem::action(crate::tr("在预览中定位源码光标"), LocateMarkdownPreview),
                MenuItem::action(crate::tr("定位预览顶部的源码"), LocatePreviewSource),
                MenuItem::action(crate::tr("编辑 Markdown 表格单元格…"), EditTableCell),
                MenuItem::action(crate::tr("切换本行 Markdown 任务"), ToggleTaskLine),
                MenuItem::separator(),
                MenuItem::action(crate::tr("查找 Word 正文…"), FindWord),
                MenuItem::action(crate::tr("替换 Word 正文…"), WordReplaceField),
            ],
        },
        Menu {
            name: crate::tr("格式").into(),
            items: vec![
                MenuItem::action(crate::tr("加粗"), ToggleBold),
                MenuItem::action(crate::tr("强调"), ToggleItalic),
                MenuItem::action(crate::tr("链接…"), EditLink),
            ],
        },
        Menu {
            name: crate::tr("视图").into(),
            items: vec![
                MenuItem::action(crate::tr("返回上一位置"), NavigateBack),
                MenuItem::action(crate::tr("文档大纲"), ShowOutline),
                MenuItem::action(crate::tr("切换分栏预览"), TogglePreview),
                MenuItem::action(crate::tr("固定或取消固定对照文档"), PinPreview),
                MenuItem::action(crate::tr("双栏编辑"), ToggleEditGroups),
                MenuItem::action(crate::tr("双栏编辑此文件"), SplitSource),
                MenuItem::action(crate::tr("切换编辑栏"), SwitchEditGroup),
                MenuItem::action(crate::tr("下一个文档"), NextDocument),
                MenuItem::action(crate::tr("上一个文档"), PreviousDocument),
            ],
        },
    ]);
}

fn user_data_dir() -> io::Result<PathBuf> {
    match std::env::var_os("TITORA_DATA_DIR").or_else(|| std::env::var_os("DOCONE_DATA_DIR")) {
        Some(path) => std::path::absolute(path),
        None => dirs::data_local_dir()
            .map(|p| {
                let legacy = p.join("DocOne");
                if legacy.is_dir() {
                    legacy
                } else {
                    p.join("Titora")
                }
            })
            .ok_or_else(|| io::Error::other(crate::tr("无法定位应用数据目录"))),
    }
}

fn format_cli(args: &[std::ffi::OsString]) -> io::Result<()> {
    use titora_core::plugins::{self, Change};
    if let Err(e) = plugins::configure(&user_data_dir()?) {
        eprintln!("{e}");
    }
    match args {
        [action, path] if action == "install" => plugins::change(Change::Install(path.into())),
        [action, id] if action == "rollback" => {
            plugins::change(Change::Rollback(id.to_string_lossy().into_owned()))
        }
        [action, id] if action == "remove" => {
            plugins::change(Change::Remove(id.to_string_lossy().into_owned()))
        }
        [action] if action == "list" => {
            for (m, _) in plugins::installed() {
                println!("{} v{}", m.id, m.version);
            }
            Ok(())
        }
        [action, path, query] if action == "find" => {
            let path = std::path::Path::new(path).canonicalize()?;
            let found = titora_core::folder_search::search(
                path.parent().unwrap(),
                &[PathBuf::from(
                    path.file_name()
                        .ok_or_else(|| io::Error::other("Expected file"))?,
                )],
                &mut Default::default(),
                query
                    .to_str()
                    .ok_or_else(|| io::Error::other("Expected UTF-8 query"))?,
                100,
                || false,
            )?;
            for hit in found.hits {
                println!("{}", hit.snippet);
            }
            Ok(())
        }
        [action, path] if action == "preview" => {
            let (_, text) = titora_core::WorkspaceFile::open(std::path::Path::new(path))?;
            print!("{text}");
            Ok(())
        }
        _ => Err(io::Error::other(
            "Usage: --format-plugin list | install PACKAGE | rollback ID | remove ID | preview FILE | find FILE QUERY",
        )),
    }
}

fn main() {
    let mut cli = std::env::args_os().skip(1);
    let mode = cli.next();
    let command = if mode.as_deref() == Some(std::ffi::OsStr::new("--format-worker")) {
        Some(titora_core::plugins::worker_main())
    } else if mode.as_deref() == Some(std::ffi::OsStr::new("--format-plugin")) {
        Some(format_cli(&cli.collect::<Vec<_>>()))
    } else {
        None
    };
    if let Some(result) = command {
        if let Err(e) = result {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let (check, mut initial) = launch_args().unwrap_or_else(|e| {
        eprintln!("启动失败：{e}");
        std::process::exit(if e.kind() == io::ErrorKind::InvalidInput {
            2
        } else {
            1
        })
    });
    let scratch = check.as_ref().map(NativeCheck::directory);
    let data = match scratch {
        Some(dir) => Ok(dir.join("state")),
        None => user_data_dir(),
    };
    let (data, instance) = match data
        .and_then(|d| instance::Instance::acquire(&d, &mut initial).map(|owner| (d, owner)))
    {
        Ok((data, Some(owner))) => (data, owner),
        Ok((_, None)) => return,
        Err(error) => {
            if scratch.is_some() {
                eprintln!("{error}");
            } else {
                rfd::MessageDialog::new()
                    .set_title(PRODUCT_NAME)
                    .set_description(error.to_string())
                    .show();
            }
            std::process::exit(1);
        }
    };
    if let Err(error) = titora_core::plugins::configure(&data) {
        eprintln!("Format plugins: {error}");
    }
    let app = Application::new().with_assets(DesktopAssets);
    let (sender, incoming) = async_channel::unbounded::<Vec<PathBuf>>();
    app.on_open_urls(move |urls| {
        let paths: Vec<_> = urls
            .iter()
            .filter_map(|s| {
                let url = url::Url::parse(s).ok()?;
                if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() {
                    return None;
                }
                url.to_file_path().ok()
            })
            .collect();
        if !paths.is_empty() {
            let _ = sender.try_send(paths);
        }
    });
    app.run(move |cx| {
        gpui_component::init(cx);
        settings::install_themes(cx);
        cx.bind_keys([
            KeyBinding::new("secondary-alt-b", ShowBatch, Some("Titora")),
            KeyBinding::new("secondary-shift-f", FindInFolder, None),
            KeyBinding::new("secondary-p", FindFile, None),
            #[cfg(target_os = "macos")]
            KeyBinding::new("cmd-alt-f", WordReplaceField, Some("TitoraWord")),
            #[cfg(not(target_os = "macos"))]
            KeyBinding::new("ctrl-h", WordReplaceField, Some("TitoraWord")),
            KeyBinding::new(
                "secondary-enter",
                ReplaceAllWordMatches,
                Some("TitoraWordReplace > Input"),
            ),
            KeyBinding::new("secondary-alt-shift-s", FocusStyles, Some("TitoraWord")),
            KeyBinding::new("secondary-shift-a", FocusAlignment, Some("TitoraWord")),
            KeyBinding::new("enter", ActivateControl, Some("TitoraWordAlignment")),
            KeyBinding::new("space", ActivateControl, Some("TitoraWordAlignment")),
            KeyBinding::new("tab", NextFindField, Some("TitoraWordAlignment")),
            KeyBinding::new("shift-tab", PrevFindField, Some("TitoraWordAlignment")),
            KeyBinding::new("escape", LeaveAlignment, Some("TitoraWordAlignment")),
            KeyBinding::new(
                "secondary-z",
                UndoParagraph,
                Some("TitoraSharedParagraph > Input"),
            ),
            KeyBinding::new(
                "secondary-shift-z",
                RedoParagraph,
                Some("TitoraSharedParagraph > Input"),
            ),
            #[cfg(windows)]
            KeyBinding::new(
                "ctrl-y",
                RedoParagraph,
                Some("TitoraSharedParagraph > Input"),
            ),
            KeyBinding::new("secondary-z", UndoParagraph, Some("TitoraSharedWord")),
            KeyBinding::new("secondary-shift-z", RedoParagraph, Some("TitoraSharedWord")),
            #[cfg(windows)]
            KeyBinding::new("ctrl-y", RedoParagraph, Some("TitoraSharedWord")),
            KeyBinding::new("secondary-z", UndoAlignment, Some("TitoraWordAlignment")),
            #[cfg(target_os = "macos")]
            KeyBinding::new("cmd-shift-z", RedoAlignment, Some("TitoraWordAlignment")),
            #[cfg(not(target_os = "macos"))]
            KeyBinding::new("ctrl-y", RedoAlignment, Some("TitoraWordAlignment")),
            KeyBinding::new("secondary-f", FindPagedText, Some("TitoraPagedText")),
            KeyBinding::new("secondary-g", GoToTextPage, Some("TitoraPagedText")),
            KeyBinding::new("secondary-f", FindInBook, Some("TitoraBook")),
            KeyBinding::new("f6", BookControls, Some("TitoraBook")),
            KeyBinding::new("escape", LeaveBookControls, Some("TitoraBook")),
            KeyBinding::new(
                "escape",
                LeaveBookControls,
                Some("TitoraBook > TitoraCommand"),
            ),
            KeyBinding::new("escape", LeaveBookControls, Some("TitoraBook > Input")),
            KeyBinding::new("secondary-f", FindWord, Some("TitoraWord")),
            KeyBinding::new("secondary-f", FindWord, Some("TitoraWord > Input")),
            KeyBinding::new("enter", ActivateControl, Some("TitoraWordFind")),
            KeyBinding::new("space", ActivateControl, Some("TitoraWordFindButton")),
            KeyBinding::new("enter", NextWordMatch, Some("TitoraWordQuery > Input")),
            KeyBinding::new(
                "shift-enter",
                PreviousWordMatch,
                Some("TitoraWordQuery > Input"),
            ),
            KeyBinding::new("enter", ReplaceWordMatch, Some("TitoraWordReplace > Input")),
            KeyBinding::new("escape", CloseWordFind, Some("TitoraWordFind")),
            KeyBinding::new("escape", CloseWordFind, Some("TitoraWordFind > Input")),
            KeyBinding::new("secondary-n", NewDocument, None),
            KeyBinding::new("secondary-s", Save, None),
            KeyBinding::new("secondary-shift-s", SaveAs, Some("Titora")),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "secondary-alt-left"
                } else {
                    "alt-left"
                },
                NavigateBack,
                Some("Titora"),
            ),
            KeyBinding::new("secondary-shift-t", ReopenDocument, Some("Titora")),
            KeyBinding::new("secondary-w", CloseDocument, Some("Titora")),
            KeyBinding::new("enter", ActivateControl, Some("TitoraToolbar")),
            KeyBinding::new("space", ActivateControl, Some("TitoraToolbar")),
            KeyBinding::new("secondary-o", OpenFile, None),
            KeyBinding::new("secondary-shift-o", OpenFolder, None),
            KeyBinding::new("secondary-,", Preferences, None),
            KeyBinding::new("enter", ActivateControl, Some("TitoraReference")),
            KeyBinding::new("space", ActivateControl, Some("TitoraReference")),
            KeyBinding::new("enter", ActivateControl, Some("TitoraCommand")),
            KeyBinding::new("space", ActivateControl, Some("TitoraCommand")),
            KeyBinding::new("enter", ActivateControl, Some("TitoraSettings")),
            KeyBinding::new("space", ActivateControl, Some("TitoraSettings")),
            KeyBinding::new("tab", NextFindField, Some("TitoraRecent")),
            KeyBinding::new("shift-tab", PrevFindField, Some("TitoraRecent")),
            KeyBinding::new("tab", NextSetting, Some("TitoraSettings")),
            KeyBinding::new("shift-tab", PreviousSetting, Some("TitoraSettings")),
            KeyBinding::new("enter", SubmitTableCell, Some("TitoraCell > Input")),
            KeyBinding::new("escape", CancelTableCell, Some("TitoraCell > Input")),
            KeyBinding::new("f7", ToggleMarkdownWriting, Some("TitoraMarkdown")),
            KeyBinding::new("f6", LocateMarkdownPreview, Some("Titora")),
            KeyBinding::new("shift-f6", LocatePreviewSource, Some("Titora")),
            KeyBinding::new("secondary-alt-e", EditTableCell, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-alt-x", ToggleTaskLine, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-k", EditLink, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-b", ToggleBold, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-i", ToggleItalic, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-alt-shift-2", SplitSource, Some("Titora")),
            KeyBinding::new("secondary-alt-2", ToggleEditGroups, Some("Titora")),
            KeyBinding::new("ctrl-tab", NextDocument, Some("Titora")),
            KeyBinding::new("ctrl-shift-tab", PreviousDocument, Some("Titora")),
            KeyBinding::new("f8", SwitchEditGroup, Some("Titora")),
            KeyBinding::new("secondary-alt-o", ShowOutline, None),
            #[cfg(target_os = "macos")]
            KeyBinding::new("cmd-q", QuitTitora, None),
        ]);
        for context in ["TitoraLink", "TitoraLink > Input"] {
            cx.bind_keys([
                KeyBinding::new("tab", NextLinkField, Some(context)),
                KeyBinding::new("shift-tab", PreviousLinkField, Some(context)),
                KeyBinding::new("enter", ActivateLinkField, Some(context)),
                KeyBinding::new("escape", CancelLinkForm, Some(context)),
            ]);
        }
        for context in ["TitoraWordFind", "TitoraWordFind > Input"] {
            cx.bind_keys([
                KeyBinding::new("tab", NextFindField, Some(context)),
                KeyBinding::new("shift-tab", PrevFindField, Some(context)),
            ]);
        }
        cx.bind_keys([
            KeyBinding::new("secondary-alt-p", ShowPrintPreview, Some("Titora")),
            KeyBinding::new("escape", ClosePrintPreview, Some("TitoraPrint")),
            KeyBinding::new("escape", ClosePrintPreview, Some("TitoraPrint > Input")),
            KeyBinding::new("pageup", PrintPrevious, Some("TitoraPrint")),
            KeyBinding::new("pagedown", PrintNext, Some("TitoraPrint")),
            KeyBinding::new("secondary-l", PrintSettings, Some("TitoraPrint")),
            KeyBinding::new("enter", ActivateControl, Some("TitoraPrintButton")),
            KeyBinding::new("space", ActivateControl, Some("TitoraPrintButton")),
        ]);
        for context in ["TitoraPrint", "TitoraPrint > Input"] {
            cx.bind_keys([
                KeyBinding::new("tab", NextFindField, Some(context)),
                KeyBinding::new("shift-tab", PrevFindField, Some(context)),
            ]);
        }
        let options = WindowOptions {
            #[cfg(target_os = "macos")]
            titlebar: Some(gpui_component::TitleBar::title_bar_options()),
            window_bounds: Some(WindowBounds::centered(size(px(1140.), px(760.)), cx)),
            window_min_size: Some(size(px(390.), px(420.))),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            window.set_window_title(PRODUCT_NAME);
            let view = cx.new(|cx| Workspace::new(data, instance, initial, incoming, window, cx));
            let weak = view.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                weak.update(cx, |view, cx| view.may_close(cx))
                    .unwrap_or(true)
            });
            #[cfg(any(windows, target_os = "macos"))]
            let check = match check {
                Some(NativeCheck::RestoreBackground(probe)) => {
                    probe.run(view.clone(), window);
                    None
                }
                other => other,
            };
            if check.is_some() {
                Workspace::after_open(view.clone(), window, move |view, window, cx| match check {
                    #[cfg(target_os = "macos")]
                    Some(NativeCheck::Dialogs(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Performance(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::WordPreview(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::WordDelivery(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::OfficeReturn(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Scan(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::PdfSave(check)) => check.run(view.clone(), cx),
                    Some(NativeCheck::WordMarkdown(check)) => check.run(view.clone(), cx),
                    Some(NativeCheck::Startup(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::Files(check)) => check.verify_file_open(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::MarkdownWriting(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::MarkdownLocation(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::MarkdownCells(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::MarkdownTasks(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::StartupChoice(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::RestoreBackground(_)) => unreachable!(),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::OfficeOpen(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::LocalData(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Recent(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::IndexUsage(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::FolderSearch(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::PdfViews(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::WordViews(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::WorkbookViews(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::Source(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::Groups(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::Preferences(check)) => check.run(view.clone(), window),
                    #[cfg(any(target_os = "macos", windows))]
                    Some(NativeCheck::ColumnFilters(check)) => {
                        check.run_column_filters(view.clone(), window, cx)
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Grid(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::MultiCriteria(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Clause(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::ImagePaste(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Print(check)) => check.run(view.clone(), window, cx),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Batch(check)) => check.run(view.clone(), window),
                    #[cfg(any(windows, target_os = "macos"))]
                    Some(NativeCheck::Recovery(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::Composition(check)) => check.run(view.clone(), window),
                    Some(NativeCheck::Frozen(check)) => check.start(view.clone(), window, cx),
                    None => {}
                });
            }
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect(crate::tr("无法打开 titora 窗口"));
        cx.activate(true);
    });
}

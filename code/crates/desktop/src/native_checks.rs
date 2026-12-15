//! Native acceptance entry points. Production startup does not depend on their fixtures.
use super::*;
pub(super) enum NativeCheck {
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
    #[cfg(target_os = "macos")]
    OfficeTools(workspace::OfficeToolsCheck),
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
    pub(super) fn directory(&self) -> &PathBuf {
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
            #[cfg(target_os = "macos")]
            Self::OfficeTools(c) => &c.directory,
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

pub(super) fn launch_args() -> io::Result<(Option<NativeCheck>, Vec<PathBuf>)> {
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
                | "--verify-office-tools"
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
        Some("--verify-office-tools") => {
            if args.next().is_some() {
                return Err(invalid());
            }
            NativeCheck::OfficeTools(workspace::OfficeToolsCheck::prepare(
                directory,
                &mut initial,
            )?)
        }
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

pub(super) fn dispatch(check: Option<NativeCheck>, view: Entity<Workspace>, window: &mut Window) {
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
            #[cfg(target_os = "macos")]
            Some(NativeCheck::OfficeTools(check)) => check.run(view.clone(), window),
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
}

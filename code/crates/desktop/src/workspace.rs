mod persistence;
mod saving;
mod tabs;
use tabs::{DocumentId, TabId};
#[cfg(target_os = "macos")]
#[cfg(feature = "native-checks")]
mod dialogs_check;
mod office_features;
mod resources;
mod ribbon;
#[cfg(target_os = "macos")]
#[cfg(feature = "native-checks")]
pub(crate) use dialogs_check::DialogsCheck;
use office_features::OFFICE;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod scan_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use scan_check::ScanCheck;
mod batch;
#[cfg(feature = "native-checks")]
pub(crate) use batch::WordMarkdownCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod performance_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use batch::BatchCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use performance_check::PerformanceCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod clipboard_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod image_paste_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use image_paste_check::ImagePasteCheck;
#[cfg(feature = "native-checks")]
mod composition_check;
#[cfg(feature = "native-checks")]
pub(crate) use composition_check::CompositionCheck;
mod content_tools;
mod controls;
use controls::Tone;
mod delivery;
mod ebook;
mod edit_groups;
mod format_plugins;
mod format_preview;
#[cfg(feature = "native-checks")]
mod groups_check;
#[cfg(target_os = "macos")]
mod mac_tools;
mod opening;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use opening::check::OpenCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod pdf_views_check;
mod startup;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use pdf_views_check::PdfViewsCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use recent::startup_choice_check::StartupChoiceCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use startup::check::RestoreCheck;
#[cfg(all(feature = "native-checks", target_os = "macos"))]
mod office_tools_check;
#[cfg(feature = "native-checks")]
mod word_views_check;
#[cfg(all(feature = "native-checks", target_os = "macos"))]
pub(crate) use office_tools_check::OfficeToolsCheck;
#[cfg(feature = "native-checks")]
pub(crate) use word_views_check::WordViewsCheck;
#[cfg(feature = "native-checks")]
mod workbook_views_check;
#[cfg(feature = "native-checks")]
pub(crate) use workbook_views_check::WorkbookViewsCheck;
#[cfg(feature = "native-checks")]
mod source_check;
#[cfg(feature = "native-checks")]
pub(crate) use groups_check::GroupsCheck;
#[cfg(feature = "native-checks")]
pub(crate) use source_check::SourceCheck;
mod external;
mod folder_find;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod folder_search_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use folder_search_check::FolderSearchCheck;
mod grid;
#[cfg(feature = "native-checks")]
pub(crate) use grid::FreezeCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use grid::MultiCriteriaCheck;
#[cfg(any(target_os = "macos", windows))]
#[cfg(feature = "native-checks")]
mod grid_check;
#[cfg(any(target_os = "macos", windows))]
#[cfg(feature = "native-checks")]
pub(crate) use grid_check::GridCheck;
mod folders;
mod navigation;
mod tree_menu;
use external::Watcher;
use titora_core::{DiskContent, DiskReport};
#[cfg(windows)]
mod clipboard_dib;
mod markdown_cell;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod markdown_cells_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use markdown_cells_check::MarkdownCellsCheck;
mod markdown_export;
mod markdown_image;
mod markdown_link;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod markdown_location_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use markdown_location_check::MarkdownLocationCheck;
mod markdown_preview;
mod markdown_style;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod markdown_writing_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use markdown_writing_check::MarkdownWritingCheck;
mod markdown_task;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod markdown_tasks_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod native_pointer_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use markdown_tasks_check::MarkdownTasksCheck;
mod outline;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod recovery_check;
#[cfg(feature = "native-checks")]
mod startup_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use recovery_check::RecoveryCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod clause_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod office_return_check;
mod word_alignment;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod word_delivery_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use office_return_check::OfficeReturnCheck;
mod word_pictures;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod word_preview_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use word_delivery_check::WordDeliveryCheck;
mod word_preview_images;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use clause_check::ClauseCheck;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use word_preview_check::WordPreviewCheck;
mod amounts;
mod word_compare;
mod word_find;
mod word_page;
mod word_review;
#[cfg(feature = "native-checks")]
pub(crate) use startup_check::StartupCheck;
use word_page::WordViewport;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod index_usage_check;
mod local_data;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use local_data::check::LocalDataCheck;
mod preferences;
#[cfg(feature = "native-checks")]
mod preferences_check;
mod recent;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use recent::check::RecentCheck;
mod search_usage;
use crate::settings::{Typeface, apply_theme, font_family};
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use index_usage_check::IndexUsageCheck;
#[cfg(feature = "native-checks")]
pub(crate) use preferences_check::PreferencesCheck;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_save;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod pdf_save_check;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use pdf_save_check::PdfSaveCheck;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pdf_view;
#[cfg(target_os = "linux")]
pub(crate) use pdf_view::ocr::linux_worker;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
mod print_check;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod print_preview;
#[cfg(any(windows, target_os = "macos"))]
#[cfg(feature = "native-checks")]
pub(crate) use print_check::PrintCheck;
mod word_to_markdown;
use crate::dialogs;
use crate::quick_open::{Pick, QuickOpen};
use crate::{FindFile, NewDocument, OpenFile, OpenFolder, Preferences, Save, settings::Settings};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
    text::TextView,
};
use grid::GridState;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use pdf_view::{PdfChanged, PdfExported, PdfTab, PdfViewer};
use rfd::{
    AsyncFileDialog as FileDialog, AsyncMessageDialog as MessageDialog, MessageButtons,
    MessageDialogResult,
};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use titora_core::{
    DraftStore, FileIndex, GridBookmark, SavedTab, Session, TextBookmark, Tree, WorkspaceFile,
};

fn document_dialog() -> FileDialog {
    // Unregistered and extensionless text files are also eligible for preview.
    FileDialog::new()
}

enum EditorKind {
    Source,
    Cell,
    Paragraph,
}

struct Tab {
    deferred: Option<startup::DeferredTab>,
    identity: TabId,
    generation: u64,
    temporary: bool,
    watch: Watcher,
    external: Option<DiskReport>,
    local_edits: u64,
    saved_revision: Option<u64>,
    outline: Option<outline::State>,
    disk_request: u64,
    doc: WorkspaceFile,
    editor: Entity<InputState>,
    source_peer: Option<edit_groups::SourceView>,
    book: Option<Entity<ebook::Reader>>,
    format_views: [titora_core::formats::ViewPosition; 2],
    text_pages: [Option<Entity<format_preview::TextPage>>; 2],
    paragraph: Option<usize>,
    word_find: Option<word_find::Find>,
    review: Option<word_review::Review>,
    word_scroll: Option<WordViewport>,
    word_preview_scroll: Option<WordViewport>,
    preview_images: word_preview_images::Pictures,
    ribbon_page: ribbon::Page,
    alignment: Option<word_alignment::AlignmentControls>,
    grid: Option<GridState>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pdf: Option<PdfTab>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pdf_peer: Option<PdfTab>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pdf_copy: Option<DocumentId>,
    draft: Option<PathBuf>,
    dirty: bool,
    recovered_checkpoint: Option<SystemTime>,
    word_export: Option<titora_core::WordExportOptions>,
    markdown_export: Option<titora_core::MarkdownExportOptions>,
    markdown_reading: bool,
    _changes: Subscription,
    _format_controls: Option<Subscription>,
    pending: Option<Task<()>>,
    text_save: Option<Task<()>>,
}

impl Tab {
    fn read_only_source(&self) -> bool {
        matches!(&self.doc, WorkspaceFile::Text(doc) if doc.is_read_only())
    }

    fn text_bookmark(&self, cx: &App) -> Option<TextBookmark> {
        if let Some(info) = &self.deferred {
            return info.position;
        }
        let paragraph = match &self.doc {
            WorkspaceFile::Markdown(_) | WorkspaceFile::Text(_) => None,
            WorkspaceFile::Word(doc) => Some(
                self.paragraph
                    .filter(|&p| doc.paragraphs().get(p).is_some_and(|v| v.editable()))?,
            ),
            _ => return None,
        };
        Self::source_bookmark(self.editor.read(cx), paragraph)
    }

    fn source_bookmark(field: &InputState, paragraph: Option<usize>) -> Option<TextBookmark> {
        if field.is_composing() {
            return None;
        }
        let range = field.source_selection();
        let caret = field.cursor();
        let anchor = if caret == range.start {
            range.end
        } else {
            range.start
        };
        Some(TextBookmark {
            paragraph,
            bytes: field.text().len(),
            anchor,
            caret,
        })
    }

    fn check_formula_entry(&self, cx: &App) -> io::Result<()> {
        if let Some((input, initial)) = self.grid.as_ref().and_then(|g| g.formula.as_ref())
            && input.read(cx).value().as_str() != initial
        {
            return Err(io::Error::other(ui_format!(
                "请先确认或取消「{}」中正在编辑的公式",
                "Confirm or cancel the formula being edited in “{}” first",
                name(self.doc.path())
            )));
        }
        Ok(())
    }

    fn sync_editor(&mut self, cx: &App) -> io::Result<()> {
        self.check_formula_entry(cx)?;
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let (WorkspaceFile::Pdf(doc), Some(tab)) = (&mut self.doc, &self.pdf) {
            *doc = tab.view.read(cx).document.clone();
        }
        if let (WorkspaceFile::Word(doc), Some(i)) = (&mut self.doc, self.paragraph)
            && doc.paragraphs()[i].editable()
        {
            let text = self.editor.read(cx).committed_value();
            if doc.text(i) != Some(text.as_str()) {
                if self.source_peer.is_some() {
                    doc.set_paragraph_input(i, text.as_str(), self.editor.entity_id().as_u64())?;
                } else {
                    doc.set_text(i, text.as_str())?;
                }
            }
        }
        if let (WorkspaceFile::Excel(book), Some(grid)) = (&mut self.doc, &self.grid)
            && grid.editing
            && let Some(addr) = &grid.selected
        {
            let input = self.editor.read(cx).committed_value();
            book.set_editor_input(
                grid.sheet,
                addr,
                input.as_ref(),
                self.editor.entity_id().as_u64(),
            )?;
        }
        Ok(())
    }
}

pub struct Workspace {
    focus: FocusHandle,
    data: PathBuf,
    _instance: crate::instance::Instance,
    store: Option<DraftStore>,
    local_data: local_data::LocalData,
    startup_pending: bool,
    restoring: Option<Vec<PathBuf>>,
    review_unopened_drafts: bool,
    closing: bool,
    session_epoch: u64,
    session_task: Option<Task<()>>,
    focus_after_close: bool,
    message_dialog: MessageDialog,
    #[cfg(target_os = "macos")]
    updating: bool,
    recent: titora_core::RecentFiles,
    settings: Settings,
    show_settings: bool,
    delivery_focus: FocusHandle,
    show_delivery: bool,
    ribbon: ribbon::State,
    settings_page: preferences::Page,
    previous_focus: Option<FocusHandle>,
    settings_first: FocusHandle,
    settings_notices: FocusHandle,
    settings_last: FocusHandle,
    settings_rows: Vec<FocusHandle>,
    settings_scroll: ScrollHandle,
    settings_error: Option<String>,
    search_usage: Option<Entity<search_usage::SearchUsage>>,
    dragged_split: Option<u8>,
    narrow_preview: bool,
    sidebar_collapsed: bool,
    narrow_tree: bool,
    show_outline: bool,
    outline_focus: FocusHandle,
    directory_scroll: UniformListScrollHandle,
    directory_height: Pixels,
    folders: Vec<folders::Folder>,
    folder_scope: Option<usize>,
    history: Vec<navigation::Place>,
    recently_closed: Vec<navigation::Place>,
    navigating: bool,
    tree_menu: Option<tree_menu::Menu>,
    disk_preview: Option<(Watcher, Tab)>,
    markdown_pane: Option<Entity<markdown_preview::MarkdownPane>>,
    link_panel: Option<(Entity<markdown_link::LinkForm>, Subscription)>,
    quick_open: Option<(AnyView, Subscription)>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    preview: bool,
    pinned: Option<usize>,
    edit_groups: Option<edit_groups::Groups>,
    group_focus: [FocusHandle; 2],
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    paper: Option<print_preview::Preview>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    print_previews: Vec<tempfile::TempDir>,
    opening: opening::OpenQueue,
    batch: Option<batch::Batch>,
    csv_owner: Option<DocumentId>,
    csv_cancel: Option<Arc<AtomicBool>>,
    document_export_cancel: Option<Arc<AtomicBool>>,
    reference_review: Option<markdown_export::Review>,
    word_markdown_review: Option<word_to_markdown::Review>,
    comparison: Option<word_compare::Comparison>,
    amounts: Vec<amounts::Entry>,
    status: String,
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl Workspace {
    pub fn new(
        data: PathBuf,
        instance: crate::instance::Instance,
        initial: Vec<PathBuf>,
        incoming: async_channel::Receiver<Vec<PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut status = String::new();
        let recent = titora_core::RecentFiles::load(&data).unwrap_or_else(|e| {
            status = ui_format!(
                "最近打开记录读取失败 · {e}",
                "Could not read recent files · {e}"
            );
            Default::default()
        });
        let settings = Settings::load(&data).unwrap_or_else(|err| {
            status = ui_format!("设置读取失败：{err}", "Could not read settings: {err}");
            Settings::default()
        });
        cx.set_global(crate::settings::UiSize(settings.interface.size));
        crate::settings::apply_language(settings.interface.language, cx);
        apply_theme(settings.interface.theme, window, cx);
        let store = DraftStore::new(data.join("drafts"))
            .map_err(|err| {
                status = ui_format!(
                    "恢复目录不可用：{err}",
                    "Recovery folder unavailable: {err}"
                );
            })
            .ok();
        let focus = cx.focus_handle();
        focus.focus(window);
        let changes = instance.changes.clone();
        let inbox = instance.directory.clone();
        let mut view = Self {
            focus,
            data,
            _instance: instance,
            store,
            local_data: Default::default(),
            startup_pending: false,
            restoring: None,
            review_unopened_drafts: false,
            closing: false,
            session_epoch: 0,
            session_task: None,
            focus_after_close: false,
            // GPUI 0.2.2 panics when rfd requests a native X11 window handle.
            #[cfg(target_os = "linux")]
            message_dialog: MessageDialog::new(),
            #[cfg(not(target_os = "linux"))]
            message_dialog: MessageDialog::new().set_parent(window),
            #[cfg(target_os = "macos")]
            updating: false,
            recent,
            settings,
            show_settings: false,
            delivery_focus: cx.focus_handle(),
            show_delivery: false,
            ribbon: Default::default(),
            settings_page: Default::default(),
            previous_focus: None,
            settings_first: cx.focus_handle().tab_stop(true),
            settings_notices: cx.focus_handle().tab_stop(true),
            settings_last: cx.focus_handle().tab_stop(true),
            settings_rows: (0..5).map(|_| cx.focus_handle()).collect(),
            settings_scroll: ScrollHandle::new(),
            settings_error: None,
            search_usage: None,
            dragged_split: None,
            narrow_preview: false,
            sidebar_collapsed: false,
            narrow_tree: false,
            show_outline: false,
            outline_focus: cx.focus_handle(),
            directory_scroll: UniformListScrollHandle::new(),
            directory_height: px(0.),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            paper: None,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            print_previews: Vec::new(),
            folders: vec![],
            folder_scope: None,
            history: vec![],
            recently_closed: vec![],
            navigating: false,
            tree_menu: None,
            disk_preview: None,
            markdown_pane: None,
            link_panel: None,
            quick_open: None,
            tabs: vec![],
            active: None,
            preview: false,
            pinned: None,
            edit_groups: None,
            group_focus: std::array::from_fn(|_| cx.focus_handle()),
            opening: Default::default(),
            batch: None,
            csv_owner: None,
            csv_cancel: None,
            document_export_cancel: None,
            reference_review: None,
            word_markdown_review: None,
            comparison: None,
            amounts: vec![],
            status,
        };
        for (side, handle) in view.group_focus.iter().enumerate() {
            cx.on_focus_in(handle, window, move |s, w, c| {
                s.activate_group(side == 1, w, c);
            })
            .detach();
        }
        cx.observe_window_appearance(window, |s, w, c| {
            if s.settings.interface.theme == crate::settings::Appearance::System {
                apply_theme(s.settings.interface.theme, w, c);
            }
        })
        .detach();
        cx.on_release(|view, _| {
            if let Some(batch) = &view.batch {
                batch.stop();
            }
            if let Some(token) = view.document_export_cancel.take() {
                token.store(true, Ordering::Relaxed);
            }
        })
        .detach();
        cx.on_app_quit(|s, _| {
            if let Err(e) = s._instance.finish() {
                eprintln!("无法记录正常退出 · {e}");
            }
            async {}
        })
        .detach();
        let drafts = if view.settings.choose_file_on_startup || view._instance.interrupted {
            view.startup_draft_count()
        } else {
            0
        };
        view.startup_pending =
            view.settings.choose_file_on_startup || (view._instance.interrupted && drafts > 0);
        view._instance.keep_recovery_prompt = view._instance.interrupted && drafts > 0;
        if !view.startup_pending {
            view.restore_workspace(window, cx);
        }
        if !initial.is_empty() {
            view.open_files(&initial, window, cx);
        } else if view.startup_pending {
            view.show_recent(window, cx);
        } else {
            view.focus_document(window, cx);
        }
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(paths) = incoming.recv().await {
                if view
                    .update_in(cx, |view, window, cx| {
                        view.open_files(&paths, window, cx);
                        window.activate_window();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            while changes.recv().await.is_ok() {
                let dir = inbox.clone();
                let batch = cx
                    .background_executor()
                    .spawn(async move {
                        crate::instance::pending(&dir).map(|requests| {
                            requests
                                .into_iter()
                                .map(|file| {
                                    let paths = crate::instance::read(&file);
                                    (file, paths)
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .await;
                if view
                    .update_in(cx, |s, w, c| {
                        match batch {
                            Ok(requests) => {
                                for (file, paths) in requests {
                                    let result = match paths {
                                        Ok(paths) => {
                                            s.open_files(&paths, w, c);
                                            w.activate_window();
                                            fs::remove_file(file)
                                        }
                                        Err(e) => {
                                            s.status = ui_format!(
                                                "无法读取打开请求：{e}",
                                                "Could not read open request: {e}"
                                            );
                                            fs::rename(&file, file.with_extension("invalid"))
                                        }
                                    };
                                    if let Err(e) = result {
                                        s.status = ui_format!(
                                            "无法确认打开请求：{e}",
                                            "Could not confirm open request: {e}"
                                        );
                                    }
                                }
                            }
                            Err(e) => {
                                s.status = ui_format!(
                                    "无法接收打开请求：{e}",
                                    "Could not receive open request: {e}"
                                )
                            }
                        }
                        c.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self::monitor_files(cx);
        view
    }

    fn find_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tree().is_none() {
            self.pick(true, window, cx);
        }
        let Some(index) = self.scope_index() else {
            return;
        };
        let picker = cx.new(|cx| QuickOpen::new(index, window, cx));
        let events = cx.subscribe_in(&picker, window, |this, _, pick: &Pick, window, cx| {
            this.quick_open = None;
            if let Pick::File(path) = pick {
                this.open(path.clone(), window, cx);
            }
            this.focus_document(window, cx);
            cx.notify();
        });
        self.quick_open = Some((picker.into(), events));
        cx.notify();
    }

    fn focus_document(&self, window: &mut Window, cx: &App) {
        let focus = match self.active.and_then(|i| self.tabs.get(i)) {
            Some(_) if self.markdown_reading() => self.focus.clone(),
            Some(tab) if tab.text_pages[0].is_some() => {
                let pane = usize::from(self.edit_groups.is_some_and(|g| g.right));
                tab.text_pages[pane]
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus
                    .clone()
            }
            Some(tab) if tab.book.is_some() => tab.book.as_ref().unwrap().read(cx).focus.clone(),
            Some(Tab {
                grid: Some(grid), ..
            }) => grid.focus.clone(),
            Some(tab)
                if matches!(tab.doc, WorkspaceFile::Markdown(_) | WorkspaceFile::Text(_))
                    || matches!(&tab.doc, WorkspaceFile::Word(d) if tab.paragraph.is_some_and(|p| d.paragraphs()[p].editable())) =>
            {
                tab.editor.focus_handle(cx)
            }
            _ => self.focus.clone(),
        };
        focus.focus(window);
    }

    fn open_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        if let Some(pending) = &mut self.restoring {
            pending.extend_from_slice(paths);
            return;
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        self.paper.take();
        if self.show_settings {
            self.toggle_preferences(window, cx);
        }
        self.link_panel = None;
        self.quick_open = None;
        self.tree_menu = None;
        for path in paths {
            self.open(path.clone(), window, cx);
        }
        if self.startup_pending {
            self.show_recent(window, cx);
            return;
        }
        if paths.last().is_some_and(|p| p.is_file()) {
            self.focus_document(window, cx);
        } else {
            self.focus.focus(window);
        }
    }

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path(path, false, window, cx);
    }

    fn open_path(
        &mut self,
        path: PathBuf,
        temporary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let canonical = path.canonicalize();
        self.opening.leave(canonical.as_deref().ok());
        self.narrow_tree = false;
        if path.is_dir() {
            match canonical {
                Ok(root) => {
                    self.open_directory(root, false, cx);
                    self.sidebar_collapsed = false;
                    self.show_outline = false;
                    self.focus.focus(window);
                }
                Err(err) => self.status = err.to_string(),
            }
        } else {
            match canonical {
                Ok(path) if self.tabs.iter().any(|t| t.doc.path() == path) => {
                    let i = self.tabs.iter().position(|t| t.doc.path() == path).unwrap();
                    let order = self.recent.request();
                    self.remember_open(&path, order, cx);
                    self.select_document(i, window, cx);
                    self.focus_document(window, cx);
                    if !temporary && let Some(i) = self.active {
                        self.tabs[i].temporary = false;
                    }
                }
                Ok(path)
                    if titora_core::formats::background(&path)
                        || fs::metadata(&path).is_ok_and(|m| m.len() >= 512 * 1024) =>
                {
                    self.open_package(path, temporary, window, cx);
                    // Only a completed open changes the session. Keep its disk write off the request path.
                    cx.notify();
                    return;
                }
                Ok(path) => match WorkspaceFile::open(&path) {
                    Ok((doc, text)) => {
                        let order = self.recent.request();
                        self.opened_tab(doc, text, temporary, window, cx);
                        self.remember_open(&path, order, cx);
                        self.focus_document(window, cx);
                    }
                    Err(err) => self.report_open_error(&path, err),
                },
                Err(err) => self.status = err.to_string(),
            }
        }
        self.save_session(cx);
        cx.notify();
    }

    fn report_open_error(&mut self, path: &Path, err: io::Error) {
        self.status = if err.kind() == io::ErrorKind::Unsupported
            && self.tree().is_some_and(|tree| path.starts_with(&tree.root))
        {
            ui_format!(
                "{} · {err}，可在目录树中右键选择“用系统默认应用打开”",
                "{} · {err}. Use Open with default app in the file tree.",
                name(path)
            )
        } else {
            format!("{} · {err}", name(path))
        };
    }

    fn opened_tab(
        &mut self,
        doc: WorkspaceFile,
        text: String,
        temporary: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let mut tab = Self::make_tab(&self.data, doc, text, None, None, w, c);
        if let Some(grid) = &tab.grid {
            grid.focus.focus(w);
        }
        tab.temporary = temporary;
        if temporary && let Some(i) = self.tabs.iter().position(|t| t.temporary) {
            let old = &mut self.tabs[i];
            old.temporary = false;
            if !old.dirty
                && old.draft.is_none()
                && old.external.is_none()
                && self.pinned != Some(i)
                && !self
                    .edit_groups
                    .is_some_and(|g| g.peer == Some(i) || self.active == Some(i))
                && !old
                    .editor
                    .update(c, |input, c| input.marked_text_range(w, c).is_some())
            {
                if self.active == Some(i) {
                    self.remember_departure(c);
                }
                self.clear_disk_preview(i);
                self.tabs[i] = tab;
                self.select_document(i, w, c);
                self.prune_folders();
                return;
            }
        }
        self.tabs.push(tab);
        self.select_document(self.tabs.len() - 1, w, c);
    }

    fn pick(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let response = async move {
            if folder {
                FileDialog::new().pick_folder().await
            } else {
                document_dialog().pick_file().await
            }
        };
        dialogs::run_in(window, cx, response, |s, selected, window, cx| {
            let Some(selected) = selected else { return };
            let path = selected.path().to_owned();
            if let Some(pending) = &mut s.restoring {
                pending.push(path);
            } else {
                s.open(path, window, cx);
            }
        });
    }

    fn add_tab(
        &mut self,
        doc: WorkspaceFile,
        text: String,
        draft: Option<PathBuf>,
        bookmark: Option<GridBookmark>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = Self::make_tab(&self.data, doc, text, draft, bookmark, window, cx);
        self.tabs.push(tab);
        self.select_document(self.tabs.len() - 1, window, cx);
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn make_pdf_tab(
        doc: titora_core::PdfDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PdfTab {
        let view = cx.new(|cx| PdfViewer::new(doc, window, cx));
        let changes = cx.observe(&view, |s, view, c| {
            if let Some(tab) = s
                .tabs
                .iter_mut()
                .flat_map(|t| t.pdf.iter_mut().chain(t.pdf_peer.iter_mut()))
                .find(|t| t.view == view)
            {
                let page = view.read(c).page;
                let zoom = view.read(c).position().zoom;
                if page != tab.page || zoom != tab.zoom {
                    tab.zoom = zoom;
                    tab.page = page;
                    s.schedule_session(c);
                }
            }
            c.notify();
        });
        let export = cx.subscribe(&view, |s, _, event: &PdfExported, c| {
            if let Err(err) = s.file_created(&event.0) {
                s.status = ui_format!(
                    "文件已导出，目录刷新失败：{err}",
                    "File exported, but the folder could not be refreshed: {err}"
                );
            }
            c.notify();
        });
        let edits = cx.subscribe(&view, |s, view, _: &PdfChanged, c| {
            let Some(i) = s.tabs.iter().position(|tab| {
                tab.pdf
                    .iter()
                    .chain(tab.pdf_peer.iter())
                    .any(|p| p.view == view)
            }) else {
                return;
            };
            let dirty = view.read(c).document.has_changes();
            let tab = &mut s.tabs[i];
            tab.temporary = false;
            tab.local_edits += 1;
            tab.dirty = dirty;
            if dirty {
                if let Err(err) = s.checkpoint(i, c) {
                    s.status =
                        ui_format!("PDF 草稿写入失败：{err}", "Could not save PDF draft: {err}");
                }
            } else if let Some(path) = &tab.draft {
                match DraftStore::remove(path) {
                    Ok(()) => {
                        tab.draft = None;
                        tab.recovered_checkpoint = None;
                        s.save_session(c);
                    }
                    Err(err) => {
                        s.status = ui_format!(
                            "已撤销，草稿清理失败：{err}",
                            "Edit undone, but draft cleanup failed: {err}"
                        )
                    }
                }
            }
            c.notify();
        });
        PdfTab {
            view,
            page: 1,
            zoom: 2,
            _page_changes: changes,
            _edits: edits,
            _export: export,
        }
    }
    fn make_tab(
        data: &Path,
        mut doc: WorkspaceFile,
        text: String,
        draft: Option<PathBuf>,
        bookmark: Option<GridBookmark>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Tab {
        let (mut editor, mut changes) = Self::editor(
            text,
            if matches!(&doc, WorkspaceFile::Markdown(_) | WorkspaceFile::Text(_)) {
                EditorKind::Source
            } else {
                EditorKind::Paragraph
            },
            window,
            cx,
        );
        let paragraph = match &doc {
            WorkspaceFile::Word(word) if word.read_only_reason().is_none() => {
                word.paragraphs().iter().position(|p| p.editable())
            }
            _ => None,
        };
        if let (WorkspaceFile::Word(word), Some(p)) = (&doc, paragraph) {
            (editor, changes) = Self::paragraph_editor(word, p, window, cx);
        }
        let grid = match &mut doc {
            WorkspaceFile::Excel(book) => {
                let mut grid = GridState::new(book, bookmark, window, cx);
                if let Some(text) = grid.selected_input(book) {
                    (editor, changes) = Self::editor(text, EditorKind::Cell, window, cx);
                    grid.editing = true;
                }
                Some(grid)
            }
            _ => None,
        };
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let pdf = if let WorkspaceFile::Pdf(doc) = &doc {
            Some(Self::make_pdf_tab(doc.clone(), window, cx))
        } else {
            None
        };
        let book = ebook::Reader::for_file(&doc, data, window, cx);
        let text_pages = std::array::from_fn(|_| {
            let WorkspaceFile::Text(d) = &doc else {
                return None;
            };
            let projection = d.projection()?;
            matches!(
                projection.as_ref(),
                titora_core::formats::Projection::PagedText(_)
            )
            .then(|| cx.new(|c| format_preview::TextPage::new(projection.clone(), c)))
        });
        let format_controls = matches!(doc, WorkspaceFile::Markdown(_))
            .then(|| Self::observe_format_controls(&editor, window, cx));
        Tab {
            deferred: None,
            identity: TabId::new(),
            generation: 0,
            temporary: false,
            watch: Arc::new(std::sync::Mutex::new(doc.watch_disk())),
            external: None,
            local_edits: 0,
            saved_revision: None,
            outline: None,
            disk_request: 0,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            pdf,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            pdf_peer: None,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            pdf_copy: None,
            word_scroll: match &doc {
                WorkspaceFile::Word(word) => Some(WordViewport::new(word)),
                _ => None,
            },
            preview_images: Default::default(),
            word_preview_scroll: match &doc {
                WorkspaceFile::Word(word) => Some(WordViewport::new(word)),
                _ => None,
            },
            ribbon_page: Default::default(),
            alignment: matches!(doc, WorkspaceFile::Word(_))
                .then(|| word_alignment::AlignmentControls::new(cx)),
            doc,
            editor,
            source_peer: None,
            book,
            format_views: Default::default(),
            text_pages,
            paragraph,
            word_find: None,
            review: None,
            grid,
            dirty: draft.is_some(),
            word_export: None,
            markdown_export: None,
            markdown_reading: false,
            recovered_checkpoint: draft
                .as_ref()
                .and_then(|path| fs::metadata(path).ok()?.modified().ok()),
            draft,
            _changes: changes,
            _format_controls: format_controls,
            text_save: None,
            pending: None,
        }
    }

    fn observe_format_controls(
        editor: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let mut showing = false;
        cx.observe_in(editor, window, move |_, input, w, c| {
            let visible = Self::format_controls_visible(&input, w, c);
            if visible != showing {
                showing = visible;
                c.notify();
            }
        })
    }

    fn editor(
        text: String,
        kind: EditorKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let editor = cx.new(|cx| {
            let input = InputState::new(window, cx);
            match kind {
                EditorKind::Source => input.multi_line(true).searchable(true).default_value(text),
                EditorKind::Cell => input.multi_line(true).default_value(text),
                EditorKind::Paragraph => input
                    .validate(|value, _| {
                        !value
                            .chars()
                            .any(|c| c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}'))
                    })
                    .default_value(text),
            }
        });
        let id = editor.entity_id();
        let changes = cx.subscribe_in(
            &editor,
            window,
            move |this, editor, event: &InputEvent, w, cx| {
                if matches!(event, InputEvent::Focus)
                    && let Some(i) = this.tab_index(id)
                    && let WorkspaceFile::Excel(book) = &mut this.tabs[i].doc
                {
                    book.finish_cell_input();
                }
                if let InputEvent::PasteImage(image) = event {
                    this.paste_markdown_image(editor.clone(), image.clone(), w, cx);
                    return;
                }
                #[cfg(windows)]
                if matches!(event, InputEvent::UnrecognizedPaste)
                    && this.active.and_then(|i| this.tabs.get(i)).is_some_and(|t| {
                        t.editor == *editor && matches!(t.doc, WorkspaceFile::Markdown(_))
                    })
                {
                    match clipboard_dib::read() {
                        Ok(Some(bytes)) => this.paste_markdown_image(
                            editor.clone(),
                            Arc::new(Image::from_bytes(ImageFormat::Bmp, bytes)),
                            w,
                            cx,
                        ),
                        Ok(None) => {}
                        Err(error) => {
                            this.status = ui_format!(
                                "读取系统剪贴板失败：{error}",
                                "Could not read system clipboard: {error}"
                            );
                            cx.notify();
                        }
                    }
                    return;
                }
                if matches!(event, InputEvent::Change) {
                    let Some(index) = this.tab_index(id) else {
                        return;
                    };
                    if this.tabs[index].grid.as_ref().is_some_and(|g| !g.editing) {
                        return;
                    }
                    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                    if this.tabs[index].pdf.is_some() {
                        return;
                    }
                    if this.active == Some(index) && editor.focus_handle(cx).is_focused(w) {
                        this.opening.leave(None);
                    }
                    this.tabs[index].temporary = false;
                    this.tabs[index].local_edits += 1;
                    this.tabs[index].dirty = true;
                    if this.tabs[index].grid.is_some() {
                        if let Err(err) = this.tabs[index].sync_editor(cx) {
                            this.status = err.to_string();
                        } else {
                            this.status = crate::tr("单元格已修改").into();
                        }
                    }
                    if this.tabs[index]
                        .source_peer
                        .as_ref()
                        .is_some_and(|p| p.word_scroll.is_some())
                        && this.tabs[index].editor == *editor
                    {
                        if let Err(e) = this.tabs[index].sync_editor(cx) {
                            this.status = e.to_string();
                        } else {
                            this.refresh_word_peer(index, w, cx);
                        }
                    }
                    let version = this.tabs[index].document_id();
                    let timer = cx.background_executor().timer(Duration::from_millis(550));
                    this.tabs[index].pending = Some(cx.spawn(async move |view, cx| {
                        timer.await;
                        let _ = view.update(cx, |view, cx| {
                            let Some(index) = view
                                .tabs
                                .iter()
                                .position(|tab| tab.document_id() == version)
                            else {
                                return;
                            };
                            if view.stage_text_draft(index, cx) {
                                return;
                            }
                            if let Err(err) = view.checkpoint(index, cx) {
                                view.status = ui_format!(
                                    "草稿写入失败：{err}",
                                    "Could not save draft: {err}"
                                );
                            }
                            cx.notify();
                        });
                    }));
                    cx.notify();
                }
            },
        );
        (editor, changes)
    }

    fn paragraph_editor(
        doc: &titora_core::WordDocument,
        paragraph: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let editable = doc.paragraphs()[paragraph].editable();
        let text = if editable {
            doc.text(paragraph).unwrap_or_default()
        } else {
            ""
        };
        let (editor, changes) = Self::editor(text.to_owned(), EditorKind::Paragraph, window, cx);
        let pictures = doc.paragraphs()[paragraph].inline_picture_count();
        if editable && pictures > 0 {
            let sizes = (0..pictures)
                .filter_map(|n| doc.paragraphs()[paragraph].inline_picture(n))
                .map(|(_, width, height)| word_preview_images::drawing_size(width, height))
                .collect();
            editor.update(cx, |input, _| input.set_inline_object_sizes(sizes));
        }
        if editable
            && doc.effective_alignment(paragraph).ok() == Some(titora_core::WordAlignment::Justify)
        {
            editor.update(cx, |input, c| input.set_justified_paragraph(true, c));
        }
        (editor, changes)
    }

    fn restore_text_bookmark(
        tab: &mut Tab,
        mark: TextBookmark,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        match (&tab.doc, mark.paragraph) {
            (WorkspaceFile::Markdown(_) | WorkspaceFile::Text(_), None) => {
                tab.editor.update(c, |input, c| {
                    if input.text().len() == mark.bytes {
                        input.restore_source_selection(mark.anchor, mark.caret, c);
                    }
                });
            }
            (WorkspaceFile::Word(doc), Some(p))
                if doc.read_only_reason().is_none()
                    && doc.paragraphs().get(p).is_some_and(|v| v.editable())
                    && doc.text(p).is_some_and(|text| {
                        text.len() == mark.bytes
                            && text.is_char_boundary(mark.anchor)
                            && text.is_char_boundary(mark.caret)
                    }) =>
            {
                if tab.paragraph == Some(p) {
                    tab.editor.update(c, |field, c| {
                        field.restore_source_selection(mark.anchor, mark.caret, c)
                    });
                    tab.scroll_to_word_paragraph(p);
                    return;
                }
                let (input, changes) = Self::paragraph_editor(doc, p, w, c);
                input.update(c, |field, c| {
                    field.restore_source_selection(mark.anchor, mark.caret, c)
                });
                tab.editor = input;
                tab._changes = changes;
                tab.paragraph = Some(p);
                tab.scroll_to_word_paragraph(p);
            }
            _ => {}
        }
    }

    fn edit_paragraph(
        &mut self,
        index: usize,
        paragraph: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = self.checkpoint(index, cx) {
            self.status = err.to_string();
            cx.notify();
            return;
        }
        let tab = &mut self.tabs[index];
        let WorkspaceFile::Word(doc) = &tab.doc else {
            return;
        };
        if doc.read_only_reason().is_some()
            || (!doc.paragraphs()[paragraph].editable() && !doc.can_style(paragraph))
        {
            return;
        }
        if let Some(find) = &mut tab.word_find {
            find.hide();
        }
        let (editor, changes) = Self::paragraph_editor(doc, paragraph, window, cx);
        tab.pending = None;
        tab.paragraph = Some(paragraph);
        Self::focus_word_paragraph(doc, paragraph, &editor, tab.alignment.as_ref(), window, cx);
        tab.editor = editor;
        tab._changes = changes;
        cx.notify();
    }

    fn focus_word_paragraph(
        doc: &titora_core::WordDocument,
        paragraph: usize,
        editor: &Entity<InputState>,
        alignment: Option<&word_alignment::AlignmentControls>,
        window: &mut Window,
        cx: &App,
    ) {
        if doc.paragraphs()[paragraph].editable() {
            editor.focus_handle(cx).focus(window);
        } else if let Some(a) = alignment {
            if doc.can_align(paragraph) {
                a.buttons[0].focus(window);
            } else {
                a.style_focus.focus(window);
            }
        }
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn print_pdf(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        let filename = self.tabs[i].doc.path().with_extension("pdf");
        let id = self.tabs[i].editor.entity_id();
        let response = FileDialog::new()
            .set_title(crate::tr("导出 Markdown PDF"))
            .set_directory(filename.parent().unwrap_or(Path::new(".")))
            .add_filter("PDF", &["pdf"])
            .set_file_name(name(&filename))
            .save_file();
        dialogs::run_in(w, c, response, move |s, path, w, c| {
            let Some(path) = path else { return };
            let Some(i) = s.tab_index(id) else { return };
            if let Err(e) = s.start_print_job(i, path.path().into(), None, w, c) {
                s.status = ui_format!("排印失败：{e}", "Print layout failed: {e}");
            }
            c.notify();
        });
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn start_print_job(
        &mut self,
        i: usize,
        path: PathBuf,
        folder: Option<tempfile::TempDir>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let tab = &mut self.tabs[i];
        tab.sync_editor(cx)?;
        match (&tab.doc, &tab.grid) {
            (WorkspaceFile::Markdown(_), _) => {
                let options = tab.word_export.unwrap_or_default();
                self.review_markdown_export(
                    i,
                    options,
                    path,
                    markdown_export::Output::Pdf(folder),
                    w,
                    cx,
                );
            }
            _ => {
                let (title, job) = tab.print_job()?;
                self.status = ui_format!("正在{title}…", "Preparing {title}…");
                let task = cx.background_executor().spawn(async move {
                    let result = job(&path, None, &|| false);
                    (path, result)
                });
                cx.spawn(async move |view, cx| {
                    let (path, result) = task.await;
                    let _ = view.update(cx, |view, cx| {
                        if let Err(err) =
                            result.and_then(|pages| view.finish_pdf(title, &path, folder, pages))
                        {
                            view.status =
                                ui_format!("排印失败：{err}", "Print layout failed: {err}");
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn finish_pdf(
        &mut self,
        title: &str,
        path: &Path,
        folder: Option<tempfile::TempDir>,
        pages: usize,
    ) -> io::Result<()> {
        if let Some(folder) = folder {
            Self::open_printed_pdf(path)?;
            self.print_previews.push(folder);
            self.status = ui_format!(
                "{title}预览 · 共 {pages} 页，可在系统预览中打印",
                "{title} preview · {pages} pages · Print from the system viewer"
            );
        } else {
            self.status = ui_format!(
                "已导出 {pages} 页 · {}",
                "Exported {pages} pages · {}",
                path.display()
            );
            if let Err(err) = self.file_created(path) {
                self.status.push_str(&ui_format!(
                    " · 目录刷新失败：{err}",
                    " · Could not refresh folder: {err}"
                ));
            }
        }
        Ok(())
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn open_printed_pdf(path: &Path) -> io::Result<()> {
        #[cfg(any(windows, target_os = "linux"))]
        titora_core::open_default(path)?;
        #[cfg(target_os = "macos")]
        {
            let opened = std::process::Command::new("/usr/bin/open")
                .args(["-a", "Preview"])
                .arg(path)
                .status()?;
            if !opened.success() {
                return Err(io::Error::other(crate::tr("无法打开系统预览")));
            }
        }
        Ok(())
    }

    fn toggle_delivery(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.show_delivery = !self.show_delivery;
        if self.show_delivery {
            self.focus.focus(w);
            let workspace = c.weak_entity();
            w.on_next_frame(move |w, c| {
                let _ = workspace.update(c, |s, _| {
                    if s.show_delivery && s.focus.is_focused(w) {
                        s.delivery_focus.focus(w);
                    }
                });
            });
        } else {
            self.focus_document(w, c);
        }
        c.notify();
    }

    fn cycle_document(&mut self, forward: bool, w: &mut Window, c: &mut Context<Self>) {
        if let Some(i) = self.active {
            let n = self.tabs.len();
            self.select_document((i + if forward { 1 } else { n - 1 }) % n, w, c);
            self.focus_document(w, c);
            self.schedule_session(c);
            c.notify();
        }
    }

    fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.active else { return };
        self.narrow_preview = false;
        self.end_source_views();
        self.edit_groups = None;
        self.preview = self.tabs[i].markdown_reading || !self.preview;
        self.tabs[i].markdown_reading = false;
        self.pinned = None;
        self.save_session(cx);
        cx.notify();
    }

    fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        controls::activate(
            controls::face(id, label.into(), Tone::Secondary, true, cx),
            cx,
            action,
        )
        .key_context("TitoraCommand")
    }

    fn toolbar_button(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.keyboard_button(id, label, cx, action)
            .key_context("TitoraToolbar")
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
    }

    fn toolbar_icon(
        &self,
        id: &'static str,
        label: &'static str,
        icon: gpui_component::Icon,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.toolbar_button(id, "", cx, action)
            .size(content_tools::HEIGHT)
            .p_0()
            .justify_center()
            .child(icon.size(px(16.)))
            .tooltip(move |_, cx| {
                cx.new(|_| gpui_component::tooltip::Tooltip::new(label))
                    .into()
            })
    }

    fn pane_layout(&self, width: Pixels, split: bool) -> titora_core::preferences::PaneLayout {
        let root = self.tree().map(|tree| tree.root.as_path());
        self.settings.panes_with_sidebar(
            width.into(),
            split,
            root,
            !self.sidebar_collapsed && (root.is_some() || self.active.is_none()),
        )
    }

    fn update_drag(&mut self, x: Pixels, w: &Window) {
        let layout = self.pane_layout(w.viewport_size().width, true);
        self.dragged_split = layout.dragged_ratio(x.into(), self.settings.layout.sidebar_right);
    }

    fn directory_body(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = div().id("directory").flex_1().min_h_0();
        if self.folders.is_empty() {
            return pane.child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(crate::tr("尚未打开文件夹"))
                    .child(self.toolbar_button(
                        "empty-folder",
                        crate::tr("打开文件夹…"),
                        cx,
                        |s, w, c| s.pick(true, w, c),
                    )),
            );
        };
        let mut ends = Vec::with_capacity(self.folders.len());
        let mut total = 0;
        for folder in &self.folders {
            total += 1 + if folder.collapsed {
                0
            } else {
                folder.tree.visible_count()
            };
            ends.push(total);
        }
        let view = cx.weak_entity();
        let list = uniform_list("directory-rows", total, move |range, _, cx| {
            view.update(cx, |s, cx| {
                range
                    .filter_map(|index| {
                        let fi = ends.partition_point(|&end| end <= index);
                        let start = if fi == 0 { 0 } else { ends[fi - 1] };
                        s.directory_row(fi, index - start, index, cx)
                    })
                    .collect()
            })
            .unwrap_or_default()
        })
        .size_full()
        .track_scroll(self.directory_scroll.clone());
        pane.child(list)
    }

    fn directory_row(
        &self,
        fi: usize,
        local: usize,
        row_id: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use gpui_component::{Icon, IconName};
        let folder = self.folders.get(fi)?;
        let tree = &folder.tree;
        let height = px(self.settings.layout.row_height.into());
        if local == 0 {
            let root = tree.root.clone();
            let close_root = root.clone();
            let full_path: SharedString = root.display().to_string().into();
            let duplicate = self
                .folders
                .iter()
                .any(|f| f.tree.root != root && f.tree.root.file_name() == root.file_name());
            let label = if duplicate {
                root.display().to_string()
            } else {
                name(&root)
            };
            return Some(
                div()
                    .flex()
                    .items_center()
                    .h(height)
                    .gap_1()
                    .on_mouse_up(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseUpEvent, w, c| {
                            s.show_tree_menu(&root, e.position, w, c)
                        }),
                    )
                    .child(
                        controls::activate(
                            controls::sidebar_row(("folder-heading", fi), false, true, cx)
                                .h_full()
                                .gap_1()
                                .pl_1()
                                .child(
                                    Icon::new(if folder.collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(px(12.))
                                    .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(label),
                                ),
                            cx,
                            move |s, _, c| {
                                s.toggle_root(fi, c);
                            },
                        )
                        .key_context("TitoraCommand")
                        .flex_1()
                        .min_w_0()
                        .justify_start()
                        .tooltip(move |_, c| {
                            c.new(|_| gpui_component::tooltip::Tooltip::new(full_path.clone()))
                                .into()
                        }),
                    )
                    .child(
                        controls::activate(
                            controls::sidebar_row(("close-folder", fi), false, true, cx)
                                .w(px(28.))
                                .h_full()
                                .flex_shrink_0()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Close)
                                        .size(px(13.))
                                        .text_color(cx.theme().muted_foreground),
                                ),
                            cx,
                            move |s, w, c| s.close_folder(close_root.clone(), w, c),
                        )
                        .key_context("TitoraCommand")
                        .tooltip(|_, c| {
                            c.new(|_| gpui_component::tooltip::Tooltip::new(crate::tr("关闭目录")))
                                .into()
                        }),
                    )
                    .into_any_element(),
            );
        }
        let (entry, depth, expanded) = tree.visible_at(local - 1)?;
        let active_folder = self
            .active
            .and_then(|i| self.owner(self.tabs[i].doc.path()));
        let path = entry.path.clone();
        let scope = path.clone();
        let directory = entry.directory;
        let active = active_folder == Some(fi)
            && self
                .active
                .is_some_and(|index| self.tabs[index].doc.path() == path);
        let icon = if !directory {
            IconName::File
        } else if expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        };
        let full_path: SharedString = path.display().to_string().into();
        Some(
            controls::sidebar_row(("file", row_id), active, true, cx)
                .h(px(self.settings.layout.row_height.into()))
                .pl(px(8. + 16. * depth as f32))
                .pr_2()
                .gap_1()
                .child(div().w(px(10.)).flex_shrink_0().when(directory, |d| {
                    d.child(
                        Icon::new(if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(10.))
                        .text_color(cx.theme().muted_foreground),
                    )
                }))
                .child(Icon::new(icon).size(px(14.)).text_color(if active {
                    cx.theme().sidebar_primary
                } else {
                    cx.theme().muted_foreground
                }))
                .child(div().flex_1().min_w_0().truncate().child(name(&path)))
                .tooltip(move |_, c| {
                    c.new(|_| gpui_component::tooltip::Tooltip::new(full_path.clone()))
                        .into()
                })
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseUpEvent, w, c| {
                        s.show_tree_menu(&scope, e.position, w, c)
                    }),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                    if directory {
                        this.toggle_directory(fi, path.clone(), cx);
                    } else {
                        let temporary = !this.settings.pin_tree_files && event.click_count() == 1;
                        this.open_path(path.clone(), temporary, w, cx);
                    }
                }))
                .into_any_element(),
        )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.render_content(window, cx);
        // Wayland compositors such as GNOME can leave the frame to the client.
        // Keep it outside the workspace so restoring, settings and reading mode
        // cannot cover the close button. A server frame already has controls.
        #[cfg(target_os = "linux")]
        if matches!(window.window_decorations(), Decorations::Client { .. }) {
            let title = gpui_component::TitleBar::new()
                .on_close_window(cx.listener(|s, _, _, c| s.request_quit(c)))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(crate::PRODUCT_NAME),
                );
            return div()
                .flex()
                .flex_col()
                .size_full()
                .child(title)
                .child(div().relative().flex_1().min_h_0().child(content))
                .into_any_element();
        }
        content
    }
}

impl Workspace {
    fn request_quit(&mut self, cx: &mut Context<Self>) {
        if self.may_close(cx) {
            cx.quit();
        }
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.restoring.is_some() {
            return div()
                .key_context("Titora")
                .on_action(cx.listener(|s, _: &crate::QuitTitora, _, c| s.request_quit(c)))
                .track_focus(&self.focus)
                .on_action(cx.listener(|s, _: &OpenFile, w, c| s.pick(false, w, c)))
                .on_action(cx.listener(|s, _: &OpenFolder, w, c| s.pick(true, w, c)))
                .on_drop(
                    cx.listener(|s, paths: &ExternalPaths, w, c| s.open_files(paths.paths(), w, c)),
                )
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .font_family(font_family(self.settings.interface.font))
                .text_size(px(self.settings.interface.size as f32))
                .child(
                    self.restoring
                        .as_ref()
                        .and_then(|paths| paths.last())
                        .map_or_else(
                            || crate::tr("正在恢复上次工作区…").to_string(),
                            |path| ui_format!("正在打开 {}", "Opening {}", name(path)),
                        ),
                )
                .into_any_element();
        }
        for i in [
            self.active,
            self.edit_groups.and_then(|g| g.peer),
            self.pinned,
        ]
        .into_iter()
        .flatten()
        {
            self.materialize(i, window, cx);
        }
        self.update_visual_resources(cx);
        self.invalidate_comparison();
        self.discard_expired_recognition();
        if std::mem::take(&mut self.focus_after_close) {
            self.focus_document(window, cx);
        }
        let comparing_disk = self.active.is_some_and(|i| {
            self.disk_preview
                .as_ref()
                .is_some_and(|(owner, _)| Arc::ptr_eq(owner, &self.tabs[i].watch))
        });
        let groups = self.edit_groups.filter(|_| !comparing_disk);
        // A reader already displays the formatted book. Preserve the Markdown preview preference
        // across tab switches and show a second pane for a distinct pinned document.
        let book_only = self.active.is_some_and(|i| {
            self.tabs[i].book.is_some() && self.pinned.is_none_or(|peer| peer == i)
        });
        let reading = self.markdown_reading();
        let split = !reading
            && self.active.is_some()
            && ((self.preview && !book_only) || comparing_disk || groups.is_some());
        let geometry = self.pane_layout(window.viewport_size().width, split);
        if geometry.sidebar > 0. {
            self.narrow_tree = false;
        }
        let left = geometry.left.map(|width| {
            self.dragged_split.map_or(width, |ratio| {
                let available = geometry.content - titora_core::preferences::SPLITTER;
                (available * f32::from(ratio) / 100.).clamp(360., available - 360.)
            })
        });
        let narrow_split = split && left.is_none();
        let right_only = reading || (narrow_split && self.narrow_preview);
        let ui_size = f32::from(self.settings.interface.size);
        let writing = self.settings.writing;
        let can_save_as = self
            .active
            .is_some_and(|i| !self.tabs[i].read_only_source());
        let can_export = self
            .active
            .is_some_and(|i| !matches!(&self.tabs[i].doc, WorkspaceFile::Text(_)));
        let can_save = can_save_as
            && self.active.is_some_and(|i| {
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                {
                    self.tabs[i].pdf.as_ref().is_none_or(|p| {
                        let doc = &p.view.read(cx).document;
                        doc.allows_annotations() || doc.allows_page_management()
                    })
                }
                #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                self.tabs.get(i).is_some()
            });
        let document_commands_available = self.active.is_some() && !self.ribbon_blocked();
        let amount_commands = OFFICE.amounts
            && document_commands_available
            && self.active.is_some_and(|i| match &self.tabs[i].doc {
                WorkspaceFile::Word(_) | WorkspaceFile::Excel(_) => true,
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                WorkspaceFile::Pdf(_) => true,
                _ => false,
            });
        let word_commands = document_commands_available
            && self
                .active
                .is_some_and(|i| matches!(self.tabs[i].doc, WorkspaceFile::Word(_)));
        let markdown_location =
            document_commands_available && self.markdown_preview_tab().is_some();
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let can_print =
            document_commands_available && self.active.is_some_and(|i| self.printable(i));
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let can_print = false;
        let compact = window.viewport_size().width < px(720.);
        if self.directory_height != window.viewport_size().height {
            self.directory_height = window.viewport_size().height;
            self.scroll_to_active_file();
        }
        let focus = self.focus.clone();
        use gpui_component::{
            Icon, IconName, Sizable,
            button::{Button, ButtonVariants},
            menu::DropdownMenu,
        };
        let active = self.active.is_some();
        let mut bar = div()
            .id("workspace-toolbar")
            .flex()
            .items_center()
            .h(px(40.))
            .px_1()
            .gap_1()
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(cfg!(target_os = "macos"), |bar| bar.flex_1().w_0())
            .min_w_0()
            .map(|row| {
                row.child(self.toolbar_icon(
                    "narrow-tree",
                    if geometry.sidebar > 0. || self.narrow_tree {
                        crate::tr("收起导航")
                    } else {
                        crate::tr("导航")
                    },
                    Icon::new(IconName::PanelLeft),
                    cx,
                    move |s, w, c| {
                        if geometry.sidebar > 0. {
                            s.sidebar_collapsed = true;
                        } else if s.sidebar_collapsed {
                            s.sidebar_collapsed = false;
                            s.narrow_tree =
                                s.pane_layout(w.viewport_size().width, split).sidebar == 0.;
                        } else {
                            s.narrow_tree = !s.narrow_tree;
                        }
                        c.notify();
                    },
                ))
            })
            .when(!cfg!(target_os = "macos"), |row| {
                row.child(
                    Button::new("file-menu")
                        .small()
                        .ghost()
                        .icon(IconName::File)
                        .w(px(42.))
                        .h(content_tools::HEIGHT)
                        .dropdown_caret(true)
                        .tooltip(crate::tr("文件"))
                        .dropdown_menu(move |menu, _, _| {
                            menu.action_context(focus.clone())
                                .menu(crate::tr("新建…"), Box::new(NewDocument))
                                .menu(crate::tr("打开文件…"), Box::new(OpenFile))
                                .menu(crate::tr("打开文件夹…"), Box::new(OpenFolder))
                                .menu(crate::tr("最近打开…"), Box::new(crate::OpenRecent))
                                .menu(
                                    crate::tr("重新打开关闭的文件"),
                                    Box::new(crate::ReopenDocument),
                                )
                                .menu(crate::tr("快速打开…"), Box::new(FindFile))
                                .menu(crate::tr("在文件夹中查找…"), Box::new(crate::FindInFolder))
                                .separator()
                                .menu_with_enable(crate::tr("保存"), Box::new(Save), can_save)
                                .menu_with_enable(
                                    crate::tr("另存为…"),
                                    Box::new(crate::SaveAs),
                                    can_save_as,
                                )
                                .menu_with_enable(
                                    crate::tr("关闭文档"),
                                    Box::new(crate::CloseDocument),
                                    active,
                                )
                                .menu(crate::tr("批量转换…"), Box::new(crate::ShowBatch))
                                .separator()
                                .menu(crate::tr("设置…"), Box::new(Preferences))
                                .when(cfg!(target_os = "linux"), |menu| {
                                    menu.separator()
                                        .menu(crate::tr("退出 Titora"), Box::new(crate::QuitTitora))
                                })
                        }),
                )
            })
            .when(!active || (!cfg!(target_os = "macos") && !compact), |row| {
                row.child(self.toolbar_icon(
                    "open",
                    crate::tr("打开文件"),
                    Icon::new(IconName::FolderOpen),
                    cx,
                    |s, w, c| s.pick(false, w, c),
                ))
            })
            .when(
                !cfg!(target_os = "macos")
                    && can_save
                    && !(compact && (narrow_split || markdown_location)),
                |row| {
                    row.child(self.toolbar_icon(
                        "save",
                        crate::tr("保存"),
                        Icon::default().path("brand/save.svg"),
                        cx,
                        |s, _, c| s.save(false, c),
                    ))
                },
            );
        if !self.history.is_empty() {
            bar = bar.child(self.toolbar_icon(
                "navigate-back",
                crate::tr("返回上一位置"),
                Icon::new(IconName::ArrowLeft),
                cx,
                |s, w, c| s.navigate(false, w, c),
            ));
        }
        let mut trailing = div().flex().items_center().flex_shrink_0();
        if let Some(i) = self.active {
            let focus = self.focus.clone();
            let reading_label = if reading {
                crate::tr("返回编辑")
            } else {
                crate::tr("阅读模式")
            };
            let preview_label = if self.preview && !reading {
                crate::tr("收起预览")
            } else {
                crate::tr("分栏预览")
            };
            let can_outline = matches!(self.tabs[i].doc, WorkspaceFile::Markdown(_));
            let groups_label = if groups.is_some() {
                crate::tr("合并编辑栏")
            } else {
                crate::tr("双栏编辑")
            };
            let has_peer = self.tabs[i].has_peer();
            let pin_label = if self.pinned.is_some() {
                crate::tr("取消固定")
            } else {
                crate::tr("固定对照文档")
            };
            let preview = self.preview && !reading;
            trailing = trailing.child(self.toolbar_icon(
                "close-document",
                crate::tr("关闭文档"),
                Icon::new(IconName::Close),
                cx,
                Self::close_document,
            ));
            trailing = trailing.child(
                Button::new("view-menu")
                    .small()
                    .ghost()
                    .icon(IconName::Eye)
                    .w(px(42.))
                    .h(content_tools::HEIGHT)
                    .dropdown_caret(true)
                    .tooltip(crate::tr("视图"))
                    .dropdown_menu(move |menu, _, _| {
                        menu.action_context(focus.clone())
                            .when(amount_commands, |m| {
                                m.menu(
                                    ui_format!("加入金额核对", "Compare selected amount"),
                                    Box::new(amounts::AddAmount),
                                )
                            })
                            .when(word_commands && OFFICE.review, |m| {
                                m.menu(crate::tr("审阅修订"), Box::new(word_review::ReviewWord))
                            })
                            .when(word_commands && OFFICE.compare, |m| {
                                m.menu(
                                    crate::tr("比较双栏正文"),
                                    Box::new(word_compare::CompareWord),
                                )
                            })
                            .when(can_outline, |m| {
                                m.menu(crate::tr("文档大纲"), Box::new(crate::ShowOutline))
                            })
                            .when(markdown_location, |m| {
                                m.menu(reading_label, Box::new(crate::ToggleMarkdownReading))
                            })
                            .when(!book_only, |m| {
                                m.menu(preview_label, Box::new(crate::TogglePreview))
                            })
                            .separator()
                            .menu(groups_label, Box::new(crate::ToggleEditGroups))
                            .menu_with_enable(
                                crate::tr("双栏编辑此文件"),
                                Box::new(crate::SplitSource),
                                !has_peer,
                            )
                            .when(preview, |m| {
                                m.separator().menu(pin_label, Box::new(crate::PinPreview))
                            })
                    }),
            );
            trailing = trailing.when(can_export, |bar| {
                bar.child(self.toolbar_button(
                    "delivery",
                    crate::tr("导出 ▾"),
                    cx,
                    Self::toggle_delivery,
                ))
            });
        }
        let reading_button = markdown_location && !(narrow_split && self.narrow_preview);
        let trailing = trailing.when(reading_button, |b| {
            b.child(self.toolbar_button(
                "markdown-reading",
                if reading {
                    crate::tr("编辑")
                } else {
                    crate::tr("阅读")
                },
                cx,
                Self::toggle_markdown_reading,
            ))
        });
        let trailing = trailing.when(narrow_split && !reading_button, |b| {
            b.child(self.toolbar_button(
                "switch-pane",
                if groups.is_some() {
                    crate::tr("切栏")
                } else if right_only {
                    crate::tr("编辑")
                } else {
                    crate::tr("对照")
                },
                cx,
                move |s, w, c| {
                    if let Some(g) = groups {
                        s.switch_group(!g.right, w, c);
                        return;
                    }
                    s.narrow_preview = !s.narrow_preview;
                    if s.narrow_preview {
                        s.focus.focus(w);
                    } else {
                        s.focus_document(w, c);
                    }
                    c.notify();
                },
            ))
        });
        let mut showing_markdown = false;
        let mut content = div().flex().flex_col().flex_1().min_w_0().h_full();
        if let Some(index) = self.active {
            let single = self.tabs.len() == 1;
            let mut tabs = div()
                .id("tabs")
                .flex()
                .items_center()
                .min_w_0()
                .overflow_x_scroll()
                .flex_1()
                .when(single, |row| row.justify_center())
                .when(!single, |row| row.h(px(34.)));
            let mut counts = HashMap::new();
            for tab in &self.tabs {
                *counts.entry(tab.doc.path().file_name()).or_insert(0usize) += 1;
            }
            let tab_label = |path: &Path| {
                if counts.get(&path.file_name()).copied().unwrap_or_default() < 2 {
                    return name(path);
                }
                let Some(parent) = path.parent() else {
                    return name(path);
                };
                let mut suffix = PathBuf::new();
                for part in parent.components().rev() {
                    suffix = PathBuf::from(part.as_os_str()).join(suffix);
                    if !self.tabs.iter().map(|t| t.doc.path()).any(|p| {
                        p != path
                            && p.file_name() == path.file_name()
                            && p.parent().is_some_and(|base| base.ends_with(&suffix))
                    }) {
                        break;
                    }
                }
                format!("{} · {}", name(path), suffix.display())
            };
            for (i, tab) in self.tabs.iter().enumerate() {
                let path = tab.doc.path();
                let label = tab
                    .book
                    .as_ref()
                    .map_or_else(|| tab_label(path), |book| book.read(cx).title().to_owned());
                let full_path: SharedString = path.display().to_string().into();
                let hover = cx.theme().secondary;
                let hover_text = cx.theme().secondary_foreground;
                tabs = tabs.child(
                    div()
                        .id(("tab", i))
                        .group("document-tab")
                        .px_3()
                        .h(px(32.))
                        .when(single, |v| v.min_w_0())
                        .when(!single, |v| v.flex_shrink_0())
                        .flex()
                        .items_center()
                        .gap_1()
                        .when(i == index && !single, |v| {
                            v.bg(hover).border_b_2().border_color(cx.theme().primary)
                        })
                        .hover(move |v| v.bg(hover).text_color(hover_text))
                        .cursor_pointer()
                        .tooltip(move |_, c| {
                            c.new(|_| gpui_component::tooltip::Tooltip::new(full_path.clone()))
                                .into()
                        })
                        .child(div().max_w(px(210.)).truncate().child(label))
                        .when(tab.temporary, |v| v.child(crate::tr("· 预览")))
                        .when(tab.external.is_some(), |v| v.child(crate::tr("· 磁盘变化")))
                        .when(tab.dirty, |v| v.child("•"))
                        .when(!single && !compact && document_commands_available, |v| {
                            let identity = tab.identity;
                            v.child(
                                div()
                                    .id(("close-tab", i))
                                    .size(px(20.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_sm()
                                    .invisible()
                                    .group_hover("document-tab", |b| b.visible())
                                    .hover(move |b| b.bg(hover_text.opacity(0.12)))
                                    .child(
                                        gpui_component::Icon::new(gpui_component::IconName::Close)
                                            .size(px(13.)),
                                    )
                                    .on_mouse_down(MouseButton::Left, |_, w, c| {
                                        w.prevent_default();
                                        c.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        c.stop_propagation();
                                        let Some(i) =
                                            s.tabs.iter().position(|t| identity == t.identity)
                                        else {
                                            return;
                                        };
                                        if Some(i) == s.active {
                                            s.close_document(w, c);
                                        } else {
                                            s.close_tab(i, c);
                                        }
                                    })),
                            )
                        })
                        .when(!single, |tab| {
                            tab.tab_index(0)
                                .key_context("TitoraToolbar")
                                .on_action(cx.listener(
                                    move |s, _: &crate::ActivateControl, w, c| {
                                        s.select_document(i, w, c);
                                        s.focus_document(w, c);
                                        s.schedule_session(c);
                                        c.notify();
                                    },
                                ))
                        })
                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            if e.click_count() >= 2 {
                                s.tabs[i].temporary = false;
                            }
                            s.opening.leave(None);
                            s.select_document(i, w, cx);
                            s.focus_document(w, cx);
                            s.schedule_session(cx);
                            cx.notify();
                        })),
                );
            }
            if compact && !single {
                let documents: Vec<_> = self
                    .tabs
                    .iter()
                    .map(|tab| {
                        let path = tab.doc.path();
                        (tab.identity, tab_label(path))
                    })
                    .collect();
                let owner = cx.weak_entity();
                let label = tab_label(self.tabs[index].doc.path());
                let reserved = if narrow_split || reading_button {
                    294.
                } else {
                    248.
                } + f32::from(content_tools::HEIGHT)
                    * if self.history.is_empty() { 1. } else { 2. };
                let name_width =
                    (f32::from(window.viewport_size().width) - reserved).clamp(40., 200.);
                tabs = div()
                    .id("document-switcher")
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(
                        Button::new("choose-document")
                            .small()
                            .ghost()
                            .compact()
                            .h(content_tools::HEIGHT)
                            .child(div().max_w(px(name_width)).truncate().child(label))
                            .when(self.tabs[index].dirty, |b| b.child("•"))
                            .dropdown_caret(true)
                            .tooltip(crate::tr("切换文档"))
                            .dropdown_menu(move |mut menu, _, _| {
                                menu = content_tools::popup(menu);
                                for (i, (id, label)) in documents.iter().enumerate() {
                                    let owner = owner.clone();
                                    let id = *id;
                                    menu = menu.item(
                                        gpui_component::menu::PopupMenuItem::new(label.clone())
                                            .checked(i == index)
                                            .on_click(move |_, w, c| {
                                                let owner = owner.clone();
                                                w.defer(c, move |w, c| {
                                                    let _ = owner.update(c, |s, c| {
                                                        if let Some(i) = s
                                                            .tabs
                                                            .iter()
                                                            .position(|t| t.identity == id)
                                                        {
                                                            s.select_document(i, w, c);
                                                            s.focus_document(w, c);
                                                            s.schedule_session(c);
                                                            c.notify();
                                                        }
                                                    });
                                                });
                                            }),
                                    );
                                }
                                menu
                            }),
                    );
            }
            let left_width = left.unwrap_or(geometry.content);
            let right_width = left.map_or(geometry.content, |l| {
                geometry.content - l - titora_core::preferences::SPLITTER
            });
            let mut panes = div().flex().flex_1().min_h_0();
            let mut sheet_tools = None;
            let left_index = groups.filter(|g| g.right).map_or(Some(index), |g| g.peer);
            if groups.map_or(!right_only, |g| !narrow_split || !g.right) {
                let body = self.edit_pane(
                    left_index,
                    false,
                    groups,
                    left_width,
                    &mut sheet_tools,
                    window,
                    cx,
                );
                panes = panes.child(
                    div()
                        .min_w_0()
                        .h_full()
                        .when_some(left, |p, width| p.w(px(width)).flex_shrink_0())
                        .when(left.is_none(), |p| p.flex_1())
                        .child(body),
                );
            }
            if left.is_some() {
                panes = panes.child(
                    div()
                        .w(px(titora_core::preferences::SPLITTER))
                        .relative()
                        .flex_shrink_0()
                        .bg(cx.theme().border),
                );
            }
            if let Some(g) = groups {
                if !narrow_split || g.right {
                    let right = if g.right { Some(index) } else { g.peer };
                    let body = self.edit_pane(
                        right,
                        true,
                        groups,
                        right_width,
                        &mut sheet_tools,
                        window,
                        cx,
                    );
                    panes = panes.child(
                        div()
                            .relative()
                            .min_w_0()
                            .flex_1()
                            .h_full()
                            .child(body)
                            .when(left.is_some() && self.tree().is_some(), |p| {
                                p.child(self.split_grip(cx))
                            }),
                    );
                }
            } else if right_only || (split && !narrow_split) {
                let right = self.pinned.unwrap_or(index);
                #[cfg(target_os = "macos")]
                let web_button = if !comparing_disk && (right_only || right != index) {
                    self.web_preview_button(&self.tabs[right], true, cx)
                } else {
                    None
                };
                #[cfg(not(target_os = "macos"))]
                let web_button: Option<Stateful<Div>> = None;
                let format_preview = (!comparing_disk)
                    .then(|| self.format_preview(right, true, cx))
                    .flatten();
                let (format_bar, format_body) =
                    format_preview.map_or((None, None), |(bar, body)| (Some(bar), body));
                let tab = if comparing_disk {
                    &mut self.disk_preview.as_mut().unwrap().1
                } else {
                    &mut self.tabs[right]
                };
                let title = if comparing_disk {
                    crate::tr("磁盘快照 · 只读")
                } else if reading {
                    crate::tr("阅读")
                } else {
                    crate::tr("预览")
                };
                let pane = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .px_4()
                    .when(matches!(&tab.doc, WorkspaceFile::Markdown(_)), |p| {
                        p.items_center()
                    });
                let pane = pane
                    .child(
                        div()
                            .w_full()
                            .py_2()
                            .text_size(px(ui_size - 1.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{title} · {}", name(tab.doc.path()))),
                            )
                            .children(web_button)
                            .when(
                                !comparing_disk
                                    && right == index
                                    && matches!(tab.doc, WorkspaceFile::Markdown(_)),
                                |bar| {
                                    bar.child(
                                        div()
                                            .id("locate-preview-source")
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(crate::tr("定位源码"))
                                            .on_click(|_, w, c| {
                                                w.dispatch_action(
                                                    Box::new(crate::LocatePreviewSource),
                                                    c,
                                                )
                                            }),
                                    )
                                },
                            ),
                    )
                    .children(format_bar)
                    .child(match &tab.doc {
                        WorkspaceFile::Text(_) if format_body.is_some() => format_body.unwrap(),
                        WorkspaceFile::Text(_) => {
                            use gpui_component::input::RopeExt;
                            let source = tab.editor.read(cx).text().clone();
                            uniform_list(
                                ("source-preview", tab.editor.entity_id()),
                                source.lines_len(),
                                move |rows, _, _| {
                                    rows.map(|row| {
                                        div()
                                            .h(px(ui_size * 1.5))
                                            .child(source.slice_line(row).to_string())
                                    })
                                    .collect()
                                },
                            )
                            .with_horizontal_sizing_behavior(
                                ListHorizontalSizingBehavior::Unconstrained,
                            )
                            .font_family(font_family(Typeface::Mono))
                            .size_full()
                            .into_any_element()
                        }
                        WorkspaceFile::Markdown(_) => {
                            showing_markdown = true;
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .max_w(px(writing.width.into()))
                                .child(markdown_preview::MarkdownPane::for_tab(
                                    &mut self.markdown_pane,
                                    tab,
                                    writing,
                                    if reading {
                                        markdown_preview::Mode::Reading
                                    } else if !comparing_disk && right == index {
                                        markdown_preview::Mode::Split
                                    } else {
                                        markdown_preview::Mode::Snapshot
                                    },
                                    cx,
                                ))
                                .into_any_element()
                        }
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        WorkspaceFile::Pdf(_) => tab
                            .pdf
                            .as_ref()
                            .unwrap()
                            .view
                            .update(cx, |v, c| v.canvas(true, c))
                            .into_any_element(),
                        WorkspaceFile::Excel(_) => {
                            Self::sheet_view(tab, right, false, false, right_width, None, cx)
                                .into_any_element()
                        }
                        WorkspaceFile::Word(_) => {
                            Self::word_page(tab, right, false, false, comparing_disk, cx)
                                .into_any_element()
                        }
                    });
                panes = panes.child(pane.when(left.is_some() && self.tree().is_some(), |p| {
                    p.child(self.split_grip(cx))
                }));
            }
            if matches!(self.tabs[index].doc, WorkspaceFile::Markdown(_))
                && !compact
                && !right_only
                && Self::format_controls_visible(&self.tabs[index].editor, window, cx)
            {
                for (id, name, style) in [
                    (
                        "md-bold",
                        crate::tr("加粗"),
                        titora_core::InlineFormat::Bold,
                    ),
                    (
                        "md-italic",
                        crate::tr("强调"),
                        titora_core::InlineFormat::Italic,
                    ),
                ] {
                    tabs = tabs.child(
                        self.button(id, name, cx, move |s, w, c| s.format_markdown(style, w, c))
                            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default()),
                    );
                }
                tabs = tabs.child(
                    self.button("md-link", crate::tr("链接…"), cx, |s, w, c| {
                        s.open_link(w, c)
                    })
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default()),
                );
            }
            if groups.is_some_and(|g| g.peer.is_some_and(|peer| peer != index))
                && self.tabs.len() == 2
                && !narrow_split
            {
                bar = bar.child(div().flex_1());
            } else {
                bar = bar.child(tabs);
            }
            if document_commands_available
                && (!right_only || groups.is_some())
                && let Some(tools) =
                    self.office_ribbon(index, geometry.content, sheet_tools, window, cx)
            {
                content = content.child(tools);
            }
            if can_export && self.show_delivery {
                content = content.child(self.delivery_panel(index, cx));
            }
            let shared_word = self.tabs[index]
                .source_peer
                .as_ref()
                .is_some_and(|p| p.word_scroll.is_some());
            if (groups.is_none() || shared_word)
                && let Some(find) = self.tabs[index].word_find.as_ref().filter(|s| s.visible)
            {
                content = content.child(self.word_find_panel(find, cx));
            }
            if let Some(panel) = self.amount_panel(cx) {
                content = content.child(panel);
            }
            if let Some(panel) = self.comparison_panel(cx) {
                content = content.child(panel);
            }
            if let Some(panel) = self.review_panel(index, cx) {
                content = content.child(panel);
            }
            if let Some(panel) = self.external_panel(index, cx) {
                content = content.child(panel);
            }
            if let Some(options) = self.tabs[index].word_export {
                content = content.child(self.word_export_panel(index, options, cx));
            }
            if let Some(options) = &self.tabs[index].markdown_export {
                content = content.child(self.markdown_export_panel(index, options, cx));
            }
            content = content.child(panes);
        } else {
            content = content.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(
                        gpui::svg()
                            .path(crate::WORDMARK_ASSET)
                            .w(px(115.))
                            .h(px(37.5))
                            .text_color(cx.theme().foreground),
                    )
                    .child(ui_format!(
                        "打开文档、文本文件或工作文件夹。",
                        "Open a document, text file, or workspace folder."
                    )),
            );
        }
        if !showing_markdown {
            self.markdown_pane = None;
        }
        let row = div().relative().flex().min_h_0().flex_1();
        let row = if geometry.sidebar == 0. {
            row.child(content).when(self.narrow_tree, |r| {
                r.child(
                    div()
                        .id("narrow-navigation")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, _, c| {
                                s.narrow_tree = false;
                                c.notify();
                            }),
                        ),
                )
                .child(
                    self.sidebar(cx)
                        .occlude()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .max_w_full()
                        .when(self.settings.layout.sidebar_right, |d| d.right_0())
                        .when(!self.settings.layout.sidebar_right, |d| d.left_0()),
                )
            })
        } else if self.settings.layout.sidebar_right {
            row.child(content).child(self.sidebar(cx))
        } else {
            row.child(self.sidebar(cx)).child(content)
        };
        let path = self
            .active
            .map(|i| {
                let tab = &self.tabs[i];
                let path = tab.doc.path().display();
                if let Some(saved) = tab.recovered_checkpoint {
                    let minutes = saved.elapsed().unwrap_or_default().as_secs() / 60;
                    if minutes == 0 {
                        ui_format!(
                            "恢复草稿 · 刚刚记录 · {path}",
                            "Recovery draft · Saved just now · {path}"
                        )
                    } else {
                        ui_format!(
                            "恢复草稿 · {minutes} 分钟前记录 · {path}",
                            "Recovery draft · Saved {minutes} min ago · {path}"
                        )
                    }
                } else {
                    path.to_string()
                }
            })
            .unwrap_or_default();
        let mut status_actions = div().flex().items_center();
        if let Some(token) = self.document_export_cancel.clone() {
            status_actions = status_actions.child(self.button(
                "cancel-md-word",
                crate::tr("取消文档导出"),
                cx,
                move |s, _, c| {
                    token.store(true, Ordering::Relaxed);
                    if s.reference_review.take().is_some()
                        || s.word_markdown_review.take().is_some()
                    {
                        s.document_export_cancel = None;
                        s.status = crate::tr("已取消文档导出").into();
                    } else {
                        s.status = crate::tr("正在取消文档导出").into();
                    }
                    c.notify();
                },
            ));
        }
        if self.csv_cancel.is_some() {
            status_actions = status_actions.child(self.button(
                "cancel-csv",
                crate::tr("取消 CSV 导出"),
                cx,
                |s, _, c| s.cancel_csv_export(c),
            ));
        }
        let bar = bar.child(trailing);
        #[cfg(target_os = "macos")]
        let bar = gpui_component::TitleBar::new().h(px(40.)).child(bar);
        let immersive = self
            .active
            .and_then(|i| self.tabs[i].book.as_ref())
            .filter(|r| {
                r.read(cx).immersive
                    && book_only
                    && !split
                    && document_commands_available
                    && !self.show_delivery
                    && self.opening.latest().is_none()
            })
            .cloned();
        let workspace = div()
            .relative()
            .key_context(
                if !self.show_settings
                    && self.quick_open.is_none()
                    && self.link_panel.is_none()
                    && self
                        .active
                        .is_some_and(|i| matches!(self.tabs[i].doc, WorkspaceFile::Word(_)))
                {
                    if self
                        .active
                        .is_some_and(|i| self.tabs[i].source_peer.is_some())
                        && self.batch.is_none()
                    {
                        "Titora TitoraWord TitoraSharedWord"
                    } else {
                        "Titora TitoraWord"
                    }
                } else {
                    "Titora"
                },
            )
            .on_action(cx.listener(|s, _: &crate::UndoParagraph, w, c| {
                s.change_clause(word_alignment::ClauseChange::Undo, w, c)
            }))
            .on_action(cx.listener(|s, _: &crate::RedoParagraph, w, c| {
                s.change_clause(word_alignment::ClauseChange::Redo, w, c)
            }))
            .when(document_commands_available && can_export, |el| {
                el.on_action(
                    cx.listener(|s, _: &crate::ToggleExport, w, c| s.toggle_delivery(w, c)),
                )
            })
            .when(document_commands_available, |el| {
                el.when(self.tabs.len() > 1, |el| {
                    el.on_action(
                        cx.listener(|s, _: &crate::NextDocument, w, c| {
                            s.cycle_document(true, w, c)
                        }),
                    )
                    .on_action(cx.listener(
                        |s, _: &crate::PreviousDocument, w, c| s.cycle_document(false, w, c),
                    ))
                })
                .on_action(
                    cx.listener(|s, _: &crate::ToggleEditGroups, w, c| s.toggle_edit_groups(w, c)),
                )
                .when(
                    self.active.is_some_and(|i| !self.tabs[i].has_peer()),
                    |el| {
                        el.on_action(
                            cx.listener(|s, _: &crate::SplitSource, w, c| s.split_source(w, c)),
                        )
                    },
                )
                .when_some(groups, |el, g| {
                    el.on_action(cx.listener(move |s, _: &crate::SwitchEditGroup, w, c| {
                        s.switch_group(!g.right, w, c)
                    }))
                })
            })
            .when(
                document_commands_available && self.preview && !reading,
                |el| {
                    el.on_action(cx.listener(|s, _: &crate::PinPreview, _, c| {
                        s.pinned = if s.pinned.is_some() { None } else { s.active };
                        if let Some(i) = s.pinned {
                            s.tabs[i].temporary = false;
                        }
                        s.save_session(c);
                        c.notify();
                    }))
                },
            )
            .when(amount_commands, |el| {
                el.on_action(cx.listener(|s, _: &amounts::AddAmount, _, c| s.add_amount(c)))
            })
            .when(word_commands, |el| {
                el.on_action(cx.listener(|s, _: &crate::WordReplaceField, w, c| {
                    s.open_word_find(w, c);
                    if let Some(f) = s
                        .active
                        .and_then(|i| s.tabs[i].word_find.as_ref())
                        .filter(|f| f.visible)
                    {
                        f.replacement.focus_handle(c).focus(w);
                    }
                }))
                .when(OFFICE.review, |el| {
                    el.on_action(
                        cx.listener(|s, _: &word_review::ReviewWord, _, c| s.open_review(c)),
                    )
                })
                .when(OFFICE.compare, |el| {
                    el.on_action(
                        cx.listener(|s, _: &word_compare::CompareWord, _, c| s.compare_word(c)),
                    )
                })
                .on_action(cx.listener(|s, _: &crate::FindWord, w, c| s.open_word_find(w, c)))
            })
            .on_action(cx.listener(|s, _: &crate::ToggleRibbon, w, c| {
                if let Some(i) = s.active
                    && !s.ribbon_blocked()
                    && (matches!(s.tabs[i].doc, WorkspaceFile::Word(_)) && OFFICE.word_ribbon
                        || matches!(s.tabs[i].doc, WorkspaceFile::Excel(_)) && OFFICE.sheet_ribbon)
                {
                    s.run_ribbon(
                        ribbon::Target::capture(&s.tabs[i], c),
                        ribbon::Command::Fold,
                        w,
                        c,
                    );
                }
            }))
            .on_action(
                cx.listener(|s, _: &crate::FocusStyles, w, c| s.reveal_word_controls(true, w, c)),
            )
            .on_action(
                cx.listener(|s, _: &crate::FocusAlignment, w, c| {
                    s.reveal_word_controls(false, w, c)
                }),
            )
            .when(can_print, |el| {
                el.on_action(cx.listener(|_s, _: &crate::ShowPrintPreview, _w, _c| {
                    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                    _s.open_paper(_w, _c);
                }))
            })
            .id("titora-workspace")
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, c| {
                if s.dragged_split.is_some() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        s.update_drag(e.position.x, w);
                    } else {
                        s.dragged_split = None;
                    }
                    c.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, c| {
                    if let Some(ratio) = s.dragged_split.take()
                        && let Some(root) = s.tree()
                    {
                        let mut next = s.settings.clone();
                        next.workspace_splits.insert(root.root.clone(), ratio);
                        match next.save(&s.data) {
                            Ok(()) => s.settings = next,
                            Err(err) => {
                                s.status = ui_format!(
                                    "分栏比例保存失败：{err}",
                                    "Could not save split ratio: {err}"
                                )
                            }
                        }
                        c.notify();
                    }
                }),
            )
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, w, c| {
                if s.link_panel.is_some() {
                    return;
                }
                if s.show_settings {
                    if e.keystroke.key == "escape" {
                        if s.local_data.removal.is_some() {
                            s.cancel_local_removal(w, c);
                        } else {
                            s.toggle_preferences(w, c);
                        }
                        w.prevent_default();
                        c.stop_propagation();
                    }
                } else {
                    s.tree_menu_key(e, w, c);
                }
            }))
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|s, action: &gpui_component::text::OpenTextLink, w, c| {
                    s.follow_preview_link(&action.url, w, c);
                }),
            )
            .on_action(
                cx.listener(|s, a: &gpui_component::text::ToggleMarkdownTask, w, c| {
                    s.toggle_preview_task(a, w, c)
                }),
            )
            .on_action(
                cx.listener(|s, a: &gpui_component::text::EditMarkdownCell, w, c| {
                    if s.editable_preview(a.owner, a.revision) {
                        s.open_markdown_cell(Some(a.cell_start), w, c);
                    }
                }),
            )
            .on_action(
                cx.listener(|s, a: &gpui_component::text::LocateMarkdownBlock, w, c| {
                    s.locate_markdown_source(a, w, c);
                }),
            )
            .when(markdown_location, |el| {
                el.on_action(cx.listener(|s, _: &crate::ToggleMarkdownReading, w, c| {
                    s.toggle_markdown_reading(w, c)
                }))
                .on_action(cx.listener(
                    |s, _: &crate::LocateMarkdownPreview, w, c| s.locate_markdown_preview(w, c),
                ))
            })
            .when(markdown_location && (self.preview || reading), |el| {
                el.on_action(cx.listener(|s, _: &crate::LocatePreviewSource, w, c| {
                    if let Some(action) = s
                        .markdown_pane
                        .as_ref()
                        .and_then(|p| p.read(c).rendered.as_ref()?.source_at(None, c))
                    {
                        s.locate_markdown_source(&action, w, c);
                    }
                }))
            })
            .on_action(cx.listener(|s, _: &crate::FindInFolder, w, cx| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.find_in_folder(w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &FindFile, w, cx| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.find_file(w, cx)
                }
            }))
            .when(!self.history.is_empty(), |el| {
                el.on_action(
                    cx.listener(|s, _: &crate::NavigateBack, w, c| s.navigate(false, w, c)),
                )
            })
            .when(!self.recently_closed.is_empty(), |el| {
                el.on_action(
                    cx.listener(|s, _: &crate::ReopenDocument, w, c| s.navigate(true, w, c)),
                )
            })
            .on_action(cx.listener(|s, _: &NewDocument, w, cx| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.new_document(w, cx)
                }
            }))
            .when(document_commands_available && can_save, |el| {
                el.on_action(cx.listener(|s, _: &Save, _, c| s.save(false, c)))
            })
            .when(document_commands_available && can_save_as, |el| {
                el.on_action(cx.listener(|s, _: &crate::SaveAs, _, c| s.save(true, c)))
            })
            .when(document_commands_available, |el| {
                el.on_action(
                    cx.listener(|s, _: &crate::CloseDocument, w, c| s.close_document(w, c)),
                )
                .on_action(cx.listener(|s, _: &crate::TogglePreview, w, c| {
                    s.toggle_preview(c);
                    s.focus_document(w, c);
                }))
            })
            .on_drop(
                cx.listener(|s, files: &ExternalPaths, w, cx| s.open_files(files.paths(), w, cx)),
            )
            .on_action(cx.listener(|s, _: &crate::ShowRecovery, w, c| s.show_recovery(w, c)))
            .when(self.opening.latest().is_some(), |el| {
                el.on_action(cx.listener(|s, _: &crate::CancelOpen, _, c| {
                    if let Some(path) = s.opening.latest().cloned() {
                        s.cancel_open(&path, c);
                    }
                }))
            })
            .on_action(cx.listener(|s, _: &crate::OpenRecent, w, c| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.show_recent(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &OpenFile, w, cx| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.pick(false, w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &crate::ShowBatch, _, c| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.show_batch(c);
                }
            }))
            .on_action(cx.listener(|s, _: &OpenFolder, w, cx| {
                if !s.show_settings && s.link_panel.is_none() {
                    s.pick(true, w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &crate::ShowOutline, w, c| {
                if s.link_panel.is_none() {
                    s.open_outline(w, c);
                }
            }))
            .map(|el| {
                #[cfg(target_os = "macos")]
                let el = el
                    .on_action(cx.listener(|s, _: &crate::CheckUpdates, _, c| s.check_updates(c)))
                    .on_action(cx.listener(|s, _: &crate::EnableFolderAction, _, c| {
                        s.enable_folder_action(c)
                    }))
                    .on_action(cx.listener(|s, _: &crate::KindleReader, _, c| s.kindle_reader(c)));
                el
            })
            .on_action(|_: &crate::OpenProductWebsite, _, cx| {
                cx.open_url(crate::PRODUCT_WEBSITE);
            })
            .on_action(cx.listener(|s, _: &crate::QuitTitora, _, c| s.request_quit(c)))
            .on_action(cx.listener(|s, _: &Preferences, w, cx| {
                if s.link_panel.is_none() {
                    s.toggle_preferences(w, cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(font_family(self.settings.interface.font))
            .text_size(px(ui_size))
            .line_height(px(ui_size + 7.))
            .when(immersive.is_none(), |el| el.child(bar))
            .when_some(self.word_markdown_review.as_ref(), |el, review| {
                el.child(self.word_markdown_review_panel(review, cx))
            })
            .when_some(self.reference_review.as_ref(), |el, review| {
                el.child(self.reference_panel(review, cx))
            })
            .when(self.batch.as_ref().is_some_and(|b| b.visible), |el| {
                el.child(self.batch_panel(cx))
            })
            .when(immersive.is_none(), |el| {
                el.child(row).child(
                    div()
                        .h(px(24.))
                        .px_3()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .flex()
                        .items_center()
                        .gap_3()
                        .text_size(px(ui_size - 1.))
                        .child(status_actions)
                        .when_some(self.opening.latest().cloned(), |row, path| {
                            row.child(self.keyboard_button(
                                "cancel-open",
                                ui_format!("取消打开 {}", "Cancel opening {}", name(&path)),
                                cx,
                                move |s, _, cx| s.cancel_open(&path, cx),
                            ))
                        })
                        .when_some(self.active, |row, i| {
                            let tab = &self.tabs[i];
                            if tab.dirty {
                                row.child(ui_format!("未保存", "Unsaved"))
                            } else if tab.external.is_none()
                                && tab.saved_revision == Some(tab.local_edits)
                                && self.status.is_empty()
                            {
                                row.child(crate::tr("已保存"))
                            } else {
                                row
                            }
                        })
                        .when(!self.status.is_empty(), |row| {
                            row.child(div().min_w_0().truncate().child(self.status.clone()))
                        })
                        .child(div().flex_1())
                        .child(div().min_w_0().truncate().child(path)),
                )
            })
            .children(immersive)
            .when_some(self.tree_menu.as_ref(), |outer, menu| {
                outer.child(self.tree_menu_panel(menu, window, cx))
            })
            .when_some(self.quick_open.as_ref(), |outer, (picker, _)| {
                outer.child(
                    div()
                        .absolute()
                        .top(px(44.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(div().w(px(560.)).max_w_full().child(picker.clone())),
                )
            })
            .when_some(self.link_panel.as_ref(), |el, (form, _)| {
                el.child(form.clone())
            })
            .when(self.show_settings, |el| {
                el.child(self.preferences(window, cx))
            });
        let outer = div().size_full().relative().child(workspace);
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let outer = outer.when_some(self.paper.as_ref(), |d, p| {
            d.child(self.print_layer(p, window, cx))
        });
        outer.into_any_element()
    }
}

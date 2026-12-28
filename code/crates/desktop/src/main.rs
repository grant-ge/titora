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
    #[cfg(target_os = "linux")]
    (
        "icons/window-close.svg",
        include_bytes!("../../../packaging/assets/window-close.svg"),
    ),
    #[cfg(target_os = "linux")]
    (
        "icons/window-maximize.svg",
        include_bytes!("../../../packaging/assets/window-maximize.svg"),
    ),
    #[cfg(target_os = "linux")]
    (
        "icons/window-minimize.svg",
        include_bytes!("../../../packaging/assets/window-minimize.svg"),
    ),
    #[cfg(target_os = "linux")]
    (
        "icons/window-restore.svg",
        include_bytes!("../../../packaging/assets/window-restore.svg"),
    ),
    (
        "brand/bold.svg",
        include_bytes!("../../../packaging/assets/bold.svg"),
    ),
    (
        "brand/italic.svg",
        include_bytes!("../../../packaging/assets/italic.svg"),
    ),
    (
        "brand/underline.svg",
        include_bytes!("../../../packaging/assets/underline.svg"),
    ),
    (
        "brand/amount.svg",
        include_bytes!("../../../packaging/assets/amount.svg"),
    ),
    (
        "brand/fill.svg",
        include_bytes!("../../../packaging/assets/fill.svg"),
    ),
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

#[cfg(target_os = "macos")]
actions!(titora, [CheckUpdates, EnableFolderAction, KindleReader]);

actions!(
    titora,
    [
        Save,
        SaveAs,
        CloseDocument,
        NavigateBack,
        ReopenDocument,
        TogglePreview,
        ToggleMarkdownReading,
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
        ToggleRibbon,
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

#[cfg(feature = "native-checks")]
mod native_checks;

fn install_menus(cx: &mut App) {
    cx.set_menus(vec![
        Menu {
            name: PRODUCT_NAME.into(),
            items: vec![
                MenuItem::action(crate::tr("设置…"), Preferences),
                #[cfg(target_os = "macos")]
                MenuItem::action(crate::tr("检查更新…"), CheckUpdates),
                #[cfg(target_os = "macos")]
                MenuItem::action(crate::tr("启用 Finder 文件夹快速操作…"), EnableFolderAction),
                #[cfg(target_os = "macos")]
                MenuItem::action(crate::tr("Kindle 阅读支持…"), KindleReader),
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
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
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
                MenuItem::action(crate::tr("切换 Markdown 阅读模式"), ToggleMarkdownReading),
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
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(std::ffi::OsStr::new("--ocr-page-v1")) {
        if workspace::linux_worker().is_err() {
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "macos")]
    if mode.as_deref() == Some(std::ffi::OsStr::new("--ocr-page-v1")) {
        if titora_core::ocr_worker_main().is_err() {
            std::process::exit(1);
        }
        return;
    }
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
    #[cfg(feature = "native-checks")]
    let (check, mut initial) = native_checks::launch_args().unwrap_or_else(|e| {
        eprintln!("启动失败：{e}");
        std::process::exit(if e.kind() == io::ErrorKind::InvalidInput {
            2
        } else {
            1
        })
    });
    #[cfg(feature = "native-checks")]
    let scratch = check.as_ref().map(native_checks::NativeCheck::directory);
    #[cfg(not(feature = "native-checks"))]
    let (mut initial, scratch) = (
        std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .collect::<Vec<_>>(),
        None::<&std::path::Path>,
    );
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
            KeyBinding::new("secondary-shift-r", ToggleMarkdownReading, Some("Titora")),
            KeyBinding::new("f6", LocateMarkdownPreview, Some("Titora")),
            KeyBinding::new("shift-f6", LocatePreviewSource, Some("Titora")),
            KeyBinding::new("secondary-alt-e", EditTableCell, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-alt-x", ToggleTaskLine, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-k", EditLink, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-b", ToggleBold, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-i", ToggleItalic, Some("TitoraMarkdown")),
            KeyBinding::new("secondary-alt-shift-2", SplitSource, Some("Titora")),
            KeyBinding::new("ctrl-f1", ToggleRibbon, Some("Titora")),
            KeyBinding::new("secondary-alt-2", ToggleEditGroups, Some("Titora")),
            KeyBinding::new("ctrl-tab", NextDocument, Some("Titora")),
            KeyBinding::new("ctrl-shift-tab", PreviousDocument, Some("Titora")),
            KeyBinding::new("f8", SwitchEditGroup, Some("Titora")),
            KeyBinding::new("secondary-alt-o", ShowOutline, None),
            #[cfg(target_os = "macos")]
            KeyBinding::new("cmd-q", QuitTitora, None),
            #[cfg(target_os = "linux")]
            KeyBinding::new("ctrl-q", QuitTitora, None),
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
            #[cfg(target_os = "linux")]
            window_decorations: Some(WindowDecorations::Client),
            #[cfg(target_os = "linux")]
            app_id: Some("titora".into()),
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
            #[cfg(feature = "native-checks")]
            native_checks::dispatch(check, view.clone(), window);
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect(crate::tr("无法打开 titora 窗口"));
        cx.activate(true);
    });
}

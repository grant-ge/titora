use gpui::{App, Global, Hsla, SharedString, Window};
use gpui_component::{Colorize, Theme, ThemeConfig, ThemeMode};
use std::rc::Rc;
pub use titora_core::preferences::{Appearance, Settings, Typeface};

pub fn install_themes(cx: &mut App) {
    let [mut light, mut dark]: [ThemeConfig; 2] =
        serde_json::from_str(include_str!("../../../packaging/assets/titora-themes.json"))
            .expect("无法读取 titora 内置配色");
    let theme = Theme::global_mut(cx);
    let color = |value: &Option<SharedString>| {
        value
            .as_ref()
            .map(|hex| Hsla::parse_hex(hex.as_ref()).expect("titora 内置颜色无效"))
    };
    for (config, base) in [
        (&mut light, &theme.light_theme),
        (&mut dark, &theme.dark_theme),
    ] {
        let mut highlight = base.highlight.clone().unwrap_or_default();
        highlight.editor_background = color(&config.colors.background);
        highlight.editor_foreground = color(&config.colors.foreground);
        highlight.editor_line_number = color(&config.colors.muted_foreground);
        highlight.editor_active_line = color(&config.colors.muted);
        config.highlight = Some(highlight);
    }
    theme.light_theme = Rc::new(light);
    theme.dark_theme = Rc::new(dark);
}

pub fn apply_theme(theme: Appearance, window: &mut Window, cx: &mut App) {
    match theme {
        Appearance::System => Theme::sync_system_appearance(Some(window), cx),
        Appearance::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
}

pub fn font_family(font: Typeface) -> &'static str {
    match (font, cfg!(target_os = "macos")) {
        (Typeface::System, _) => ".SystemUIFont",
        (Typeface::Sans, true) => "PingFang SC",
        (Typeface::Sans, false) => "Microsoft YaHei",
        (Typeface::Serif, true) => "Songti SC",
        (Typeface::Serif, false) => "SimSun",
        (Typeface::Mono, true) => "Menlo",
        (Typeface::Mono, false) => "Consolas",
    }
}

// Entity-based panels (including Quick Open) use the same scale as the workspace.
pub struct UiSize(pub u8);
impl Global for UiSize {}

pub fn control_size(cx: &App) -> f32 {
    f32::from(cx.global::<UiSize>().0)
}

pub fn apply_language(language: titora_core::preferences::Language, cx: &mut App) {
    let english = language == titora_core::preferences::Language::English;
    titora_core::i18n::set_language(language);
    gpui_component::set_locale(if english { "en" } else { "zh-CN" });
    crate::install_menus(cx);
}

//! Personalisation: wallpaper, light/dark mode, accent colour and taskbar options.
//!
//! These are per-user settings stored under `HKEY_CURRENT_USER`. WinAssist
//! writes the same values the Settings app writes and then broadcasts
//! `WM_SETTINGCHANGE`, so Explorer and apps repaint without a sign-out. Every
//! setter returns the previous values so the model can undo a change.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool, paths};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub fn register(r: &mut ToolRegistry) {
    r.register(PersonalizationGet)
        .register(WallpaperSet)
        .register(WallpaperList)
        .register(ThemeSet)
        .register(AccentColorSet)
        .register(TaskbarSet);
}

#[cfg_attr(not(windows), allow(dead_code))]
mod keys {
    pub const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    pub const DWM: &str = r"Software\Microsoft\Windows\DWM";
    pub const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
    pub const DESKTOP: &str = r"Control Panel\Desktop";
    pub const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    pub const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
}
#[cfg(windows)]
use keys::*;

// ---------------------------------------------------------------- pure helpers

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperStyle {
    Fill,
    Fit,
    Stretch,
    Tile,
    Center,
    Span,
}

impl WallpaperStyle {
    /// (`WallpaperStyle`, `TileWallpaper`) registry strings.
    pub fn registry_values(self) -> (&'static str, &'static str) {
        match self {
            Self::Fill => ("10", "0"),
            Self::Fit => ("6", "0"),
            Self::Stretch => ("2", "0"),
            Self::Tile => ("0", "1"),
            Self::Center => ("0", "0"),
            Self::Span => ("22", "0"),
        }
    }
    pub fn from_registry(style: &str, tile: &str) -> Option<Self> {
        Some(match (style.trim(), tile.trim()) {
            ("0", "1") => Self::Tile,
            ("10", _) => Self::Fill,
            ("6", _) => Self::Fit,
            ("2", _) => Self::Stretch,
            ("22", _) => Self::Span,
            ("0", _) => Self::Center,
            _ => return None,
        })
    }
}

pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "jfif", "png", "bmp", "gif", "tif", "tiff"];

pub fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Folder for pictures sent from a paired phone (`<data dir>\wallpapers`).
pub fn uploaded_wallpaper_dir(ctx: &ToolContext) -> PathBuf {
    ctx.data_dir.join("wallpapers")
}

/// Built-in wallpapers (C:\Windows\Web) are always allowed, even outside the user's folders.
fn windows_web_dir() -> Option<PathBuf> {
    std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Web"))
}

pub fn resolve_wallpaper(input: &str, ctx: &ToolContext) -> Result<PathBuf, ToolError> {
    let p = match paths::resolve_allowed(input, ctx) {
        Ok(p) => p,
        Err(e) => {
            let abs = paths::canonical_lenient(&paths::resolve(input)?)?;
            let abs_s = abs.to_string_lossy().to_lowercase().replace(r"\\?\", "");
            let ok = [windows_web_dir(), Some(uploaded_wallpaper_dir(ctx))]
                .into_iter()
                .flatten()
                .filter_map(|w| w.canonicalize().ok())
                .any(|w| {
                    abs_s.starts_with(&w.to_string_lossy().to_lowercase().replace(r"\\?\", ""))
                });
            if !ok {
                return Err(e);
            }
            abs
        }
    };
    if !is_image(&p) {
        return Err(ToolError::InvalidArgs(format!(
            "{} is not a supported image (use {})",
            p.display(),
            IMAGE_EXTS.join(", ")
        )));
    }
    if !p.is_file() {
        return Err(ToolError::InvalidArgs(format!(
            "{} does not exist",
            p.display()
        )));
    }
    Ok(p)
}

/// Parse "#RRGGBB", "RRGGBB" or "#RGB".
pub fn parse_hex_color(s: &str) -> Result<[u8; 3], ToolError> {
    let h = s.trim().trim_start_matches('#');
    let bad = || ToolError::InvalidArgs(format!("'{s}' is not a hex colour like #0078D4"));
    let full: String = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect(),
        6 => h.to_string(),
        _ => return Err(bad()),
    };
    let v = u32::from_str_radix(&full, 16).map_err(|_| bad())?;
    Ok([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// DWORD in the 0xAABBGGRR layout used by `AccentColor` / `AccentColorMenu`.
pub fn abgr(rgb: [u8; 3]) -> u32 {
    0xFF00_0000 | (rgb[2] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[0] as u32
}

pub fn from_abgr(v: u32) -> [u8; 3] {
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// DWORD in the 0xAARRGGBB layout used by `ColorizationColor`.
pub fn argb(rgb: [u8; 3], alpha: u8) -> u32 {
    (alpha as u32) << 24 | (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32
}

fn mix(c: [u8; 3], with: u8, t: f32) -> [u8; 3] {
    c.map(|x| (x as f32 + (with as f32 - x as f32) * t).round() as u8)
}

/// The 8-entry `AccentPalette` (RGBA bytes): three lighter shades, the colour,
/// three darker shades and a neutral grey, lightest first, like Settings writes.
pub fn accent_palette(rgb: [u8; 3]) -> [[u8; 3]; 8] {
    [
        mix(rgb, 255, 0.60),
        mix(rgb, 255, 0.40),
        mix(rgb, 255, 0.20),
        rgb,
        mix(rgb, 0, 0.20),
        mix(rgb, 0, 0.40),
        mix(rgb, 0, 0.60),
        [0x88, 0x88, 0x88],
    ]
}

pub fn palette_bytes(p: &[[u8; 3]; 8]) -> Vec<u8> {
    p.iter().flat_map(|c| [c[0], c[1], c[2], 0]).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    /// Switch to the opposite of the current apps mode.
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeScope {
    /// Apps and Windows (taskbar, Start). Default.
    #[default]
    Both,
    Apps,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarAlignment {
    Left,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    Hidden,
    Icon,
    Box,
    IconAndLabel,
}

impl SearchMode {
    pub fn to_dword(self) -> u32 {
        match self {
            Self::Hidden => 0,
            Self::Icon => 1,
            Self::Box => 2,
            Self::IconAndLabel => 3,
        }
    }
    pub fn from_dword(v: u32) -> Option<Self> {
        Some(match v {
            0 => Self::Hidden,
            1 => Self::Icon,
            2 => Self::Box,
            3 => Self::IconAndLabel,
            _ => return None,
        })
    }
}

// ---------------------------------------------------------------- tools

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct PersonalizationGet;
#[async_trait]
impl TypedTool for PersonalizationGet {
    type Args = NoArgs;
    const NAME: &'static str = "personalization_get";
    const DESCRIPTION: &'static str =
        "Read the current wallpaper, light/dark mode, accent colour and taskbar settings.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "Read personalisation settings".into(),
        })
    }
    async fn run(&self, _: NoArgs, _: &ToolContext) -> Result<Value, ToolError> {
        tokio::task::spawn_blocking(platform::snapshot)
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct WallpaperArgs {
    /// Image file (jpg, png, bmp, ...). Accepts Pictures/..., Desktop/..., ~ or an absolute path.
    pub path: String,
    /// How the image fits the screen. Default: keep the current style.
    pub style: Option<WallpaperStyle>,
}

pub struct WallpaperSet;
#[async_trait]
impl TypedTool for WallpaperSet {
    type Args = WallpaperArgs;
    const NAME: &'static str = "wallpaper_set";
    const DESCRIPTION: &'static str = "Set the desktop background to an image file. Returns the previous wallpaper so it can be restored.";
    fn assess(&self, a: &WallpaperArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let p = resolve_wallpaper(&a.path, ctx)?;
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!(
                "Set wallpaper to {}{}",
                p.display(),
                a.style.map(|s| format!(" ({s:?})")).unwrap_or_default()
            ),
        })
    }
    async fn run(&self, a: WallpaperArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let p = resolve_wallpaper(&a.path, ctx)?;
        tokio::task::spawn_blocking(move || platform::set_wallpaper(&p, a.style))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

/// Pictures that can be used as wallpaper without adding a folder: the
/// built-in Windows wallpapers and pictures sent from a paired phone.
pub fn list_wallpapers(ctx: &ToolContext, limit: usize) -> Vec<Value> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>, limit: usize) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if out.len() >= limit {
                return;
            }
            if p.is_dir() && depth > 0 {
                walk(&p, depth - 1, out, limit);
            } else if p.is_file() && is_image(&p) {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    let mut found = vec![];
    walk(&uploaded_wallpaper_dir(ctx), 0, &mut found, limit);
    for p in found.drain(..).rev() {
        out.push(serde_json::json!({"path": p, "source": "phone"}));
    }
    if let Some(web) = windows_web_dir() {
        for sub in ["Wallpaper", "4K\\Wallpaper", "Screen"] {
            walk(
                &web.join(sub),
                2,
                &mut found,
                limit.saturating_sub(out.len()),
            );
        }
        // Skip the many resolution variants of the same 4K picture.
        found.dedup_by_key(|p| p.parent().map(|d| d.to_path_buf()));
        for p in found {
            out.push(serde_json::json!({"path": p, "source": "windows"}));
        }
    }
    out.truncate(limit);
    out
}

pub struct WallpaperList;
#[async_trait]
impl TypedTool for WallpaperList {
    type Args = NoArgs;
    const NAME: &'static str = "wallpaper_list";
    const DESCRIPTION: &'static str = "List ready-to-use wallpapers: the built-in Windows pictures and pictures sent from the user's phone. Pass a path to wallpaper_set.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List available wallpapers".into(),
        })
    }
    async fn run(&self, _: NoArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let ctx = ctx.clone();
        let list = tokio::task::spawn_blocking(move || list_wallpapers(&ctx, 60))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?;
        Ok(serde_json::json!({ "wallpapers": list }))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ThemeArgs {
    pub mode: ThemeMode,
    /// What to switch. Default: both apps and Windows.
    #[serde(default)]
    pub scope: ThemeScope,
}

pub struct ThemeSet;
#[async_trait]
impl TypedTool for ThemeSet {
    type Args = ThemeArgs;
    const NAME: &'static str = "theme_set";
    const DESCRIPTION: &'static str =
        "Switch Windows between light and dark mode (apps, Windows, or both).";
    fn assess(&self, a: &ThemeArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!(
                "Switch {} to {} mode",
                match a.scope {
                    ThemeScope::Both => "apps and Windows",
                    ThemeScope::Apps => "apps",
                    ThemeScope::System => "Windows (taskbar, Start)",
                },
                match a.mode {
                    ThemeMode::Light => "light",
                    ThemeMode::Dark => "dark",
                    ThemeMode::Toggle => "the opposite",
                }
            ),
        })
    }
    async fn run(&self, a: ThemeArgs, _: &ToolContext) -> Result<Value, ToolError> {
        tokio::task::spawn_blocking(move || platform::set_theme(a.mode, a.scope))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct AccentArgs {
    /// Hex colour like "#0078D4", or "auto" to pick it from the wallpaper.
    pub color: String,
    /// Also colour Start and the taskbar (Windows needs dark mode for this).
    pub show_on_start_and_taskbar: Option<bool>,
    /// Also colour window title bars and borders.
    pub show_on_title_bars: Option<bool>,
}

pub enum AccentChoice {
    Auto,
    Color([u8; 3]),
}

fn accent_choice(a: &AccentArgs) -> Result<AccentChoice, ToolError> {
    if a.color.trim().eq_ignore_ascii_case("auto") {
        Ok(AccentChoice::Auto)
    } else {
        parse_hex_color(&a.color).map(AccentChoice::Color)
    }
}

pub struct AccentColorSet;
#[async_trait]
impl TypedTool for AccentColorSet {
    type Args = AccentArgs;
    const NAME: &'static str = "accent_color_set";
    const DESCRIPTION: &'static str = "Set the Windows accent colour (hex like #0078D4, or \"auto\" from the wallpaper), and optionally show it on Start/taskbar and title bars.";
    fn assess(&self, a: &AccentArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let what = match accent_choice(a)? {
            AccentChoice::Auto => "automatic (from wallpaper)".to_string(),
            AccentChoice::Color(c) => hex(c),
        };
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Set accent colour to {what}"),
        })
    }
    async fn run(&self, a: AccentArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let choice = accent_choice(&a)?;
        tokio::task::spawn_blocking(move || {
            platform::set_accent(choice, a.show_on_start_and_taskbar, a.show_on_title_bars)
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?
    }
}

#[derive(Deserialize, JsonSchema, Default)]
pub struct TaskbarArgs {
    /// Hide the taskbar until the mouse reaches the screen edge.
    pub auto_hide: Option<bool>,
    /// Windows 11: icons on the left or centred.
    pub alignment: Option<TaskbarAlignment>,
    /// Search on the taskbar.
    pub search: Option<SearchMode>,
    pub show_task_view_button: Option<bool>,
    /// Widgets button. Some Windows 11 builds block third-party changes to this one.
    pub show_widgets: Option<bool>,
}

impl TaskbarArgs {
    pub fn describe(&self) -> Vec<String> {
        let on = |b: bool| if b { "on" } else { "off" };
        let mut v = vec![];
        if let Some(b) = self.auto_hide {
            v.push(format!("auto-hide {}", on(b)));
        }
        if let Some(a) = self.alignment {
            v.push(format!("align {a:?}").to_lowercase());
        }
        if let Some(s) = self.search {
            v.push(format!("search {s:?}").to_lowercase());
        }
        if let Some(b) = self.show_task_view_button {
            v.push(format!("task view button {}", on(b)));
        }
        if let Some(b) = self.show_widgets {
            v.push(format!("widgets {}", on(b)));
        }
        v
    }
}

pub struct TaskbarSet;
#[async_trait]
impl TypedTool for TaskbarSet {
    type Args = TaskbarArgs;
    const NAME: &'static str = "taskbar_set";
    const DESCRIPTION: &'static str = "Change taskbar options: auto-hide, alignment (left/center), search box style, Task View and Widgets buttons. Only the fields given are changed.";
    fn assess(&self, a: &TaskbarArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let d = a.describe();
        if d.is_empty() {
            return Err(ToolError::InvalidArgs("no taskbar option given".into()));
        }
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Taskbar: {}", d.join(", ")),
        })
    }
    async fn run(&self, a: TaskbarArgs, _: &ToolContext) -> Result<Value, ToolError> {
        tokio::task::spawn_blocking(move || platform::set_taskbar(&a))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

// ---------------------------------------------------------------- Windows

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::winutil::{
        broadcast_setting_change, failed, from_wide, get_dword, get_string, set_binary, set_dword,
        set_string, wide,
    };
    use serde_json::json;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::Shell::{
        ABM_GETSTATE, ABM_SETSTATE, ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SPIF_SENDWININICHANGE, SPIF_UPDATEINIFILE,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };

    fn current_wallpaper() -> Option<String> {
        let mut buf = [0u16; 1024];
        unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                buf.len() as u32,
                Some(buf.as_mut_ptr() as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .ok()?;
        Some(from_wide(&buf)).filter(|s| !s.is_empty())
    }

    fn current_style() -> Option<WallpaperStyle> {
        let s = get_string(DESKTOP, "WallpaperStyle").ok().flatten()?;
        let t = get_string(DESKTOP, "TileWallpaper")
            .ok()
            .flatten()
            .unwrap_or_else(|| "0".into());
        WallpaperStyle::from_registry(&s, &t)
    }

    fn appbar_state() -> u32 {
        let mut d = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) as u32 }
    }

    fn set_autohide(on: bool) {
        let state = (appbar_state() & ABS_ALWAYSONTOP) | if on { ABS_AUTOHIDE } else { 0 };
        let mut d = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: HWND::default(),
            lParam: LPARAM(state as isize),
            ..Default::default()
        };
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
    }

    fn light(name: &str) -> Option<bool> {
        get_dword(PERSONALIZE, name).ok().flatten().map(|v| v != 0)
    }
    fn mode_name(light: Option<bool>) -> Value {
        match light {
            Some(true) => json!("light"),
            Some(false) => json!("dark"),
            None => json!("light"), // Windows' default when the value is absent
        }
    }

    pub fn snapshot() -> Result<Value, ToolError> {
        let accent = get_dword(DWM, "AccentColor")?.map(|v| hex(from_abgr(v)));
        let auto = get_dword(DESKTOP, "AutoColorization")
            .ok()
            .flatten()
            .unwrap_or(0)
            != 0;
        let auto_desktop = get_string(DESKTOP, "AutoColorization")
            .ok()
            .flatten()
            .is_some_and(|s| s.trim() == "1");
        Ok(json!({
            "wallpaper": { "path": current_wallpaper(), "style": current_style() },
            "theme": {
                "apps": mode_name(light("AppsUseLightTheme")),
                "windows": mode_name(light("SystemUsesLightTheme")),
                "transparency": light("EnableTransparency").unwrap_or(true),
            },
            "accent": {
                "color": accent,
                "automatic": auto || auto_desktop,
                "on_start_and_taskbar": light("ColorPrevalence").unwrap_or(false),
                "on_title_bars": get_dword(DWM, "ColorPrevalence")?.unwrap_or(0) != 0,
            },
            "taskbar": {
                "auto_hide": appbar_state() & ABS_AUTOHIDE != 0,
                "alignment": match get_dword(ADVANCED, "TaskbarAl")? { Some(0) => "left", _ => "center" },
                "search": get_dword(SEARCH, "SearchboxTaskbarMode")?.and_then(SearchMode::from_dword),
                "show_task_view_button": get_dword(ADVANCED, "ShowTaskViewButton")?.unwrap_or(1) != 0,
                "show_widgets": get_dword(ADVANCED, "TaskbarDa")?.map(|v| v != 0),
            },
        }))
    }

    pub fn set_wallpaper(p: &Path, style: Option<WallpaperStyle>) -> Result<Value, ToolError> {
        let prev = current_wallpaper();
        let prev_style = current_style();
        if let Some(s) = style {
            let (st, tile) = s.registry_values();
            set_string(DESKTOP, "WallpaperStyle", st)?;
            set_string(DESKTOP, "TileWallpaper", tile)?;
        }
        let w = wide(&p.to_string_lossy());
        unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(w.as_ptr() as *mut _),
                SPIF_UPDATEINIFILE | SPIF_SENDWININICHANGE,
            )
        }
        .map_err(|e| failed("could not set wallpaper", e.message()))?;
        Ok(json!({
            "wallpaper": p, "style": style.or(prev_style),
            "previous": { "path": prev, "style": prev_style },
        }))
    }

    pub fn set_theme(mode: ThemeMode, scope: ThemeScope) -> Result<Value, ToolError> {
        let prev_apps = light("AppsUseLightTheme").unwrap_or(true);
        let prev_sys = light("SystemUsesLightTheme").unwrap_or(true);
        let to_light = match mode {
            ThemeMode::Light => true,
            ThemeMode::Dark => false,
            ThemeMode::Toggle => !prev_apps,
        };
        let v = to_light as u32;
        if matches!(scope, ThemeScope::Both | ThemeScope::Apps) {
            set_dword(PERSONALIZE, "AppsUseLightTheme", v)?;
        }
        if matches!(scope, ThemeScope::Both | ThemeScope::System) {
            set_dword(PERSONALIZE, "SystemUsesLightTheme", v)?;
        }
        broadcast_setting_change("ImmersiveColorSet");
        let name = |b: bool| if b { "light" } else { "dark" };
        Ok(json!({
            "apps": name(light("AppsUseLightTheme").unwrap_or(true)),
            "windows": name(light("SystemUsesLightTheme").unwrap_or(true)),
            "previous": { "apps": name(prev_apps), "windows": name(prev_sys) },
        }))
    }

    pub fn set_accent(
        choice: AccentChoice,
        on_start: Option<bool>,
        on_titles: Option<bool>,
    ) -> Result<Value, ToolError> {
        let prev = get_dword(DWM, "AccentColor")?.map(|v| hex(from_abgr(v)));
        let mut notes = vec![];
        match choice {
            AccentChoice::Auto => {
                set_dword(DESKTOP, "AutoColorization", 1)?;
            }
            AccentChoice::Color(rgb) => {
                set_dword(DESKTOP, "AutoColorization", 0)?;
                let pal = accent_palette(rgb);
                set_binary(ACCENT, "AccentPalette", &palette_bytes(&pal))?;
                set_dword(ACCENT, "AccentColorMenu", abgr(rgb))?;
                set_dword(ACCENT, "StartColorMenu", abgr(pal[5]))?;
                set_dword(DWM, "AccentColor", abgr(rgb))?;
                set_dword(DWM, "ColorizationColor", argb(rgb, 0xC4))?;
                set_dword(DWM, "ColorizationAfterglow", argb(rgb, 0xC4))?;
            }
        }
        if let Some(b) = on_start {
            set_dword(PERSONALIZE, "ColorPrevalence", b as u32)?;
            if b && light("SystemUsesLightTheme").unwrap_or(true) {
                notes.push("Windows only shows the accent on Start and the taskbar in dark mode; use theme_set with scope 'system' to switch.");
            }
        }
        if let Some(b) = on_titles {
            set_dword(DWM, "ColorPrevalence", b as u32)?;
        }
        broadcast_setting_change("ImmersiveColorSet");
        broadcast_setting_change("WindowsThemeElement");
        Ok(json!({
            "accent": get_dword(DWM, "AccentColor")?.map(|v| hex(from_abgr(v))),
            "automatic": matches!(choice, AccentChoice::Auto),
            "previous": prev,
            "notes": notes,
        }))
    }

    pub fn set_taskbar(a: &TaskbarArgs) -> Result<Value, ToolError> {
        let before = snapshot()?["taskbar"].clone();
        let mut warnings = vec![];
        if let Some(b) = a.auto_hide {
            set_autohide(b);
        }
        if let Some(al) = a.alignment {
            set_dword(
                ADVANCED,
                "TaskbarAl",
                (al == TaskbarAlignment::Center) as u32,
            )?;
        }
        if let Some(s) = a.search {
            set_dword(SEARCH, "SearchboxTaskbarMode", s.to_dword())?;
        }
        if let Some(b) = a.show_task_view_button {
            set_dword(ADVANCED, "ShowTaskViewButton", b as u32)?;
        }
        if let Some(b) = a.show_widgets
            && let Err(e) = set_dword(ADVANCED, "TaskbarDa", b as u32)
        {
            warnings.push(format!(
                "Windows blocked the Widgets change ({e}); use settings_open with page 'taskbar'."
            ));
        }
        broadcast_setting_change("TraySettings");
        let after = snapshot()?["taskbar"].clone();
        Ok(json!({ "taskbar": after, "previous": before, "warnings": warnings }))
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    fn no() -> ToolError {
        ToolError::Unsupported("personalisation settings are only available on Windows".into())
    }
    pub fn snapshot() -> Result<Value, ToolError> {
        Err(no())
    }
    pub fn set_wallpaper(_: &Path, _: Option<WallpaperStyle>) -> Result<Value, ToolError> {
        Err(no())
    }
    pub fn set_theme(_: ThemeMode, _: ThemeScope) -> Result<Value, ToolError> {
        Err(no())
    }
    pub fn set_accent(
        _: AccentChoice,
        _: Option<bool>,
        _: Option<bool>,
    ) -> Result<Value, ToolError> {
        Err(no())
    }
    pub fn set_taskbar(_: &TaskbarArgs) -> Result<Value, ToolError> {
        Err(no())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(parse_hex_color("#0078D4").unwrap(), [0x00, 0x78, 0xD4]);
        assert_eq!(parse_hex_color("f0a").unwrap(), [0xFF, 0x00, 0xAA]);
        assert!(parse_hex_color("blue").is_err());
        assert!(parse_hex_color("#12345").is_err());
        let c = [0x00, 0x78, 0xD4];
        assert_eq!(abgr(c), 0xFFD47800);
        assert_eq!(from_abgr(abgr(c)), c);
        assert_eq!(argb(c, 0xC4), 0xC40078D4);
        assert_eq!(hex(c), "#0078D4");
    }

    #[test]
    fn palette_is_light_to_dark() {
        let p = accent_palette([0x00, 0x78, 0xD4]);
        assert_eq!(p[3], [0x00, 0x78, 0xD4]);
        let lum = |c: [u8; 3]| c.iter().map(|&x| x as u32).sum::<u32>();
        for i in 0..6 {
            assert!(lum(p[i]) > lum(p[i + 1]), "{p:?}");
        }
        let b = palette_bytes(&p);
        assert_eq!(b.len(), 32);
        assert_eq!(&b[12..16], &[0x00, 0x78, 0xD4, 0]);
    }

    #[test]
    fn phone_wallpapers_are_allowed_and_listed() {
        let data = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            allowed_roots: vec![docs.path().to_path_buf()],
            data_dir: data.path().to_path_buf(),
            ..Default::default()
        };
        let dir = uploaded_wallpaper_dir(&ctx);
        std::fs::create_dir_all(&dir).unwrap();
        let pic = dir.join("phone-1.jpg");
        std::fs::write(&pic, b"x").unwrap();
        assert!(resolve_wallpaper(pic.to_str().unwrap(), &ctx).is_ok());
        // Other files in the data folder stay off limits.
        let other = data.path().join("secret.jpg");
        std::fs::write(&other, b"x").unwrap();
        assert!(resolve_wallpaper(other.to_str().unwrap(), &ctx).is_err());
        let list = list_wallpapers(&ctx, 10);
        assert_eq!(list[0]["source"], "phone");
    }

    #[test]
    fn wallpaper_styles_roundtrip() {
        for s in [
            WallpaperStyle::Fill,
            WallpaperStyle::Fit,
            WallpaperStyle::Stretch,
            WallpaperStyle::Tile,
            WallpaperStyle::Center,
            WallpaperStyle::Span,
        ] {
            let (a, b) = s.registry_values();
            assert_eq!(WallpaperStyle::from_registry(a, b), Some(s));
        }
    }

    #[test]
    fn wallpaper_path_checks() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            allowed_roots: vec![dir.path().canonicalize().unwrap()],
            ..Default::default()
        };
        let img = dir.path().join("sunset.PNG");
        std::fs::write(&img, b"x").unwrap();
        let txt = dir.path().join("notes.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(resolve_wallpaper(img.to_str().unwrap(), &ctx).is_ok());
        assert!(resolve_wallpaper(txt.to_str().unwrap(), &ctx).is_err());
        assert!(resolve_wallpaper(dir.path().join("missing.jpg").to_str().unwrap(), &ctx).is_err());
        // Outside the allowed folders.
        let other = tempfile::tempdir().unwrap();
        let out = other.path().join("x.jpg");
        std::fs::write(&out, b"x").unwrap();
        assert!(resolve_wallpaper(out.to_str().unwrap(), &ctx).is_err());
    }

    #[test]
    fn taskbar_needs_an_option() {
        let t = TaskbarSet;
        let ctx = ToolContext::default();
        assert!(t.assess(&TaskbarArgs::default(), &ctx).is_err());
        let a = TaskbarArgs {
            auto_hide: Some(true),
            alignment: Some(TaskbarAlignment::Left),
            ..Default::default()
        };
        let s = t.assess(&a, &ctx).unwrap();
        assert_eq!(s.risk, Risk::Normal);
        assert_eq!(s.summary, "Taskbar: auto-hide on, align left");
    }

    #[test]
    fn search_modes() {
        for v in 0..4 {
            assert_eq!(SearchMode::from_dword(v).unwrap().to_dword(), v);
        }
        assert!(SearchMode::from_dword(9).is_none());
    }
}

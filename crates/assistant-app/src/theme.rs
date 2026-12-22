//! The look of the desktop app: colours, type, and the few widgets every
//! screen is built from. The phone page uses the same values (web/style.css).

use crate::icons;
use assistant_core::config::Appearance;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Margin, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2,
    vec2,
};
use std::sync::Arc;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// One theme's colours.
pub struct Palette {
    /// Behind everything.
    pub bg: Color32,
    /// Cards, the text box.
    pub surface: Color32,
    /// Buttons and fields on a card.
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// The brand blue as text or an outline.
    pub accent: Color32,
    pub accent_soft: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
}

/// Fills that carry their own text colour, the same in both themes.
pub const COBALT: Color32 = rgb(0x2347FF);
pub const CORAL: Color32 = rgb(0xD9361A);
pub const LIME: Color32 = rgb(0xCBFF35);
pub const INK: Color32 = rgb(0x12131A);

static DARK: Palette = Palette {
    bg: rgb(0x101116),
    surface: rgb(0x191B22),
    raised: rgb(0x252833),
    hover: rgb(0x303442),
    line: rgb(0x2C2F3B),
    text: rgb(0xF3F2EE),
    muted: rgb(0xA3A7B5),
    accent: rgb(0x93A5FF),
    accent_soft: rgb(0x1F2750),
    ok: rgb(0x4CD08A),
    warn: rgb(0xFFBE4D),
    danger: rgb(0xFF8A73),
    danger_soft: rgb(0x3A1D1A),
};

static LIGHT: Palette = Palette {
    bg: rgb(0xF4F3EF),
    surface: rgb(0xFFFFFF),
    raised: rgb(0xEDECE7),
    hover: rgb(0xE1DFD8),
    line: rgb(0xDCDAD2),
    text: INK,
    muted: rgb(0x5D606C),
    accent: COBALT,
    accent_soft: rgb(0xE3E8FF),
    ok: rgb(0x0F7A45),
    warn: rgb(0x8A5200),
    danger: rgb(0xBF2A10),
    danger_soft: rgb(0xFFE5DF),
};

pub fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

pub fn pal(ui: &Ui) -> &'static Palette {
    palette(ui.visuals().dark_mode)
}

// ---------------------------------------------------------------- type

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// Medium-weight text: labels, buttons, card titles.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, family("semi"))
}

/// Wide, heavy type for the few big words on a screen.
pub fn display(size: f32) -> FontId {
    FontId::new(size, family("display"))
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, family("icons"))
}

pub fn icon(glyph: &str, size: f32, color: Color32) -> RichText {
    RichText::new(glyph).font(icon_font(size)).color(color)
}

fn fonts() -> FontDefinitions {
    let archivo = |weight: f32, width: f32| {
        let mut f = FontData::from_static(include_bytes!("../assets/fonts/Archivo.ttf"));
        f.tweak.coords =
            egui::epaint::text::VariationCoords::new([(*b"wght", weight), (*b"wdth", width)]);
        Arc::new(f)
    };
    let mut d = FontDefinitions::default();
    d.font_data.insert("archivo".into(), archivo(400.0, 100.0));
    d.font_data
        .insert("archivo-semi".into(), archivo(600.0, 100.0));
    d.font_data
        .insert("archivo-display".into(), archivo(760.0, 125.0));
    d.font_data.insert(
        "icons".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Icons.ttf"
        ))),
    );
    // Scripts Archivo doesn't have (Hindi, Arabic, symbols) come from Windows.
    let mut fallback = d.families[&FontFamily::Proportional].clone();
    if cfg!(windows) {
        let dir = std::path::PathBuf::from(
            std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()),
        )
        .join("Fonts");
        for file in ["Nirmala.ttc", "Nirmala.ttf", "segoeui.ttf", "seguisym.ttf"] {
            if let Ok(bytes) = std::fs::read(dir.join(file)) {
                d.font_data
                    .insert(file.into(), Arc::new(FontData::from_owned(bytes)));
                fallback.push(file.into());
            }
        }
    }
    let with = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    let mono = d.families.get_mut(&FontFamily::Monospace).unwrap();
    mono.extend(fallback.iter().cloned());
    d.families.insert(FontFamily::Proportional, with("archivo"));
    d.families.insert(family("semi"), with("archivo-semi"));
    d.families
        .insert(family("display"), with("archivo-display"));
    d.families.insert(family("icons"), vec!["icons".into()]);
    d
}

// ---------------------------------------------------------------- style

/// Fonts and both themes. Call once at start.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for (theme, p) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
        let mut s = (*ctx.style_of(theme)).clone();
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, FontId::proportional(12.0)),
            (Body, FontId::proportional(14.5)),
            (Button, semi(14.0)),
            (Heading, display(20.0)),
            (Monospace, FontId::monospace(12.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.scroll.floating = true;
        let v = &mut s.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.surface;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        v.faint_bg_color = p.raised;
        v.extreme_bg_color = p.raised;
        v.text_edit_bg_color = Some(p.raised);
        v.hyperlink_color = p.accent;
        v.warn_fg_color = p.warn;
        v.error_fg_color = p.danger;
        v.weak_text_color = Some(p.muted);
        v.selection.bg_fill = if theme == egui::Theme::Dark {
            rgb(0x3350D8)
        } else {
            rgb(0xBFCBFF)
        };
        v.selection.stroke = Stroke::new(1.5, p.accent);
        let r = CornerRadius::same(8);
        for (w, fill, line, text) in [
            (&mut v.widgets.noninteractive, p.surface, p.line, p.text),
            (
                &mut v.widgets.inactive,
                p.raised,
                Color32::TRANSPARENT,
                p.text,
            ),
            (
                &mut v.widgets.hovered,
                p.hover,
                Color32::TRANSPARENT,
                p.text,
            ),
            (&mut v.widgets.active, p.hover, p.accent, p.text),
            (&mut v.widgets.open, p.hover, Color32::TRANSPARENT, p.text),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, line);
            w.fg_stroke = Stroke::new(1.0, text);
            w.corner_radius = r;
            w.expansion = 0.0;
        }
        ctx.set_style_of(theme, s);
    }
}

/// Use the light or dark look. Every window must get the same answer: a second
/// one in the other look would rebuild the shared glyph texture in the middle
/// of a frame and garble the first one's text. winit asks Windows per window
/// and misses changes, so on Windows the setting is read here instead.
pub fn apply(ctx: &egui::Context, a: Appearance) {
    use egui::ThemePreference as T;
    let want = match a {
        Appearance::System => match windows_is_dark() {
            Some(true) => T::Dark,
            Some(false) => T::Light,
            None => T::System,
        },
        Appearance::Light => T::Light,
        Appearance::Dark => T::Dark,
    };
    if ctx.options(|o| o.theme_preference) != want {
        ctx.set_theme(want);
        ctx.request_repaint();
    }
}

#[cfg(windows)]
const PERSONALIZE: windows::core::PCWSTR =
    windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

/// Whether Windows shows apps in dark mode (light if it was never set).
fn windows_is_dark() -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        let (mut v, mut n) = (0u32, 4u32);
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PERSONALIZE,
                windows::core::w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut v).cast()),
                Some(&mut n),
            )
        };
        Some(r.is_ok() && v == 0)
    }
    #[cfg(not(windows))]
    None
}

/// Repaint when Windows switches between light and dark, so `apply` sees it.
pub fn watch_windows(ctx: &egui::Context) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
            RegNotifyChangeKeyValue, RegOpenKeyExW,
        };
        let ctx = ctx.clone();
        std::thread::spawn(move || unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, PERSONALIZE, None, KEY_NOTIFY, &mut key).is_err() {
                return;
            }
            while RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_LAST_SET, None, false)
                .is_ok()
            {
                ctx.request_repaint();
            }
        });
    }
    #[cfg(not(windows))]
    let _ = ctx;
}

/// Rounded corners for the frameless pop-up and a title bar in the app's own
/// colour. Windows 11 only; older versions ignore both.
pub fn dress_windows(dark: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::Graphics::Dwm::{
            DWMWA_CAPTION_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            DwmSetWindowAttribute,
        };
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowTextW};
        use windows::core::BOOL;
        unsafe extern "system" fn dress(h: HWND, color: LPARAM) -> BOOL {
            unsafe {
                let mut name = [0u16; 16];
                let n = GetWindowTextW(h, &mut name) as usize;
                if String::from_utf16_lossy(&name[..n]) == "WinAssist" {
                    let color = color.0 as u32;
                    let round = DWMWCP_ROUND.0;
                    let _ =
                        DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, (&raw const color).cast(), 4);
                    let _ = DwmSetWindowAttribute(
                        h,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&raw const round).cast(),
                        4,
                    );
                }
            }
            true.into()
        }
        let c = palette(dark).bg;
        // COLORREF is 0x00BBGGRR.
        let color = c.r() as isize | (c.g() as isize) << 8 | (c.b() as isize) << 16;
        unsafe {
            let _ = EnumThreadWindows(GetCurrentThreadId(), Some(dress), LPARAM(color));
        }
    }
    #[cfg(not(windows))]
    let _ = dark;
}

// ---------------------------------------------------------------- widgets

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    /// The "yes" on something that can't easily be undone.
    Danger,
    /// No background until hovered.
    Quiet,
}

/// Fill and text colour of a button.
fn button_colors(p: &Palette, kind: Kind, r: &Response) -> (Color32, Color32) {
    let hot = r.hovered() || r.is_pointer_button_down_on();
    let shade = |c: Color32| {
        if hot {
            c.lerp_to_gamma(Color32::BLACK, 0.14)
        } else {
            c
        }
    };
    match kind {
        Kind::Primary => (shade(COBALT), Color32::WHITE),
        Kind::Danger => (shade(CORAL), Color32::WHITE),
        Kind::Secondary => (if hot { p.hover } else { p.raised }, p.text),
        Kind::Quiet => (if hot { p.raised } else { Color32::TRANSPARENT }, p.muted),
    }
}

fn finish(ui: &Ui, r: &Response, radius: f32, label: &str) {
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect.expand(2.0),
            radius + 2.0,
            Stroke::new(1.5, pal(ui).accent),
            StrokeKind::Outside,
        );
    }
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
}

/// A button at least `min_w` wide, with an optional icon.
pub fn button_sized(
    ui: &mut Ui,
    ico: Option<&str>,
    label: &str,
    kind: Kind,
    min: Vec2,
) -> Response {
    let p = pal(ui);
    let text = ui
        .painter()
        .layout_no_wrap(label.into(), semi(14.0), Color32::PLACEHOLDER);
    let glyph = ico.map(|i| {
        ui.painter()
            .layout_no_wrap(i.into(), icon_font(15.0), Color32::PLACEHOLDER)
    });
    let iw = glyph.as_ref().map_or(0.0, |g| g.size().x + 7.0);
    let size = vec2((text.size().x + iw + 26.0).max(min.x), min.y.max(32.0));
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let (fill, ink) = button_colors(p, kind, &r);
    ui.painter().rect_filled(rect, 9.0, fill);
    let mut x = rect.center().x - (text.size().x + iw) / 2.0;
    if let Some(g) = glyph {
        ui.painter()
            .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, ink);
        x += iw;
    }
    ui.painter()
        .galley(pos2(x, rect.center().y - text.size().y / 2.0), text, ink);
    finish(ui, &r, 9.0, label);
    r
}

pub fn button(ui: &mut Ui, label: &str, kind: Kind) -> Response {
    button_sized(ui, None, label, kind, Vec2::ZERO)
}

/// A round button with only an icon; `name` is its tooltip and accessible name.
pub fn icon_button(ui: &mut Ui, glyph: &str, name: &str, kind: Kind, d: f32) -> Response {
    let p = pal(ui);
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(d), Sense::click());
    let (fill, ink) = button_colors(p, kind, &r);
    ui.painter().rect_filled(rect, d / 2.0, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        icon_font(d * 0.5),
        ink,
    );
    finish(ui, &r, d / 2.0, name);
    r.on_hover_text(name)
}

/// A small rounded chip. `on` = chosen.
pub fn chip(
    ui: &mut Ui,
    ico: Option<&str>,
    label: &str,
    on: bool,
    after: Option<&str>,
) -> Response {
    let p = pal(ui);
    let ink = if on { p.accent } else { p.text };
    let lay = |s: &str, f: FontId| ui.painter().layout_no_wrap(s.into(), f, ink);
    let parts: Vec<_> = [
        ico.map(|i| lay(i, icon_font(13.0))),
        Some(lay(label, semi(12.5))),
        after.map(|i| lay(i, icon_font(10.0))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let w: f32 = parts.iter().map(|g| g.size().x + 4.0).sum::<f32>() - 4.0;
    let (rect, r) = ui.allocate_exact_size(vec2(w + 18.0, 27.0), Sense::click());
    let fill = match (on, r.hovered()) {
        (true, false) => p.accent_soft,
        (true, true) => p.accent_soft.lerp_to_gamma(p.accent, 0.15),
        (false, true) => p.hover,
        (false, false) => p.raised,
    };
    ui.painter().rect_filled(rect, 13.5, fill);
    let mut x = rect.left() + 9.0;
    for g in parts {
        let gw = g.size().x;
        ui.painter()
            .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, ink);
        x += gw + 4.0;
    }
    finish(ui, &r, 13.5, label);
    r
}

/// A small tag that isn't a button.
pub fn tag(ui: &mut Ui, label: &str, ink: Color32, fill: Color32) {
    let g = ui.painter().layout_no_wrap(label.into(), semi(11.0), ink);
    let (rect, _) = ui.allocate_exact_size(g.size() + vec2(12.0, 5.0), Sense::hover());
    ui.painter().rect_filled(rect, 6.0, fill);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, ink);
}

/// A settings line: name and explanation on the left, a switch on the right.
/// The whole line is the target.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> Response {
    let p = pal(ui);
    let w = ui.available_width();
    let text_w = w - 56.0;
    let title = ui
        .painter()
        .layout(label.into(), FontId::proportional(14.5), p.text, text_w);
    let sub = (!hint.is_empty()).then(|| {
        ui.painter()
            .layout(hint.into(), FontId::proportional(12.5), p.muted, text_w)
    });
    let h = title.size().y + sub.as_ref().map_or(0.0, |s| s.size().y + 2.0);
    let (rect, mut r) = ui.allocate_exact_size(vec2(w, h.max(24.0) + 6.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let top = rect.center().y - h / 2.0;
    let th = title.size().y;
    ui.painter().galley(pos2(rect.left(), top), title, p.text);
    if let Some(s) = sub {
        ui.painter()
            .galley(pos2(rect.left(), top + th + 2.0), s, p.muted);
    }
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    let track =
        Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(38.0, 22.0));
    let off = if r.hovered() {
        p.muted
    } else {
        p.muted.gamma_multiply(0.7)
    };
    ui.painter()
        .rect_filled(track, 11.0, off.lerp_to_gamma(COBALT, t));
    let x = egui::lerp(track.left() + 11.0..=track.right() - 11.0, t);
    ui.painter()
        .circle_filled(pos2(x, track.center().y), 8.0, Color32::WHITE);
    if r.has_focus() {
        ui.painter().rect_stroke(
            track.expand(2.0),
            13.0,
            Stroke::new(1.5, p.accent),
            StrokeKind::Outside,
        );
    }
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r
}

/// Two to four short choices side by side.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    let p = pal(ui);
    Frame::new()
        .fill(p.raised)
        .corner_radius(9.0)
        .inner_margin(3.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (v, label) in options {
                    let on = *value == *v;
                    let ink = if on { p.text } else { p.muted };
                    let g = ui
                        .painter()
                        .layout_no_wrap((*label).into(), semi(13.0), ink);
                    let (rect, r) =
                        ui.allocate_exact_size(vec2(g.size().x + 20.0, 26.0), Sense::click());
                    if on {
                        let fill = if ui.visuals().dark_mode {
                            p.hover
                        } else {
                            p.surface
                        };
                        ui.painter().rect_filled(rect, 7.0, fill);
                    }
                    let at = rect.center() - g.size() / 2.0;
                    ui.painter().galley(at, g, ink);
                    finish(ui, &r, 7.0, label);
                    if r.clicked() {
                        *value = *v;
                    }
                }
            });
        });
}

/// One of a list of choices, with an explanation under it.
pub fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, label: &str, hint: &str) {
    let p = pal(ui);
    let on = *value == this;
    let w = ui.available_width();
    let tw = w - 46.0;
    let a = ui.painter().layout(label.into(), semi(14.0), p.text, tw);
    let b = ui
        .painter()
        .layout(hint.into(), FontId::proportional(12.5), p.muted, tw);
    let h = a.size().y + b.size().y + 2.0;
    let (rect, r) = ui.allocate_exact_size(vec2(w, h + 18.0), Sense::click());
    let fill = match (on, r.hovered()) {
        (true, _) => p.accent_soft,
        (_, true) => p.raised,
        _ => Color32::TRANSPARENT,
    };
    let line = Stroke::new(
        if on { 1.5 } else { 1.0 },
        if on { p.accent } else { p.line },
    );
    ui.painter()
        .rect(rect, 10.0, fill, line, StrokeKind::Inside);
    let dot = pos2(rect.left() + 19.0, rect.top() + 9.0 + a.size().y / 2.0);
    ui.painter().circle_stroke(
        dot,
        7.0,
        Stroke::new(1.5, if on { p.accent } else { p.muted }),
    );
    if on {
        ui.painter().circle_filled(dot, 3.5, p.accent);
    }
    let (x, y, ah) = (rect.left() + 36.0, rect.top() + 9.0, a.size().y);
    ui.painter().galley(pos2(x, y), a, p.text);
    ui.painter().galley(pos2(x, y + ah + 2.0), b, p.muted);
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label));
    if r.clicked() {
        *value = this;
    }
}

/// A titled group of settings.
pub fn card<R>(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal(ui);
    let r = Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(12.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(RichText::new(title).font(semi(15.5)));
            }
            body(ui)
        })
        .inner;
    ui.add_space(4.0);
    r
}

/// The name of the field that follows.
pub fn field(ui: &mut Ui, label: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(label).font(semi(13.0)).color(pal(ui).muted));
}

pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(12.5).color(pal(ui).muted));
}

/// A line of news with an icon: good, needs attention, or bad.
pub fn message(ui: &mut Ui, glyph: &str, ink: Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.label(icon(glyph, 15.0, ink));
        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(ink)).wrap());
    });
}

/// A one-line text box as wide as the space allows.
pub fn text_box(s: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(s)
        .margin(Margin::symmetric(10, 7))
        .align(Align2::LEFT_CENTER)
        .desired_width(f32::INFINITY)
}

/// The frame of a dialog.
pub fn dialog(ui_dark: bool) -> Frame {
    let p = palette(ui_dark);
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(16.0)
        .inner_margin(Margin::same(20))
}

/// The status of a finished or running step, as an icon in a 18 pt box.
pub enum Step {
    Running,
    Ok,
    Failed,
    Denied,
}

pub fn step_icon(ui: &mut Ui, s: Step) {
    let p = pal(ui);
    let (g, c, name) = match s {
        Step::Running => {
            ui.add(egui::Spinner::new().size(15.0).color(p.accent));
            return;
        }
        Step::Ok => (icons::CHECK_CIRCLE, p.ok, "Done"),
        Step::Failed => (icons::X_CIRCLE, p.danger, "Failed"),
        Step::Denied => (icons::HAND_PALM, p.warn, "Denied"),
    };
    ui.label(icon(g, 16.0, c)).on_hover_text(name);
}

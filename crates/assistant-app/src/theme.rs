//! The look of the desktop app: a quiet page and one coloured bar. You talk in
//! the bar, and whenever WinAssist needs you the bar turns into the question,
//! so there is one place to look. Plain text is only read; anything with a fill
//! can be pressed or typed in. The phone page uses the same values
//! (web/style.css). See docs/features/look.md.

use assistant_core::config::Appearance;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Margin, Painter, Pos2, Rect, Response, RichText, Role, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// One theme's colours.
pub struct Palette {
    /// The page.
    pub bg: Color32,
    /// Anything that can be pressed or typed in.
    pub surface: Color32,
    /// The same, pointed at. Also the track behind a set of choices.
    pub hover: Color32,
    /// Edges of text boxes.
    pub line: Color32,
    pub ink: Color32,
    pub muted: Color32,
    /// Blue that is readable as text.
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
}

/// The bar, and the one button on a page that matters most.
pub const BLUE: Color32 = rgb(0x2347FF);
/// The bar when it asks about something risky.
pub const RED: Color32 = rgb(0xC92D14);

/// Left and right edge of the page's text.
pub const PAD: f32 = 28.0;
/// Nothing gets wider than this; past it the page has wider edges.
const COLUMN: f32 = 700.0;
/// Space around the bar.
const BAR_GAP: f32 = 12.0;
pub const BAR_ROUND: u8 = 24;

static DARK: Palette = Palette {
    bg: rgb(0x141518),
    surface: rgb(0x24262C),
    hover: rgb(0x31343C),
    line: rgb(0x3D414B),
    ink: rgb(0xF0F1F4),
    muted: rgb(0xA0A5B1),
    accent: rgb(0x9DB0FF),
    ok: rgb(0x7FD6A0),
    warn: rgb(0xF5BE62),
    danger: rgb(0xFF907A),
};

static LIGHT: Palette = Palette {
    bg: rgb(0xF6F7F9),
    surface: Color32::WHITE,
    hover: rgb(0xE6E8EE),
    line: rgb(0xCBD0DB),
    ink: rgb(0x15181F),
    muted: rgb(0x5A6070),
    accent: rgb(0x1F3FE6),
    ok: rgb(0x12693A),
    warn: rgb(0x7A4A00),
    danger: rgb(0xB3260F),
};

pub fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

pub fn pal(ui: &Ui) -> &'static Palette {
    palette(ui.visuals().dark_mode)
}

/// White, seen through: controls that sit on the bar.
pub fn veil(strength: f32) -> Color32 {
    Color32::WHITE.gamma_multiply(strength)
}

// ---------------------------------------------------------------- type

/// Labels, buttons, bold words.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

fn fonts() -> FontDefinitions {
    let at = |bytes: &'static [u8], weight: f32| {
        let mut f = FontData::from_static(bytes);
        f.tweak.coords = egui::epaint::text::VariationCoords::new([(*b"wght", weight)]);
        Arc::new(f)
    };
    let next = include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext.ttf");
    let mono = include_bytes!("../assets/fonts/AtkinsonHyperlegibleMono.ttf");
    let mut d = FontDefinitions::default();
    for (name, bytes, weight) in [
        ("next", &next[..], 400.0),
        ("next-semi", &next[..], 620.0),
        ("next-mono", &mono[..], 400.0),
    ] {
        d.font_data.insert(name.into(), at(bytes, weight));
    }
    // Scripts it doesn't have (Hindi, Arabic, symbols) come from Windows.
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
    d.families.insert(FontFamily::Proportional, with("next"));
    d.families
        .insert(FontFamily::Name("semi".into()), with("next-semi"));
    let mono = d.families.get_mut(&FontFamily::Monospace).unwrap();
    mono.insert(0, "next-mono".into());
    mono.extend(fallback.iter().cloned());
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
            (Small, regular(13.0)),
            (Body, regular(16.0)),
            (Button, semi(15.0)),
            (Heading, semi(20.0)),
            (Monospace, FontId::monospace(13.5)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.interact_size.y = 36.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.scroll.floating = true;
        let v = &mut s.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.surface;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(14);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.faint_bg_color = p.surface;
        v.extreme_bg_color = p.surface;
        v.text_edit_bg_color = Some(p.surface);
        v.hyperlink_color = p.accent;
        v.warn_fg_color = p.warn;
        v.error_fg_color = p.danger;
        v.weak_text_color = Some(p.muted);
        v.selection.bg_fill = BLUE.gamma_multiply(if v.dark_mode { 0.55 } else { 0.25 });
        v.selection.stroke = Stroke::new(2.0, p.accent);
        v.text_cursor.stroke = Stroke::new(2.0, p.accent);
        for (w, fill, line) in [
            (&mut v.widgets.noninteractive, p.surface, p.line),
            (&mut v.widgets.inactive, p.surface, p.line),
            (&mut v.widgets.hovered, p.hover, p.line),
            (&mut v.widgets.active, p.hover, p.accent),
            (&mut v.widgets.open, p.hover, p.line),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, line);
            w.fg_stroke = Stroke::new(1.5, p.ink);
            w.corner_radius = CornerRadius::same(10);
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

/// Round corners (the pop-up has none by itself) and a title bar in the page's
/// colour. Windows 11 only;
/// older versions ignore both.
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

// --------------------------------------------------------------- icons

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Mic,
    Up,
    Back,
    Stop,
    Check,
    Cross,
    Plus,
    Down,
    Right,
}

/// A line drawing, `size` across.
pub fn icon(painter: &Painter, center: Pos2, size: f32, i: Icon, ink: Color32) {
    let at = |x: f32, y: f32| center + vec2(x, y) * size;
    let pen = Stroke::new((size * 0.1).max(1.6), ink);
    let path = |points: &[(f32, f32)]| {
        let points: Vec<Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
        for p in [points[0], points[points.len() - 1]] {
            painter.circle_filled(p, pen.width / 2.0, ink);
        }
        painter.add(Shape::line(points, pen));
    };
    match i {
        Icon::Mic => {
            let body = Rect::from_min_max(at(-0.14, -0.42), at(0.14, 0.12));
            painter.rect_filled(body, size * 0.14, ink);
            let arc: Vec<_> = (0..=14)
                .map(|n| {
                    let a = std::f32::consts::PI * n as f32 / 14.0;
                    (a.cos() * 0.3, -0.03 + a.sin() * 0.3)
                })
                .collect();
            path(&arc);
            path(&[(0.0, 0.28), (0.0, 0.42)]);
        }
        Icon::Up => {
            path(&[(0.0, 0.36), (0.0, -0.36)]);
            path(&[(-0.27, -0.09), (0.0, -0.36), (0.27, -0.09)]);
        }
        Icon::Back => {
            path(&[(0.36, 0.0), (-0.36, 0.0)]);
            path(&[(-0.09, -0.27), (-0.36, 0.0), (-0.09, 0.27)]);
        }
        Icon::Stop => {
            let r = Rect::from_center_size(center, Vec2::splat(size * 0.62));
            painter.rect_filled(r, size * 0.14, ink);
        }
        Icon::Check => path(&[(-0.32, 0.03), (-0.1, 0.25), (0.33, -0.22)]),
        Icon::Cross => {
            path(&[(-0.24, -0.24), (0.24, 0.24)]);
            path(&[(-0.24, 0.24), (0.24, -0.24)]);
        }
        Icon::Plus => {
            path(&[(-0.3, 0.0), (0.3, 0.0)]);
            path(&[(0.0, -0.3), (0.0, 0.3)]);
        }
        Icon::Down => path(&[(-0.24, -0.11), (0.0, 0.13), (0.24, -0.11)]),
        Icon::Right => path(&[(-0.11, -0.24), (0.13, 0.0), (-0.11, 0.24)]),
    }
}

// ------------------------------------------------------------- buttons

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one that matters most on the page.
    Primary,
    Secondary,
    /// No fill until it is pointed at.
    Quiet,
    /// On the bar: solid white.
    OnBar,
    /// On the bar: see-through.
    OnBarQuiet,
}

/// Fill and text colour.
fn paint(p: &Palette, kind: Kind, hot: bool) -> (Color32, Color32) {
    match (kind, hot) {
        (Kind::Primary, false) => (BLUE, Color32::WHITE),
        (Kind::Primary, true) => (BLUE.lerp_to_gamma(Color32::BLACK, 0.18), Color32::WHITE),
        (Kind::Secondary, false) => (p.surface, p.ink),
        (Kind::Secondary, true) => (p.hover, p.ink),
        (Kind::Quiet, false) => (Color32::TRANSPARENT, p.muted),
        (Kind::Quiet, true) => (p.hover, p.ink),
        (Kind::OnBar, false) => (Color32::WHITE, LIGHT.ink),
        (Kind::OnBar, true) => (rgb(0xE2E6F5), LIGHT.ink),
        (Kind::OnBarQuiet, false) => (veil(0.18), Color32::WHITE),
        (Kind::OnBarQuiet, true) => (veil(0.3), Color32::WHITE),
    }
}

fn hot(ui: &Ui, r: &Response) -> bool {
    ui.is_enabled() && (r.hovered() || r.is_pointer_button_down_on())
}

fn finish(ui: &Ui, r: Response, round: f32, label: &str) -> Response {
    focus_ring(ui, &r, r.rect, round);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Keyboard focus: readable on the page and on the bar.
fn focus_ring(ui: &Ui, r: &Response, rect: Rect, round: f32) {
    if r.has_focus() {
        let ring = |grow: f32, c: Color32| {
            let s = Stroke::new(2.0, c);
            ui.painter()
                .rect_stroke(rect.expand(grow), round + grow, s, StrokeKind::Outside);
        };
        ring(0.0, Color32::WHITE);
        ring(2.0, LIGHT.accent);
    }
}

/// A button that fills `rect`, with its word in the middle.
pub fn button_at(ui: &mut Ui, rect: Rect, label: &str, kind: Kind, font: FontId) -> Response {
    let r = ui.interact(rect, ui.scope_id().with((label, "button")), Sense::click());
    let (fill, ink) = paint(pal(ui), kind, hot(ui, &r));
    let round = (rect.height() * 0.3).min(14.0);
    ui.painter().rect_filled(rect, round, fill);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    finish(ui, r, round, label)
}

fn text_width(ui: &Ui, label: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(label.into(), font, Color32::PLACEHOLDER)
        .size()
        .x
}

/// The width of a button with this word.
pub fn button_width(ui: &Ui, label: &str) -> f32 {
    (text_width(ui, label, semi(15.0)) + 30.0).ceil()
}

pub fn button(ui: &mut Ui, label: &str, kind: Kind) -> Response {
    let size = vec2(button_width(ui, label), 38.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    button_at(ui, rect, label, kind, semi(15.0))
}

/// One of many buttons side by side.
pub fn small_button(ui: &mut Ui, label: &str) -> Response {
    let size = vec2(text_width(ui, label, regular(15.0)) + 24.0, 36.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    button_at(ui, rect, label, Kind::Secondary, regular(15.0))
}

/// A small button without a fill, for things that are rarely needed.
pub fn quiet(ui: &mut Ui, label: &str) -> Response {
    let size = vec2(text_width(ui, label, regular(15.0)) + 22.0, 34.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    button_at(ui, rect, label, Kind::Quiet, regular(15.0))
}

/// A round button with a picture. `name` is what it is called.
pub fn round(ui: &mut Ui, rect: Rect, i: Icon, name: &str, kind: Kind) -> Response {
    let r = ui.interact(rect, ui.scope_id().with((name, "round")), Sense::click());
    let (fill, ink) = match (kind, hot(ui, &r)) {
        // Bare on the bar: only the picture.
        (Kind::OnBarQuiet, false) => (Color32::TRANSPARENT, Color32::WHITE),
        (Kind::OnBar, h) => (paint(pal(ui), kind, h).0, BLUE),
        (_, h) => paint(pal(ui), kind, h),
    };
    let d = rect.height() / 2.0;
    ui.painter().circle_filled(rect.center(), d, fill);
    icon(ui.painter(), rect.center(), d * 1.02, i, ink);
    finish(ui, r, d, name).on_hover_text(name)
}

/// An underlined-by-colour word that opens something.
fn opener(ui: &mut Ui, label: &str, open: bool, ink: Color32) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.into(), semi(15.0), Color32::PLACEHOLDER);
    let size = vec2(g.size().x + 26.0, 32.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let y = rect.center().y;
    let right = rect.left() + g.size().x;
    ui.painter()
        .galley(pos2(rect.left(), y - g.size().y / 2.0), g, ink);
    let i = if open { Icon::Down } else { Icon::Right };
    icon(ui.painter(), pos2(right + 14.0, y), 15.0, i, ink);
    finish(ui, r, 8.0, label)
}

/// Things few people need, folded away until asked for.
pub fn more<R>(ui: &mut Ui, label: &str, ink: Color32, body: impl FnOnce(&mut Ui) -> R) {
    let id = ui.scope_id().with((label, "more"));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if opener(ui, label, open, ink).clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if open {
        body(ui);
    }
}

// ------------------------------------------------------------ controls

/// The little switch itself, centred at `c`.
fn knob(ui: &Ui, id: egui::Id, c: Pos2, on: bool, hovered: bool) -> Rect {
    let p = pal(ui);
    let shell = Rect::from_center_size(c, vec2(44.0, 26.0));
    let t = ui.ctx().animate_bool_with_time(id, on, 0.12);
    // On the bar blue would vanish, so there "on" is white with a blue dot.
    let (off, on, dot) = if is_on_bar(ui) {
        (veil(0.35), Color32::WHITE, BLUE)
    } else {
        (p.muted, BLUE, Color32::WHITE)
    };
    let mut fill = off.lerp_to_gamma(on, t);
    if hovered && !is_on_bar(ui) {
        fill = fill.lerp_to_gamma(p.ink, 0.15);
    }
    ui.painter().rect_filled(shell, 13.0, fill);
    let x = egui::lerp(shell.left() + 13.0..=shell.right() - 13.0, t);
    ui.painter()
        .circle_filled(pos2(x, c.y), 10.0, Color32::WHITE.lerp_to_gamma(dot, t));
    shell
}

/// A settings line: name and explanation on the left, a switch on the right.
/// The whole line is the target.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> Response {
    let p = pal(ui);
    let w = ui.available_width();
    let text_w = w - 64.0;
    let title = ui
        .painter()
        .layout(label.into(), regular(16.0), p.ink, text_w);
    let sub = (!hint.is_empty()).then(|| {
        ui.painter()
            .layout(hint.into(), regular(14.0), p.muted, text_w)
    });
    let th = title.size().y;
    let h = th + sub.as_ref().map_or(0.0, |s| s.size().y + 1.0);
    let (rect, mut r) = ui.allocate_exact_size(vec2(w, h.max(26.0) + 18.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let top = rect.center().y - h / 2.0;
    ui.painter().galley(pos2(rect.left(), top), title, p.ink);
    if let Some(s) = sub {
        ui.painter()
            .galley(pos2(rect.left(), top + th + 1.0), s, p.muted);
    }
    let c = pos2(rect.right() - 24.0, rect.center().y);
    let shell = knob(ui, r.id, c, *on, hot(ui, &r));
    focus_ring(ui, &r, shell, 13.0);
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A switch with its name right behind it.
pub fn small_switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let ink = if is_on_bar(ui) {
        Color32::WHITE
    } else {
        pal(ui).ink
    };
    let g = ui
        .painter()
        .layout_no_wrap(label.into(), regular(15.0), ink);
    let (rect, mut r) = ui.allocate_exact_size(vec2(56.0 + g.size().x, 34.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let y = rect.center().y;
    let c = pos2(rect.left() + 23.0, y);
    let shell = knob(ui, r.id, c, *on, hot(ui, &r));
    ui.painter()
        .galley(pos2(rect.left() + 54.0, y - g.size().y / 2.0), g, ink);
    focus_ring(ui, &r, shell, 13.0);
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Two to four short choices side by side in one track.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    let p = pal(ui);
    let track = ui.painter().add(Shape::Noop);
    let all = ui
        .horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (v, label) in options {
                let on = *value == *v;
                let font = if on { semi(15.0) } else { regular(15.0) };
                let w = text_width(ui, label, semi(15.0)) + 28.0;
                let (rect, r) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                let ink = if on || hot(ui, &r) { p.ink } else { p.muted };
                if on {
                    ui.painter().rect_filled(rect.shrink(3.0), 9.0, p.surface);
                }
                ui.painter()
                    .text(rect.center(), Align2::CENTER_CENTER, *label, font, ink);
                focus_ring(ui, &r, rect.shrink(3.0), 9.0);
                r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, *label));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *value = *v;
                }
            }
        })
        .response
        .rect;
    let fill = if ui.visuals().dark_mode {
        rgb(0x1C1E23)
    } else {
        p.hover
    };
    ui.painter().set(track, Shape::rect_filled(all, 12.0, fill));
}

/// One of a list of choices, with an explanation under it.
pub fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, label: &str, hint: &str) {
    let p = pal(ui);
    let on = *value == this;
    let w = ui.available_width();
    const IN: f32 = 34.0;
    let font = if on { semi(16.0) } else { regular(16.0) };
    let a = ui.painter().layout(label.into(), font, p.ink, w - IN);
    let b = (!hint.is_empty()).then(|| {
        ui.painter()
            .layout(hint.into(), regular(14.0), p.muted, w - IN)
    });
    let ah = a.size().y;
    let h = ah + b.as_ref().map_or(0.0, |b| b.size().y + 1.0);
    let (rect, r) = ui.allocate_exact_size(vec2(w, h + 16.0), Sense::click());
    let top = rect.top() + 8.0;
    let c = pos2(rect.left() + 11.0, top + ah / 2.0);
    if on {
        ui.painter().circle_filled(c, 10.0, BLUE);
        ui.painter().circle_filled(c, 4.0, Color32::WHITE);
    } else {
        let ink = if hot(ui, &r) { p.ink } else { p.muted };
        ui.painter()
            .circle(c, 9.0, p.surface, Stroke::new(1.5, ink));
    }
    let x = rect.left() + IN;
    ui.painter().galley(pos2(x, top), a, p.ink);
    if let Some(b) = b {
        ui.painter().galley(pos2(x, top + ah + 1.0), b, p.muted);
    }
    focus_ring(ui, &r, rect.shrink2(vec2(0.0, 2.0)), 10.0);
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label));
    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *value = this;
    }
}

/// A group of settings under a title.
pub fn group<R>(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = RichText::new(title).font(semi(20.0)).color(pal(ui).ink);
        ui.add(egui::Label::new(title).selectable(false));
        ui.add_space(6.0);
        let r = body(ui);
        ui.add_space(28.0);
        r
    })
    .inner
}

/// Loose content (fields, notes, buttons) inside a group.
pub fn loose<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(6.0);
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        })
        .inner;
    ui.add_space(6.0);
    r
}

/// Something in a list, with what can be done to it at the right. True when
/// that was pressed.
pub fn entry(ui: &mut Ui, title: &str, sub: &str, action: &str) -> bool {
    let p = pal(ui);
    let h = if sub.is_empty() { 44.0 } else { 56.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let w = button_width(ui, action);
    let hit = ui
        .push_id((title, sub), |ui| {
            let at = Rect::from_center_size(
                pos2(rect.right() - w / 2.0, rect.center().y),
                vec2(w, 36.0),
            );
            button_at(ui, at, action, Kind::Secondary, semi(15.0)).clicked()
        })
        .inner;
    let bar = rect.with_max_x(rect.right() - w - 12.0);
    let one_line = |text: &str, font: FontId, ink: Color32| {
        let mut j = LayoutJob::simple_singleline(text.into(), font, ink);
        j.wrap = egui::text::TextWrapping::truncate_at_width(bar.width());
        ui.painter().layout_job(j)
    };
    let a = one_line(title, regular(16.0), p.ink);
    let b = one_line(sub, regular(14.0), p.muted);
    let ah = a.size().y;
    let all = if sub.is_empty() { ah } else { ah + b.size().y };
    let top = rect.center().y - all / 2.0;
    let id = ui.scope_id().with((title, sub, "text"));
    let seen = ui.interact(bar, id, Sense::hover());
    if a.elided {
        seen.on_hover_text(title);
    }
    ui.painter().galley(pos2(rect.left(), top), a, p.ink);
    if !sub.is_empty() {
        ui.painter().galley(pos2(rect.left(), top + ah), b, p.muted);
    }
    hit
}

/// The name of the field that follows.
pub fn field(ui: &mut Ui, label: &str) {
    ui.add_space(6.0);
    ui.label(label);
}

pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(14.0).color(pal(ui).muted));
}

/// A line of news: good, needs attention, or bad.
pub fn message(ui: &mut Ui, ink: Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(15.0).color(ink)).wrap());
}

/// Something went wrong.
pub fn alert(ui: &mut Ui, text: &str) {
    alert_with(ui, text, None);
}

/// The same with something to press after it. True when pressed.
pub fn alert_with(ui: &mut Ui, text: &str, action: Option<&str>) -> bool {
    let p = pal(ui);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (rect, _) = ui.allocate_exact_size(vec2(26.0, 22.0), Sense::hover());
        let c = pos2(rect.left() + 8.0, rect.center().y);
        icon(ui.painter(), c, 17.0, Icon::Cross, p.danger);
        let side = action.map_or(0.0, |a| button_width(ui, a) + 8.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - side);
            ui.add(egui::Label::new(RichText::new(text).color(p.danger)).wrap());
        });
        action.is_some_and(|a| quiet(ui, a).clicked())
    })
    .inner
}

/// A one-line text box as wide as the space allows.
pub fn text_box(s: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(s)
        .margin(Margin::symmetric(12, 9))
        .align(Align2::LEFT_CENTER)
        .desired_width(f32::INFINITY)
}

/// Right-click menu with "Paste" for every text box in this window. Call once
/// per frame, before the window's contents, which then get the text.
pub fn paste_menu(ctx: &egui::Context) {
    let key = egui::Id::unique("paste-menu-for");
    let is_text = |id: &egui::Id| egui::text_edit::TextEditState::load(ctx, *id).is_some();
    if ctx.input(|i| i.pointer.secondary_clicked())
        && let Some(id) = ctx.interaction_snapshot(|s| s.clicked).filter(is_text)
    {
        ctx.data_mut(|d| d.insert_temp(key, id));
    }
    let Some(edit) = ctx
        .data(|d| d.get_temp::<egui::Id>(key))
        .and_then(|id| ctx.read_response(id))
    else {
        return;
    };
    let picked = key.with("text");
    if let Some(text) = ctx.data_mut(|d| d.remove_temp::<String>(picked)) {
        edit.request_focus();
        ctx.input_mut(|i| i.events.push(egui::Event::Paste(text)));
    }
    edit.context_menu(|ui| {
        if ui.button("Paste").clicked() {
            // Not `ViewportCommand::RequestPaste`: eframe ignores it in the pop-up.
            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                // Kept for the next frame: this click still takes the focus away.
                Ok(text) => {
                    ctx.data_mut(|d| d.insert_temp(picked, text.replace("\r\n", "\n")));
                    ctx.request_repaint();
                }
                Err(e) => tracing::warn!("paste: {e}"),
            }
            ui.close();
        }
    });
}

// ------------------------------------------------------------- the bar

/// Space left and right of a column `width` wide at most, in `ui`.
fn sides(ui: &Ui, least: f32, width: f32) -> i8 {
    // A wide window gets wide edges, as far as a margin can say it.
    ((ui.available_width() - width) / 2.0).clamp(least, 120.0) as i8
}

/// The column that text is read in.
pub fn column<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    let side = sides(ui, PAD, COLUMN - 2.0 * (PAD - BAR_GAP));
    Frame::new()
        .inner_margin(Margin::symmetric(side, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(COLUMN + 80.0));
            body(ui)
        })
        .inner
}

/// The bar at the bottom of the window. `body` gets its inside, at least as
/// high as one line.
pub fn bar<R>(ui: &mut Ui, color: Color32, body: impl FnOnce(&mut Ui) -> R) -> R {
    let side = sides(ui, BAR_GAP, COLUMN);
    Frame::new()
        .fill(color)
        .corner_radius(BAR_ROUND)
        .outer_margin(Margin {
            left: side,
            right: side,
            top: 0,
            bottom: BAR_GAP as i8,
        })
        .show(ui, |ui| {
            on_bar(ui);
            body(ui)
        })
        .inner
}

/// White text, for what stands on the bar.
pub fn on_bar(ui: &mut Ui) {
    let v = ui.visuals_mut();
    v.override_text_color = Some(Color32::WHITE);
    v.weak_text_color = Some(veil(0.86));
    v.selection.bg_fill = Color32::BLACK.gamma_multiply(0.35);
    v.text_cursor.stroke = Stroke::new(2.0, Color32::WHITE);
}

fn is_on_bar(ui: &Ui) -> bool {
    ui.visuals().override_text_color == Some(Color32::WHITE)
}

/// The bar, grown to ask something: it covers the one below it and holds the
/// window until answered. Returns what `body` gives, and whether to close it.
pub fn dock<R>(
    ctx: &egui::Context,
    name: &str,
    color: Color32,
    body: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let id = egui::Id::unique(name);
    let win = ctx.content_rect();
    let since = ctx.data(|d| d.get_temp::<(u64, f64)>(id));
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let from = match since {
        Some((last, t)) if last + 2 >= pass => t,
        _ => now,
    };
    ctx.data_mut(|d| d.insert_temp(id, (pass, from)));
    let t = ((now - from) / 0.16).min(1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    let rest = (1.0 - t).powi(3);
    let area = egui::Modal::default_area(id)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, rest * 36.0 - BAR_GAP))
        .constrain(false);
    let width = (win.width() - 2.0 * BAR_GAP).min(COLUMN);
    egui::Modal::new(id)
        .area(area)
        .frame(Frame::new().fill(color).corner_radius(BAR_ROUND))
        .backdrop_color(Color32::BLACK.gamma_multiply(0.12))
        .show(ctx, |ui| {
            on_bar(ui);
            Frame::new()
                .inner_margin(Margin::symmetric(20, 18))
                .show(ui, |ui| {
                    ui.set_width(width - 40.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    body(ui)
                })
                .inner
        })
}

/// Two answers side by side at the foot of the bar. True = the right one.
pub fn two_answers(ui: &mut Ui, no: &str, yes: &str) -> Option<bool> {
    ui.add_space(10.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let half = (rect.width() - 10.0) / 2.0;
    let left = rect.with_max_x(rect.left() + half);
    let right = rect.with_min_x(rect.right() - half);
    let no = button_at(ui, left, no, Kind::OnBarQuiet, semi(16.0)).clicked();
    let yes = button_at(ui, right, yes, Kind::OnBar, semi(16.0)).clicked();
    (no || yes).then_some(yes)
}

// ------------------------------------------------------------ the page

/// What was asked, as the heading of what came of it.
pub fn request(ui: &mut Ui, text: &str) {
    let mut j = LayoutJob::default();
    // A long message is not a heading.
    let (font, tall) = if text.chars().count() <= 200 {
        (semi(20.0), 26.0)
    } else {
        (semi(16.0), 23.0)
    };
    let mut f = egui::TextFormat::simple(font, pal(ui).ink);
    f.line_height = Some(tall);
    j.append(text, 0.0, f);
    ui.add(egui::Label::new(j).wrap().selectable(true));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Running,
    Ok,
    Failed,
    Denied,
}

/// Where text beside a step's sign starts.
const BESIDE: f32 = 26.0;

/// The sign in front of a step, 18 across.
fn sign(ui: &Ui, c: Pos2, s: Step) {
    let p = pal(ui);
    match s {
        Step::Ok => icon(ui.painter(), c, 17.0, Icon::Check, p.accent),
        Step::Failed => icon(ui.painter(), c, 17.0, Icon::Cross, p.danger),
        Step::Denied => icon(ui.painter(), c, 17.0, Icon::Cross, p.muted),
        Step::Running => {
            // Breathes, so you can see it is alive.
            let t = (ui.input(|i| i.time) * 4.4).sin() as f32 * 0.5 + 0.5;
            let halo = p.accent.gamma_multiply(0.28 * (1.0 - t));
            ui.painter().circle_filled(c, 4.0 + 5.0 * t, halo);
            ui.painter().circle_filled(c, 4.0, p.accent);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
}

/// One quiet line about something that was done. Click it to open or close it
/// when `open` is given.
pub fn step_row(ui: &mut Ui, text: &str, s: Step, open: Option<bool>) -> Response {
    let p = pal(ui);
    let sense = if open.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), sense);
    let y = rect.center().y;
    sign(ui, pos2(rect.left() + 8.0, y), s);
    let ink = if open.is_some() && hot(ui, &r) {
        p.ink
    } else {
        p.muted
    };
    let after = match s {
        Step::Failed => "Didn't work",
        Step::Denied => "Denied",
        _ => "",
    };
    let after = ui
        .painter()
        .layout_no_wrap(after.into(), semi(14.0), p.danger);
    let mut room = rect.width() - BESIDE - 24.0;
    if s == Step::Failed || s == Step::Denied {
        room -= after.size().x + 10.0;
    }
    let mut j = LayoutJob::simple_singleline(text.into(), regular(15.0), ink);
    j.wrap = egui::text::TextWrapping::truncate_at_width(room.max(20.0));
    let g = ui.painter().layout_job(j);
    let mut x = rect.left() + BESIDE;
    let gw = g.size().x;
    ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, ink);
    x += gw + 10.0;
    if s == Step::Failed || s == Step::Denied {
        let ink = if s == Step::Failed { p.danger } else { p.muted };
        let w = after.size().x;
        let at = pos2(x, y - after.size().y / 2.0);
        ui.painter().galley_with_override_text_color(at, after, ink);
        x += w + 10.0;
    }
    if let Some(open) = open
        && (open || hot(ui, &r) || r.has_focus())
    {
        let i = if open { Icon::Down } else { Icon::Right };
        icon(ui.painter(), pos2(x + 4.0, y), 14.0, i, ink);
    }
    focus_ring(ui, &r, rect, 8.0);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    if open.is_some() {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Text on a surface: the insides of a step.
pub fn well<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(pal(ui).surface)
        .corner_radius(12.0)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        })
        .inner
}

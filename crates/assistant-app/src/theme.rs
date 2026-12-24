//! The look of the desktop app: blocks of board-marked concrete with thick
//! joints, heavy type, and one painted bar. You talk in the bar, and whenever
//! WinAssist needs you the bar turns into the question, so there is one place
//! to look. Nothing is rounded. Plain text is only read; anything in a block
//! of its own can be pressed or typed in. The phone page uses the same values
//! (web/style.css). See docs/features/look.md.

use assistant_core::config::Appearance;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Galley, Margin, Mesh, Painter, Pos2, Rect, Response, RichText, Role, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// One theme's colours.
pub struct Palette {
    /// What the concrete of the page is tinted with.
    pub bg: Color32,
    /// Anything that can be pressed or typed in.
    pub surface: Color32,
    /// Joints between blocks.
    pub line: Color32,
    /// Text, edges of controls, and whatever is chosen or pointed at.
    pub ink: Color32,
    /// Text on an ink block.
    pub on_ink: Color32,
    pub muted: Color32,
    /// Blue that is readable as text.
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
}

/// Paint. Each has one job, the same in both themes. Blue: the bar, and the
/// way forward. Red: risky or broken. Lime: a ringing alarm.
pub const BLUE: Color32 = rgb(0x2347FF);
pub const RED: Color32 = rgb(0xEC5530);
pub const LIME: Color32 = rgb(0xCBFF35);
const INK: Color32 = rgb(0x12110F);

/// Width of the joints between blocks.
pub const WALL: f32 = 3.0;
/// Edge of a control that stands by itself.
const EDGE: f32 = 2.0;
/// Left and right edge of the page's text.
pub const PAD: f32 = 22.0;
/// Text gets no wider than this; past it the page has wider edges.
const COLUMN: f32 = 700.0;
/// Height of the bar with one line in it. Its buttons are as wide.
pub const BAR: f32 = 66.0;

static DARK: Palette = Palette {
    bg: rgb(0x292826),
    surface: rgb(0x393734),
    line: rgb(0x080807),
    ink: rgb(0xEDEAE3),
    on_ink: INK,
    muted: rgb(0xB3AEA4),
    accent: rgb(0x9DADFF),
    ok: rgb(0x8BD9A5),
    warn: rgb(0xFFC568),
    danger: rgb(0xFF917A),
};

static LIGHT: Palette = Palette {
    bg: rgb(0xE9E6DF),
    surface: rgb(0xFBFAF7),
    line: INK,
    ink: INK,
    on_ink: Color32::WHITE,
    muted: rgb(0x514D45),
    accent: rgb(0x1732C9),
    ok: rgb(0x0B4F2A),
    warn: rgb(0x653700),
    danger: rgb(0x8F1B05),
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

// ------------------------------------------------------------ concrete

/// The wall picture is drawn at half its pixel size.
const TILE: f32 = 384.0;
/// Its average brightness: what a tint really comes out as.
#[cfg(windows)]
fn cast(c: Color32) -> Color32 {
    let f = |v: u8| (v as f32 * 232.0 / 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn picture(png: &[u8]) -> egui::ColorImage {
    let (w, h, rgba) = crate::icon::pixels(png);
    egui::ColorImage::from_rgba_unmultiplied([w as _, h as _], &rgba)
}

/// A slab of concrete painted `color`. The grain starts at the slab's own
/// corner, so it moves with it.
pub fn slab_shape(ctx: &egui::Context, rect: Rect, color: Color32) -> egui::Shape {
    let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(egui::Id::NULL)) else {
        return egui::Shape::rect_filled(rect, 0.0, color);
    };
    let mut m = Mesh::with_texture(t.id());
    let uv = Rect::from_min_size(egui::Pos2::ZERO, rect.size() / TILE);
    m.add_rect_with_uv(rect, uv, color);
    m.into()
}

pub fn slab(painter: &Painter, rect: Rect, color: Color32) {
    painter.add(slab_shape(painter.ctx(), rect, color));
}

/// Paint the page behind the whole window. Call first in every window.
pub fn page(ui: &Ui) {
    slab(ui.painter(), ui.ctx().viewport_rect(), pal(ui).bg);
}

/// A joint along the bottom edge of `r`.
pub fn floor(ui: &Ui, r: Rect) {
    let r = r.with_min_y(r.bottom() - WALL);
    ui.painter().rect_filled(r, 0.0, pal(ui).line);
}

/// A joint along the left edge of `r`.
pub fn side(ui: &Ui, r: Rect) {
    let r = r.with_max_x(r.left() + WALL);
    ui.painter().rect_filled(r, 0.0, pal(ui).line);
}

// --------------------------------------------------------------- depth

/// How far a block stands out of the page. The light comes from the upper left
/// everywhere, as in the logo and in the grain of the concrete.
const RISE: f32 = 5.0;

/// Four flat sides around `rect`, cut at the corners: `near` thick at the top
/// and left, `far` thick at the bottom and right.
fn sides(painter: &Painter, rect: Rect, near: f32, far: f32, colors: [Color32; 4]) {
    let face = Rect::from_min_max(rect.min + Vec2::splat(near), rect.max - Vec2::splat(far));
    if face.is_negative() {
        return;
    }
    let out = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let inner = [
        face.left_top(),
        face.right_top(),
        face.right_bottom(),
        face.left_bottom(),
    ];
    let mut m = Mesh::default();
    for (n, c) in colors.into_iter().enumerate() {
        let next = (n + 1) % 4;
        let first = m.vertices.len() as u32;
        for p in [out[n], out[next], inner[next], inner[n]] {
            m.colored_vertex(p, c);
        }
        m.add_triangle(first, first + 1, first + 2);
        m.add_triangle(first, first + 2, first + 3);
    }
    painter.add(m);
}

/// Make the painted `rect` a block that stands out of the page.
pub fn raise(painter: &Painter, rect: Rect) {
    lift(painter, rect, RISE);
}

fn lift(painter: &Painter, rect: Rect, far: f32) {
    let light = |a: f32| Color32::WHITE.gamma_multiply(a);
    let dark = |a: f32| Color32::BLACK.gamma_multiply(a);
    let near = (far / 2.0).floor().max(1.0);
    let colors = [light(0.34), dark(0.2), dark(0.36), light(0.2)];
    sides(painter, rect, near, far, colors);
}

/// Make the painted `rect` a hollow: the page around it throws a shadow in.
pub fn sink(painter: &Painter, rect: Rect) {
    let dark = |a: f32| Color32::BLACK.gamma_multiply(a);
    let light = Color32::WHITE.gamma_multiply(0.16);
    let colors = [dark(0.3), light, light, dark(0.2)];
    sides(painter, rect, RISE, 1.0, colors);
}

/// A block that can be pressed: it goes in while the pointer is down. Returns
/// how far what is written on it moves.
pub fn key(ui: &Ui, rect: Rect, r: &Response) -> Vec2 {
    if ui.is_enabled() && r.is_pointer_button_down_on() {
        sink(ui.painter(), rect);
        Vec2::splat(1.0)
    } else {
        raise(ui.painter(), rect);
        Vec2::splat(-1.0)
    }
}

// ---------------------------------------------------------------- type

/// Labels, buttons, bold words.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Wide, heavy type.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FORMS[1].0.into()))
}

/// The heavy face in six widths, widest first.
const FORMS: [(&str, f32); 6] = [
    ("form-125", 125.0),
    ("form-112", 112.0),
    ("form-100", 100.0),
    ("form-88", 88.0),
    ("form-75", 75.0),
    ("form-62", 62.0),
];

/// The same widths a little lighter, for questions.
const CALM: [(&str, f32); 6] = [
    ("calm-125", 125.0),
    ("calm-112", 112.0),
    ("calm-100", 100.0),
    ("calm-88", 88.0),
    ("calm-75", 75.0),
    ("calm-62", 62.0),
];

fn heavy(form: &str, text: &str, size: f32, width: f32) -> LayoutJob {
    let mut f = egui::TextFormat::simple(
        FontId::new(size, FontFamily::Name(form.into())),
        Color32::PLACEHOLDER,
    );
    f.line_height = Some((size * 0.95).round());
    f.extra_letter_spacing = -size * 0.018;
    let mut j = LayoutJob::default();
    j.append(text, 0.0, f);
    j.wrap.max_width = width;
    j
}

/// Pour `text` into a space: as large as fits (between `sizes`), in the width
/// of type that fills the lines best. The text goes narrow before it goes small.
pub fn pour(ui: &Ui, text: &str, space: Vec2, sizes: (f32, f32), calm: bool) -> Arc<Galley> {
    let forms = if calm { &CALM } else { &FORMS };
    let width = space.x.max(40.0).round();
    let key = egui::Id::unique((
        "pour",
        calm,
        text,
        width as i32,
        space.y as i32,
        sizes.1 as i32,
    ));
    let (form, size) = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| {
        let mut best = (forms.len() - 1, sizes.0);
        let mut size = sizes.1;
        'sizes: while size >= sizes.0 {
            let mut top = 0.0;
            for (form, (name, _)) in forms.iter().enumerate() {
                let g = ui.painter().layout_job(heavy(name, text, size, width));
                if g.size().y > space.y || splits_a_word(&g) {
                    continue;
                }
                // How full the lines are, ignoring the last of several.
                let n = g.rows.len();
                let full = g.rows[..(n - 1).max(1)]
                    .iter()
                    .map(|r| r.rect().width())
                    .sum::<f32>()
                    / ((n - 1).max(1) as f32 * width);
                if full > top + 0.04 {
                    top = full;
                    best = (form, size);
                }
            }
            if top > 0.0 {
                break 'sizes;
            }
            size -= 2.0;
        }
        ui.data_mut(|d| d.insert_temp(key, best));
        best
    });
    ui.painter()
        .layout_job(heavy(forms[form].0, text, size, width))
}

fn splits_a_word(g: &Galley) -> bool {
    let n = g.rows.len();
    g.rows[..n.saturating_sub(1)].iter().any(|r| {
        !r.ends_with_newline
            && r.glyphs
                .last()
                .is_some_and(|c| c.chr.is_alphanumeric() && c.chr.is_ascii())
    })
}

fn fonts() -> FontDefinitions {
    let archivo = |weight: f32, width: f32| {
        let mut f = FontData::from_static(include_bytes!("../assets/fonts/Archivo.ttf"));
        f.tweak.coords =
            egui::epaint::text::VariationCoords::new([(*b"wght", weight), (*b"wdth", width)]);
        Arc::new(f)
    };
    let mut d = FontDefinitions::default();
    d.font_data.insert("archivo".into(), archivo(470.0, 100.0));
    d.font_data
        .insert("archivo-semi".into(), archivo(680.0, 100.0));
    for (forms, weight) in [(FORMS, 860.0), (CALM, 740.0)] {
        for (name, width) in forms {
            d.font_data.insert(name.into(), archivo(weight, width));
        }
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
    d.families.insert(FontFamily::Proportional, with("archivo"));
    d.families
        .insert(FontFamily::Name("semi".into()), with("archivo-semi"));
    for (name, _) in FORMS.into_iter().chain(CALM) {
        d.families.insert(FontFamily::Name(name.into()), with(name));
    }
    let mono = d.families.get_mut(&FontFamily::Monospace).unwrap();
    mono.extend(fallback.iter().cloned());
    d
}

// ---------------------------------------------------------------- style

/// Fonts, concrete and both themes. Call once at start.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let wall = picture(include_bytes!("../assets/wall.png"));
    let wall = ctx.load_texture("wall", wall, TextureOptions::LINEAR_REPEAT);
    let logo =
        crate::icon::HEAD.map(|png| ctx.load_texture("logo", picture(png), TextureOptions::LINEAR));
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::NULL, wall);
        d.insert_temp(egui::Id::NULL, logo);
    });
    for (theme, p) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
        let mut s = (*ctx.style_of(theme)).clone();
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, regular(13.5)),
            (Body, regular(15.5)),
            (Button, semi(15.0)),
            (Heading, display(18.5)),
            (Monospace, FontId::monospace(12.5)),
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
        v.window_stroke = Stroke::new(WALL, p.line);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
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
        v.selection.stroke = Stroke::new(WALL, BLUE);
        v.text_cursor.stroke = Stroke::new(2.0, p.accent);
        for (w, line) in [
            (&mut v.widgets.noninteractive, p.ink),
            (&mut v.widgets.inactive, p.ink),
            (&mut v.widgets.hovered, p.ink),
            (&mut v.widgets.active, BLUE),
            (&mut v.widgets.open, BLUE),
        ] {
            w.bg_fill = p.surface;
            w.weak_bg_fill = p.surface;
            w.bg_stroke = Stroke::new(EDGE, line);
            w.fg_stroke = Stroke::new(2.0, p.ink);
            w.corner_radius = CornerRadius::ZERO;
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

/// Square corners and a title bar in the page's colour. Windows 11 only; older
/// versions ignore both.
pub fn dress_windows(dark: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::Graphics::Dwm::{
            DWMWA_CAPTION_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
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
                    let square = DWMWCP_DONOTROUND.0;
                    let _ =
                        DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, (&raw const color).cast(), 4);
                    let _ = DwmSetWindowAttribute(
                        h,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&raw const square).cast(),
                        4,
                    );
                }
            }
            true.into()
        }
        let c = cast(palette(dark).bg);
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

/// A heavy line drawing with square ends, `size` across.
pub fn icon(painter: &Painter, center: Pos2, size: f32, i: Icon, ink: Color32) {
    let at = |x: f32, y: f32| center + vec2(x, y) * size;
    let pen = Stroke::new((size * 0.13).max(2.0), ink);
    let path = |points: &[(f32, f32)]| {
        painter.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            pen,
        ));
    };
    match i {
        Icon::Mic => {
            let body = Rect::from_min_max(at(-0.13, -0.48), at(0.13, 0.08));
            painter.rect_filled(body, 0.0, ink);
            path(&[(-0.33, -0.08), (-0.33, 0.25), (0.33, 0.25), (0.33, -0.08)]);
            path(&[(0.0, 0.25), (0.0, 0.46)]);
            path(&[(-0.2, 0.46), (0.2, 0.46)]);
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
            painter.rect_filled(r, 0.0, ink);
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

/// The logo. It has its own frame, light and shadows, so it is shown as it is.
pub fn logo(ui: &Ui, rect: Rect) {
    let Some(sizes) = ui.data(|d| d.get_temp::<[TextureHandle; 2]>(egui::Id::NULL)) else {
        return;
    };
    let dense = ui.pixels_per_point() > 1.0;
    let uv = Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0));
    ui.painter()
        .image(sizes[dense as usize].id(), rect, uv, Color32::WHITE);
}

// ------------------------------------------------------------- buttons

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one that matters most on the page.
    Primary,
    Secondary,
    /// No block until it is pointed at.
    Quiet,
    /// Goes with the text box in front of it.
    Dark,
    /// On the bar: solid white.
    OnBar,
    /// On the bar: solid black.
    OnBarDark,
    /// On the bar: only a joint around it.
    OnBarQuiet,
}

/// Fill and text colour.
fn paint(p: &Palette, kind: Kind, hot: bool) -> (Color32, Color32) {
    match (kind, hot) {
        (Kind::Primary, false) => (BLUE, Color32::WHITE),
        (Kind::Dark, true) => (BLUE, Color32::WHITE),
        (Kind::Primary | Kind::Secondary | Kind::Quiet, true) => (p.ink, p.on_ink),
        (Kind::Dark, false) => (p.ink, p.on_ink),
        (Kind::Secondary, false) => (p.surface, p.ink),
        (Kind::Quiet, false) => (Color32::TRANSPARENT, p.ink),
        (Kind::OnBar, false) => (Color32::WHITE, INK),
        (Kind::OnBar, true) => (rgb(0xD5DCFF), INK),
        (Kind::OnBarDark, false) => (INK, Color32::WHITE),
        (Kind::OnBarDark, true) => (rgb(0x3A3731), Color32::WHITE),
        (Kind::OnBarQuiet, false) => (Color32::TRANSPARENT, Color32::WHITE),
        (Kind::OnBarQuiet, true) => (veil(0.2), Color32::WHITE),
    }
}

fn hot(ui: &Ui, r: &Response) -> bool {
    ui.is_enabled() && (r.hovered() || r.is_pointer_button_down_on())
}

fn finish(ui: &Ui, r: Response, label: &str) -> Response {
    focus_ring(ui, &r, r.rect);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Keyboard focus: a frame inside the block, readable on every colour.
fn focus_ring(ui: &Ui, r: &Response, rect: Rect) {
    if r.has_focus() {
        let ring = |inset: f32, c: Color32| {
            let s = Stroke::new(2.0, c);
            ui.painter()
                .rect_stroke(rect.shrink(inset), 0.0, s, StrokeKind::Inside);
        };
        ring(0.0, Color32::WHITE);
        ring(2.0, LIGHT.accent);
    }
}

/// A block that fills `rect`, with its word in the middle.
pub fn button_at(ui: &mut Ui, rect: Rect, label: &str, kind: Kind, font: FontId) -> Response {
    let r = ui.interact(rect, ui.scope_id().with((label, "button")), Sense::click());
    let (fill, ink) = paint(pal(ui), kind, hot(ui, &r));
    ui.painter().rect_filled(rect, 0.0, fill);
    let mut shift = Vec2::ZERO;
    if matches!(kind, Kind::Primary | Kind::Secondary | Kind::Dark) {
        shift = key(ui, rect.shrink(EDGE), &r);
        let edge = Stroke::new(EDGE, pal(ui).ink);
        ui.painter()
            .rect_stroke(rect, 0.0, edge, StrokeKind::Inside);
    }
    ui.painter().text(
        rect.center() + shift,
        Align2::CENTER_CENTER,
        label,
        font,
        ink,
    );
    finish(ui, r, label)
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

/// A small button without a block, for things that are rarely needed.
pub fn quiet(ui: &mut Ui, label: &str) -> Response {
    let size = vec2(text_width(ui, label, regular(15.0)) + 22.0, 34.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    button_at(ui, rect, label, Kind::Quiet, regular(15.0))
}

/// A word in the row at the top, with a joint in front of it.
pub fn head_button(ui: &mut Ui, label: &str) -> Response {
    let w = text_width(ui, label, semi(14.5)) + 34.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, ui.available_height()), Sense::hover());
    let r = button_at(ui, rect, label, Kind::Quiet, semi(14.5));
    side(ui, rect);
    r
}

/// A block with a picture. `name` is what it is called.
pub fn block(ui: &mut Ui, rect: Rect, i: Icon, name: &str, kind: Kind) -> Response {
    let r = ui.interact(rect, ui.scope_id().with((name, "block")), Sense::click());
    let (fill, ink) = paint(pal(ui), kind, hot(ui, &r));
    ui.painter().rect_filled(rect, 0.0, fill);
    let mut c = rect.center();
    if kind != Kind::Quiet {
        side(ui, rect);
        let face = rect.with_min_x(rect.left() + WALL);
        c = face.center() + key(ui, face, &r);
    }
    icon(ui.painter(), c, (rect.height() * 0.4).min(25.0), i, ink);
    finish(ui, r, name).on_hover_text(name)
}

/// One of the blocks in a [`row`].
pub struct Cell<'a> {
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub kind: Kind,
}

impl<'a> Cell<'a> {
    pub fn new(label: &'a str, kind: Kind) -> Self {
        let icon = None;
        Cell { label, icon, kind }
    }
}

/// Blocks that share their joints and fill the width of `ui`, `h` high with a
/// joint under them. `each` gets every block's response and place.
pub fn row(ui: &mut Ui, h: f32, cells: &[Cell], mut each: impl FnMut(usize, Response)) {
    let font = |c: &Cell| {
        if c.kind == Kind::Quiet {
            regular(14.5)
        } else {
            semi(14.5)
        }
    };
    let want = |c: &Cell| {
        text_width(ui, c.label, font(c)) + 26.0 + if c.icon.is_some() { 20.0 } else { 0.0 }
    };
    let wants: Vec<f32> = cells.iter().map(want).collect();
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let spare = (all.width() - wants.iter().sum::<f32>()) / cells.len().max(1) as f32;
    let mut x = all.left();
    for (n, (c, w)) in cells.iter().zip(&wants).enumerate() {
        let w = w + spare;
        let rect = Rect::from_min_size(pos2(x, all.top()), vec2(w, h - WALL));
        x += w;
        let r = ui.interact(
            rect,
            ui.scope_id().with((c.label, n, "cell")),
            Sense::click(),
        );
        let (fill, ink) = paint(pal(ui), c.kind, hot(ui, &r));
        ui.painter().rect_filled(rect, 0.0, fill);
        let mut face = rect;
        if n > 0 {
            side(ui, rect);
            face.min.x += WALL;
        }
        let mut middle = face.center();
        if c.kind != Kind::Quiet {
            middle += key(ui, face, &r);
        }
        let g = ui
            .painter()
            .layout_no_wrap(c.label.into(), font(c), Color32::PLACEHOLDER);
        let sign = if c.icon.is_some() { 20.0 } else { 0.0 };
        let left = middle.x - (g.size().x + sign) / 2.0;
        let y = middle.y;
        if let Some(i) = c.icon {
            let ink = if i == Icon::Check && !hot(ui, &r) {
                pal(ui).accent
            } else {
                ink
            };
            icon(ui.painter(), pos2(left + 7.0, y), 14.0, i, ink);
        }
        ui.painter()
            .galley(pos2(left + sign, y - g.size().y / 2.0), g, ink);
        each(n, finish(ui, r, c.label));
    }
    floor(ui, all);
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
    finish(ui, r, label)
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
    let shell = Rect::from_center_size(c, vec2(48.0, 26.0));
    let t = ui.ctx().animate_bool_with_time(id, on, 0.1);
    // On the bar blue would vanish, so there "on" is white with a blue block.
    let (edge, off, on, from, to) = match bar_ink(ui) {
        Some(ink) => (ink, Color32::TRANSPARENT, ink, ink, BLUE),
        None => (p.ink, p.surface, BLUE, p.ink, Color32::WHITE),
    };
    let edge = Stroke::new(if hovered { EDGE + 1.0 } else { EDGE }, edge);
    ui.painter().rect(
        shell,
        0.0,
        off.lerp_to_gamma(on, t),
        edge,
        StrokeKind::Inside,
    );
    // A block that slides in a hollow.
    sink(ui.painter(), shell.shrink(EDGE));
    let x = egui::lerp(shell.left() + 13.0..=shell.right() - 13.0, t);
    let block = Rect::from_center_size(pos2(x, c.y), Vec2::splat(18.0));
    ui.painter()
        .rect_filled(block, 0.0, from.lerp_to_gamma(to, t));
    lift(ui.painter(), block, 3.0);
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
    let h = th + sub.as_ref().map_or(0.0, |s| s.size().y + 3.0);
    let (rect, mut r) = ui.allocate_exact_size(vec2(w, h.max(26.0) + 18.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let top = rect.center().y - h / 2.0;
    ui.painter().galley(pos2(rect.left(), top), title, p.ink);
    if let Some(s) = sub {
        ui.painter()
            .galley(pos2(rect.left(), top + th + 3.0), s, p.muted);
    }
    let c = pos2(rect.right() - 24.0, rect.center().y);
    let shell = knob(ui, r.id, c, *on, hot(ui, &r));
    focus_ring(ui, &r, shell.expand(3.0));
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A switch with its name right behind it.
pub fn small_switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let ink = bar_ink(ui).unwrap_or(pal(ui).ink);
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
    focus_ring(ui, &r, shell.expand(3.0));
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Two to four short choices in blocks that share their edges.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    let p = pal(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(-EDGE);
        for (v, label) in options {
            let on = *value == *v;
            let font = if on { semi(15.0) } else { regular(15.0) };
            let w = text_width(ui, label, semi(15.0)) + 28.0;
            let (rect, r) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
            let (fill, ink) = match (on, hot(ui, &r)) {
                (true, _) => (p.ink, p.on_ink),
                (_, true) => (p.muted, p.on_ink),
                _ => (p.surface, p.ink),
            };
            let edge = Stroke::new(EDGE, p.ink);
            ui.painter().rect(rect, 0.0, fill, edge, StrokeKind::Inside);
            // The chosen one stays pressed in.
            let shift = if on {
                sink(ui.painter(), rect.shrink(EDGE));
                Vec2::splat(1.0)
            } else {
                key(ui, rect.shrink(EDGE), &r)
            };
            ui.painter().text(
                rect.center() + shift,
                Align2::CENTER_CENTER,
                *label,
                font,
                ink,
            );
            focus_ring(ui, &r, rect);
            r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, *label));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *value = *v;
            }
        }
    });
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
    let h = ah + b.as_ref().map_or(0.0, |b| b.size().y + 3.0);
    let (rect, r) = ui.allocate_exact_size(vec2(w, h + 16.0), Sense::click());
    let top = rect.top() + 8.0;
    let c = pos2(rect.left() + 11.0, top + ah / 2.0);
    let square = Rect::from_center_size(c, Vec2::splat(20.0));
    let edge = Stroke::new(if hot(ui, &r) { EDGE + 1.0 } else { EDGE }, p.ink);
    ui.painter()
        .rect(square, 0.0, p.surface, edge, StrokeKind::Inside);
    sink(ui.painter(), square.shrink(EDGE));
    if on {
        let block = square.shrink(4.0);
        ui.painter().rect_filled(block, 0.0, BLUE);
        lift(ui.painter(), block, 3.0);
    }
    let x = rect.left() + IN;
    ui.painter().galley(pos2(x, top), a, p.ink);
    if let Some(b) = b {
        ui.painter().galley(pos2(x, top + ah + 3.0), b, p.muted);
    }
    focus_ring(ui, &r, square.expand(3.0));
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label));
    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *value = this;
    }
}

/// A group of settings under a title.
pub fn group<R>(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = RichText::new(title).font(display(17.5)).color(pal(ui).ink);
        ui.add(egui::Label::new(title).selectable(false));
        ui.add_space(8.0);
        let r = body(ui);
        ui.add_space(26.0);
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

/// A text box and the button that takes what is in it, as one block. True when
/// the button was pressed.
pub fn text_and_button(ui: &mut Ui, text: egui::TextEdit<'_>, label: &str) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let w = button_width(ui, label);
        let text = text.desired_width(ui.available_width() - w);
        let r = typed(ui, text);
        let size = vec2(w, r.rect.height());
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        button_at(ui, rect, label, Kind::Dark, semi(15.0)).clicked()
    })
    .inner
}

/// Show a text box as a hollow that what you type goes into.
pub fn typed(ui: &mut Ui, text: egui::TextEdit<'_>) -> Response {
    let r = ui.add(text);
    sink(ui.painter(), r.rect.shrink(EDGE));
    r
}

/// A one-line text box as wide as the space allows. Show it with [`typed`].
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

/// Space left and right of the text, so that it stays in the middle of a wide
/// window.
pub fn margin(width: f32) -> f32 {
    // Margins are stored in a byte.
    ((width - COLUMN) / 2.0).clamp(PAD, 120.0).round()
}

/// The column that text is read in.
pub fn column<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    let m = margin(ui.available_width());
    Frame::new()
        .inner_margin(Margin::symmetric(m as i8, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(COLUMN + 80.0));
            body(ui)
        })
        .inner
}

/// A painted block as wide as `ui` with a joint above it. Its text starts at
/// `left`.
fn painted<R>(ui: &mut Ui, color: Color32, pad: Margin, body: impl FnOnce(&mut Ui) -> R) -> R {
    let behind = ui.painter().add(Shape::Noop);
    let r = Frame::new().inner_margin(pad).show(ui, |ui| {
        on_bar(ui, color);
        ui.set_width(ui.available_width());
        body(ui)
    });
    let all = r.response.rect;
    ui.painter().set(behind, slab_shape(ui.ctx(), all, color));
    let top = all.with_max_y(all.top() + WALL);
    ui.painter().rect_filled(top, 0.0, pal(ui).line);
    r.inner
}

/// The bar at the bottom of the window. `body` gets its inside, at least as
/// high as one line; its text starts `PAD` from the left.
pub fn bar<R>(ui: &mut Ui, color: Color32, body: impl FnOnce(&mut Ui) -> R) -> R {
    let left = (margin(ui.available_width()) - PAD) as i8;
    let top = WALL as i8;
    let pad = Margin {
        left,
        top,
        ..Margin::ZERO
    };
    painted(ui, color, pad, body)
}

/// A question on the bar, for a window without room for [`dock`].
pub fn question<R>(ui: &mut Ui, color: Color32, body: impl FnOnce(&mut Ui) -> R) -> R {
    let m = margin(ui.available_width()) as i8;
    let pad = Margin {
        left: m,
        right: m,
        top: 18,
        bottom: 0,
    };
    painted(ui, color, pad, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        body(ui)
    })
}

/// Text colours for what stands on the bar: white on blue, black on the rest.
pub fn on_bar(ui: &mut Ui, color: Color32) {
    let ink = if color == BLUE { Color32::WHITE } else { INK };
    let v = ui.visuals_mut();
    v.override_text_color = Some(ink);
    v.weak_text_color = Some(ink.gamma_multiply(0.86));
    v.selection.bg_fill = Color32::BLACK.gamma_multiply(0.35);
    v.text_cursor.stroke = Stroke::new(3.0, ink);
}

/// The text colour of the bar, when `ui` is on it.
pub fn bar_ink(ui: &Ui) -> Option<Color32> {
    ui.visuals().override_text_color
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
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, rest * 60.0))
        .constrain(false);
    egui::Modal::new(id)
        .area(area)
        .frame(Frame::NONE)
        .backdrop_color(Color32::BLACK.gamma_multiply(0.3))
        .show(ctx, |ui| {
            ui.set_width(win.width());
            question(ui, color, body)
        })
}

/// Two answers side by side at the foot of the bar, as wide as the window.
/// True = the right one.
pub fn two_answers(ui: &mut Ui, no: &str, yes: &str) -> Option<bool> {
    ui.add_space(12.0);
    let left = answer(ui, no, Kind::OnBarDark, 0.0..=0.5);
    let right = answer(ui, yes, Kind::OnBar, 0.5..=1.0);
    ui.add_space(ANSWER - ui.spacing().item_spacing.y);
    (left || right).then_some(right)
}

const ANSWER: f32 = 62.0;

/// One answer at the cursor, over a part of the window's width. Takes no space.
pub fn answer(ui: &mut Ui, label: &str, kind: Kind, part: std::ops::RangeInclusive<f32>) -> bool {
    let win = ui.ctx().content_rect();
    let (a, b) = part.into_inner();
    let y = ui.cursor().top();
    let rect = Rect::from_min_max(
        pos2(win.left() + win.width() * a, y),
        pos2(win.left() + win.width() * b, y + ANSWER),
    );
    let r = ui.interact(rect, ui.scope_id().with((label, "answer")), Sense::click());
    let (fill, ink) = paint(pal(ui), kind, hot(ui, &r));
    ui.painter().rect_filled(rect, 0.0, fill);
    let face = rect.with_min_y(rect.top() + WALL);
    let at = pos2(rect.left() + PAD, face.center().y) + key(ui, face, &r);
    ui.painter()
        .text(at, Align2::LEFT_CENTER, label, display(18.5), ink);
    let top = rect.with_max_y(rect.top() + WALL);
    ui.painter().rect_filled(top, 0.0, pal(ui).line);
    let r = finish(ui, r, label);
    r.clicked()
}

// ------------------------------------------------------------ the page

/// Text beside the painted line starts this far in.
const INDENT: f32 = 34.0;
/// Size of the blocks on the line.
const STATION: f32 = 20.0;

/// Room for the painted line at the left of what is said.
pub fn beside_line<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    let left = Margin {
        left: INDENT as i8,
        ..Margin::ZERO
    };
    Frame::new().inner_margin(left).show(ui, body).inner
}

fn station(ui: &Ui, y: f32) -> Rect {
    let x = ui.max_rect().left() - INDENT + STATION / 2.0;
    Rect::from_center_size(pos2(x, y), Vec2::splat(STATION))
}

/// The line from a request to the end of its answer.
pub struct Line {
    behind: egui::layers::ShapeIdx,
    top: f32,
}

impl Line {
    /// Call where the request starts, inside [`beside_line`].
    pub fn start(ui: &Ui) -> Line {
        Line {
            behind: ui.painter().add(Shape::Noop),
            top: ui.cursor().top() + 12.0,
        }
    }

    /// Call where the answer ends.
    pub fn end(self, ui: &Ui) {
        let x = station(ui, 0.0).center().x;
        let r = Rect::from_x_y_ranges(x - 2.0..=x + 2.0, self.top..=ui.cursor().top());
        ui.painter()
            .set(self.behind, Shape::rect_filled(r, 0.0, BLUE));
    }
}

/// What was asked: the heading of what came of it, and the start of the line.
pub fn request(ui: &mut Ui, text: &str) {
    // A long message is not a heading.
    let (font, tall) = if text.chars().count() <= 200 {
        (display(18.5), 23.0)
    } else {
        (semi(15.5), 22.0)
    };
    let mut f = egui::TextFormat::simple(font, pal(ui).ink);
    f.line_height = Some(tall);
    f.extra_letter_spacing = -0.2;
    let mut j = LayoutJob::default();
    j.append(text, 0.0, f);
    let at = station(ui, ui.cursor().top() + tall / 2.0);
    ui.painter().rect_filled(at, 0.0, BLUE);
    lift(ui.painter(), at, 3.0);
    ui.add(egui::Label::new(j).wrap().selectable(true));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Running,
    Ok,
    Failed,
    Denied,
}

/// A step's block on the line.
fn sign(ui: &Ui, y: f32, s: Step) {
    let p = pal(ui);
    let at = station(ui, y);
    let block = |fill: Color32, i: Icon, ink: Color32| {
        ui.painter().rect_filled(at, 0.0, fill);
        lift(ui.painter(), at, 3.0);
        icon(ui.painter(), at.center() - Vec2::splat(1.0), 13.0, i, ink);
    };
    match s {
        Step::Ok => block(BLUE, Icon::Check, Color32::WHITE),
        Step::Failed => block(RED, Icon::Cross, INK),
        Step::Denied => block(p.ink, Icon::Cross, p.on_ink),
        Step::Running => {
            // Beats, so you can see it is alive.
            let t = (ui.input(|i| i.time) * 4.4).sin() as f32 * 0.5 + 0.5;
            ui.painter().rect_filled(at, 0.0, BLUE);
            lift(ui.painter(), at, 3.0);
            let inner = Rect::from_center_size(at.center(), Vec2::splat(4.0 + 9.0 * t));
            ui.painter().rect_filled(inner, 0.0, Color32::WHITE);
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
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), sense);
    let y = rect.center().y;
    sign(ui, y, s);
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
    let mut room = rect.width() - 24.0;
    if s == Step::Failed || s == Step::Denied {
        room -= after.size().x + 10.0;
    }
    let mut j = LayoutJob::simple_singleline(text.into(), regular(15.0), ink);
    j.wrap = egui::text::TextWrapping::truncate_at_width(room.max(20.0));
    let g = ui.painter().layout_job(j);
    let mut x = rect.left();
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
    focus_ring(ui, &r, rect.expand2(vec2(4.0, 0.0)));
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
        .stroke(Stroke::new(EDGE, pal(ui).ink))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        })
        .inner
}

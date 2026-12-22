//! The look of the desktop app: one wall of board-marked concrete, paint on it,
//! and type big enough to read across the room. Nothing floats, nothing is
//! rounded, and every control says what it does in words. The phone page uses
//! the same values (web/style.css). See docs/features/look.md.

use assistant_core::config::Appearance;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Galley, Margin, Mesh, Painter, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// One theme's colours.
pub struct Palette {
    /// What the wall is tinted with.
    pub bg: Color32,
    /// Slots to type in.
    pub field: Color32,
    /// Text, walls between controls, and slabs of the opposite tone.
    pub ink: Color32,
    /// Text on an ink slab.
    pub on_ink: Color32,
    pub muted: Color32,
    /// Quiet text on an ink slab.
    pub muted_on_ink: Color32,
    /// Links and progress.
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
}

/// Paint. Each has one job, the same in both themes. Blue: you, and the way
/// forward. Red: risky, broken, stop. Lime: a ringing alarm.
pub const COBALT: Color32 = rgb(0x2347FF);
pub const CORAL: Color32 = rgb(0xF2431F);
pub const LIME: Color32 = rgb(0xCBFF35);
pub const INK: Color32 = rgb(0x12110F);
pub const CHALK: Color32 = rgb(0xEDEAE3);

/// Width of the walls between things.
pub const WALL: f32 = 3.0;
/// Text starts this far from the edge of a slab.
pub const PAD: f32 = 18.0;

static DARK: Palette = Palette {
    bg: rgb(0x2C2B29),
    field: rgb(0x141412),
    ink: CHALK,
    on_ink: INK,
    muted: rgb(0xAFAAA0),
    muted_on_ink: rgb(0x57534C),
    accent: rgb(0x9DADFF),
    ok: rgb(0x8BD9A5),
    warn: rgb(0xFFC568),
    danger: rgb(0xFF917A),
};

static LIGHT: Palette = Palette {
    bg: rgb(0xD5D2CB),
    field: rgb(0xE9E7E1),
    ink: INK,
    on_ink: Color32::WHITE,
    muted: rgb(0x45423C),
    muted_on_ink: rgb(0xB3AFA6),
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

// ------------------------------------------------------------ concrete

/// The wall picture is drawn at half its pixel size.
const TILE: f32 = 384.0;
/// Its average brightness: what a tint really comes out as.
#[cfg(windows)]
fn cast(c: Color32) -> Color32 {
    let f = |v: u8| (v as f32 * 232.0 / 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

#[derive(Clone)]
struct Textures {
    wall: TextureHandle,
    mark: TextureHandle,
}

fn picture(bytes: &[u8]) -> egui::ColorImage {
    let i = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("bundled picture")
        .into_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([i.width() as _, i.height() as _], &i)
}

/// A slab of concrete painted `color`. The grain starts at the slab's own
/// corner, so it moves with it.
pub fn slab_shape(ctx: &egui::Context, rect: Rect, color: Color32) -> egui::Shape {
    let Some(t) = ctx.data(|d| d.get_temp::<Textures>(egui::Id::NULL)) else {
        return egui::Shape::rect_filled(rect, 0.0, color);
    };
    let mut m = Mesh::with_texture(t.wall.id());
    let uv = Rect::from_min_size(egui::Pos2::ZERO, rect.size() / TILE);
    m.add_rect_with_uv(rect, uv, color);
    m.into()
}

pub fn slab(painter: &Painter, rect: Rect, color: Color32) {
    painter.add(slab_shape(painter.ctx(), rect, color));
}

/// The WinAssist mark, cast into whatever is behind it.
pub fn cast_mark(painter: &Painter, rect: Rect) {
    if let Some(t) = painter
        .ctx()
        .data(|d| d.get_temp::<Textures>(egui::Id::NULL))
    {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(t.mark.id(), rect, uv, Color32::WHITE);
    }
}

/// Paint the wall behind the whole window. Call first in every window.
pub fn wall(ui: &Ui) {
    slab(ui.painter(), ui.ctx().viewport_rect(), pal(ui).bg);
}

/// Panels are see-through: the wall is behind them.
pub fn bare(x: i8, y: i8) -> Frame {
    Frame::new().inner_margin(Margin::symmetric(x, y))
}

pub fn hline(ui: &Ui, x: egui::Rangef, y: f32) {
    let p = ui.painter();
    p.rect_filled(Rect::from_x_y_ranges(x, y - WALL..=y), 0.0, pal(ui).ink);
}

pub fn vline(ui: &Ui, x: f32, y: egui::Rangef) {
    ui.painter()
        .rect_filled(Rect::from_x_y_ranges(x..=x + WALL, y), 0.0, pal(ui).ink);
}

// ---------------------------------------------------------------- type

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// Labels, buttons, bold words.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, family("semi"))
}

/// Wide, heavy type.
pub fn display(size: f32) -> FontId {
    FontId::new(size, family(FORMS[1].0))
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

fn heavy(form: usize, text: &str, size: f32, width: f32) -> LayoutJob {
    let mut f = egui::TextFormat::simple(
        FontId::new(size, family(FORMS[form].0)),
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
pub fn pour(ui: &Ui, text: &str, space: Vec2, sizes: (f32, f32)) -> Arc<Galley> {
    let width = space.x.max(40.0).round();
    let key = egui::Id::unique(("pour", text, width as i32, space.y as i32, sizes.1 as i32));
    let (form, size) = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| {
        let mut best = (FORMS.len() - 1, sizes.0);
        let mut size = sizes.1;
        'sizes: while size >= sizes.0 {
            let mut top = 0.0;
            for form in 0..FORMS.len() {
                let g = ui.painter().layout_job(heavy(form, text, size, width));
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
    ui.painter().layout_job(heavy(form, text, size, width))
}

/// The widest, heaviest type at a size chosen by the caller.
pub fn poured(ui: &Ui, text: &str, size: f32) -> Arc<Galley> {
    ui.painter().layout_job(heavy(0, text, size, f32::INFINITY))
}

/// Digits stacked in `space`, each line as large as it goes.
pub fn digits(ui: &Ui, space: Rect, lines: &[&str], ink: Color32) {
    // Digits are 0.69 of the type size tall, and this wide at size 100.
    const TALL: f32 = 0.69;
    let gap = 18.0;
    let n = lines.len() as f32;
    let tall = (space.height() - gap * (n - 1.0)) / n;
    let widest = lines
        .iter()
        .map(|l| {
            let j = heavy(0, l, 100.0, f32::INFINITY);
            ui.painter().layout_job(j).size().x
        })
        .fold(1.0, f32::max);
    // Whole steps, so that resizing doesn't fill the glyph texture.
    let size = (space.width() / widest * 100.0).min(tall / TALL).min(420.0);
    let size = (size / 8.0).floor().max(4.0) * 8.0;
    let step = size * TALL + gap;
    let mut foot = space.top() + size * TALL;
    for l in lines {
        let g = ui.painter().layout_job(heavy(0, l, size, f32::INFINITY));
        let base = g.rows[0].glyphs.first().map_or(0.0, |c| c.pos.y) + g.rows[0].pos.y;
        ui.painter()
            .galley(pos2(space.left() - size * 0.04, foot - base), g, ink);
        foot += step;
    }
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
        .insert("archivo-semi".into(), archivo(720.0, 100.0));
    for (name, width) in FORMS {
        d.font_data.insert(name.into(), archivo(860.0, width));
    }
    d.font_data.insert(
        "mark".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Mark.ttf"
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
    for (name, _) in FORMS {
        d.families.insert(family(name), with(name));
    }
    d.families.insert(family("mark"), vec!["mark".into()]);
    d
}

// ---------------------------------------------------------------- style

/// Fonts, pictures and both themes. Call once at start.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let load =
        |name: &str, bytes: &[u8], o: TextureOptions| ctx.load_texture(name, picture(bytes), o);
    let t = Textures {
        wall: load(
            "wall",
            include_bytes!("../assets/wall.png"),
            TextureOptions::LINEAR_REPEAT,
        ),
        mark: load(
            "mark",
            include_bytes!("../assets/mark.png"),
            TextureOptions::LINEAR,
        ),
    };
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, t));
    for (theme, p) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
        let mut s = (*ctx.style_of(theme)).clone();
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, FontId::proportional(13.0)),
            (Body, FontId::proportional(15.0)),
            (Button, semi(15.0)),
            (Heading, display(24.0)),
            (Monospace, FontId::monospace(12.5)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.interact_size.y = 36.0;
        s.spacing.menu_margin = Margin::same(0);
        s.spacing.scroll.floating = true;
        let v = &mut s.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.field;
        v.window_stroke = Stroke::new(WALL, p.ink);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.faint_bg_color = p.field;
        v.extreme_bg_color = p.field;
        v.text_edit_bg_color = Some(p.field);
        v.hyperlink_color = p.accent;
        v.warn_fg_color = p.warn;
        v.error_fg_color = p.danger;
        v.weak_text_color = Some(p.muted);
        v.selection.bg_fill = COBALT;
        v.selection.stroke = Stroke::new(WALL, COBALT);
        for (w, fill, line, text) in [
            (&mut v.widgets.noninteractive, p.field, p.ink, p.ink),
            (&mut v.widgets.inactive, p.field, p.ink, p.ink),
            (&mut v.widgets.hovered, p.ink, p.ink, p.on_ink),
            (&mut v.widgets.active, p.ink, p.ink, p.on_ink),
            (&mut v.widgets.open, p.ink, p.ink, p.on_ink),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(2.0, line);
            w.fg_stroke = Stroke::new(2.0, text);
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

/// Square corners and a title bar in the app's own colour. Windows 11 only;
/// older versions ignore both.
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

// ---------------------------------------------------------------- widgets

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Painted blue.
    Primary,
    /// The wall itself.
    Secondary,
    /// Painted red: stop, or yes to something risky.
    Danger,
    /// The opposite tone of the wall.
    Ink,
}

/// Fill and text colour. Pointing at a control turns it over.
fn paint(p: &Palette, kind: Kind, hot: bool) -> (Color32, Color32) {
    match (kind, hot) {
        (Kind::Primary, false) => (COBALT, Color32::WHITE),
        (Kind::Danger, false) => (CORAL, INK),
        (Kind::Secondary, false) => (Color32::TRANSPARENT, p.ink),
        (Kind::Primary, true) => (Color32::WHITE, COBALT),
        (Kind::Danger, true) => (INK, CORAL),
        (Kind::Ink, true) => (COBALT, Color32::WHITE),
        _ => (p.ink, p.on_ink),
    }
}

fn hot(r: &Response) -> bool {
    r.hovered() || r.is_pointer_button_down_on()
}

fn finish(ui: &Ui, r: &Response, label: &str) {
    focus_ring(ui, r, r.rect);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
}

/// Keyboard focus: a thick line just inside the edge, readable on any paint.
fn focus_ring(ui: &Ui, r: &Response, rect: Rect) {
    if r.has_focus() {
        let paint = ui.painter();
        let ring = |inset: f32, c: Color32| {
            let s = Stroke::new(WALL, c);
            paint.rect_stroke(rect.shrink(inset), 0.0, s, StrokeKind::Inside);
        };
        ring(0.0, COBALT);
        ring(WALL, Color32::WHITE);
    }
}

/// A control that fills `rect` to its edges, with its word at the left.
pub fn block(ui: &mut Ui, rect: Rect, label: &str, kind: Kind, font: FontId) -> Response {
    let r = ui.interact(rect, ui.scope_id().with((label, "block")), Sense::click());
    let p = pal(ui);
    let (fill, ink) = paint(p, kind, hot(&r) && ui.is_enabled());
    if fill != Color32::TRANSPARENT {
        slab(ui.painter(), rect, fill);
    }
    let x = if rect.width() > 300.0 { PAD } else { 14.0 };
    let g = ui
        .painter()
        .layout(label.into(), font, ink, rect.width() - x - 4.0);
    let at = pos2(rect.left() + x, rect.center().y - g.size().y / 2.0);
    ui.painter().galley(at, g, ink);
    finish(ui, &r, label);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Arrow {
    Up,
    Left,
}

/// Like `block`, with an arrow instead of a word. As heavy as the type.
pub fn sign(ui: &mut Ui, rect: Rect, arrow: Arrow, name: &str, kind: Kind) -> Response {
    let r = ui.interact(rect, ui.scope_id().with((name, "sign")), Sense::click());
    let (fill, ink) = paint(pal(ui), kind, hot(&r) && ui.is_enabled());
    if fill != Color32::TRANSPARENT {
        slab(ui.painter(), rect, fill);
    }
    let d = rect.height().min(rect.width()) * 0.23;
    let turn = |x: f32, y: f32| {
        let v = match arrow {
            Arrow::Up => vec2(x, y),
            Arrow::Left => vec2(y, -x),
        };
        rect.center() + v * d
    };
    let pen = Stroke::new(d * 0.42, ink);
    let head = vec![turn(-0.85, 0.0), turn(0.0, -0.85), turn(0.85, 0.0)];
    ui.painter().line(head, pen);
    ui.painter()
        .line_segment([turn(0.0, -0.7), turn(0.0, 1.0)], pen);
    finish(ui, &r, name);
    r.on_hover_text(name)
}

/// The WinAssist star, `size` across.
pub fn mark(painter: &Painter, center: egui::Pos2, size: f32, ink: Color32) {
    const STAR: &str = "\u{f8ff}";
    let font = FontId::new(size, family("mark"));
    painter.text(center, Align2::CENTER_CENTER, STAR, font, ink);
}

/// The width a word needs in a bar, with room at both sides.
pub fn cell_width(ui: &Ui, label: &str, font: FontId) -> f32 {
    let g = ui
        .painter()
        .layout_no_wrap(label.into(), font, Color32::PLACEHOLDER);
    (g.size().x + 30.0).ceil()
}

/// Cut a cell off the right end of `bar`, behind a wall.
pub fn cell(ui: &mut Ui, bar: &mut Rect, label: &str, kind: Kind, font: FontId) -> Response {
    let w = cell_width(ui, label, font.clone());
    let rect = Rect::from_min_max(pos2(bar.right() - w, bar.top()), bar.max);
    bar.max.x -= w + WALL;
    vline(ui, bar.right(), rect.y_range());
    block(ui, rect, label, kind, font)
}

/// A free-standing button at least `min` in size.
pub fn button_sized(ui: &mut Ui, label: &str, kind: Kind, min: Vec2) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.into(), semi(15.0), Color32::PLACEHOLDER);
    let size = vec2((g.size().x + 30.0).max(min.x), min.y.max(38.0));
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let p = pal(ui);
    let (fill, ink) = paint(p, kind, hot(&r) && ui.is_enabled());
    if fill != Color32::TRANSPARENT {
        slab(ui.painter(), rect, fill);
    }
    if kind == Kind::Secondary {
        let s = Stroke::new(WALL, p.ink);
        ui.painter().rect_stroke(rect, 0.0, s, StrokeKind::Inside);
    }
    let at = pos2(rect.left() + 15.0, rect.center().y - g.size().y / 2.0);
    ui.painter().galley(at, g, ink);
    finish(ui, &r, label);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn button(ui: &mut Ui, label: &str, kind: Kind) -> Response {
    button_sized(ui, label, kind, Vec2::ZERO)
}

/// A settings line across the whole slab: name and explanation on the left, an
/// Off and On block on the right. The whole line is the target.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> Response {
    let p = pal(ui);
    let w = ui.available_width();
    let text_w = w - 104.0;
    let title = ui.painter().layout(label.into(), semi(16.0), p.ink, text_w);
    let sub = (!hint.is_empty()).then(|| {
        ui.painter()
            .layout(hint.into(), FontId::proportional(14.0), p.muted, text_w)
    });
    let h = title.size().y + sub.as_ref().map_or(0.0, |s| s.size().y + 2.0);
    let (rect, mut r) = ui.allocate_exact_size(vec2(w, h.max(32.0) + 20.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    row_line(ui, rect);
    let top = rect.center().y - h / 2.0;
    let th = title.size().y;
    ui.painter().galley(pos2(rect.left(), top), title, p.ink);
    if let Some(s) = sub {
        ui.painter()
            .galley(pos2(rect.left(), top + th + 2.0), s, p.muted);
    }
    let shell =
        Rect::from_center_size(pos2(rect.right() - 44.0, rect.center().y), vec2(88.0, 32.0));
    off_on(ui, shell, *on, r.hovered());
    focus_ring(ui, &r, shell.expand(WALL));
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r
}

/// Two blocks, Off and On, with the one that holds painted.
fn off_on(ui: &Ui, shell: Rect, on: bool, hovered: bool) {
    let p = pal(ui);
    let (left, right) = shell.split_left_right_at_fraction(0.5);
    let (side, fill, ink) = if on {
        (right, COBALT, Color32::WHITE)
    } else {
        (left, p.ink, p.on_ink)
    };
    slab(ui.painter(), side, fill);
    let line = Stroke::new(if hovered { WALL + 2.0 } else { WALL }, p.ink);
    ui.painter()
        .rect_stroke(shell, 0.0, line, StrokeKind::Inside);
    for (half, word, set) in [(left, "Off", !on), (right, "On", on)] {
        ui.painter().text(
            half.center(),
            Align2::CENTER_CENTER,
            word,
            semi(13.5),
            if set { ink } else { p.muted },
        );
    }
}

/// A switch that sits in a bar: its name, then Off and On.
pub fn bar_switch(ui: &mut Ui, bar: &mut Rect, on: &mut bool, label: &str) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(label.into(), semi(14.5), pal(ui).ink);
    let w = 14.0 + g.size().x + 10.0 + 76.0 + 10.0;
    let rect = Rect::from_min_size(bar.min, vec2(w, bar.height()));
    bar.min.x += w;
    let mut r = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let at = pos2(rect.left() + 14.0, rect.center().y - g.size().y / 2.0);
    let shell = Rect::from_min_size(
        pos2(at.x + g.size().x + 10.0, rect.center().y - 14.0),
        vec2(76.0, 28.0),
    );
    ui.painter().galley(at, g, pal(ui).ink);
    off_on(ui, shell, *on, r.hovered());
    focus_ring(ui, &r, shell.expand(WALL));
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, label));
    r
}

/// The line under a row, from edge to edge of the slab it is on.
fn row_line(ui: &Ui, rect: Rect) {
    let y = rect.bottom();
    ui.painter().rect_filled(
        Rect::from_x_y_ranges(rect.left() - PAD..=rect.right() + PAD, y - 2.0..=y),
        0.0,
        pal(ui).ink,
    );
}

/// Two to four short choices side by side, sharing their walls.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    let p = pal(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(-WALL, 6.0);
        for (v, label) in options {
            let on = *value == *v;
            let g = ui
                .painter()
                .layout_no_wrap((*label).into(), semi(14.5), Color32::PLACEHOLDER);
            let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 38.0), Sense::click());
            let (fill, ink) = match (on, hot(&r)) {
                (true, _) => (COBALT, Color32::WHITE),
                (_, true) => (p.ink, p.on_ink),
                _ => (Color32::TRANSPARENT, p.ink),
            };
            if fill != Color32::TRANSPARENT {
                slab(ui.painter(), rect, fill);
            }
            let s = Stroke::new(WALL, p.ink);
            ui.painter().rect_stroke(rect, 0.0, s, StrokeKind::Inside);
            ui.painter().galley(rect.center() - g.size() / 2.0, g, ink);
            focus_ring(ui, &r, rect);
            r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, *label));
            if r.clicked() {
                *value = *v;
            }
        }
    });
}

/// One of a list of choices, with an explanation under it. The chosen one is
/// painted from edge to edge.
pub fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, label: &str, hint: &str) {
    let p = pal(ui);
    let on = *value == this;
    let w = ui.available_width();
    let lay = |s: &str, f: FontId| ui.painter().layout(s.into(), f, Color32::PLACEHOLDER, w);
    let a = lay(label, semi(16.0));
    let b = lay(hint, FontId::proportional(14.0));
    let under = if hint.is_empty() {
        0.0
    } else {
        b.size().y + 2.0
    };
    let (rect, r) = ui.allocate_exact_size(vec2(w, a.size().y + under + 22.0), Sense::click());
    let (fill, ink, soft) = match (on, hot(&r)) {
        (true, _) => (COBALT, Color32::WHITE, Color32::WHITE),
        (_, true) => (p.ink, p.on_ink, p.on_ink),
        _ => (Color32::TRANSPARENT, p.ink, p.muted),
    };
    let edge = rect.expand2(vec2(PAD, 0.0));
    if fill != Color32::TRANSPARENT {
        slab(ui.painter(), edge, fill);
    }
    row_line(ui, rect);
    let (x, y, ah) = (rect.left(), rect.top() + 10.0, a.size().y);
    ui.painter().galley(pos2(x, y), a, ink);
    if !hint.is_empty() {
        ui.painter().galley(pos2(x, y + ah + 2.0), b, soft);
    }
    focus_ring(ui, &r, edge);
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label));
    if r.clicked() {
        *value = this;
    }
}

/// A group of settings under a big title, right on the wall.
pub fn group<R>(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal(ui);
    ui.add_space(14.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let head = ui
        .add(
            egui::Label::new(RichText::new(title).font(display(27.0)).color(p.ink))
                .selectable(false),
        )
        .rect;
    ui.add_space(9.0);
    let line = Rect::from_min_size(
        pos2(head.left(), ui.cursor().top() - WALL),
        vec2(ui.available_width(), WALL),
    );
    ui.painter()
        .rect_filled(line.expand2(vec2(PAD, 0.0)), 0.0, p.ink);
    ui.spacing_mut().item_spacing.y = 0.0;
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui)
        })
        .inner;
    ui.add_space(10.0);
    r
}

/// Loose content (fields, notes, buttons) inside a group.
pub fn loose<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(12.0);
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        })
        .inner;
    ui.add_space(12.0);
    r
}

/// Something in a list, with what can be done to it at the right. True when
/// that was pressed.
pub fn entry(ui: &mut Ui, title: &str, sub: &str, action: &str) -> bool {
    let p = pal(ui);
    let h = if sub.is_empty() { 48.0 } else { 62.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    row_line(ui, rect);
    let mut bar = Rect::from_min_max(rect.min, pos2(rect.right() + PAD, rect.bottom() - 2.0));
    let hit = ui
        .push_id((title, sub), |ui| {
            cell(ui, &mut bar, action, Kind::Secondary, semi(14.5)).clicked()
        })
        .inner;
    let one_line = |text: &str, font: FontId, ink: Color32| {
        let mut j = LayoutJob::simple_singleline(text.into(), font, ink);
        j.wrap = egui::text::TextWrapping::truncate_at_width(bar.width() - 10.0);
        ui.painter().layout_job(j)
    };
    let a = one_line(title, semi(15.5), p.ink);
    let b = one_line(sub, FontId::proportional(14.0), p.muted);
    let ah = a.size().y;
    let all = if sub.is_empty() { ah } else { ah + b.size().y };
    let top = rect.center().y - all / 2.0;
    let seen = ui.interact(
        bar,
        ui.scope_id().with((title, sub, "text")),
        Sense::hover(),
    );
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
    ui.add_space(4.0);
    ui.label(RichText::new(label).font(semi(15.0)));
}

pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(14.0).color(pal(ui).muted));
}

/// A line of news: good, needs attention, or bad.
pub fn message(ui: &mut Ui, ink: Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).font(semi(14.5)).color(ink)).wrap());
}

/// Something went wrong: a red slab from edge to edge of `ui`.
pub fn alert(ui: &mut Ui, text: &str) {
    alert_with(ui, text, None);
}

/// The same with something to press at its right. True when pressed.
pub fn alert_with(ui: &mut Ui, text: &str, action: Option<&str>) -> bool {
    let side = action.map_or(0.0, |a| cell_width(ui, a, semi(15.0)) + WALL);
    let w = ui.available_width();
    let g = ui
        .painter()
        .layout(text.into(), semi(15.0), INK, w - side - 2.0 * PAD);
    let (rect, _) = ui.allocate_exact_size(vec2(w, g.size().y + 26.0), Sense::hover());
    slab(ui.painter(), rect, CORAL);
    words(ui, rect.min + vec2(PAD, 13.0), g, INK);
    let mut bar = rect;
    action.is_some_and(|a| button_in(ui, &mut bar, a))
}

/// A cell at the end of a painted strip. True when pressed.
pub fn button_in(ui: &mut Ui, bar: &mut Rect, label: &str) -> bool {
    let w = cell_width(ui, label, semi(15.0));
    let rect = bar.with_min_x(bar.right() - w);
    bar.max.x -= w;
    let r = block(ui, rect, label, Kind::Danger, semi(15.0));
    let edge = Rect::from_min_size(rect.min, vec2(WALL, rect.height()));
    ui.painter().rect_filled(edge, 0.0, INK);
    r.clicked()
}

/// A one-line slot as wide as the space allows.
pub fn text_box(s: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(s)
        .margin(Margin::symmetric(12, 9))
        .align(Align2::LEFT_CENTER)
        .desired_width(f32::INFINITY)
}

/// A slab that rises over the lower part of the window and holds it until
/// answered. Returns what `body` gives, and whether to close it.
pub fn rise<R>(
    ctx: &egui::Context,
    name: &str,
    color: Color32,
    height: Option<f32>,
    body: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let id = egui::Id::unique(name);
    let win = ctx.content_rect();
    // Concrete drops into place: fast, then a dead stop.
    let since = ctx.data(|d| d.get_temp::<(u64, f64)>(id));
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let from = match since {
        Some((last, t)) if last + 2 >= pass => t,
        _ => now,
    };
    ctx.data_mut(|d| d.insert_temp(id, (pass, from)));
    let t = ((now - from) / 0.14).min(1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    let seen = ctx
        .data(|d| d.get_temp::<f32>(id.with("h")))
        .unwrap_or(win.height() * 0.5);
    let area = egui::Modal::default_area(id)
        .anchor(Align2::LEFT_BOTTOM, vec2(0.0, seen * (1.0 - t * t)))
        .constrain(false);
    let r = egui::Modal::new(id)
        .area(area)
        .frame(Frame::NONE)
        .backdrop_color(INK.gamma_multiply(0.55))
        .show(ctx, |ui| {
            ui.set_width(win.width());
            if let Some(h) = height {
                ui.set_min_height(h);
            }
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let back = ui.painter().add(egui::Shape::Noop);
            let line = ui.painter().add(egui::Shape::Noop);
            let out = body(ui);
            let rect = ui.min_rect();
            let m = slab_shape(ui.ctx(), rect, color);
            ui.painter().set(back, m);
            let top = Rect::from_min_size(rect.min, vec2(rect.width(), WALL));
            let line_ink = if color == pal(ui).bg {
                pal(ui).ink
            } else {
                INK
            };
            ui.painter()
                .set(line, egui::Shape::rect_filled(top, 0.0, line_ink));
            out
        });
    ctx.data_mut(|d| d.insert_temp(id.with("h"), r.response.rect.height()));
    r
}

/// Two answers side by side, each half of the slab. True = the right one.
/// `ink` is the text colour of the paint they sit on.
pub fn two_answers(ui: &mut Ui, ink: Color32, no: &str, yes: &str, height: f32) -> Option<bool> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let top = Rect::from_min_size(rect.min, vec2(rect.width(), WALL));
    let below = Rect::from_min_max(pos2(rect.left(), top.bottom()), rect.max);
    ui.painter().rect_filled(top, 0.0, INK);
    let (a, b) = below.split_left_right_at_fraction(0.5);
    let mut out = None;
    let long = [no, yes].map(|w| {
        let g = ui.painter().layout_no_wrap(w.into(), display(100.0), INK);
        g.size().x
    });
    let fits = (a.width() - 2.0 * PAD) / long[0].max(long[1]) * 100.0;
    let size = (height * 0.36).min(fits).clamp(12.0, 34.0).floor();
    for (rect, word, solid) in [(a, no, false), (b, yes, true)] {
        let r = ui.interact(rect, ui.scope_id().with(word), Sense::click());
        let over = hot(&r);
        let word_ink = if solid {
            ui.painter()
                .rect_filled(rect, 0.0, if over { Color32::BLACK } else { INK });
            Color32::WHITE
        } else {
            if over {
                ui.painter()
                    .rect_filled(rect, 0.0, INK.gamma_multiply(0.16));
            }
            ink
        };
        if over {
            // The foot of the button you are about to press.
            let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 10.0), rect.max);
            ui.painter().rect_filled(foot, 0.0, word_ink);
        }
        ui.painter().text(
            rect.left_center() + vec2(PAD, 0.0),
            Align2::LEFT_CENTER,
            word,
            display(size),
            word_ink,
        );
        focus_ring(ui, &r, rect);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, word));
        if r.clicked() {
            out = Some(solid);
        }
    }
    out
}

// ------------------------------------------------------------ the line

/// Left edge of the painted line that ties a request to what came of it.
const LINE: f32 = 18.0;
const LINE_W: f32 = 14.0;
/// Text beside the line starts here.
pub const BESIDE: f32 = 58.0;
/// Stations on the line.
const STOP: f32 = 26.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Running,
    Ok,
    Failed,
    Denied,
}

impl Step {
    pub fn word(self) -> &'static str {
        match self {
            Step::Running => "Working",
            Step::Ok => "Done",
            Step::Failed => "Failed",
            Step::Denied => "Denied",
        }
    }
}

pub fn line_shape(left: f32, y: egui::Rangef) -> egui::Shape {
    let x = left + LINE;
    egui::Shape::rect_filled(Rect::from_x_y_ranges(x..=x + LINE_W, y), 0.0, COBALT)
}

pub fn line(painter: &Painter, left: f32, y: egui::Rangef) {
    painter.add(line_shape(left, y));
}

/// A station at height `y`. Done is solid; running blinks; one that failed or
/// was refused is a red barrier across the line.
pub fn stop(ui: &Ui, left: f32, y: f32, s: Step) {
    let c = pos2(left + LINE + LINE_W / 2.0, y);
    let r = Rect::from_center_size(c, Vec2::splat(STOP));
    let paint = ui.painter();
    match s {
        Step::Ok => {
            paint.rect_filled(r, 0.0, COBALT);
        }
        Step::Running => {
            paint.rect_filled(r, 0.0, COBALT);
            if ui.input(|i| i.time) % 0.8 < 0.4 {
                paint.rect_filled(r.shrink(6.0), 0.0, Color32::WHITE);
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        Step::Failed | Step::Denied => {
            let bar = Rect::from_center_size(c, vec2(STOP + 14.0, 14.0));
            paint.rect_filled(bar.expand(WALL), 0.0, INK);
            paint.rect_filled(bar, 0.0, CORAL);
        }
    }
}

/// The end of the line, beside the first words of the answer that starts at
/// `top`: a foot, where the job is finished.
pub fn terminus(painter: &Painter, left: f32, top: f32) {
    let y = top + 32.0;
    line(painter, left, egui::Rangef::new(top, y));
    let x = left + LINE + LINE_W / 2.0;
    let foot = Rect::from_center_size(pos2(x, y), vec2(STOP + 6.0, 10.0));
    painter.rect_filled(foot, 0.0, COBALT);
}

/// Work in progress: a block rolls the line on, again and again.
pub fn roller(ui: &mut Ui, word: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::hover());
    let left = rect.left();
    let t = (ui.input(|i| i.time) / 0.9).fract() as f32;
    // Out fast, a short rest at the end.
    let out = (t / 0.7).min(1.0);
    let y = rect.top() + 14.0 + (1.0 - (1.0 - out).powi(3)) * 52.0;
    line(ui.painter(), left, egui::Rangef::new(rect.top(), y));
    let c = pos2(left + LINE + LINE_W / 2.0, y);
    let block = Rect::from_center_size(c, vec2(STOP + 10.0, 16.0));
    ui.painter().rect_filled(block, 0.0, pal(ui).ink);
    ui.painter().text(
        pos2(left + BESIDE, rect.top() + 26.0),
        Align2::LEFT_CENTER,
        word,
        semi(15.0),
        pal(ui).muted,
    );
    ui.ctx().request_repaint();
}

/// One thing that was done, as a stop on the line. Returns the whole row; click
/// it to open or close it when `open` is given.
pub fn step_row(
    ui: &mut Ui,
    summary: &str,
    risky: bool,
    s: Step,
    open: Option<bool>,
    height: f32,
) -> Response {
    let p = pal(ui);
    let sense = if open.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    let over = open.is_some() && (hot(&r) || r.has_focus());
    let ink = if over { p.on_ink } else { p.ink };
    if over {
        slab(ui.painter(), rect.with_min_x(rect.left() + 48.0), p.ink);
    }
    ui.painter().rect_filled(
        Rect::from_x_y_ranges(rect.x_range(), rect.bottom() - 2.0..=rect.bottom()),
        0.0,
        p.ink,
    );
    line(ui.painter(), rect.left(), rect.y_range());
    stop(ui, rect.left(), rect.center().y, s);
    let mut right = rect.right() - PAD;
    let word = match open {
        Some(true) => format!("{} \u{2212}", s.word()),
        Some(false) => format!("{} +", s.word()),
        None => s.word().to_string(),
    };
    let y = rect.center().y;
    let font = semi(13.5);
    let faint = if over { p.on_ink } else { p.muted };
    right = ui
        .painter()
        .text(
            pos2(right, y),
            Align2::RIGHT_CENTER,
            word,
            font.clone(),
            faint,
        )
        .left()
        - 12.0;
    if risky {
        let g = ui.painter().layout_no_wrap("Risky".into(), font, INK);
        let tag = Rect::from_min_max(
            pos2(right - g.size().x - 14.0, y - 12.0),
            pos2(right, y + 12.0),
        );
        slab(ui.painter(), tag, CORAL);
        ui.painter().galley(tag.center() - g.size() / 2.0, g, INK);
        right = tag.left() - 12.0;
    }
    let left = rect.left() + BESIDE;
    let mut j = LayoutJob::simple_singleline(summary.into(), semi(15.0), ink);
    j.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(20.0));
    let g = ui.painter().layout_job(j);
    ui.painter()
        .galley(pos2(left, y - g.size().y / 2.0), g, ink);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, summary));
    r
}

/// Lay `body` out beside the line, no wider than is good to read.
pub fn beside<R>(ui: &mut Ui, y: (i8, i8), body: impl FnOnce(&mut Ui) -> R) -> (R, Rect) {
    const READ: f32 = 700.0;
    let r = Frame::new()
        .inner_margin(Margin {
            left: BESIDE as i8,
            right: PAD as i8,
            top: y.0,
            bottom: y.1,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(READ));
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        });
    (r.inner, r.response.rect.with_max_x(ui.max_rect().right()))
}

/// How far a slab has come down since it was first seen, 0 to 1. Fast, then a
/// dead stop.
pub fn landing(ui: &Ui, id: egui::Id) -> f32 {
    let now = ui.input(|i| i.time);
    let from = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    let t = ((now - from) / 0.14).min(1.0) as f32;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    t * t
}

/// Text that can be selected, at a fixed place, on paint.
pub fn words(ui: &mut Ui, at: egui::Pos2, g: Arc<Galley>, color: Color32) {
    ui.scope(|ui| {
        ui.visuals_mut().override_text_color = Some(color);
        if color == Color32::WHITE {
            ui.visuals_mut().selection.bg_fill = INK;
        }
        let rect = Rect::from_min_size(at, g.size());
        ui.put(
            rect,
            egui::Label::new(g)
                .halign(egui::Align::Min)
                .selectable(true),
        );
    });
}

//! The logo, in the sizes that are drawn for each place. The .exe gets its own
//! from `assets/logo/winassist.ico`, see build.rs. New files come in with
//! tools/icon/build.py.

#[cfg(windows)]
pub const TRAY: &[u8] = include_bytes!("../assets/logo/32.png");
pub const WINDOW: &[u8] = include_bytes!("../assets/logo/256.png");
/// The block at the top of the window, for normal and for dense screens.
pub const HEAD: [&[u8]; 2] = [
    include_bytes!("../assets/logo/43.png"),
    include_bytes!("../assets/logo/86.png"),
];

/// Width, height and RGBA pixels of one of these pictures.
pub fn pixels(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let i = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("bundled picture")
        .into_rgba8();
    (i.width(), i.height(), i.into_raw())
}

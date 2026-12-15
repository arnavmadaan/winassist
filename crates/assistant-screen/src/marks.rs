//! Screenshot encoding and set-of-marks.
//!
//! [`encode`] downscales a raw window capture to ≤ 1280 px on the long side,
//! optionally draws a numbered box on every interactable element (label `14`
//! means ref `e14`), and encodes JPEG q80. Pure `image` code, unit-tested.

use assistant_core::screen::{NodeRef, RawCapture, Rect, Screenshot};
use image::{ImageBuffer, Rgb, RgbImage, imageops};

#[derive(Debug, Clone, Copy)]
pub struct ShotOpts {
    pub max_side: u32,
    pub quality: u8,
}

impl Default for ShotOpts {
    fn default() -> Self {
        Self {
            max_side: 1280,
            quality: 80,
        }
    }
}

/// Box colors, cycled. Saturated so they read on light and dark UIs.
const COLORS: [[u8; 3]; 6] = [
    [230, 25, 75],
    [0, 130, 200],
    [245, 130, 48],
    [60, 180, 75],
    [145, 30, 180],
    [0, 128, 128],
];

/// 3×5 bitmap digits, one row per u8 (low 3 bits, MSB = left).
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
const GLYPH_SCALE: u32 = 2;

/// Downscale, mark, encode. `marks` are element refs with their screen rects.
pub fn encode(
    cap: &RawCapture,
    marks: &[(NodeRef, Rect)],
    opts: ShotOpts,
) -> Result<Screenshot, String> {
    let (w, h) = (cap.width, cap.height);
    if w == 0 || h == 0 || cap.rgba.len() < (w * h * 4) as usize {
        return Err("empty capture".into());
    }
    let rgb: RgbImage = ImageBuffer::from_fn(w, h, |x, y| {
        let i = ((y * w + x) * 4) as usize;
        Rgb([cap.rgba[i], cap.rgba[i + 1], cap.rgba[i + 2]])
    });
    let long = w.max(h);
    let (img, scale) = if long > opts.max_side {
        let s = opts.max_side as f64 / long as f64;
        let nw = ((w as f64 * s).round() as u32).max(1);
        let nh = ((h as f64 * s).round() as u32).max(1);
        (
            imageops::resize(&rgb, nw, nh, imageops::FilterType::Triangle),
            s,
        )
    } else {
        (rgb, 1.0)
    };
    let mut img = img;
    for (i, (r, rect)) in marks.iter().enumerate() {
        let local = Rect::new(
            ((rect.x - cap.window_rect.x) as f64 * scale).round() as i32,
            ((rect.y - cap.window_rect.y) as f64 * scale).round() as i32,
            (rect.w as f64 * scale).round() as i32,
            (rect.h as f64 * scale).round() as i32,
        );
        let label = r.index().map(|n| n.to_string()).unwrap_or_default();
        draw_mark(&mut img, local, &label, COLORS[i % COLORS.len()]);
    }
    let mut jpeg = vec![];
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, opts.quality);
    img.write_with_encoder(enc).map_err(|e| e.to_string())?;
    Ok(Screenshot {
        jpeg,
        width: img.width(),
        height: img.height(),
        scale_milli: (scale * 1000.0).round() as u32,
        window_rect: cap.window_rect,
    })
}

/// Draw a 2-px box and a filled label tag. Everything is clipped to the image.
pub fn draw_mark(img: &mut RgbImage, r: Rect, label: &str, color: [u8; 3]) {
    let bounds = Rect::new(0, 0, img.width() as i32, img.height() as i32);
    let r = r.intersect(&bounds);
    if r.is_empty() {
        return;
    }
    let c = Rgb(color);
    for t in 0..2 {
        hline(img, r.x, r.right() - 1, r.y + t, c);
        hline(img, r.x, r.right() - 1, r.bottom() - 1 - t, c);
        vline(img, r.x + t, r.y, r.bottom() - 1, c);
        vline(img, r.right() - 1 - t, r.y, r.bottom() - 1, c);
    }
    if label.is_empty() {
        return;
    }
    let gw = 3 * GLYPH_SCALE as i32;
    let gh = 5 * GLYPH_SCALE as i32;
    let tag_w = label.len() as i32 * (gw + 2) + 3;
    let tag_h = gh + 4;
    // Tag sits on the top-left corner, inside the image.
    let tx = r.x.clamp(0, (bounds.w - tag_w).max(0));
    let ty = r.y.clamp(0, (bounds.h - tag_h).max(0));
    for y in ty..(ty + tag_h).min(bounds.h) {
        hline(img, tx, (tx + tag_w - 1).min(bounds.w - 1), y, c);
    }
    let white = Rgb([255, 255, 255]);
    for (i, ch) in label.chars().enumerate() {
        let Some(d) = ch.to_digit(10) else { continue };
        let gx = tx + 2 + i as i32 * (gw + 2);
        for (row, bits) in DIGITS[d as usize].iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    for dy in 0..GLYPH_SCALE as i32 {
                        for dx in 0..GLYPH_SCALE as i32 {
                            put(
                                img,
                                gx + col * GLYPH_SCALE as i32 + dx,
                                ty + 2 + row as i32 * GLYPH_SCALE as i32 + dy,
                                white,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn put(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, c);
    }
}
fn hline(img: &mut RgbImage, x0: i32, x1: i32, y: i32, c: Rgb<u8>) {
    for x in x0..=x1 {
        put(img, x, y, c);
    }
}
fn vline(img: &mut RgbImage, x: i32, y0: i32, y1: i32, c: Rgb<u8>) {
    for y in y0..=y1 {
        put(img, x, y, c);
    }
}

/// A rough "is this frame blank?" check (all black or all one color), used to
/// detect apps that `PrintWindow` can't capture.
pub fn looks_blank(rgba: &[u8]) -> bool {
    if rgba.len() < 4 {
        return true;
    }
    let first = &rgba[..3];
    rgba.as_chunks::<4>()
        .0
        .iter()
        .step_by(97)
        .all(|p| &p[..3] == first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(w: u32, h: u32) -> RawCapture {
        RawCapture {
            width: w,
            height: h,
            rgba: vec![200; (w * h * 4) as usize],
            window_rect: Rect::new(100, 100, w as i32, h as i32),
        }
    }

    #[test]
    fn downscales_and_maps_back() {
        let s = encode(&cap(2560, 1440), &[], ShotOpts::default()).unwrap();
        assert_eq!((s.width, s.height), (1280, 720));
        assert_eq!(s.scale_milli, 500);
        assert_eq!(s.to_screen(640, 360), (100 + 1280, 100 + 720));
        assert_eq!(&s.jpeg[..2], &[0xFF, 0xD8]);
        let small = encode(&cap(300, 200), &[], ShotOpts::default()).unwrap();
        assert_eq!(
            (small.width, small.height, small.scale_milli),
            (300, 200, 1000)
        );
    }

    #[test]
    fn marks_stay_in_bounds() {
        let mut img = RgbImage::new(50, 40);
        // Partly and fully outside, and a label wider than the image.
        draw_mark(&mut img, Rect::new(-20, -20, 40, 40), "123", [255, 0, 0]);
        draw_mark(&mut img, Rect::new(45, 35, 40, 40), "99999999", [0, 255, 0]);
        draw_mark(&mut img, Rect::new(500, 500, 10, 10), "1", [0, 0, 255]);
        assert_eq!(img.get_pixel(0, 0), &Rgb([255, 0, 0]));
        assert!(img.pixels().any(|p| p == &Rgb([0, 255, 0])));
        let s = encode(
            &cap(200, 100),
            &[(NodeRef::new(14), Rect::new(90, 90, 300, 300))],
            ShotOpts::default(),
        )
        .unwrap();
        assert_eq!((s.width, s.height), (200, 100));
    }

    #[test]
    fn blank_detection() {
        assert!(looks_blank(&[0; 400]));
        let mut v = vec![0u8; 4000];
        v[4 * 97 * 3] = 255;
        assert!(!looks_blank(&v));
        assert!(encode(&cap(0, 0), &[], ShotOpts::default()).is_err());
    }
}

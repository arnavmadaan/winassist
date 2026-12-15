//! The app icon, drawn in code so there are no binary assets in the repo.

pub const SIZE: u32 = 64;

/// RGBA pixels: a blue rounded badge with a white spark.
pub fn rgba() -> Vec<u8> {
    let n = SIZE as f32;
    let mut px = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (fx, fy) = (x as f32 + 0.5 - n / 2.0, y as f32 + 0.5 - n / 2.0);
            let r = (fx * fx + fy * fy).sqrt();
            let inside = r < n / 2.0 - 1.0;
            // four-point star
            let star = fx.abs().powf(0.6) + fy.abs().powf(0.6) < (n * 0.22).powf(0.6);
            let (cr, cg, cb, a) = if !inside {
                (0, 0, 0, 0)
            } else if star {
                (255, 255, 255, 255)
            } else {
                (37, 99, 235, 255)
            };
            px.extend_from_slice(&[cr, cg, cb, a]);
        }
    }
    px
}

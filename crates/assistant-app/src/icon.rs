//! The app icon, drawn in code so there are no binary assets in the repo.

pub const SIZE: u32 = 64;

/// RGBA pixels: a round-cornered blue tile with a white four-point star.
pub fn rgba() -> Vec<u8> {
    draw(SIZE)
}

/// The icon at `size` pixels square, with smooth edges.
pub fn draw(size: u32) -> Vec<u8> {
    // Samples per pixel, each way.
    const S: u32 = 4;
    let half = size as f32 / 2.0;
    // Position inside the icon, -1 to 1 from its centre.
    let at = |p: u32, sub: u32| ((p as f32 + (sub as f32 + 0.5) / S as f32) / half - 1.0).abs();
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut star, mut tile) = (0, 0);
            for (i, j) in (0..S).flat_map(|i| (0..S).map(move |j| (i, j))) {
                let (u, v) = (at(x, i), at(y, j));
                star += (u.powf(0.6) + v.powf(0.6) < 0.76f32.powf(0.6)) as u32;
                // Corners with a radius of 0.46.
                let (cx, cy) = ((u - 0.54).max(0.0), (v - 0.54).max(0.0));
                tile += (cx.hypot(cy) < 0.46) as u32;
            }
            let n = (S * S) as f32;
            let w = star as f32 / n;
            let mix = |c: f32| (c + (255.0 - c) * w).round() as u8;
            let alpha = (tile as f32 / n * 255.0).round() as u8;
            px.extend_from_slice(&[mix(35.0), mix(71.0), 255, alpha]);
        }
    }
    px
}

//! A moving test pattern used as the screen source where real capture is not
//! available (Linux dev/CI), so the phone viewer can be exercised end to end.

use crate::protocol::MonitorInfo;
use crate::server::ScreenSource;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Default)]
pub struct TestPattern {
    tick: AtomicU32,
}

impl ScreenSource for TestPattern {
    /// Two pretend monitors, so switching can be tried.
    fn monitors(&self) -> Vec<MonitorInfo> {
        [true, false]
            .map(|primary| MonitorInfo {
                w: 960,
                h: 540,
                primary,
            })
            .to_vec()
    }
    fn capture(&self, monitor: usize, max_width: u32) -> Result<(Vec<u8>, u32, u32), String> {
        let t = self.tick.fetch_add(1, Ordering::Relaxed);
        let w = max_width.min(960);
        let h = w * 9 / 16;
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            let bar = (x * 8 / w) as u8;
            let moving = ((x + t * 12) / 40 + y / 40).is_multiple_of(2);
            let base = [bar * 32, 255 - bar * 32, (y * 255 / h) as u8];
            let base = if monitor == 1 { [base[2]; 3] } else { base };
            if moving {
                image::Rgb(base)
            } else {
                image::Rgb(base.map(|c| c / 2))
            }
        });
        encode_jpeg(&img, 70).map(|j| (j, w, h))
    }
}

pub fn encode_jpeg(img: &image::RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(img)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn produces_jpeg() {
        let (j, w, h) = TestPattern::default().capture(0, 640).unwrap();
        assert_eq!((w, h), (640, 360));
        assert_eq!(&j[..2], &[0xFF, 0xD8]);
    }
}

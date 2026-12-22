//! Gives winassist.exe its icon and version details (Explorer's Properties >
//! Details), which code-signing services and the update test check.

#[path = "src/icon.rs"]
mod icon;

/// A one-image .ico file from the RGBA icon (32-bit BMP inside).
fn ico() -> Vec<u8> {
    let (n, rgba) = (icon::SIZE, icon::rgba());
    let mask_row = n.div_ceil(32) * 4;
    let image = 40 + n * n * 4 + mask_row * n;
    let mut o: Vec<u8> = vec![0, 0, 1, 0, 1, 0, n as u8, n as u8, 0, 0, 1, 0, 32, 0];
    o.extend(image.to_le_bytes());
    o.extend(22u32.to_le_bytes());
    // BITMAPINFOHEADER; the height covers the image and the mask.
    for v in [40, n, n * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0u32] {
        o.extend(v.to_le_bytes());
    }
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            o.extend([rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    o.resize(22 + image as usize, 0);
    o
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=WINASSIST_BUILD_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let path = dir.join("winassist.ico");
    std::fs::write(&path, ico()).unwrap();
    let version = std::env::var("WINASSIST_BUILD_VERSION")
        .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap());
    let mut numbers = version.split(['.', '-', '+']).map(|p| p.parse::<u64>());
    let mut next = || numbers.next().and_then(Result::ok).unwrap_or(0);
    let packed = next() << 48 | next() << 32 | next() << 16;
    winresource::WindowsResource::new()
        .set_icon(path.to_str().unwrap())
        .set("ProductName", "WinAssist")
        .set("FileDescription", "WinAssist")
        .set("CompanyName", "WinAssist")
        .set("OriginalFilename", "winassist.exe")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed)
        .set_version_info(winresource::VersionInfo::FILEVERSION, packed)
        .compile()
        .unwrap();
}

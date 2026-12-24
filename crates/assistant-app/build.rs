//! Gives winassist.exe its icon and version details (Explorer's Properties >
//! Details), which code-signing services and the update test check.

fn main() {
    println!("cargo:rerun-if-changed=assets/logo/winassist.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=WINASSIST_BUILD_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("WINASSIST_BUILD_VERSION")
        .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap());
    let mut numbers = version.split(['.', '-', '+']).map(|p| p.parse::<u64>());
    let mut next = || numbers.next().and_then(Result::ok).unwrap_or(0);
    let packed = next() << 48 | next() << 32 | next() << 16;
    winresource::WindowsResource::new()
        .set_icon("assets/logo/winassist.ico")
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

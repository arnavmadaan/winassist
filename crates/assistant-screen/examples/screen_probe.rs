//! Prints what WinAssist's screen layer sees in the foreground window.
//!
//! ```text
//! cargo run -p assistant-screen --example screen_probe            # after 3 s
//! cargo run -p assistant-screen --example screen_probe -- 0 out   # now; save screenshot.jpg + outline.txt to out/
//! ```

#[tokio::main]
async fn main() {
    #[cfg(windows)]
    {
        use assistant_screen::outline::{OutlineOpts, render};
        use assistant_screen::*;
        let args: Vec<String> = std::env::args().collect();
        let delay: u64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(3);
        let out = args.get(2).map(std::path::PathBuf::from);
        println!("Switch to the window to inspect… ({delay} s)");
        tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
        let b = platform_backend(Default::default()).expect("UI Automation backend");
        let w = match b.foreground().await {
            Ok(w) => w,
            Err(e) => {
                eprintln!("foreground: {e}");
                std::process::exit(1);
            }
        };
        println!("{}", serde_json::to_string_pretty(&w).unwrap());
        let t = std::time::Instant::now();
        match b
            .capture_context(
                w.hwnd,
                CaptureOpts {
                    clipboard_fallback: false,
                    ..Default::default()
                },
            )
            .await
        {
            Ok(c) => {
                println!(
                    "context ({} ms): {}",
                    t.elapsed().as_millis(),
                    serde_json::to_string_pretty(&c).unwrap()
                );
                match &c.selection {
                    Some(s) => println!(
                        "selection: {:?} editable={} whole={} {:?}",
                        s.source, s.editable, s.whole_value, s.text
                    ),
                    None => println!("selection: none"),
                }
            }
            Err(e) => println!("context: {e}"),
        }
        let t = std::time::Instant::now();
        match b.snapshot(w.hwnd, SnapshotOpts::default()).await {
            Ok(s) => {
                let text = render(&s, OutlineOpts::default());
                println!(
                    "snapshot: {} nodes in {} ms\n{text}",
                    s.node_count,
                    t.elapsed().as_millis()
                );
                if let Some(dir) = &out {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = std::fs::write(dir.join("outline.txt"), &text);
                }
            }
            Err(e) => println!("snapshot: {e}"),
        }
        let t = std::time::Instant::now();
        match b.capture(w.hwnd).await {
            Ok(c) => {
                let shot = marks::encode(&c, &[], marks::ShotOpts::default()).unwrap();
                println!(
                    "screenshot: {}x{} in {} ms",
                    shot.width,
                    shot.height,
                    t.elapsed().as_millis()
                );
                if let Some(dir) = &out {
                    let _ = std::fs::write(dir.join("screenshot.jpg"), &shot.jpeg);
                }
            }
            Err(e) => println!("screenshot: {e}"),
        }
    }
    #[cfg(not(windows))]
    println!("screen_probe needs Windows (UI Automation).");
}

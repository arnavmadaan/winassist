//! WinAssist: a fast, LLM-driven assistant for Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod autostart;
#[cfg(windows)]
mod hotkey;
mod icon;
mod instance;
mod markdown;
mod notify;
mod overlay;
mod phone_sky;
mod release_ui;
mod remote;
mod secrets;
mod theme;
#[cfg(windows)]
mod tray;
mod ui;
mod updater;
mod voice;
mod worker;

use assistant_core::config::{Config, app_dir};
use assistant_tools::alarms::AlarmStore;
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Bring the window to the front (also from the tray).
pub fn tray_show(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

fn init_logging(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("winassist.log"));
    let filter = tracing_subscriber::EnvFilter::try_from_env("WINASSIST_LOG")
        .unwrap_or_else(|_| "info".into());
    match file {
        Ok(f) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .init(),
        Err(_) => tracing_subscriber::fmt().with_env_filter(filter).init(),
    }
}

/// Pick the screen backend: UI Automation on Windows, or the scripted mock
/// mail window when `WINASSIST_SCREEN_MOCK=1` (used by tests and Linux demos).
/// The second value is the window the overlay targets when the hotkey did not
/// report one (0 = none).
fn screen_backend(
    stop: Arc<AtomicBool>,
) -> (Option<Arc<dyn assistant_screen::ScreenBackend>>, u64) {
    if std::env::var("WINASSIST_SCREEN_MOCK").is_ok_and(|v| v == "1") {
        let mock = assistant_screen::mock::MockBackend::demo();
        *mock.selection.lock().unwrap() = Some(assistant_core::screen::Selection {
            text: "hey can u send me the report by tmrw, thx".into(),
            source: assistant_core::screen::SelectionSource::UiaTextPattern,
            editable: true,
            whole_value: false,
            truncated: false,
            caret_rect: None,
        });
        let hwnd = mock.window.hwnd;
        tracing::info!("screen backend: mock");
        return (Some(Arc::new(mock)), hwnd);
    }
    let backend = assistant_screen::platform_backend(stop);
    tracing::info!(available = backend.is_some(), "screen backend: platform");
    (backend, 0)
}

fn main() -> anyhow::Result<()> {
    let data_dir = app_dir();
    init_logging(&data_dir);
    // A windowed exe has no stderr, so crashes go to the log too.
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("crashed: {info}");
        print(info);
    }));
    // reqwest is built without a bundled crypto backend. We use ring because it
    // cross-compiles cleanly; see docs/DECISIONS.md (ADR-007) for the PQ trade-off.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let background = std::env::args().any(|a| a == autostart::BACKGROUND_FLAG);
    let guard = match instance::acquire() {
        instance::Instance::Primary(g) => Arc::new(g),
        instance::Instance::AlreadyRunning => {
            tracing::info!("WinAssist is already running; asked it to show its window");
            return Ok(());
        }
    };

    let mut cfg = Config::load();
    if cfg!(windows) {
        // The Run key may have been set or cleared by the installer or by hand.
        cfg.start_at_login = autostart::is_enabled();
        if cfg.start_at_login {
            let _ = autostart::sync(true); // refresh the exe path
        }
    }
    tracing::info!(provider = ?cfg.provider.kind, model = %cfg.provider.model, version = updater::VERSION, "starting WinAssist");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let alarms = AlarmStore::open(data_dir.join("alarms.json"));
    let registry = {
        let mut reg = assistant_tools::default_registry(alarms.clone());
        assistant_screen::register(&mut reg);
        Arc::new(reg)
    };
    let quitting = Arc::new(AtomicBool::new(false));
    let (remote, inbox) = remote::Remote::new(rt.handle().clone(), data_dir.clone());
    remote.apply(&cfg.remote, &cfg.provider.model);
    remote.set_tools(&registry);
    remote.set_config(&cfg, None);
    let updates = updater::Updater::new(&data_dir, cfg.updates.automatic);
    rt.spawn(updates.clone().run());
    // Debug builds only: write a pairing link to a file so automated tests can
    // pair a headless browser without clicking the QR dialog.
    #[cfg(debug_assertions)]
    if let Ok(path) = std::env::var("WINASSIST_DEV_PAIR_LINK_FILE") {
        let r = remote.clone();
        // Writes a fresh one-time link whenever the test deletes the file.
        rt.spawn(async move {
            loop {
                if !std::path::Path::new(&path).exists()
                    && let Ok(link) = r.pair_link()
                {
                    let _ = std::fs::write(&path, link);
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
        });
    }

    // The on-screen assistant ("Sky"). `stop` is shared by the stop hotkey, the
    // overlay's Stop button and the backend's typing loops.
    let stop = Arc::new(AtomicBool::new(false));
    let (screen, default_target) = screen_backend(stop.clone());

    let mut viewport = egui::ViewportBuilder::default();
    let mut height = 740.0;
    if let Some(area) = work_area() {
        // Leave room for the title bar, so the message box is never behind the
        // taskbar on a small or scaled-up screen.
        height = f32::min(height, area.height() - 48.0);
        viewport = viewport.with_position([
            area.center().x - 280.0,
            area.top() + ((area.height() - height - 40.0) / 2.0).max(0.0),
        ]);
    }
    let (width, height_px, rgba) = icon::pixels(icon::WINDOW);
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_title("WinAssist")
            .with_inner_size([560.0, height])
            .with_min_inner_size([380.0, 420.0])
            .with_visible(!background)
            .with_icon(egui::IconData {
                rgba,
                width,
                height: height_px,
            }),
        ..Default::default()
    };

    let handle = rt.handle().clone();
    // The creator closure below runs once and is then dropped, so it only gets
    // a clone: `guard` itself must live until the app exits, or the
    // single-instance mutex is released after start-up.
    let show_guard = guard.clone();
    eframe::run_native(
        "WinAssist",
        options,
        Box::new(move |cc| {
            let c = cc.egui_ctx.clone();
            let u = cc.egui_ctx.clone();
            updates.on_change(move || u.request_repaint());
            show_guard.on_show(move || tray_show(&c));
            let (ui_tx, ui_rx) = std::sync::mpsc::channel();
            let sink = worker::UiSink::new(ui_tx, cc.egui_ctx.clone(), remote.hub.clone());
            let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
            handle.spawn(remote::bridge(
                remote.clone(),
                inbox,
                sink.clone(),
                cmd_tx.clone(),
            ));

            let s = sink.clone();
            handle.spawn(
                alarms
                    .clone()
                    .run(move |a| s.send(worker::UiEvent::AlarmFired(a))),
            );
            let voice = voice::Voice::new(sink.clone(), cmd_tx.clone());
            handle.spawn(worker::run(
                worker::Worker {
                    cfg: cfg.clone(),
                    registry: registry.clone(),
                    data_dir: data_dir.clone(),
                    sink,
                    screen,
                    stop,
                    no_images: Arc::default(),
                },
                cmd_rx,
            ));

            let mut app = ui::App::new(
                cc,
                cfg,
                cmd_tx,
                ui_rx,
                alarms,
                registry,
                quitting,
                remote,
                updates,
                default_target,
                voice,
            );
            if background {
                app.hide_until =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(10));
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("UI error: {e}"))?;
    drop(guard);
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    Ok(())
}

/// The main screen without the taskbar, in points.
fn work_area() -> Option<egui::Rect> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
        let mut r = RECT::default();
        // Both answer in the same units, whether or not the process has been
        // made DPI aware yet.
        let scale = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&raw mut r).cast()),
                Default::default(),
            )
            .ok()?;
            GetDpiForSystem() as f32 / 96.0
        };
        let p = |x: i32, y: i32| egui::pos2(x as f32 / scale, y as f32 / scale);
        Some(egui::Rect::from_min_max(
            p(r.left, r.top),
            p(r.right, r.bottom),
        ))
    }
    #[cfg(not(windows))]
    None
}

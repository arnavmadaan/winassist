//! System tray icon (Windows). Left-click shows the window; the menu has Open and Quit.

use eframe::egui::{Context, ViewportCommand};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub fn show_window(ctx: &Context) {
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    ctx.request_repaint();
}

/// Must be called on the UI thread after the event loop exists. Keep the
/// returned icon alive for as long as it should be shown.
pub fn create(ctx: Context, quitting: Arc<AtomicBool>) -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new("Open WinAssist", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&open)?;
    menu.append(&quit)?;
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());

    let (width, height, rgba) = crate::icon::pixels(crate::icon::TRAY);
    let icon = Icon::from_rgba(rgba, width, height)?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("WinAssist")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let c = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            show_window(&c);
        }
    }));
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            show_window(&ctx);
        } else if e.id == quit_id {
            quitting.store(true, Ordering::SeqCst);
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Close);
            ctx.request_repaint();
        }
    })));
    Ok(tray)
}

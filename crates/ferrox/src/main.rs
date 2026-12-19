//! Ferrox: a fast file manager for Linux that never waits on the disk.
//!
//! Usage: `ferrox [FOLDER...]` — each folder opens in a tab.

#![forbid(unsafe_code)]

mod actions;
mod app;
mod bus;
mod integrate;
mod jobs;
mod opened;
mod pane;
mod shot;
mod ui;
mod updater;
mod worker;

use std::path::PathBuf;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,ferrox=info")).init();

    use ferrox_fs::file_manager1::Request;
    let mut start = Vec::new();
    let mut service = false;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("Ferrox {} — a fast file manager for Linux\n\nUsage: ferrox [FOLDER...]", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("-V" | "--version") => {
                println!("ferrox {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some(ferrox_fs::default_app::SERVICE_FLAG) => {
                service = true;
                continue;
            }
            _ => {}
        }
        let s = arg.to_string_lossy();
        // File managers are handed URIs by other apps ("Show in folder").
        let p = match s.strip_prefix("file://") {
            Some(rest) => ferrox_core::uri::unescape_path(rest),
            None => PathBuf::from(&arg),
        };
        let p = std::path::absolute(&p).unwrap_or(p);
        // A file opens its folder, with it selected.
        start.push(if p.is_dir() { Request::Folders(vec![p]) } else { Request::Items(vec![p]) });
    }

    // Started by the bus because another app asked to show something ("Show in folder").
    let show_in_folder = bus::ShowInFolder::default();
    if service && let Some(r) = show_in_folder.serve_now(std::time::Duration::from_secs(3)) {
        start.push(r);
    }

    // Read before the window exists: it decides who draws the title bar.
    let settings = ferrox_core::Settings::load(&ferrox_core::Settings::default_path());
    let own_frame = !settings.system_titlebar;
    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Ferrox")
            .with_decorations(!own_frame)
            // See-through, so the window can be translucent and have round corners.
            .with_transparent(true)
            .with_app_id(integrate::APP_ID)
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([560.0, 360.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // Wayland takes the icon from the launcher entry and ignores this one, which costs about 20 ms
    // to draw: only X11 gets it.
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        options.viewport = options.viewport.with_icon(integrate::window_icon().unwrap_or_default());
    }
    if std::env::var_os("FERROX_SCREENSHOT").is_none() {
        integrate::ensure_launcher();
    }
    eframe::run_native("Ferrox", options, Box::new(move |cc| Ok(Box::new(app::FerroxApp::new(cc, start, settings, show_in_folder)))))
}

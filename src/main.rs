#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod buffer;
mod commands;
mod editor;
mod fileio;
#[cfg(not(target_arch = "wasm32"))]
mod icon;
mod layout;
#[cfg(target_os = "macos")]
mod macos;
mod search;
mod session;
mod syntax;
mod theme;

#[cfg(not(target_arch = "wasm32"))]
use eframe::egui;
#[cfg(not(target_arch = "wasm32"))]
use session::Instance;

/// The page calls `app::web::start` instead.
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn fail(text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("HexaTypes")
        .set_description(text)
        .show();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let files: Vec<_> = std::env::args_os().skip(1).filter_map(|a| std::path::absolute(a).ok()).collect();
    let dir = session::data_dir();
    let _lock = match session::single_instance(&dir, &files) {
        Ok(Instance::Forwarded) => return,
        Ok(first) => first,
        Err(e) => return fail(&format!("HexaTypes can't use its data folder {}: {e}", dir.display())),
    };
    let saved: session::Session = session::load_json(&dir.join("session.json"));
    let size = saved.window.map_or(egui::vec2(1100.0, 720.0), |w| egui::vec2(w.0.max(400.0), w.1.max(300.0)));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("HexaTypes")
            // Desktops on Linux find the icon through hexatypes.desktop.
            .with_app_id("hexatypes")
            .with_inner_size(size)
            .with_min_inner_size([400.0, 260.0])
            .with_maximized(saved.maximized)
            .with_drag_and_drop(true)
            .with_icon(egui::IconData { rgba: icon::rgba(64), width: 64, height: 64 }),
        ..Default::default()
    };
    let app: eframe::AppCreator = Box::new(move |cc| Ok(Box::new(app::App::new(&cc.egui_ctx, dir, saved, files))));
    #[cfg(not(target_os = "macos"))]
    let run = eframe::run_native("HexaTypes", options, app);
    #[cfg(target_os = "macos")]
    let run = macos::run(options, app);
    if let Err(e) = run {
        fail(&format!("HexaTypes couldn't start: {e}"));
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod buffer;
mod coding;
mod commands;
mod diff;
mod editor;
mod fileio;
#[cfg(not(target_arch = "wasm32"))]
mod graphics;
mod json;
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
    // Not every system can show the dialog.
    eprintln!("{text}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("HexaTypes")
        .set_description(text)
        .show();
    std::process::exit(1);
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
    let mut settings: session::Settings = session::load_json(&dir.join("settings.json"));
    let marker = graphics::Marker::new(&dir);
    let crashed = marker.found() && settings.graphics != session::Graphics::OpenGl;
    if crashed {
        // The last start ended before it drew anything, so avoid that driver from now on.
        settings.graphics = session::Graphics::OpenGl;
        let _ = session::save_json(&dir.join("settings.json"), &settings);
    }
    marker.set();
    let options = || eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("HexaTypes")
            // Desktops on Linux find the icon through hexatypes.desktop.
            .with_app_id("hexatypes")
            .with_inner_size(size)
            .with_min_inner_size([400.0, 260.0])
            .with_maximized(saved.maximized)
            .with_drag_and_drop(true)
            .with_icon(hexa_ui::window_icon(&hexa_ui::TYPES)),
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    let mut events = match macos::events() {
        Ok(e) => e,
        Err(e) => return fail(&format!("HexaTypes couldn't start: {e}")),
    };
    let run = graphics::start(settings.graphics, options, |options, started| {
        let (dir, saved, files) = (dir.clone(), saved.clone(), files.clone());
        let app: eframe::AppCreator = Box::new(move |cc| {
            started.set(true);
            let mut app = app::App::new(&cc.egui_ctx, dir, saved, files);
            app.set_graphics(graphics::describe(cc), crashed);
            Ok(Box::new(app))
        });
        #[cfg(not(target_os = "macos"))]
        return eframe::run_native("HexaTypes", options, app);
        #[cfg(target_os = "macos")]
        return macos::run(&mut events, options, app);
    });
    marker.clear();
    if let Err(e) = run {
        fail(&format!("HexaTypes couldn't start: {e}"));
    }
}

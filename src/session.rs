//! Settings and session: what is remembered between runs.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use ropey::Rope;
use serde::{Deserialize, Serialize};

use crate::buffer::Sel;
use crate::fileio::{Encoding, Eol, Stamp};

#[cfg(not(target_arch = "wasm32"))]
mod store;
#[cfg(not(target_arch = "wasm32"))]
pub use store::*;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub font: String,
    pub font_size: f32,
    pub tab: usize,
    pub spaces: bool,
    pub wrap: bool,
    pub line_numbers: bool,
    pub whitespace: bool,
    pub auto_close: bool,
    pub trim_on_save: bool,
    pub final_newline: bool,
    pub sidebar: bool,
    pub animations: bool,
    /// A short word, and the text that the Tab key makes of it.
    pub snippets: Vec<(String, String)>,
    /// Used at the next start.
    pub graphics: Graphics,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Graphics {
    #[default]
    Automatic,
    DirectX,
    Vulkan,
    OpenGl,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Dark,
            font: crate::theme::FONTS[0].0.into(),
            font_size: 14.0,
            tab: 4,
            spaces: true,
            wrap: false,
            line_numbers: true,
            whitespace: false,
            auto_close: true,
            trim_on_save: false,
            final_newline: false,
            sidebar: true,
            animations: !reduced_motion(),
            snippets: vec![],
            graphics: Graphics::Automatic,
        }
    }
}

/// Whether the system is set to avoid animations. Linux has no common way to ask.
fn reduced_motion() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
        let mut on = 1i32;
        let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
        ok != 0 && on == 0
    }
    #[cfg(target_os = "macos")]
    {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let query = web_sys::window().and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten());
        query.is_some_and(|q| q.matches())
    }
    #[cfg(not(any(windows, target_os = "macos", target_arch = "wasm32")))]
    false
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct SavedDoc {
    pub uid: u64,
    pub path: Option<PathBuf>,
    pub title: String,
    /// The text is in backups/<uid>.txt because it differs from the file.
    pub backup: bool,
    /// The stored text equals the file.
    #[serde(default)]
    pub clean: bool,
    #[serde(default)]
    pub read_only: bool,
    pub encoding: Encoding,
    pub eol: Eol,
    pub syntax: String,
    pub sels: Vec<Sel>,
    pub primary: usize,
    pub scroll: f64,
    pub tab: usize,
    pub spaces: bool,
    pub stamp: Option<Stamp>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub docs: Vec<SavedDoc>,
    pub active: usize,
    pub folder: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub window: Option<(f32, f32)>,
    pub maximized: bool,
}

pub struct Job {
    pub session: Session,
    /// Texts whose backup is out of date.
    pub texts: Vec<(u64, Rope)>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub done: Option<Sender<Result<(), String>>>,
}

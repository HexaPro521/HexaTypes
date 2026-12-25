use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use eframe::egui::{self, Color32};

use crate::syntax::Tok;

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub struct Theme {
    pub bg: Color32,
    pub panel: Color32,
    pub border: Color32,
    pub fg: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub line: Color32,
    pub sel: Color32,
    pub hit: Color32,
    pub accent: Color32,
    toks: [Color32; 15],
}

const fn theme(p: hexa_ui::Palette, line: u32, hit: u32, toks: [Color32; 15]) -> Theme {
    Theme { bg: p.bg, panel: p.panel, border: p.line, fg: p.text, dim: p.dim, faint: p.raised, line: c(line), sel: p.select, hit: c(hit), accent: p.accent, toks }
}
static DARK: Theme = theme(
    hexa_ui::Palette::dark(&hexa_ui::TYPES),
    0x232325,
    0x5A4A1E,
    [
        c(0xE4E4E7), c(0xC792EA), c(0x7FD1C7), c(0x82AAFF), c(0xA5D18A), c(0xF2A272), c(0x85858F), c(0xE0B872),
        c(0xF2A272), c(0xF07F8C), c(0xE0B872), c(0x4FB3D1), c(0xA6AEBB), c(0xA5D18A), c(0xF07F8C),
    ],
);
static LIGHT: Theme = theme(
    hexa_ui::Palette::light(&hexa_ui::TYPES),
    0xF6F6F8,
    0xFFE9A8,
    [
        c(0x1F1F23), c(0x8A2BB8), c(0x0B7A6F), c(0x1F55C4), c(0x2F7A2A), c(0xB04A12), c(0x6B6B75), c(0x8F5F00),
        c(0xB04A12), c(0xB8283A), c(0x8F5F00), c(0x0F7597), c(0x4C4C55), c(0x2F7A2A), c(0xB8283A),
    ],
);

impl Theme {
    pub fn get(dark: bool) -> &'static Theme {
        if dark { &DARK } else { &LIGHT }
    }
    pub fn tok(&self, t: Tok) -> Color32 {
        self.toks[t as usize]
    }
}

pub fn install(ctx: &egui::Context) {
    hexa_ui::install(ctx, &hexa_ui::TYPES);
}

pub fn set_animations(ctx: &egui::Context, on: bool) {
    hexa_ui::motion(ctx, on);
}

/// Goes smoothly between 0 and 1 as `on` changes.
pub fn fade(ui: &egui::Ui, id: egui::Id, on: bool) -> f32 {
    ui.ctx().animate_bool_responsive(id, on)
}

/// Larger targets for fingers.
pub fn set_touch(ctx: &egui::Context, on: bool) {
    hexa_ui::touch(ctx, on);
    // Buttons of the key bar must not close the phone keyboard.
    ctx.options_mut(|o| {
        o.input_options.surrender_focus_on =
            if on { egui::SurrenderFocusOn::Never } else { egui::SurrenderFocusOn::Presses }
    });
}

/// Monospace fonts offered in the settings: label and file name.
pub const FONTS: &[(&str, &str)] = if cfg!(target_os = "macos") {
    &[
        ("Menlo", "Menlo.ttc"),
        ("SF Mono", "SFNSMono.ttf"),
        ("Monaco", "Monaco.ttf"),
        ("Courier New", "Courier New.ttf"),
        ("Hack", BUILT_IN),
    ]
} else if cfg!(target_os = "linux") {
    &[
        ("Hack", BUILT_IN),
        ("Adwaita Mono", "AdwaitaMono-Regular.ttf"),
        ("DejaVu Sans Mono", "DejaVuSansMono.ttf"),
        ("Fira Code", "FiraCode-Regular.ttf"),
        ("JetBrains Mono", "JetBrainsMono-Regular.ttf"),
        ("Liberation Mono", "LiberationMono-Regular.ttf"),
        ("Noto Sans Mono", "NotoSansMono-Regular.ttf"),
        ("Ubuntu Mono", "UbuntuMono-R.ttf"),
    ]
} else {
    &[
        ("Cascadia Mono", "CascadiaMono.ttf"),
        ("Cascadia Code", "CascadiaCode.ttf"),
        ("Consolas", "consola.ttf"),
        ("Courier New", "cour.ttf"),
        ("Lucida Console", "lucon.ttf"),
    ]
};
/// Comes with egui.
const BUILT_IN: &str = "";

/// All font files of the system by name. Linux sorts them into folders, so look there too.
fn font_files() -> &'static HashMap<String, PathBuf> {
    static FILES: OnceLock<HashMap<String, PathBuf>> = OnceLock::new();
    fn scan(dir: &Path, depth: usize, out: &mut HashMap<String, PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if depth > 0 && p.is_dir() {
                scan(&p, depth - 1, out);
            } else if let Some(n) = p.file_name() {
                out.entry(n.to_string_lossy().to_lowercase()).or_insert(p);
            }
        }
    }
    FILES.get_or_init(|| {
        let mut out = HashMap::new();
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            scan(&Path::new(&root).join("Fonts"), 0, &mut out);
        } else if cfg!(target_os = "macos") {
            for d in ["/System/Library/Fonts", "/Library/Fonts"] {
                scan(Path::new(d), 1, &mut out);
            }
            scan(&home.join("Library/Fonts"), 1, &mut out);
        } else if cfg!(target_os = "linux") {
            for d in ["/usr/share/fonts", "/usr/local/share/fonts"] {
                scan(Path::new(d), 4, &mut out);
            }
            for d in [".local/share/fonts", ".fonts"] {
                scan(&home.join(d), 4, &mut out);
            }
        }
        out
    })
}

pub fn font_exists(file: &str) -> bool {
    file == BUILT_IN || font_files().contains_key(&file.to_lowercase())
}

/// Uses the chosen editor font and the system's interface font, falling back to the bundled fonts.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_fonts(ctx: &egui::Context, mono: &str) {
    use egui::{FontData, FontFamily};
    use std::sync::Arc;

    let mut defs = hexa_ui::fonts();
    let mut add = |file: &str, family: FontFamily| {
        if let Some(Ok(bytes)) = font_files().get(&file.to_lowercase()).map(std::fs::read) {
            defs.font_data.insert(file.to_owned(), Arc::new(FontData::from_owned(bytes)));
            defs.families.entry(family).or_default().insert(0, file.to_owned());
            return true;
        }
        false
    };
    let chosen = FONTS.iter().find(|f| f.0 == mono);
    if !chosen.is_some_and(|f| f.1 == BUILT_IN || add(f.1, FontFamily::Monospace)) {
        add(if cfg!(target_os = "macos") { "Menlo.ttc" } else { "consola.ttf" }, FontFamily::Monospace);
    }
    // Has the arrows and dots of the interface, which the bundled interface font lacks.
    defs.families.entry(FontFamily::Proportional).or_default().push("Hack".into());
    ctx.set_fonts(defs);
}

/// The website uses the bundled fonts; the browser draws characters they lack in the text.
#[cfg(target_arch = "wasm32")]
pub fn load_fonts(ctx: &egui::Context, _: &str) {
    let mut defs = hexa_ui::fonts();
    defs.families.entry(egui::FontFamily::Proportional).or_default().push("Hack".into());
    ctx.set_fonts(defs);
}

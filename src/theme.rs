use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle};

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

static DARK: Theme = Theme {
    bg: c(0x1B1E23),
    panel: c(0x23272E),
    border: c(0x343A43),
    fg: c(0xD5D9E0),
    dim: c(0x7D8694),
    faint: c(0x353B45),
    line: c(0x22262D),
    sel: c(0x2F5266),
    hit: c(0x5A4A1E),
    accent: c(0x4FB3D1),
    toks: [
        c(0xD5D9E0), c(0xC792EA), c(0x7FD1C7), c(0x82AAFF), c(0xA5D18A), c(0xF2A272), c(0x75808F), c(0xE0B872),
        c(0xF2A272), c(0xF07F8C), c(0xE0B872), c(0x4FB3D1), c(0xA6AEBB), c(0xA5D18A), c(0xF07F8C),
    ],
};
static LIGHT: Theme = Theme {
    bg: c(0xFFFFFF),
    panel: c(0xF2F4F6),
    border: c(0xD5DAE0),
    fg: c(0x24292F),
    dim: c(0x6B7480),
    faint: c(0xE0E4E8),
    line: c(0xF5F7F9),
    sel: c(0xB9DDEB),
    hit: c(0xFFE9A8),
    accent: c(0x0F7597),
    toks: [
        c(0x24292F), c(0x8A2BB8), c(0x0B7A6F), c(0x1F55C4), c(0x2F7A2A), c(0xB04A12), c(0x6B7480), c(0x8F5F00),
        c(0xB04A12), c(0xB8283A), c(0x8F5F00), c(0x0F7597), c(0x4C5560), c(0x2F7A2A), c(0xB8283A),
    ],
};

impl Theme {
    pub fn get(dark: bool) -> &'static Theme {
        if dark { &DARK } else { &LIGHT }
    }
    pub fn tok(&self, t: Tok) -> Color32 {
        self.toks[t as usize]
    }
}

pub fn install(ctx: &egui::Context) {
    for (which, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
        let t = Theme::get(dark);
        ctx.style_mut_of(which, |s| {
            for (style, size) in [
                (TextStyle::Body, 13.5),
                (TextStyle::Button, 13.5),
                (TextStyle::Small, 11.5),
                (TextStyle::Heading, 18.0),
            ] {
                s.text_styles.insert(style, FontId::proportional(size));
            }
            s.spacing.button_padding = egui::vec2(8.0, 4.0);
            s.spacing.item_spacing = egui::vec2(6.0, 4.0);
            let v = &mut s.visuals;
            v.panel_fill = t.panel;
            v.window_fill = t.panel;
            v.extreme_bg_color = t.bg;
            v.faint_bg_color = t.line;
            v.window_stroke = Stroke::new(1.0, t.border);
            v.selection.bg_fill = t.sel;
            v.selection.stroke = Stroke::new(1.0, t.fg);
            v.hyperlink_color = t.accent;
            v.weak_text_color = Some(t.dim);
            let r = CornerRadius::same(4);
            v.window_corner_radius = CornerRadius::same(8);
            v.menu_corner_radius = CornerRadius::same(6);
            let w = &mut v.widgets;
            for (s, bg, line) in [
                (&mut w.noninteractive, t.panel, t.border),
                (&mut w.inactive, t.faint, t.faint),
                (&mut w.hovered, t.border, t.dim),
                (&mut w.active, t.sel, t.accent),
                (&mut w.open, t.border, t.border),
            ] {
                s.bg_fill = bg;
                s.weak_bg_fill = bg;
                s.bg_stroke = Stroke::new(1.0, line);
                s.fg_stroke = Stroke::new(1.0, t.fg);
                s.corner_radius = r;
                s.expansion = 0.0;
            }
        });
    }
}

/// Larger targets for fingers.
pub fn set_touch(ctx: &egui::Context, on: bool) {
    let pad = if on { egui::vec2(10.0, 8.0) } else { egui::vec2(8.0, 4.0) };
    for which in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(which, |s| {
            s.spacing.button_padding = pad;
            s.spacing.interact_size.y = if on { 34.0 } else { 18.0 };
            s.spacing.icon_width = if on { 22.0 } else { 14.0 };
        });
    }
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
    use egui::{FontData, FontDefinitions, FontFamily};
    use std::sync::Arc;

    let mut defs = FontDefinitions::default();
    let mut add = |file: &str, family: FontFamily| {
        if let Some(Ok(bytes)) = font_files().get(&file.to_lowercase()).map(std::fs::read) {
            defs.font_data.insert(file.to_owned(), Arc::new(FontData::from_owned(bytes)));
            defs.families.entry(family).or_default().insert(0, file.to_owned());
            return true;
        }
        false
    };
    add(if cfg!(target_os = "macos") { "SFNS.ttf" } else { "segoeui.ttf" }, FontFamily::Proportional);
    let chosen = FONTS.iter().find(|f| f.0 == mono);
    if !chosen.is_some_and(|f| f.1 == BUILT_IN || add(f.1, FontFamily::Monospace)) {
        add(if cfg!(target_os = "macos") { "Menlo.ttc" } else { "consola.ttf" }, FontFamily::Monospace);
    }
    // Has the arrows and dots of the interface, which the bundled interface font lacks.
    defs.families.entry(FontFamily::Proportional).or_default().push("Hack".into());
    ctx.set_fonts(defs);
}

/// The website uses the bundled fonts; the browser draws characters they lack.
#[cfg(target_arch = "wasm32")]
pub fn load_fonts(_: &egui::Context, _: &str) {}

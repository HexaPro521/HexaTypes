//! Every command with its name and shortcut. Menus, the palette and the keyboard use this table.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{Key, Modifiers};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    New, Open, OpenFolder, CloseFolder, Save, SaveAs, SaveAll, Reload, Close, CloseOthers, CloseAll, Reopen, Exit,
    NextTab, PrevTab,
    Undo, Redo, Cut, Copy, Paste, SelectAll, SelectLine, AddNext, SelectOccurrences, CaretUp, CaretDown, SplitLines,
    Duplicate, DeleteLine, MoveUp, MoveDown, Join, Indent, Outdent, Comment, Newline,
    Upper, Lower, Title, SortAsc, SortDesc, Unique, Reverse, Trim, TabsToSpaces, SpacesToTabs, JsonFormat, JsonMinify,
    NumberLines, Base64Encode, Base64Decode, UrlEncode, UrlDecode, Record, Play, PlayAll,
    Find, Replace, FindNext, FindPrev, FindInFiles, GotoLine, Bracket, QuickOpen, Palette, Mark, NextMark, PrevMark, ClearMarks,
    Wrap, Whitespace, LineNumbers, Sidebar, ZoomIn, ZoomOut, ZoomReset, FullScreen, Focus, Settings, CopyPath, Reveal, Compare, AskAi, About,
}

const C: u8 = 1;
const S: u8 = 2;
const A: u8 = 4;
/// The Control key of a Mac, where C stands for Command.
const M: u8 = 8;

/// Tests use the shortcuts of the other systems everywhere.
static MAC: AtomicBool = AtomicBool::new(cfg!(all(target_os = "macos", not(test))));

pub fn mac() -> bool {
    MAC.load(Ordering::Relaxed)
}

/// The website learns the system from the browser.
#[cfg(target_arch = "wasm32")]
pub fn set_mac(on: bool) {
    MAC.store(on, Ordering::Relaxed);
}

pub struct Def {
    pub cmd: Cmd,
    pub name: &'static str,
    keys: &'static [(u8, Key)],
    /// Works while the find bar or another field has the focus.
    pub global: bool,
}

const fn g(cmd: Cmd, name: &'static str, keys: &'static [(u8, Key)]) -> Def {
    Def { cmd, name, keys, global: true }
}
const fn e(cmd: Cmd, name: &'static str, keys: &'static [(u8, Key)]) -> Def {
    Def { cmd, name, keys, global: false }
}

pub const REVEAL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(target_os = "linux") {
    "Show in File Manager"
} else {
    "Show in File Explorer"
};

pub static ALL: &[Def] = &[
    g(Cmd::New, "New File", &[(C, Key::N), (C, Key::T), (A, Key::N)]),
    g(Cmd::Open, "Open File…", &[(C, Key::O)]),
    g(Cmd::OpenFolder, "Open Folder…", &[(C | S, Key::O)]),
    g(Cmd::CloseFolder, "Close Folder", &[]),
    g(Cmd::Save, "Save", &[(C, Key::S)]),
    g(Cmd::SaveAs, "Save As…", &[(C | S, Key::S)]),
    g(Cmd::SaveAll, "Save All", &[]),
    g(Cmd::Reload, "Reload from Disk", &[]),
    g(Cmd::Close, "Close Tab", &[(C, Key::W), (C, Key::F4), (A, Key::W)]),
    g(Cmd::CloseOthers, "Close Other Tabs", &[]),
    g(Cmd::CloseAll, "Close All Tabs", &[]),
    g(Cmd::Reopen, "Reopen Closed File", &[(C | S, Key::T), (A, Key::T)]),
    g(Cmd::Exit, if cfg!(target_os = "macos") { "Quit" } else { "Exit" }, &[(A, Key::F4)]),
    g(Cmd::NextTab, "Next Tab", &[(C, Key::Tab), (C, Key::PageDown), (A, Key::PageDown)]),
    g(Cmd::PrevTab, "Previous Tab", &[(C | S, Key::Tab), (C, Key::PageUp), (A, Key::PageUp)]),
    e(Cmd::Undo, "Undo", &[(C, Key::Z)]),
    e(Cmd::Redo, "Redo", &[(C, Key::Y), (C | S, Key::Z)]),
    e(Cmd::Cut, "Cut", &[]),
    e(Cmd::Copy, "Copy", &[]),
    e(Cmd::Paste, "Paste", &[]),
    e(Cmd::SelectAll, "Select All", &[(C, Key::A)]),
    e(Cmd::SelectLine, "Select Line", &[(C, Key::L)]),
    e(Cmd::AddNext, "Add Next Occurrence", &[(C, Key::D)]),
    e(Cmd::SelectOccurrences, "Select All Occurrences", &[(C | S, Key::L)]),
    e(Cmd::CaretUp, "Add Caret Above", &[(C | A, Key::ArrowUp)]),
    e(Cmd::CaretDown, "Add Caret Below", &[(C | A, Key::ArrowDown)]),
    e(Cmd::SplitLines, "Split Selection into Lines", &[(S | A, Key::I)]),
    e(Cmd::Duplicate, "Duplicate", &[(C | S, Key::D)]),
    e(Cmd::DeleteLine, "Delete Line", &[(C | S, Key::K)]),
    e(Cmd::MoveUp, "Move Line Up", &[(A, Key::ArrowUp)]),
    e(Cmd::MoveDown, "Move Line Down", &[(A, Key::ArrowDown)]),
    e(Cmd::Join, "Join Lines", &[(C, Key::J)]),
    e(Cmd::Indent, "Indent", &[(C, Key::CloseBracket)]),
    e(Cmd::Outdent, "Outdent", &[(C, Key::OpenBracket)]),
    e(Cmd::Comment, "Toggle Comment", &[(C, Key::Slash)]),
    e(Cmd::Newline, "Insert Line Below", &[(C, Key::Enter)]),
    e(Cmd::Upper, "Convert to Upper Case", &[]),
    e(Cmd::Lower, "Convert to Lower Case", &[]),
    e(Cmd::Title, "Convert to Title Case", &[]),
    e(Cmd::SortAsc, "Sort Lines Ascending", &[]),
    e(Cmd::SortDesc, "Sort Lines Descending", &[]),
    e(Cmd::Unique, "Remove Duplicate Lines", &[]),
    e(Cmd::Reverse, "Reverse Lines", &[]),
    e(Cmd::Trim, "Trim Trailing Whitespace", &[]),
    e(Cmd::TabsToSpaces, "Convert Indentation to Spaces", &[]),
    e(Cmd::SpacesToTabs, "Convert Indentation to Tabs", &[]),
    e(Cmd::JsonFormat, "Format JSON", &[]),
    e(Cmd::JsonMinify, "Minify JSON", &[]),
    e(Cmd::NumberLines, "Number Lines", &[]),
    e(Cmd::Base64Encode, "Encode as Base64", &[]),
    e(Cmd::Base64Decode, "Decode Base64", &[]),
    e(Cmd::UrlEncode, "Encode for Web Addresses", &[]),
    e(Cmd::UrlDecode, "Decode Web Address", &[]),
    g(Cmd::Record, "Record Steps", &[(S, Key::F8)]),
    g(Cmd::Play, "Repeat Steps", &[(0, Key::F8)]),
    g(Cmd::PlayAll, "Repeat Steps to End of File", &[(C, Key::F8)]),
    g(Cmd::Find, "Find", &[(C, Key::F)]),
    g(Cmd::Replace, "Replace", &[(C, Key::H)]),
    g(Cmd::FindNext, "Find Next", &[(0, Key::F3)]),
    g(Cmd::FindPrev, "Find Previous", &[(S, Key::F3)]),
    g(Cmd::FindInFiles, "Find in Files", &[(C | S, Key::F)]),
    g(Cmd::GotoLine, "Go to Line…", &[(C, Key::G)]),
    e(Cmd::Bracket, "Go to Matching Bracket", &[(C | S, Key::Backslash), (C | S, Key::Pipe)]),
    e(Cmd::Mark, "Toggle Bookmark", &[(C, Key::F2)]),
    e(Cmd::NextMark, "Next Bookmark", &[(0, Key::F2)]),
    e(Cmd::PrevMark, "Previous Bookmark", &[(S, Key::F2)]),
    e(Cmd::ClearMarks, "Clear Bookmarks", &[]),
    g(Cmd::QuickOpen, "Go to File…", &[(C, Key::P)]),
    g(Cmd::Palette, "Command Palette…", &[(C | S, Key::P), (0, Key::F1)]),
    g(Cmd::Wrap, "Word Wrap", &[(A, Key::Z)]),
    g(Cmd::Whitespace, "Show Whitespace", &[]),
    g(Cmd::LineNumbers, "Line Numbers", &[]),
    g(Cmd::Sidebar, "Sidebar", &[(C, Key::B)]),
    g(Cmd::ZoomIn, "Zoom In", &[(C, Key::Equals), (C, Key::Plus), (C | S, Key::Plus)]),
    g(Cmd::ZoomOut, "Zoom Out", &[(C, Key::Minus)]),
    g(Cmd::ZoomReset, "Reset Zoom", &[(C, Key::Num0)]),
    g(Cmd::FullScreen, "Full Screen", &[(0, Key::F11)]),
    g(Cmd::Focus, "Only the Text", &[(S, Key::F11)]),
    g(Cmd::Settings, "Settings…", &[(C, Key::Comma)]),
    g(Cmd::CopyPath, "Copy File Path", &[]),
    g(Cmd::Reveal, REVEAL, &[]),
    g(Cmd::Compare, "Compare Files…", &[]),
    g(Cmd::AskAi, "Ask HexaAI…", &[(C | S, Key::A)]),
    g(Cmd::About, "About HexaTypes", &[]),
];

/// Where Macs differ. Option with a letter types characters there, and Cmd+H hides the app.
static ON_MAC: &[(Cmd, &[(u8, Key)])] = &[
    (Cmd::New, &[(C, Key::N), (C, Key::T), (M, Key::N)]),
    (Cmd::Close, &[(C, Key::W), (M, Key::W)]),
    (Cmd::Reopen, &[(C | S, Key::T), (M | S, Key::T)]),
    (Cmd::Exit, &[(C, Key::Q)]),
    (Cmd::NextTab, &[(M, Key::Tab), (A, Key::PageDown)]),
    (Cmd::PrevTab, &[(M | S, Key::Tab), (A, Key::PageUp)]),
    (Cmd::Redo, &[(C | S, Key::Z)]),
    (Cmd::Replace, &[(C | A, Key::F)]),
    (Cmd::FindNext, &[(C, Key::G), (0, Key::F3)]),
    (Cmd::FindPrev, &[(C | S, Key::G), (S, Key::F3)]),
    (Cmd::GotoLine, &[(M, Key::G)]),
    (Cmd::SplitLines, &[]),
    (Cmd::Wrap, &[]),
    (Cmd::FullScreen, &[(C | M, Key::F)]),
];

pub fn def(cmd: Cmd) -> &'static Def {
    ALL.iter().find(|d| d.cmd == cmd).unwrap()
}

/// Command for an exact key combination.
pub fn lookup(m: Modifiers, key: Key) -> Option<&'static Def> {
    lookup_on(mac(), m, key)
}

fn lookup_on(mac: bool, m: Modifiers, key: Key) -> Option<&'static Def> {
    let (c, control) = if mac { (m.command, m.ctrl) } else { (m.ctrl, false) };
    let bits = (c as u8 * C) | (m.shift as u8 * S) | (m.alt as u8 * A) | (control as u8 * M);
    ALL.iter().find(|d| d.keys_on(mac).contains(&(bits, key)))
}

impl Def {
    fn keys_on(&self, mac: bool) -> &'static [(u8, Key)] {
        let own = ON_MAC.iter().find(|k| mac && k.0 == self.cmd);
        own.map_or(self.keys, |k| k.1)
    }

    pub fn shortcut(&self) -> String {
        self.shortcut_on(mac())
    }

    fn shortcut_on(&self, mac: bool) -> String {
        let keys = match self.cmd {
            // The clipboard keys arrive as events of their own.
            Cmd::Cut => &[(C, Key::X)],
            Cmd::Copy => &[(C, Key::C)],
            Cmd::Paste => &[(C, Key::V)],
            _ => self.keys_on(mac),
        };
        // Browsers keep Ctrl+N, Ctrl+W and the like; show the alternative there.
        let reserved = matches!(self.cmd, Cmd::New | Cmd::Close | Cmd::Reopen | Cmd::NextTab | Cmd::PrevTab);
        let key = if cfg!(target_arch = "wasm32") && reserved { keys.last() } else { keys.first() };
        let Some((m, k)) = key else { return String::new() };
        let mut s = String::new();
        let names = if mac {
            [(M, "⌃"), (A, "⌥"), (S, "⇧"), (C, "⌘")]
        } else {
            [(M, ""), (C, "Ctrl+"), (S, "Shift+"), (A, "Alt+")]
        };
        for (bit, name) in names {
            if m & bit != 0 {
                s.push_str(name);
            }
        }
        s + match k {
            Key::ArrowUp => "Up",
            Key::ArrowDown => "Down",
            Key::Equals => "+",
            Key::Minus => "-",
            Key::Comma => ",",
            Key::Slash => "/",
            Key::Backslash => "\\",
            Key::OpenBracket => "[",
            Key::CloseBracket => "]",
            k => k.name(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_unique() {
        for mac in [false, true] {
            let mut seen = vec![];
            for d in ALL {
                for k in d.keys_on(mac) {
                    assert!(!seen.contains(k), "{} reuses a shortcut", d.name);
                    seen.push(*k);
                }
            }
        }
    }

    #[test]
    fn mac_shortcuts() {
        let cmd = Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE };
        let shift = Modifiers { shift: true, ..cmd };
        let at = |m, k| lookup_on(true, m, k).map(|d| d.cmd);
        assert_eq!(at(cmd, Key::S), Some(Cmd::Save));
        assert_eq!(at(cmd, Key::G), Some(Cmd::FindNext));
        assert_eq!(at(shift, Key::Z), Some(Cmd::Redo));
        assert_eq!(at(Modifiers::CTRL, Key::Tab), Some(Cmd::NextTab));
        // Left to the system and to typing special characters.
        assert_eq!(at(cmd, Key::H), None);
        assert_eq!(at(Modifiers::ALT, Key::N), None);
        assert_eq!(at(Modifiers::CTRL, Key::S), None);
        assert_eq!(def(Cmd::SaveAs).shortcut_on(true), "⇧⌘S");
        assert_eq!(def(Cmd::SaveAs).shortcut_on(false), "Ctrl+Shift+S");
        assert_eq!(def(Cmd::Copy).shortcut_on(true), "⌘C");
    }
}

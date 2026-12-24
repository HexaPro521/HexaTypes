//! Every command with its name and shortcut. Menus, the palette and the keyboard use this table.

use eframe::egui::{Key, Modifiers};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    New, Open, OpenFolder, CloseFolder, Save, SaveAs, SaveAll, Reload, Close, CloseOthers, CloseAll, Reopen, Exit,
    NextTab, PrevTab,
    Undo, Redo, Cut, Copy, Paste, SelectAll, SelectLine, AddNext, SelectOccurrences, CaretUp, CaretDown, SplitLines,
    Duplicate, DeleteLine, MoveUp, MoveDown, Join, Indent, Outdent, Comment, Newline,
    Upper, Lower, Title, SortAsc, SortDesc, Unique, Reverse, Trim, TabsToSpaces, SpacesToTabs,
    Find, Replace, FindNext, FindPrev, FindInFiles, GotoLine, Bracket, QuickOpen, Palette,
    Wrap, Whitespace, LineNumbers, Sidebar, ZoomIn, ZoomOut, ZoomReset, FullScreen, Settings, CopyPath, Reveal, About,
}

const C: u8 = 1;
const S: u8 = 2;
const A: u8 = 4;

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
    g(Cmd::Exit, "Exit", &[(A, Key::F4)]),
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
    g(Cmd::Find, "Find", &[(C, Key::F)]),
    g(Cmd::Replace, "Replace", &[(C, Key::H)]),
    g(Cmd::FindNext, "Find Next", &[(0, Key::F3)]),
    g(Cmd::FindPrev, "Find Previous", &[(S, Key::F3)]),
    g(Cmd::FindInFiles, "Find in Files", &[(C | S, Key::F)]),
    g(Cmd::GotoLine, "Go to Line…", &[(C, Key::G)]),
    e(Cmd::Bracket, "Go to Matching Bracket", &[(C | S, Key::Backslash), (C | S, Key::Pipe)]),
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
    g(Cmd::Settings, "Settings…", &[(C, Key::Comma)]),
    g(Cmd::CopyPath, "Copy File Path", &[]),
    g(Cmd::Reveal, "Show in File Explorer", &[]),
    g(Cmd::About, "About HexaTypes", &[]),
];

pub fn def(cmd: Cmd) -> &'static Def {
    ALL.iter().find(|d| d.cmd == cmd).unwrap()
}

/// Command for an exact key combination.
pub fn lookup(m: Modifiers, key: Key) -> Option<&'static Def> {
    let bits = (m.ctrl as u8 * C) | (m.shift as u8 * S) | (m.alt as u8 * A);
    ALL.iter().find(|d| d.keys.contains(&(bits, key)))
}

impl Def {
    pub fn shortcut(&self) -> String {
        match self.cmd {
            Cmd::Cut => return "Ctrl+X".into(),
            Cmd::Copy => return "Ctrl+C".into(),
            Cmd::Paste => return "Ctrl+V".into(),
            _ => {}
        }
        // Browsers keep Ctrl+N, Ctrl+W and the like; show the alternative there.
        let reserved = matches!(self.cmd, Cmd::New | Cmd::Close | Cmd::Reopen | Cmd::NextTab | Cmd::PrevTab);
        let key = if cfg!(target_arch = "wasm32") && reserved { self.keys.last() } else { self.keys.first() };
        let Some((m, k)) = key else { return String::new() };
        let mut s = String::new();
        for (bit, name) in [(C, "Ctrl+"), (S, "Shift+"), (A, "Alt+")] {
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
        let mut seen = vec![];
        for d in ALL {
            for k in d.keys {
                assert!(!seen.contains(k), "{} reuses a shortcut", d.name);
                seen.push(*k);
            }
        }
    }
}

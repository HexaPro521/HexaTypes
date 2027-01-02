//! The application window: documents, tabs, menus, panels and dialogs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Context, Event, FontId, Frame, Id, Key, Layout, Margin, Panel, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui, ViewportCommand, pos2, vec2,
};

use crate::buffer::{After, Buffer, Case, Kind, Motion, Sel};
use crate::commands::{self, Cmd};
use crate::editor::{self, View};
use crate::fileio::{self, Encoding, Eol, Stamp};
use crate::search::{self, FolderSearch, Hit, Query};
#[cfg(not(target_arch = "wasm32"))]
use crate::session;
use crate::session::{Job, SavedDoc, Session, Settings, ThemeChoice};
use crate::syntax::{self, Syntax};
use crate::theme::{self, Theme};

mod compare;
mod steps;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native::{KEEP_ALL_TEXTS, Platform, SNAPSHOT_SECONDS, can_open_folder, reveal, show_path};
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web::{KEEP_ALL_TEXTS, Platform, SNAPSHOT_SECONDS, can_open_folder, reveal, show_path};

/// How a request to save ended.
#[derive(PartialEq)]
enum Saved {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Done,
    Failed,
    /// The browser answers later.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Pending,
}


struct Doc {
    uid: u64,
    path: Option<PathBuf>,
    title: String,
    buf: Buffer,
    view: View,
    syntax: &'static Syntax,
    encoding: Encoding,
    eol: Eol,
    /// The file version our text is based on.
    stamp: Option<Stamp>,
    /// Buffer version last handed to the backup writer.
    backed_up: Option<u64>,
    /// How far the tab has grown to its full width, which is `width`.
    grown: f32,
    width: f32,
}

impl Doc {
    fn dirty(&self) -> bool {
        self.buf.dirty()
    }
    fn is_blank(&self) -> bool {
        self.path.is_none() && self.buf.len() == 0 && !self.dirty()
    }
}

#[derive(Clone, PartialEq)]
enum PromptKind {
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
}

enum Modal {
    /// Closing a tab with unsaved changes.
    Close(u64),
    /// The file changed on disk while we have edits.
    Changed(u64),
    /// Saving would overwrite someone else's changes.
    Overwrite(u64),
    /// The session couldn't be stored on exit.
    ExitFailed(String),
    Prompt { kind: PromptKind, text: String, error: String, fresh: bool },
    Settings,
    About,
}

#[derive(Default)]
struct FindBar {
    open: bool,
    replacing: bool,
    query: Query,
    with: String,
    focus: bool,
    /// Limits find and replace to this range.
    scope: Option<Range<usize>>,
    /// Where incremental search starts.
    origin: usize,
    /// Results for (document, version, query, scope).
    key: Option<(u64, u64, Query, Option<Range<usize>>)>,
    hits: Vec<Range<usize>>,
    error: Option<String>,
}

#[derive(Default)]
struct FolderFind {
    open: bool,
    focus: bool,
    query: Query,
    job: Option<FolderSearch>,
    hits: Vec<Hit>,
    status: String,
}

struct Palette {
    text: String,
    selected: usize,
    files: Vec<PathBuf>,
    rx: Option<Receiver<Vec<PathBuf>>>,
    fresh: bool,
}

#[derive(Clone)]
enum Pick {
    Cmd(Cmd),
    File(PathBuf),
    Line(usize),
}

struct Toast {
    text: String,
    error: bool,
    until: f64,
    since: f64,
}

pub struct App {
    platform: Platform,
    settings: Settings,
    stored_settings: Settings,
    loaded_font: String,
    docs: Vec<Doc>,
    active: usize,
    folder: Option<PathBuf>,
    tree: HashMap<PathBuf, Vec<(PathBuf, bool)>>,
    expanded: HashSet<PathBuf>,
    recent: Vec<PathBuf>,
    closed: Vec<PathBuf>,
    find: FindBar,
    folder_find: FolderFind,
    compare: Option<compare::Compare>,
    /// The window "Ask HexaAI", and the file and the part of it that it is about.
    ai: Option<(hexa_ai_client::Helper, u64, std::ops::Range<usize>)>,
    /// Shows only the text, without what is around it.
    alone: bool,
    steps: steps::Steps,
    palette: Option<Palette>,
    modal: Option<Modal>,
    closing: VecDeque<u64>,
    toasts: Vec<Toast>,
    /// Closed tabs whose place is shrinking: position, width, part that is left.
    gaps: Vec<(usize, f32, f32)>,
    /// The setting that the interface style was last made for.
    animated: Option<bool>,
    line_clip: Option<String>,
    focus_editor: bool,
    scroll_to_tab: bool,
    /// Fingers are in use: show the key bar and larger controls.
    touch: bool,
    last_touch: f64,
    /// Sticky "Select" of the key bar.
    shift: bool,
    narrow: bool,
    /// Close this document when its save completes.
    close_after: Option<u64>,
    pending_goto: Option<(PathBuf, usize, Range<usize>)>,
    last_session: Option<Session>,
    next_snapshot: f64,
    window: Option<(f32, f32)>,
    maximized: bool,
    title: String,
    exiting: bool,
    was_focused: bool,
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Subsequence match; higher is better.
fn fuzzy(hay: &str, needle: &str) -> Option<i32> {
    let (mut score, mut run, mut prev) = (0, 0, ' ');
    let mut want = needle.chars().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace()).peekable();
    for c in hay.chars() {
        let Some(w) = want.peek() else { break };
        if c.to_lowercase().next() == Some(*w) {
            want.next();
            run += 1;
            score += run * 2 + if !prev.is_alphanumeric() || (prev.is_lowercase() && c.is_uppercase()) { 8 } else { 0 };
        } else {
            run = 0;
        }
        prev = c;
    }
    want.peek().is_none().then(|| score - hay.chars().count() as i32 / 8)
}

impl App {
    /// The state shared by all platforms, still without documents.
    fn build(ctx: &Context, settings: Settings, saved: &Session, platform: Platform) -> Self {
        theme::install(ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self {
            stored_settings: settings.clone(),
            loaded_font: String::new(),
            settings,
            docs: vec![],
            active: 0,
            folder: saved.folder.clone(),
            tree: HashMap::new(),
            expanded: HashSet::new(),
            recent: saved.recent.clone(),
            closed: vec![],
            find: FindBar::default(),
            folder_find: FolderFind::default(),
            compare: None,
            ai: None,
            alone: false,
            steps: Default::default(),
            palette: None,
            modal: None,
            closing: VecDeque::new(),
            toasts: vec![],
            gaps: vec![],
            animated: None,
            line_clip: None,
            focus_editor: true,
            scroll_to_tab: true,
            last_session: None,
            next_snapshot: 0.0,
            window: saved.window,
            maximized: saved.maximized,
            title: String::new(),
            exiting: false,
            was_focused: true,
            platform,
            touch: false,
            last_touch: 0.0,
            shift: false,
            narrow: false,
            close_after: None,
            pending_goto: None,
        }
    }

    // ---- documents -----------------------------------------------------

    fn uid(&self) -> u64 {
        let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(1, |d| d.as_micros() as u64);
        self.docs.iter().map(|d| d.uid + 1).max().unwrap_or(0).max(now)
    }

    fn new_doc(&mut self) {
        let n = (1..).find(|n| !self.docs.iter().any(|d| d.title == format!("Untitled {n}"))).unwrap();
        let mut buf = Buffer::new("");
        (buf.tab, buf.spaces) = (self.settings.tab, self.settings.spaces);
        self.docs.push(Doc {
            uid: self.uid(),
            path: None,
            title: format!("Untitled {n}"),
            buf,
            view: View::default(),
            syntax: &syntax::all()[0],
            encoding: Encoding::Utf8,
            eol: Eol::DEFAULT,
            stamp: None,
            backed_up: None,
            grown: 0.0,
            width: 0.0,
        });
        self.activate(self.docs.len() - 1);
    }

    fn activate(&mut self, i: usize) {
        let uid = self.docs[i].uid;
        self.compare = self.compare.take().filter(|c| c.wait.is_some()).map(|mut c| {
            let (side, _) = c.wait.unwrap();
            c.side[side] = uid;
            c.wait = Some((side, true));
            c
        });
        self.active = i;
        self.focus_editor = true;
        self.scroll_to_tab = true;
        self.find.scope = None;
    }

    fn cur(&mut self) -> &mut Doc {
        &mut self.docs[self.active]
    }

    fn index(&self, uid: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.uid == uid)
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        // The deadline is set when it is first drawn.
        self.toasts.push(Toast { text: text.into(), error, until: 0.0, since: 0.0 });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    /// Builds a document from file content. Also tells whether line endings were mixed.
    fn doc_from_bytes(&self, path: &Path, bytes: &[u8], stamp: Option<Stamp>, force: Option<Encoding>) -> (Doc, bool) {
        let l = fileio::decode(bytes, force);
        let mut buf = Buffer::new(&l.text);
        let indented = l.text.lines().take(2000).any(|l| l.starts_with([' ', '\t']));
        if !indented {
            (buf.tab, buf.spaces) = (self.settings.tab, self.settings.spaces);
        } else if !buf.spaces {
            buf.tab = self.settings.tab;
        }
        buf.read_only = l.lossy;
        let title = file_name(path);
        let doc = Doc {
            uid: self.uid(),
            path: Some(path.to_owned()),
            syntax: syntax::detect(&title, l.text.lines().next().unwrap_or("")),
            title,
            buf,
            view: View::default(),
            encoding: l.encoding,
            eol: l.eol,
            stamp,
            backed_up: None,
            grown: 0.0,
            width: 0.0,
        };
        (doc, l.mixed_eol)
    }

    fn add_opened(&mut self, doc: Doc, mixed: bool) {
        let Some(path) = doc.path.clone() else { return };
        if doc.buf.read_only {
            self.toast(format!("{} contains binary data or invalid text, so it is opened read-only.", doc.title), false);
        }
        if mixed {
            self.toast(format!("{} mixes line endings. Saving will make them all {}.", doc.title, doc.eol.name()), false);
        }
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(20);
        if self.docs.get(self.active).is_some_and(|d| d.is_blank()) {
            self.docs[self.active] = Doc { grown: 1.0, ..doc };
            self.activate(self.active);
        } else {
            self.docs.push(doc);
            self.activate(self.docs.len() - 1);
        }
    }

    /// Replaces the text with the newly read file, as an undoable edit.
    fn finish_reload(&mut self, i: usize, new: Doc) {
        let d = &mut self.docs[i];
        d.buf.read_only = false;
        d.buf.set_text(&new.buf.rope().to_string());
        d.buf.mark_saved();
        d.buf.read_only = new.buf.read_only;
        (d.stamp, d.encoding, d.eol) = (new.stamp, new.encoding, new.eol);
    }

    /// The document's text as it goes to disk, after the clean-up chosen in the settings.
    fn prepare_save(&mut self, i: usize) -> Result<Vec<u8>, String> {
        let (trim, newline) = (self.settings.trim_on_save, self.settings.final_newline);
        let d = &mut self.docs[i];
        if trim {
            d.buf.trim_trailing();
        }
        if newline {
            d.buf.ensure_final_newline();
        }
        fileio::encode(d.buf.rope(), d.encoding, d.eol)
    }

    /// Records that the text of history state `point` is now stored at `path`.
    fn finish_save(&mut self, i: usize, path: PathBuf, stamp: Option<Stamp>, point: u64) {
        let d = &mut self.docs[i];
        d.stamp = stamp;
        d.buf.mark_saved_at(point);
        if d.path.as_ref() != Some(&path) {
            d.title = file_name(&path);
            let first = d.buf.line(0).into_owned();
            d.syntax = syntax::detect(&d.title, &first);
            d.buf.lex.clear();
        }
        d.path = Some(path.clone());
        if let Some(p) = path.parent() {
            self.tree.remove(p);
        }
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
    }

    /// Rebuilds a document from the session and its stored text.
    fn restore_text(&mut self, s: SavedDoc, text: &str) {
        let mut buf = Buffer::new(text);
        if !s.clean {
            buf.mark_unsaved();
        }
        buf.read_only = s.read_only;
        let doc = Doc {
            uid: s.uid,
            path: s.path.clone(),
            title: s.title.clone(),
            buf,
            view: View::default(),
            syntax: &syntax::all()[0],
            encoding: s.encoding,
            eol: s.eol,
            stamp: s.stamp,
            backed_up: Some(0),
            grown: 1.0,
            width: 0.0,
        };
        self.restore_view(doc, s);
    }

    fn restore_view(&mut self, mut doc: Doc, s: SavedDoc) {
        doc.syntax = syntax::by_name(&s.syntax);
        (doc.buf.tab, doc.buf.spaces) = (s.tab.clamp(1, 16), s.spaces);
        doc.buf.set_sels(s.sels, s.primary);
        doc.view.scroll = s.scroll;
        self.docs.push(doc);
    }

    /// Selects the place a search result pointed to, once its file is open.
    fn apply_goto(&mut self) {
        let Some((path, line, cols)) = self.pending_goto.take() else { return };
        if self.docs[self.active].path.as_ref() != Some(&path) {
            return;
        }
        let b = &self.docs[self.active].buf;
        // The file may have changed since the search.
        let line = line.min(b.lines() - 1);
        let (s, e) = (b.line_start(line), b.line_end(line));
        self.goto((s + cols.start).min(e)..(s + cols.end).min(e));
    }

    fn close_now(&mut self, uid: u64) {
        let Some(i) = self.index(uid) else { return };
        let d = self.docs.remove(i);
        if self.settings.animations {
            self.gaps.push((i, d.width * d.grown, 1.0));
        }
        self.closed.extend(d.path);
        if self.active > i || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if self.docs.is_empty() {
            self.new_doc();
        }
        self.activate(self.active);
    }

    fn pump_closing(&mut self) {
        while self.modal.is_none() && self.close_after.is_none() {
            let Some(uid) = self.closing.pop_front() else { break };
            let Some(i) = self.index(uid) else { continue };
            if self.docs[i].dirty() {
                self.activate(i);
                self.modal = Some(Modal::Close(uid));
            } else {
                self.close_now(uid);
            }
        }
    }

    // ---- background work -----------------------------------------------

    fn session(&self) -> Session {
        Session {
            docs: self
                .docs
                .iter()
                .filter(|d| !d.is_blank())
                .map(|d| SavedDoc {
                    uid: d.uid,
                    path: d.path.clone(),
                    title: d.title.clone(),
                    backup: KEEP_ALL_TEXTS || d.dirty() || d.path.is_none(),
                    clean: !d.dirty(),
                    read_only: d.buf.read_only,
                    encoding: d.encoding,
                    eol: d.eol,
                    syntax: d.syntax.name.into(),
                    // Huge multi-caret states are not worth keeping.
                    sels: if d.buf.sels.len() > 100 { vec![d.buf.main()] } else { d.buf.sels.clone() },
                    primary: d.buf.primary,
                    scroll: d.view.scroll,
                    tab: d.buf.tab,
                    spaces: d.buf.spaces,
                    stamp: d.stamp,
                })
                .collect(),
            active: self.docs[..self.active].iter().filter(|d| !d.is_blank()).count(),
            folder: self.folder.clone(),
            recent: self.recent.clone(),
            window: self.window,
            maximized: self.maximized,
        }
    }

    /// Hands changed state to the writer thread.
    fn snapshot(&mut self, done: Option<Sender<Result<(), String>>>) {
        let session = self.session();
        let mut texts = vec![];
        for d in &mut self.docs {
            if (KEEP_ALL_TEXTS || d.dirty() || d.path.is_none()) && !d.is_blank() {
                if d.backed_up != Some(d.buf.version) {
                    d.backed_up = Some(d.buf.version);
                    texts.push((d.uid, d.buf.rope().clone()));
                }
            } else {
                // The writer removes backups that are not needed.
                d.backed_up = None;
            }
        }
        if done.is_some() || !texts.is_empty() || self.last_session.as_ref() != Some(&session) {
            self.last_session = Some(session.clone());
            self.send_job(Job { session, texts, done });
        }
        if self.settings != self.stored_settings {
            match self.store_settings() {
                Ok(()) => self.stored_settings = self.settings.clone(),
                Err(e) => self.toast(format!("Can't save the settings: {e}"), true),
            }
        }
    }

    fn background(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        self.poll(ctx);
        if now >= self.next_snapshot {
            self.next_snapshot = now + SNAPSHOT_SECONDS;
            self.snapshot(None);
        }
        ctx.request_repaint_after(Duration::from_secs_f64(SNAPSHOT_SECONDS));
    }

    // ---- commands ------------------------------------------------------

    fn run(&mut self, ctx: &Context, cmd: Cmd) {
        let i = self.active;
        let syn = self.docs[i].syntax;
        let editing = !commands::def(cmd).global;
        if self.compare_run(cmd) {
            return;
        }
        self.steps.command(cmd);
        if self.steps.on && matches!(cmd, Cmd::Undo | Cmd::Redo) {
            self.toast("Undoing is not recorded. After a mistake, record again.", false);
        }
        match cmd {
            Cmd::Compare => self.start_compare(),
            Cmd::AskAi => self.ask_ai(),
            Cmd::Record => self.record(),
            Cmd::Play | Cmd::PlayAll => self.play(ctx, cmd == Cmd::PlayAll),
            Cmd::New => self.new_doc(),
            Cmd::Open => self.open_dialog(),
            Cmd::OpenFolder => self.open_folder_dialog(),
            Cmd::CloseFolder => self.folder = None,
            Cmd::Save => {
                self.save(i, false, false);
            }
            Cmd::SaveAs => {
                self.save(i, true, false);
            }
            Cmd::SaveAll => {
                for i in 0..self.docs.len() {
                    if !self.docs[i].dirty() {
                        continue;
                    }
                    // Only one file dialog can wait for an answer.
                    let asks = self.docs[i].path.is_none();
                    match self.save(i, false, false) {
                        Saved::Failed => break,
                        Saved::Pending if asks => break,
                        _ => {}
                    }
                }
            }
            Cmd::Reload => {
                if self.docs[i].dirty() && self.docs[i].path.is_some() {
                    self.modal = Some(Modal::Changed(self.docs[i].uid));
                } else {
                    let e = self.docs[i].encoding.sticky();
                    self.reload(i, e);
                }
            }
            Cmd::Close => self.closing.push_back(self.docs[i].uid),
            Cmd::CloseOthers => {
                self.closing = self.docs.iter().map(|d| d.uid).filter(|u| *u != self.docs[i].uid).collect()
            }
            Cmd::CloseAll => self.closing = self.docs.iter().map(|d| d.uid).collect(),
            Cmd::Reopen => {
                if let Some(p) = self.closed.pop() {
                    self.open_file(&p);
                }
            }
            Cmd::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Cmd::NextTab => self.activate((i + 1) % self.docs.len()),
            Cmd::PrevTab => self.activate((i + self.docs.len() - 1) % self.docs.len()),
            Cmd::Undo => self.cur().buf.undo(),
            Cmd::Redo => self.cur().buf.redo(),
            Cmd::Cut if self.docs[i].buf.read_only => {}
            Cmd::Cut | Cmd::Copy => {
                self.shift = false;
                let b = &mut self.docs[i].buf;
                let (text, whole) = if cmd == Cmd::Cut { b.cut() } else { b.copy() };
                editor::copy_to_clipboard(ctx, &text);
                self.line_clip = whole.then_some(text);
            }
            Cmd::Paste => self.paste(ctx),
            Cmd::SelectAll => self.cur().buf.select_all(),
            Cmd::SelectLine => self.cur().buf.select_line(),
            Cmd::AddNext => self.cur().buf.add_next_occurrence(),
            Cmd::SelectOccurrences => self.cur().buf.select_all_occurrences(),
            Cmd::CaretUp => self.cur().buf.add_caret_vertical(false),
            Cmd::CaretDown => self.cur().buf.add_caret_vertical(true),
            Cmd::SplitLines => self.cur().buf.split_into_lines(),
            Cmd::Duplicate => self.cur().buf.duplicate(),
            Cmd::DeleteLine => self.cur().buf.delete_lines(),
            Cmd::MoveUp => self.cur().buf.move_lines(false),
            Cmd::MoveDown => self.cur().buf.move_lines(true),
            Cmd::Join => self.cur().buf.join_lines(),
            Cmd::Indent => self.cur().buf.indent(),
            Cmd::Outdent => self.cur().buf.outdent(),
            Cmd::Comment => self.cur().buf.toggle_comment(syn),
            Cmd::Newline => {
                let b = &mut self.cur().buf;
                let ends = b.sels.iter().map(|s| Sel::caret(b.line_end(b.line_of(s.end())))).collect();
                let p = b.primary;
                b.set_sels(ends, p);
                b.newline(syn);
            }
            Cmd::Upper => self.cur().buf.change_case(Case::Upper),
            Cmd::Lower => self.cur().buf.change_case(Case::Lower),
            Cmd::Title => self.cur().buf.change_case(Case::Title),
            Cmd::SortAsc => self.cur().buf.map_lines(|v| v.sort_by_cached_key(|l| (l.to_lowercase(), l.clone()))),
            Cmd::SortDesc => self.cur().buf.map_lines(|v| {
                v.sort_by_cached_key(|l| std::cmp::Reverse((l.to_lowercase(), l.clone())))
            }),
            Cmd::Unique => self.cur().buf.map_lines(|v| {
                let mut seen = HashSet::new();
                v.retain(|l| seen.insert(l.clone()));
            }),
            Cmd::Reverse => self.cur().buf.map_lines(|v| v.reverse()),
            Cmd::Trim => self.cur().buf.trim_trailing(),
            Cmd::TabsToSpaces => self.cur().buf.convert_indent(true),
            Cmd::SpacesToTabs => self.cur().buf.convert_indent(false),
            Cmd::Find | Cmd::Replace => {
                let b = &self.docs[i].buf;
                let m = b.main();
                let one_line = b.line_of(m.start()) == b.line_of(m.end());
                self.find.origin = m.start();
                if !m.is_empty() && one_line {
                    self.find.query.text = b.text(m.start()..m.end());
                    if self.find.query.regex {
                        self.find.query.text = regex::escape(&self.find.query.text);
                    }
                }
                self.find.scope = (!m.is_empty() && !one_line).then(|| m.start()..m.end());
                self.find.open = true;
                self.find.replacing = cmd == Cmd::Replace;
                self.find.focus = true;
            }
            Cmd::FindNext => self.step(true),
            Cmd::FindPrev => self.step(false),
            Cmd::FindInFiles => {
                let b = &self.docs[i].buf;
                let m = b.main();
                if !m.is_empty() && b.line_of(m.start()) == b.line_of(m.end()) {
                    self.folder_find.query.text = b.text(m.start()..m.end());
                }
                self.folder_find.open = true;
                self.folder_find.focus = true;
            }
            Cmd::GotoLine => self.open_palette(ctx, ":"),
            Cmd::QuickOpen => self.open_palette(ctx, ""),
            Cmd::Palette => self.open_palette(ctx, ">"),
            Cmd::Bracket => {
                let b = &mut self.cur().buf;
                if let Some((_, to)) = b.matching_bracket() {
                    b.select(to, to);
                }
            }
            Cmd::JsonFormat | Cmd::JsonMinify => {
                let b = &mut self.cur().buf;
                let m = b.main();
                let r = if m.is_empty() { 0..b.len() } else { m.start()..m.end() };
                let unit = if b.spaces { " ".repeat(b.tab) } else { "\t".into() };
                let old = b.text(r.clone());
                match crate::json::format(&old, (cmd == Cmd::JsonFormat).then_some(&unit)) {
                    Ok(mut new) => {
                        if old.ends_with('\n') {
                            new.push('\n');
                        }
                        b.edit(vec![(r.start, r.end, new)], After::Map, Kind::Other);
                    }
                    Err(e) => self.toast(format!("This is not valid JSON: {e}"), true),
                }
            }
            Cmd::NumberLines => self.cur().buf.map_lines(|v| {
                let wide = v.len().to_string().len();
                v.iter_mut().enumerate().for_each(|(i, l)| *l = format!("{:>wide$}  {l}", i + 1));
            }),
            Cmd::Base64Encode | Cmd::Base64Decode | Cmd::UrlEncode | Cmd::UrlDecode => {
                let b = &mut self.cur().buf;
                let m = b.main();
                let r = if m.is_empty() { 0..b.len() } else { m.start()..m.end() };
                let old = b.text(r.clone());
                let new = match cmd {
                    Cmd::Base64Encode => Ok(crate::coding::base64(&old)),
                    Cmd::Base64Decode => crate::coding::from_base64(&old),
                    Cmd::UrlEncode => Ok(crate::coding::url(&old)),
                    _ => crate::coding::from_url(&old),
                };
                match new {
                    Ok(new) => b.edit(vec![(r.start, r.end, new)], After::Map, Kind::Other),
                    Err(e) => self.toast(e, true),
                }
            }
            Cmd::Mark => self.cur().buf.toggle_mark(),
            Cmd::ClearMarks => self.cur().buf.clear_marks(),
            Cmd::NextMark | Cmd::PrevMark => {
                if !self.cur().buf.to_mark(cmd == Cmd::NextMark) {
                    self.toast(format!("No bookmarks yet. {} sets one.", commands::def(Cmd::Mark).shortcut()), false);
                }
            }
            Cmd::Wrap => self.settings.wrap ^= true,
            Cmd::Whitespace => self.settings.whitespace ^= true,
            Cmd::LineNumbers => self.settings.line_numbers ^= true,
            Cmd::Sidebar => self.settings.sidebar ^= true,
            Cmd::ZoomIn => self.zoom(1.0),
            Cmd::ZoomOut => self.zoom(-1.0),
            Cmd::ZoomReset => self.settings.font_size = 14.0,
            Cmd::FullScreen => {
                let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!on));
            }
            Cmd::Focus => {
                self.alone ^= true;
                self.focus_editor = true;
            }
            Cmd::Settings => self.modal = Some(Modal::Settings),
            Cmd::About => self.modal = Some(Modal::About),
            Cmd::CopyPath => {
                if let Some(p) = &self.docs[i].path {
                    ctx.copy_text(p.display().to_string());
                }
            }
            Cmd::Reveal => {
                if let Some(p) = &self.docs[i].path {
                    reveal(p);
                }
            }
        }
        if editing {
            self.focus_editor = true;
            self.cur().view.reveal = cmd != Cmd::SelectAll;
        }
    }

    fn zoom(&mut self, by: f32) {
        self.settings.font_size = (self.settings.font_size + by).clamp(6.0, 60.0);
    }

    /// About the chosen text. With several carets, about the last one.
    fn ask_ai(&mut self) {
        if !hexa_ai_client::HERE {
            return;
        }
        let d = &self.docs[self.active];
        let s = d.buf.main();
        let r = s.start()..s.end();
        let text = d.buf.text(r.clone());
        // Plain text is a matter of writing, everything else of code.
        let kind = if d.syntax.name == "Plain Text" || d.syntax.name == "Markdown" { hexa_ai_client::Kind::Writing } else { hexa_ai_client::Kind::Code };
        self.ai = Some((hexa_ai_client::Helper::new(kind, text), d.uid, r));
    }
    fn ai_ui(&mut self, ctx: &Context) {
        let Some((mut ai, uid, r)) = self.ai.take() else { return };
        let mut open = true;
        let put = ai.show(ctx, &hexa_ui::TYPES, &mut open);
        if let (Some(put), Some(i)) = (put, self.index(uid)) {
            let b = &mut self.docs[i].buf;
            let (at, t) = match put {
                hexa_ai_client::Put::Instead(t) => (r, t),
                hexa_ai_client::Put::Behind(t) => (r.end..r.end, format!("\n{t}")),
            };
            // The file can have been loaded again meanwhile.
            let end = b.len();
            b.select(at.start.min(end), at.end.min(end));
            b.insert(&t.replace("\r\n", "\n"));
            self.focus_editor = true;
        } else if open {
            self.ai = Some((ai, uid, r));
        } else {
            self.focus_editor = true;
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.modal.is_some() || self.ai.is_some() {
            return;
        }
        let editor = ctx.memory(|m| m.has_focus(Id::unique("editor")));
        let mut cmds = vec![];
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let Event::Key { key, pressed: true, modifiers, .. } = e else { return true };
                match commands::lookup(*modifiers, *key) {
                    Some(d) if available(d.cmd) && (d.global || editor) => {
                        cmds.push(d.cmd);
                        false
                    }
                    _ => true,
                }
            })
        });
        for c in cmds {
            self.palette = None;
            self.run(ctx, c);
        }
    }

    // ---- find ----------------------------------------------------------

    fn update_matches(&mut self) {
        let d = &self.docs[self.active];
        if !self.find.open {
            self.find.hits.clear();
            self.find.key = None;
            return;
        }
        let key = (d.uid, d.buf.version, self.find.query.clone(), self.find.scope.clone());
        if self.find.key.as_ref() == Some(&key) {
            return;
        }
        self.find.error = None;
        self.find.hits = match self.find.query.compile() {
            Ok(Some(re)) => search::find_all(d.buf.rope(), &re),
            Ok(None) => vec![],
            Err(e) => {
                self.find.error = Some(e);
                vec![]
            }
        };
        if let Some(s) = &self.find.scope {
            self.find.hits.retain(|m| m.start >= s.start && m.end <= s.end);
        }
        self.find.key = Some(key);
    }

    fn step(&mut self, forward: bool) {
        if !self.find.open {
            if self.find.query.text.is_empty() {
                return;
            }
            self.find.open = true;
        }
        self.update_matches();
        let m = self.docs[self.active].buf.main();
        let h = &self.find.hits;
        let hit = if forward {
            h.iter().find(|r| r.start >= m.end() && (!m.is_empty() || r.start >= m.head)).or(h.first())
        } else {
            h.iter().rev().find(|r| r.end <= m.start()).or(h.last())
        };
        if let Some(r) = hit.cloned() {
            self.goto(r);
        }
    }

    fn goto(&mut self, r: Range<usize>) {
        let d = self.cur();
        d.buf.select(r.start, r.end);
        d.view.reveal = true;
        d.view.center = true;
    }

    fn replace(&mut self, all: bool) {
        self.update_matches();
        let q = self.find.query.clone();
        let Ok(Some(re)) = q.compile() else { return };
        let d = &mut self.docs[self.active];
        let m = d.buf.main();
        let scope = if all {
            self.find.scope.clone().unwrap_or(0..d.buf.len())
        } else if self.find.hits.contains(&(m.start()..m.end())) {
            m.start()..m.end()
        } else {
            return self.step(true);
        };
        let before = d.buf.len();
        let n = search::replace(&mut d.buf, &q, &re, &self.find.with, scope, all);
        let after = d.buf.len();
        if let Some(s) = &mut self.find.scope {
            s.end = (s.end + after).saturating_sub(before).max(s.start);
        }
        if all {
            self.toast(format!("Replaced {n} {}", if n == 1 { "match" } else { "matches" }), false);
        } else {
            self.step(true);
        }
    }

    fn find_bar(&mut self, ui: &mut Ui) {
        let open = self.find.open;
        if open {
            self.update_matches();
        }
        let (enter, shift, esc) =
            ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
        let mut close = false;
        let (mut next, mut prev, mut one, mut all, mut changed) = (false, false, false, false, false);
        let frame = Frame::side_top_panel(ui.style()).inner_margin(8);
        Panel::top("find").frame(frame).show_collapsible(ui, &mut open.clone(), |ui| {
            let f = &mut self.find;
            let narrow = self.narrow;
            let width = if narrow { ui.available_width() - 16.0 } else { 280.0 };
            flow(ui, narrow, |ui| {
                let r = ui.add(TextEdit::singleline(&mut f.query.text).id_salt("find").hint_text("Find").desired_width(width));
                if std::mem::take(&mut f.focus) {
                    r.request_focus();
                    select_all_text(ui.ctx(), r.id, &f.query.text);
                }
                changed |= r.changed();
                if r.lost_focus() && enter {
                    (next, prev) = (!shift, shift);
                    r.request_focus();
                }
                close |= (r.has_focus() || r.lost_focus()) && esc;
                changed |= ui.toggle_value(&mut f.query.case, "Aa").on_hover_text("Match case").changed();
                changed |= ui.toggle_value(&mut f.query.word, "“ab”").on_hover_text("Whole words").changed();
                changed |= ui.toggle_value(&mut f.query.regex, ".*").on_hover_text("Regular expression").changed();
                let d = &self.docs[self.active];
                let mut scoped = f.scope.is_some();
                if ui.toggle_value(&mut scoped, "In selection").changed() {
                    let m = d.buf.main();
                    f.scope = (scoped && !m.is_empty()).then(|| m.start()..m.end());
                }
                prev |= ui.button("↑").on_hover_text("Previous (Shift+Enter)").clicked();
                next |= ui.button("↓").on_hover_text("Next (Enter)").clicked();
                let m = d.buf.main();
                match (&f.error, f.hits.len()) {
                    (Some(e), _) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    (_, 0) if f.query.text.is_empty() => {}
                    (_, 0) => {
                        ui.weak("No matches");
                    }
                    (_, n) => {
                        let at = f.hits.partition_point(|h| h.start < m.start());
                        let on = f.hits.get(at).is_some_and(|h| *h == (m.start()..m.end()));
                        ui.weak(if on { format!("{} of {n}", at + 1) } else { format!("{n} matches") });
                    }
                }
                tail(ui, narrow, |ui| {
                    close |= ui.button("×").on_hover_text("Close (Esc)").clicked();
                    if ui.selectable_label(f.replacing, "Replace").clicked() {
                        f.replacing ^= true;
                    }
                });
            });
            if f.replacing {
                flow(ui, narrow, |ui| {
                    let hint = if f.query.regex { "Replace with ($1, \\n)" } else { "Replace with" };
                    let r = ui.add(TextEdit::singleline(&mut f.with).id_salt("with").hint_text(hint).desired_width(width));
                    if r.lost_focus() && enter {
                        one = true;
                        r.request_focus();
                    }
                    close |= (r.has_focus() || r.lost_focus()) && esc;
                    one |= ui.button("Replace").clicked();
                    all |= ui.button("Replace All").clicked();
                });
            }
        });
        if !open {
            return; // still sliding away
        }
        if changed {
            // Search as you type, from where the search began.
            self.update_matches();
            let o = self.find.origin;
            let hit = self.find.hits.iter().find(|r| r.start >= o).or(self.find.hits.first()).cloned();
            if let Some(r) = hit {
                self.goto(r);
            }
        }
        if next || prev {
            self.step(next);
            self.find.origin = self.docs[self.active].buf.main().start();
        }
        if one || all {
            self.replace(all);
        }
        if close {
            self.find.open = false;
            self.find.scope = None;
            self.focus_editor = true;
        }
    }

    fn folder_find_panel(&mut self, ui: &mut Ui) {
        let mut open = None;
        let mut close = false;
        let mut start = false;
        let panel = Panel::bottom("folder_find").resizable(true).drag_to_open(false).default_size(240.0).min_size(100.0);
        panel.show_collapsible(ui, &mut self.folder_find.open.clone(), |ui| {
            ui.add_space(4.0);
            let f = &mut self.folder_find;
            let narrow = self.narrow;
            let width = if narrow { ui.available_width() - 16.0 } else { 280.0 };
            flow(ui, narrow, |ui| {
                let r = ui.add(TextEdit::singleline(&mut f.query.text).id_salt("ff").hint_text("Find in files").desired_width(width));
                if std::mem::take(&mut f.focus) {
                    r.request_focus();
                    select_all_text(ui.ctx(), r.id, &f.query.text);
                }
                start |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                close |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
                ui.toggle_value(&mut f.query.case, "Aa").on_hover_text("Match case");
                ui.toggle_value(&mut f.query.word, "“ab”").on_hover_text("Whole words");
                ui.toggle_value(&mut f.query.regex, ".*").on_hover_text("Regular expression");
                start |= ui.button("Search").clicked();
                if f.job.is_some() {
                    ui.spinner();
                    if ui.button("Stop").clicked() {
                        f.job = None;
                        f.status = format!("Stopped after {} matches", f.hits.len());
                    }
                } else {
                    ui.weak(&f.status);
                }
                tail(ui, narrow, |ui| close |= ui.button("×").on_hover_text("Close (Esc)").clicked());
            });
            ui.separator();
            let root = self.folder.clone().unwrap_or_default();
            ScrollArea::both().auto_shrink(false).show_rows(ui, 20.0, f.hits.len(), |ui, range| {
                for i in range {
                    let h = &f.hits[i];
                    let rel = h.path.strip_prefix(&root).unwrap_or(&h.path);
                    ui.horizontal(|ui| {
                        let place = format!("{}:{}", rel.display(), h.line + 1);
                        let r = ui.add(Button::new(RichText::new(place).color(ui.visuals().hyperlink_color)).frame(false));
                        let p = ui.add(Button::new(RichText::new(&h.preview).monospace().size(12.0)).frame(false));
                        if r.clicked() || p.clicked() {
                            open = Some(i);
                        }
                    });
                }
            });
        });
        if close {
            self.folder_find.open = false;
            self.folder_find.job = None;
            self.focus_editor = true;
        }
        if start {
            self.start_folder_search(ui.ctx());
        }
        if let Some(i) = open {
            let h = &self.folder_find.hits[i];
            let path = h.path.clone();
            self.pending_goto = Some((path.clone(), h.line, h.cols.clone()));
            if self.open_file(&path) {
                self.apply_goto();
            }
        }
    }

    // ---- palette -------------------------------------------------------

    fn open_palette(&mut self, ctx: &Context, prefix: &str) {
        let (files, rx) = self.list_files(ctx);
        self.palette = Some(Palette { text: prefix.into(), selected: 0, files, rx, fresh: true });
    }

    fn picks(&self, p: &Palette) -> Vec<(String, String, Pick)> {
        if let Some(q) = p.text.strip_prefix(':') {
            return match q.trim().parse::<usize>() {
                Ok(n) => vec![(format!("Go to line {n}"), String::new(), Pick::Line(n))],
                Err(_) => {
                    let n = self.docs[self.active].buf.lines();
                    vec![(format!("Type a line number from 1 to {n}"), String::new(), Pick::Line(0))]
                }
            };
        }
        let mut out: Vec<(i32, String, String, Pick)> = vec![];
        if let Some(q) = p.text.strip_prefix('>') {
            for d in commands::ALL.iter().filter(|d| available(d.cmd)) {
                if let Some(s) = fuzzy(d.name, q) {
                    out.push((s, d.name.into(), d.shortcut(), Pick::Cmd(d.cmd)));
                }
            }
        } else {
            let root = self.folder.clone().unwrap_or_default();
            let mut seen = HashSet::new();
            let open = self.docs.iter().filter_map(|d| d.path.as_ref());
            for f in open.chain(&self.recent).chain(&p.files) {
                let name = file_name(f);
                let rel = f.strip_prefix(&root).map_or_else(|_| show_path(f), |r| r.display().to_string());
                let score = fuzzy(&name, &p.text).map(|s| s + 20).or_else(|| fuzzy(&rel, &p.text));
                if let Some(s) = score {
                    if seen.insert(f) {
                        out.push((s, name, rel, Pick::File(f.clone())));
                    }
                }
            }
        }
        let empty = p.text.is_empty() || p.text == ">";
        if !empty {
            out.sort_by_key(|o| -o.0);
        }
        out.truncate(200);
        out.into_iter().map(|(_, a, b, c)| (a, b, c)).collect()
    }

    fn palette_ui(&mut self, ctx: &Context) {
        let k = ctx.animate_bool_responsive(Id::unique("palette_in"), self.palette.is_some());
        let Some(mut p) = self.palette.take() else { return };
        if let Some(files) = p.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            p.files = files;
            p.rx = None;
        }
        let picks = self.picks(&p);
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        let n = picks.len().max(1);
        p.selected = p.selected.min(n - 1);
        if up {
            p.selected = (p.selected + n - 1) % n;
        }
        if down {
            p.selected = (p.selected + 1) % n;
        }
        let mut chosen = enter.then_some(p.selected);
        let width = (ctx.content_rect().width() - 40.0).min(600.0);
        let area = egui::Area::new(Id::unique("palette"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, if self.narrow { 8.0 } else { 60.0 } - 14.0 * (1.0 - k)))
            .show(ctx, |ui| {
                Frame::popup(ui.style()).inner_margin(8).show(ui, |ui| {
                    ui.set_width(width);
                    let r = ui.add(
                        TextEdit::singleline(&mut p.text)
                            .hint_text("File name,  > command,  : line")
                            .desired_width(f32::INFINITY),
                    );
                    if std::mem::take(&mut p.fresh) {
                        r.request_focus();
                        let end = egui::text::CCursor::new(p.text.chars().count());
                        set_text_selection(ui.ctx(), r.id, end, end);
                    }
                    if r.changed() {
                        p.selected = 0;
                    }
                    ui.add_space(4.0);
                    if picks.is_empty() {
                        ui.weak(if p.rx.is_some() { "Listing files…" } else { "Nothing found" });
                    }
                    ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (i, (name, extra, _)) in picks.iter().enumerate() {
                            let r = row(ui, name, extra, i == p.selected);
                            if i == p.selected && (up || down) {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() {
                                chosen = Some(i);
                            }
                        }
                    });
                })
            });
        let outside = ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer();
        if let Some((_, _, pick)) = chosen.and_then(|c| picks.get(c)) {
            self.focus_editor = true;
            match pick.clone() {
                Pick::Cmd(c) => self.run(ctx, c),
                Pick::File(f) => {
                    self.open_file(&f);
                }
                Pick::Line(0) => self.palette = Some(p),
                Pick::Line(l) => {
                    let b = &self.docs[self.active].buf;
                    let at = b.line_start(l.min(b.lines()) - 1);
                    self.goto(at..at);
                }
            }
        } else if esc || outside {
            self.focus_editor = true;
        } else {
            self.palette = Some(p);
        }
    }

    // ---- window parts --------------------------------------------------

    fn menu_item(&self, ui: &mut Ui, cmd: Cmd, out: &mut Vec<Cmd>) {
        if !available(cmd) {
            return;
        }
        let d = commands::def(cmd);
        let s = &self.settings;
        let on = match cmd {
            Cmd::Wrap => Some(s.wrap),
            Cmd::Whitespace => Some(s.whitespace),
            Cmd::LineNumbers => Some(s.line_numbers),
            Cmd::Sidebar => Some(s.sidebar),
            Cmd::Record => Some(self.steps.on),
            _ => None,
        };
        let doc = &self.docs[self.active];
        let enabled = match cmd {
            Cmd::Undo => doc.buf.can_undo(),
            Cmd::Redo => doc.buf.can_redo(),
            Cmd::Reopen => !self.closed.is_empty(),
            Cmd::Reload | Cmd::CopyPath | Cmd::Reveal => doc.path.is_some(),
            Cmd::CloseFolder => self.folder.is_some(),
            _ => true,
        };
        let name = match on {
            Some(true) => format!("•  {}", d.name),
            Some(false) => format!("    {}", d.name),
            None => d.name.into(),
        };
        if ui.add_enabled(enabled, Button::new(name).shortcut_text(d.shortcut())).clicked() {
            out.push(cmd);
            ui.close();
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        use Cmd::*;
        let menus: [(&str, &[&[Cmd]]); 5] = [
            (
                "File",
                &[
                    &[New, Open, OpenFolder, CloseFolder],
                    &[Save, SaveAs, SaveAll, Reload],
                    &[CopyPath, Reveal],
                    &[Close, CloseOthers, CloseAll, Reopen],
                    &[Settings, Exit],
                ],
            ),
            (
                "Edit",
                &[
                    &[Undo, Redo],
                    &[Cut, Copy, Paste],
                    &[Duplicate, DeleteLine, MoveUp, MoveDown, Join],
                    &[Comment, Indent, Outdent],
                    if hexa_ai_client::HERE { &[AskAi] } else { &[] },
                ],
            ),
            (
                "Selection",
                &[
                    &[SelectAll, SelectLine, SplitLines],
                    &[AddNext, SelectOccurrences, CaretUp, CaretDown],
                ],
            ),
            (
                "Search",
                &[&[Find, Replace, FindNext, FindPrev], &[FindInFiles, Compare], &[QuickOpen, GotoLine, Bracket], &[Mark, NextMark, PrevMark, ClearMarks]],
            ),
            (
                "View",
                &[
                    &[Palette],
                    &[Wrap, LineNumbers, Whitespace, Sidebar],
                    &[ZoomIn, ZoomOut, ZoomReset, FullScreen, Focus],
                    &[About],
                ],
            ),
        ];
        let mut recent = None;
        let narrow = self.narrow;
        Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let mut all = |ui: &mut Ui| for (name, groups) in menus {
                    ui.menu_button(name, |ui| {
                        ui.set_min_width(if narrow { 200.0 } else { 230.0 });
                        for (i, group) in groups.iter().enumerate() {
                            if i > 0 {
                                ui.separator();
                            }
                            for c in *group {
                                self.menu_item(ui, *c, out);
                            }
                            if name == "File" && i == 0 {
                                ui.menu_button("Open Recent", |ui| {
                                    if self.recent.is_empty() {
                                        ui.weak("No recent files");
                                    }
                                    for p in &self.recent {
                                        if ui.button(show_path(p)).clicked() {
                                            recent = Some(p.clone());
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        }
                        if name == "Edit" {
                            ui.separator();
                            ui.menu_button("Transform", |ui| {
                                for c in [
                                    Upper, Lower, Title, SortAsc, SortDesc, Unique, Reverse, Trim, TabsToSpaces,
                                    SpacesToTabs, NumberLines, JsonFormat, JsonMinify, Base64Encode, Base64Decode,
                                    UrlEncode, UrlDecode,
                                ] {
                                    self.menu_item(ui, c, out);
                                }
                            });
                            ui.menu_button("Steps", |ui| {
                                for c in [Record, Play, PlayAll] {
                                    self.menu_item(ui, c, out);
                                }
                            });
                        }
                    });
                };
                if narrow {
                    ui.menu_button("Menu", all);
                    ui.separator();
                    for c in [Sidebar, Open, Save, Find] {
                        if ui.button(commands::def(c).name.trim_end_matches('…').replace("Open File", "Open")).clicked() {
                            out.push(c);
                        }
                    }
                } else {
                    all(ui);
                }
            });
        });
        if let Some(p) = recent {
            self.open_file(&p);
        }
    }

    fn tab_bar(&mut self, ui: &mut Ui, t: &Theme, out: &mut Vec<Cmd>) {
        let mut activate = None;
        let mut close = None;
        let mut swap = None;
        let step = if self.settings.animations { ui.input(|i| i.stable_dt).min(0.05) / 0.14 } else { 1.0 };
        for d in &mut self.docs {
            d.grown = (d.grown + step).min(1.0);
        }
        for g in &mut self.gaps {
            g.2 -= step;
        }
        self.gaps.retain(|g| g.2 > 0.0);
        if !self.gaps.is_empty() || self.docs.iter().any(|d| d.grown < 1.0) {
            ui.ctx().request_repaint();
        }
        let mut widths = vec![];
        let frame = Frame::new().fill(t.panel);
        Panel::top("tabs").frame(frame).exact_size(34.0).show_separator_line(false).show(ui, |ui| {
            ScrollArea::horizontal()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let mut rects = vec![];
                        let mut marker = None;
                        let left = ui.min_rect().left();
                        let gap = |ui: &mut Ui, hit: &dyn Fn(usize) -> bool| {
                            for g in self.gaps.iter().filter(|g| hit(g.0)) {
                                ui.allocate_exact_size(vec2(g.1 * g.2 * g.2, 34.0), Sense::hover());
                            }
                        };
                        for (i, d) in self.docs.iter().enumerate() {
                            gap(ui, &|at| at == i);
                            let on = i == self.active;
                            let color = if on { t.fg } else { t.dim };
                            // Tell equal names apart by their folder.
                            let twin = self.docs.iter().any(|o| o.uid != d.uid && o.title == d.title);
                            let dir = d.path.as_deref().and_then(Path::parent).map(file_name);
                            let label = match dir {
                                Some(dir) if twin => format!("{} · {dir}", d.title),
                                _ => d.title.clone(),
                            };
                            let g = ui.painter().layout_no_wrap(label, FontId::proportional(13.0), color);
                            let full = g.size().x + 44.0;
                            widths.push(full);
                            let grown = egui::emath::easing::cubic_out(d.grown);
                            let (rect, _) = ui.allocate_exact_size(vec2(full * grown, 34.0), Sense::hover());
                            let paint = ui.painter().with_clip_rect(rect.expand2(vec2(1.0, 0.0)).intersect(ui.clip_rect()));
                            let id = Id::unique(("tab", d.uid));
                            let r = ui.interact(rect, id, Sense::click_and_drag());
                            rects.push((rect, r.dragged()));
                            let near = theme::fade(ui, id.with("fade"), r.hovered());
                            if on {
                                paint.rect_filled(rect, 0.0, t.bg);
                                marker = Some(rect.x_range());
                                if d.grown == 1.0 && std::mem::take(&mut self.scroll_to_tab) {
                                    ui.scroll_to_rect(rect, None);
                                }
                            } else if near > 0.0 {
                                paint.rect_filled(rect, 0.0, t.line.gamma_multiply(near));
                            }
                            paint.vline(rect.right(), rect.y_range().shrink(8.0), Stroke::new(1.0, t.border));
                            paint.galley(pos2(rect.left() + 14.0, rect.center().y - g.size().y / 2.0), g, color);
                            let c = pos2(rect.right() - 16.0, rect.center().y);
                            let xr = egui::Rect::from_center_size(c, vec2(20.0, 20.0));
                            let x = ui.interact(xr, id.with("x"), Sense::click()).on_hover_text("Close");
                            if d.dirty() && !x.hovered() {
                                paint.circle_filled(c, 4.0, if on { t.accent } else { t.dim });
                            } else if d.grown == 1.0 && (on || r.hovered() || x.hovered()) {
                                if x.hovered() {
                                    paint.rect_filled(xr, 4.0, t.faint);
                                }
                                for s in [-1.0, 1.0] {
                                    paint.line_segment(
                                        [c + vec2(-3.5, -3.5 * s), c + vec2(3.5, 3.5 * s)],
                                        Stroke::new(1.3, color),
                                    );
                                }
                            }
                            if x.clicked() || r.middle_clicked() {
                                close = Some(d.uid);
                            } else if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                                activate = Some(i);
                            }
                            r.context_menu(|ui| {
                                activate = Some(i);
                                for c in [Cmd::Close, Cmd::CloseOthers, Cmd::CloseAll, Cmd::CopyPath, Cmd::Reveal] {
                                    self.menu_item(ui, c, out);
                                }
                            });
                            if let Some(p) = &d.path {
                                r.on_hover_text(show_path(p));
                            }
                        }
                        gap(ui, &|at| at >= self.docs.len());
                        // The mark of the active tab slides along.
                        if let Some(x) = marker {
                            let time = ui.style().animation_time;
                            let at = |name, x: f32| left + ui.ctx().animate_value_with_time(Id::unique(name), x - left, time);
                            let (a, b) = (at("tab_mark_a", x.min), at("tab_mark_b", x.max));
                            let y = ui.min_rect().top() + 1.0;
                            ui.painter().hline(a..=b, y, Stroke::new(2.0, t.accent));
                        }
                        // Drag to reorder.
                        if let Some(from) = rects.iter().position(|r| r.1) {
                            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                                let to = rects.iter().position(|r| r.0.x_range().contains(p.x));
                                if let Some(to) = to.filter(|to| *to != from) {
                                    // Only once it would land under the pointer, to avoid flicker.
                                    let w = rects[from].0.width();
                                    let r = rects[to].0;
                                    if (to > from && p.x > r.right() - w) || (to < from && p.x < r.left() + w) {
                                        swap = Some((from, to));
                                    }
                                }
                            }
                        }
                        let (rest, _) = ui.allocate_exact_size(vec2(ui.available_width().max(30.0), 34.0), Sense::hover());
                        if ui.interact(rest, Id::unique("tabs_rest"), Sense::click()).double_clicked() {
                            out.push(Cmd::New);
                        }
                    });
                });
        });
        for (d, w) in self.docs.iter_mut().zip(widths) {
            d.width = w;
        }
        if let Some(i) = activate {
            if i != self.active {
                self.activate(i);
            }
            self.focus_editor = true;
        }
        if let Some((from, to)) = swap {
            let d = self.docs.remove(from);
            self.docs.insert(to, d);
            self.active = to;
        }
        if let Some(uid) = close {
            self.closing.push_back(uid);
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let mut reopen = None;
        let mut out = vec![];
        Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let d = &mut self.docs[self.active];
                let (l, c) = d.buf.line_col();
                let place = if self.narrow { format!("{l}:{c}") } else { format!("Ln {l}, Col {c}") };
                if ui.add(Button::new(place).frame(false)).on_hover_text("Go to line").clicked() {
                    out.push(Cmd::GotoLine);
                }
                if self.steps.on && ui.add(Button::new(RichText::new("● Recording").color(ui.visuals().error_fg_color)).frame(false)).on_hover_text("Click to end").clicked() {
                    out.push(Cmd::Record);
                }
                let chars: usize = d.buf.sels.iter().map(|s| s.end() - s.start()).sum();
                if d.buf.sels.len() > 1 && !self.narrow {
                    ui.weak(format!("{} selections", d.buf.sels.len()));
                }
                if chars > 0 && !self.narrow {
                    ui.weak(format!("{chars} selected"));
                }
                if d.buf.read_only {
                    ui.colored_label(ui.visuals().warn_fg_color, "Read-only");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.menu_button(d.syntax.name, |ui| {
                        ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                            for s in syntax::all() {
                                if ui.selectable_label(s.name == d.syntax.name, s.name).clicked() {
                                    d.syntax = s;
                                    d.buf.lex.clear();
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.menu_button(d.eol.name(), |ui| {
                        for (e, label) in [(Eol::Crlf, "CRLF (Windows)"), (Eol::Lf, "LF (Unix)"), (Eol::Cr, "CR (classic Mac)")] {
                            if ui.selectable_label(d.eol == e, label).clicked() {
                                if d.eol != e {
                                    d.eol = e;
                                    d.buf.mark_unsaved();
                                }
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button(d.encoding.name(), |ui| {
                        ui.menu_button("Save with encoding", |ui| {
                            for e in Encoding::all() {
                                if ui.selectable_label(d.encoding == e, e.name()).clicked() {
                                    if d.encoding != e {
                                        d.encoding = e;
                                        d.buf.mark_unsaved();
                                    }
                                    ui.close();
                                }
                            }
                        });
                        if d.path.is_some() {
                            ui.menu_button("Reopen with encoding", |ui| {
                                for e in Encoding::all() {
                                    if ui.selectable_label(d.encoding == e, e.name()).clicked() {
                                        reopen = Some(e);
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
                    let indent = if d.buf.spaces { format!("Spaces: {}", d.buf.tab) } else { format!("Tabs: {}", d.buf.tab) };
                    ui.menu_button(indent, |ui| {
                        for spaces in [true, false] {
                            if ui.radio(d.buf.spaces == spaces, if spaces { "Indent with spaces" } else { "Indent with tabs" }).clicked() {
                                d.buf.spaces = spaces;
                            }
                        }
                        ui.separator();
                        for w in [2, 3, 4, 8] {
                            if ui.radio(d.buf.tab == w, format!("Width {w}")).clicked() {
                                d.buf.tab = w;
                            }
                        }
                        ui.separator();
                        for c in [Cmd::TabsToSpaces, Cmd::SpacesToTabs] {
                            if ui.button(commands::def(c).name).clicked() {
                                out.push(c);
                                ui.close();
                            }
                        }
                    });
                });
            });
        });
        if let Some(e) = reopen {
            if self.docs[self.active].dirty() {
                self.toast("Save or undo your changes before reopening with another encoding.", true);
            } else {
                self.reload(self.active, Some(e));
            }
        }
        for c in out {
            self.run(ui.ctx(), c);
        }
    }

    // ---- sidebar -------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let mut act = TreeAct::default();
        let row = if self.touch { 34.0 } else { 23.0 };
        let panel = if self.narrow {
            Panel::left("sidebar_narrow").resizable(false).exact_size(ui.available_width() * 0.75)
        } else {
            Panel::left("sidebar").resizable(true).drag_to_open(false).default_size(230.0).min_size(140.0)
        };
        panel.show_collapsible(ui, &mut self.settings.sidebar.clone(), |ui| {
            ui.add_space(6.0);
            let Some(root) = self.folder.clone() else {
                ui.vertical_centered(|ui| {
                    ui.add_space(20.0);
                    ui.weak("No folder open");
                    ui.add_space(6.0);
                    if !can_open_folder() {
                        ui.weak("This browser can't open folders.");
                    } else if ui.button("Open Folder…").clicked() {
                        out.push(Cmd::OpenFolder);
                    }
                });
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(file_name(&root)).on_hover_text(show_path(&root));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new("⟳").frame(false)).on_hover_text("Refresh").clicked() {
                        self.tree.clear();
                        self.refresh_folder();
                    }
                    if ui.add(Button::new("+").frame(false)).on_hover_text("New file").clicked() {
                        act.prompt = Some((PromptKind::NewFile(root.clone()), String::new()));
                    }
                });
            });
            if self.folder_offline() {
                ui.weak("The browser needs your permission to read this folder again.");
                if ui.button("Reconnect").clicked() {
                    self.reconnect_folder();
                }
                return;
            }
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.tree_level(ui, &root, 0, row, &mut act);
            });
        });
        if let Some(p) = act.open {
            self.open_file(&p);
            if self.narrow {
                self.settings.sidebar = false;
            }
        }
        if let Some((kind, text)) = act.prompt {
            self.modal = Some(Modal::Prompt { kind, text, error: String::new(), fresh: true });
        }
    }

    fn tree_level(&mut self, ui: &mut Ui, dir: &Path, depth: usize, row: f32, act: &mut TreeAct) {
        if !self.tree.contains_key(dir) {
            let mut v = self.list_dir(dir);
            v.sort_by_cached_key(|(p, d)| (!d, file_name(p).to_lowercase()));
            self.tree.insert(dir.to_owned(), v);
        }
        let entries = self.tree[dir].clone();
        let current = self.docs[self.active].path.clone();
        for (p, is_dir) in entries {
            let id = Id::unique(("tree", &p));
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
            state.set_open(self.expanded.contains(&p));
            let k = if is_dir { state.openness(ui.ctx()) } else { 0.0 };
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::click());
            if ui.is_rect_visible(rect) {
                let v = ui.visuals();
                if current.as_ref() == Some(&p) {
                    ui.painter().rect_filled(rect, 4.0, v.selection.bg_fill);
                } else {
                    let near = theme::fade(ui, r.id.with("fade"), r.hovered() || r.context_menu_opened());
                    ui.painter().rect_filled(rect, 4.0, v.widgets.inactive.bg_fill.gamma_multiply(near));
                }
                let x = rect.left() + 6.0 + depth as f32 * 14.0;
                let (y, dim) = (rect.center().y, v.weak_text_color());
                if is_dir {
                    let c = pos2(x + 4.0, y);
                    let turn = egui::emath::Rot2::from_angle(k * std::f32::consts::FRAC_PI_2);
                    let pts = [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)].map(|v| c + turn * v).to_vec();
                    ui.painter().line(pts, Stroke::new(1.3, dim));
                }
                let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                clip.text(pos2(x + 14.0, y), Align2::LEFT_CENTER, file_name(&p), FontId::proportional(13.0), v.text_color());
            }
            if r.clicked() {
                if !is_dir {
                    act.open = Some(p.clone());
                } else if !self.expanded.remove(&p) {
                    self.expanded.insert(p.clone());
                }
            }
            r.context_menu(|ui| {
                let into = if is_dir { p.clone() } else { dir.to_owned() };
                if ui.button("New File…").clicked() {
                    act.prompt = Some((PromptKind::NewFile(into.clone()), String::new()));
                    ui.close();
                }
                if ui.button("New Folder…").clicked() {
                    act.prompt = Some((PromptKind::NewFolder(into), String::new()));
                    ui.close();
                }
                if !cfg!(target_arch = "wasm32") && ui.button("Rename…").clicked() {
                    act.prompt = Some((PromptKind::Rename(p.clone()), file_name(&p)));
                    ui.close();
                }
                if cfg!(target_arch = "wasm32") {
                    return;
                }
                ui.separator();
                if ui.button("Copy Path").clicked() {
                    ui.ctx().copy_text(p.display().to_string());
                    ui.close();
                }
                if ui.button(commands::REVEAL).clicked() {
                    reveal(&p);
                    ui.close();
                }
            });
            if k > 0.0 || (is_dir && state.is_open()) {
                state.show_body_unindented(ui, |ui| self.tree_level(ui, &p, depth + 1, row, act));
            }
        }
    }

    // ---- dialogs -------------------------------------------------------

    fn modal_ui(&mut self, ctx: &Context) {
        let id = Id::unique("modal");
        let k = ctx.animate_bool_responsive(id.with("in"), self.modal.is_some());
        let Some(mut modal) = self.modal.take() else { return };
        let mut keep = true;
        let title = |app: &Self, uid: u64| app.index(uid).map(|i| app.docs[i].title.clone()).unwrap_or_default();
        let mut choice = 0;
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let response = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(Align2::CENTER_CENTER, vec2(0.0, 14.0 * (1.0 - k))))
            .frame(Frame::popup(&ctx.global_style()).inner_margin(18))
            .show(ctx, |ui| {
            ui.set_width((ui.ctx().content_rect().width() - 60.0).clamp(200.0, 400.0));
            let mut ask = |ui: &mut Ui, head: String, body: &str, buttons: &[&str]| {
                ui.heading(head);
                ui.add_space(6.0);
                ui.label(body);
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (i, b) in buttons.iter().enumerate().rev() {
                        let r = if i == 0 { hexa_ui::primary(ui, &hexa_ui::TYPES, *b) } else { ui.button(*b) };
                        if r.clicked() || (i == 0 && enter) {
                            choice = i + 1;
                        }
                    }
                });
            };
            match &mut modal {
                Modal::Close(uid) => ask(
                    ui,
                    format!("Save changes to {}?", title(self, *uid)),
                    "Your changes will be lost if you don't save them.",
                    &["Save", "Don't Save", "Cancel"],
                ),
                Modal::Changed(uid) => ask(
                    ui,
                    format!("{} differs from the file on disk", title(self, *uid)),
                    "Keep your version, or load the file and drop your changes? You can undo loading.",
                    &["Keep Mine", "Load File"],
                ),
                Modal::Overwrite(uid) => ask(
                    ui,
                    format!("{} was changed by another program", title(self, *uid)),
                    "Saving now replaces those changes with your version.",
                    &["Cancel", "Overwrite", "Load File"],
                ),
                Modal::ExitFailed(e) => ask(
                    ui,
                    "Unsaved changes could not be stored".into(),
                    &format!("{e}\n\nIf you exit anyway, changes you haven't saved are lost."),
                    &["Stay", "Exit Anyway"],
                ),
                Modal::Prompt { kind, text, error, fresh } => {
                    ui.heading(match kind {
                        PromptKind::NewFile(_) => "New file",
                        PromptKind::NewFolder(_) => "New folder",
                        PromptKind::Rename(_) => "Rename",
                    });
                    ui.add_space(6.0);
                    let r = ui.add(TextEdit::singleline(text).hint_text("Name").desired_width(f32::INFINITY));
                    if std::mem::take(fresh) {
                        r.request_focus();
                        select_all_text(ui.ctx(), r.id, text);
                    }
                    if !error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                    }
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            choice = 2;
                        }
                        if hexa_ui::primary(ui, &hexa_ui::TYPES, "OK").clicked() || enter {
                            choice = 1;
                        }
                    });
                }
                Modal::Settings => {
                    self.settings_ui(ui);
                    if hexa_ui::primary(ui, &hexa_ui::TYPES, "Done").clicked() {
                        choice = 1;
                    }
                }
                Modal::About => ask(
                    ui,
                    "HexaTypes".into(),
                    concat!("Version ", env!("CARGO_PKG_VERSION"), "\nA fast text editor for Windows, macOS, Linux, Android and the web."),
                    &["OK"],
                ),
            }
        });
        let dismissed = response.should_close();
        match (&mut modal, choice) {
            (_, 0) if !dismissed => {}
            (Modal::Close(uid), 1) => {
                keep = false;
                match self.index(*uid).map(|i| self.save(i, false, false)) {
                    Some(Saved::Done) => self.close_now(*uid),
                    Some(Saved::Pending) => self.close_after = Some(*uid),
                    _ => self.closing.clear(),
                }
            }
            (Modal::Close(uid), 2) => {
                keep = false;
                self.close_now(*uid);
            }
            (Modal::Changed(uid), 1 | 0) => {
                keep = false;
                if let Some(i) = self.index(*uid) {
                    self.docs[i].stamp = self.docs[i].path.as_deref().and_then(|p| self.disk_stamp(p));
                }
            }
            (Modal::Changed(uid), 2) | (Modal::Overwrite(uid), 3) => {
                keep = false;
                if let Some(i) = self.index(*uid) {
                    let e = self.docs[i].encoding.sticky();
                    self.reload(i, e);
                }
            }
            (Modal::Overwrite(uid), 2) => {
                keep = false;
                if let Some(i) = self.index(*uid) {
                    self.save(i, false, true);
                }
            }
            (Modal::ExitFailed(_), 2) => {
                self.exiting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            (Modal::Prompt { kind, text, error, .. }, 1) => match self.apply_prompt(&kind.clone(), &text.clone()) {
                Ok(()) => keep = false,
                Err(e) => *error = e,
            },
            _ => {
                keep = false;
                self.closing.clear();
            }
        }
        if keep {
            self.modal = Some(modal);
        } else {
            self.focus_editor = true;
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui) {
        ui.heading("Settings");
        ui.add_space(8.0);
        let s = &mut self.settings;
        egui::Grid::new("settings").num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| {
            ui.label("Theme");
            ui.horizontal(|ui| {
                for t in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
                    ui.selectable_value(&mut s.theme, t, format!("{t:?}"));
                }
            });
            ui.end_row();
            if !cfg!(target_arch = "wasm32") {
            ui.label("Editor font");
            egui::ComboBox::from_id_salt("font").selected_text(&s.font).show_ui(ui, |ui| {
                for (name, file) in theme::FONTS {
                    if theme::font_exists(file) {
                        ui.selectable_value(&mut s.font, (*name).to_owned(), *name);
                    }
                }
            });
            ui.end_row();
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                use crate::session::Graphics;
                let label = |g: Graphics| match g {
                    Graphics::DirectX => "DirectX 12",
                    Graphics::OpenGl => "OpenGL",
                    Graphics::Vulkan => "Vulkan",
                    Graphics::Automatic => "Automatic",
                };
                ui.label("Graphics, from the next start");
                egui::ComboBox::from_id_salt("graphics").selected_text(label(s.graphics)).show_ui(ui, |ui| {
                    for g in crate::graphics::choices() {
                        ui.selectable_value(&mut s.graphics, *g, label(*g));
                    }
                });
                ui.end_row();
                ui.label("In use now");
                ui.label(&self.platform.graphics);
                ui.end_row();
            }
            ui.label("Font size");
            ui.add(egui::Slider::new(&mut s.font_size, 6.0..=60.0).step_by(1.0));
            ui.end_row();
            ui.label("Tab width for new files");
            ui.add(egui::Slider::new(&mut s.tab, 1..=8));
            ui.end_row();
        });
        ui.add_space(8.0);
        for (v, label) in [
            (&mut s.spaces, "Indent new files with spaces"),
            (&mut s.wrap, "Wrap long lines"),
            (&mut s.line_numbers, "Show line numbers"),
            (&mut s.whitespace, "Show whitespace"),
            (&mut s.auto_close, "Close brackets and quotes automatically"),
            (&mut s.trim_on_save, "Trim trailing whitespace when saving"),
            (&mut s.final_newline, "End files with a line break when saving"),
            (&mut s.animations, "Animations"),
        ] {
            ui.checkbox(v, label);
        }
        ui.add_space(16.0);
        ui.heading("Snippets");
        ui.label("Type the short word in a file and press Tab to get the text. $0 in the text is where you go on typing.");
        ui.add_space(6.0);
        let mut gone = None;
        for (i, (name, text)) in s.snippets.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(name).id_salt(("snippet", i)).hint_text("Short word").desired_width(130.0));
                if ui.button("Delete").on_hover_text("Delete this snippet").clicked() {
                    gone = Some(i);
                }
            });
            ui.add(TextEdit::multiline(text).id_salt(("snippet text", i)).hint_text("Its text").code_editor().desired_rows(2).desired_width(460.0_f32.min(ui.available_width())));
            ui.add_space(8.0);
        }
        if let Some(i) = gone {
            s.snippets.remove(i);
        }
        if ui.button("Add a snippet").clicked() {
            s.snippets.push(Default::default());
        }
        ui.add_space(12.0);
    }

    fn detect_touch(&mut self, ctx: &Context) {
        let (now, touched, mouse) = ctx.input(|i| {
            let touched = i.any_touches() || i.events.iter().any(|e| matches!(e, Event::Touch { .. }));
            (i.time, touched, i.events.iter().any(|e| matches!(e, Event::MouseWheel { .. } | Event::PointerMoved(_))))
        });
        let was = self.touch;
        if touched {
            self.touch = true;
            self.last_touch = now;
        } else if mouse && now - self.last_touch > 1.0 {
            self.touch = false;
        }
        if self.touch != was {
            theme::set_touch(ctx, self.touch);
        }
    }

    /// Keys that phone keyboards lack.
    fn key_bar(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        const SYMBOLS: &str = "{}()[]<>;:=\"'/\\_-+*&|!#$%@`~^";
        Panel::bottom("keys").show(ui, |ui| {
            ScrollArea::horizontal()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let size = vec2(38.0, 36.0);
                        let key = |ui: &mut Ui, s: &str| ui.add(Button::new(s).min_size(size)).clicked();
                        let extend = self.shift;
                        let d = &mut self.docs[self.active];
                        if key(ui, "Tab") {
                            d.buf.tab_key();
                            self.steps.key(Key::Tab, false);
                            d.view.reveal = true;
                        }
                        for (s, m, k) in [("←", Motion::Left, Key::ArrowLeft), ("→", Motion::Right, Key::ArrowRight), ("↑", Motion::Up(1), Key::ArrowUp), ("↓", Motion::Down(1), Key::ArrowDown)] {
                            if key(ui, s) {
                                d.buf.motion(m, extend);
                                self.steps.key(k, extend);
                                d.view.reveal = true;
                            }
                        }
                        if ui.add(Button::new("Select").min_size(size).selected(self.shift)).clicked() {
                            self.shift ^= true;
                        }
                        for c in [Cmd::Undo, Cmd::Redo, Cmd::Cut, Cmd::Copy, Cmd::Paste] {
                            if key(ui, commands::def(c).name) {
                                out.push(c);
                            }
                        }
                        for c in SYMBOLS.chars() {
                            if key(ui, c.encode_utf8(&mut [0; 4])) {
                                self.docs[self.active].buf.type_text(&c.to_string(), self.settings.auto_close);
                                self.steps.text(c);
                                self.docs[self.active].view.reveal = true;
                            }
                        }
                    });
                });
        });
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        for t in &mut self.toasts {
            if t.until == 0.0 {
                t.until = now + if t.error { 9.0 } else { 5.0 };
                t.since = now;
            }
        }
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        const MOVE: f64 = 0.18;
        let animate = self.settings.animations;
        // Slides in, stays, and fades at the end.
        let shown = |t: &Toast| {
            let k = ((now - t.since + 0.008) / MOVE).min((t.until - now) / MOVE).clamp(0.0, 1.0) as f32;
            if animate { egui::emath::easing::cubic_out(k) } else { 1.0 }
        };
        let wait = if self.toasts.iter().any(|t| shown(t) < 1.0) {
            0.0
        } else {
            self.toasts.iter().map(|t| t.until - now - if animate { MOVE } else { 0.0 }).fold(9.0, f64::min).max(0.0)
        };
        ctx.request_repaint_after(Duration::from_secs_f64(wait));
        let mut gone = None;
        egui::Area::new(Id::unique("toasts"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -40.0))
            .show(ctx, |ui| {
                for (i, t) in self.toasts.iter().enumerate() {
                    let color = if t.error { ui.visuals().error_fg_color } else { ui.visuals().text_color() };
                    let k = shown(t);
                    let slide = egui::emath::TSTransform::from_translation(vec2(30.0 * (1.0 - k), 0.0));
                    let r = ui.with_visual_transform(slide, |ui| {
                        ui.multiply_opacity(k);
                        Frame::popup(ui.style()).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                            ui.set_max_width(380.0_f32.min(ui.ctx().content_rect().width() - 80.0));
                            ui.add(egui::Label::new(RichText::new(&t.text).color(color)).wrap());
                        })
                    });
                    if r.inner.response.interact(Sense::click()).clicked() {
                        gone = Some(i);
                    }
                }
            });
        if let Some(i) = gone {
            let t = &mut self.toasts[i];
            t.until = t.until.min(now + if animate { MOVE } else { 0.0 });
            ctx.request_repaint();
        }
    }

    // ---- frame ---------------------------------------------------------

    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.loaded_font != self.settings.font {
            theme::load_fonts(&ctx, &self.settings.font);
            self.loaded_font = self.settings.font.clone();
        }
        ctx.set_theme(match self.settings.theme {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        });
        let t = Theme::get(ctx.global_style().visuals.dark_mode);
        if self.animated != Some(self.settings.animations) {
            self.animated = Some(self.settings.animations);
            theme::set_animations(&ctx, self.settings.animations);
        }
        self.detect_touch(&ctx);
        self.narrow = ctx.content_rect().width() < 600.0;

        let (focused, dropped, close, zoom) = ctx.input(|i| {
            let v = i.viewport();
            self.maximized = v.maximized.unwrap_or(false);
            if let (Some(r), false, false) =
                (v.inner_rect, self.maximized, v.fullscreen.unwrap_or(false) || v.minimized.unwrap_or(false))
            {
                self.window = Some((r.width(), r.height()));
            }
            // The website's own page script takes dropped files.
            let dropped: Vec<PathBuf> = if cfg!(target_arch = "wasm32") {
                vec![]
            } else {
                i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect()
            };
            (i.focused, dropped, v.close_requested(), i.zoom_delta())
        });
        if focused && !self.was_focused {
            // Files may have changed while we were in the background.
            self.tree.clear();
        }
        self.was_focused = focused;
        self.open_paths(&dropped);
        if zoom != 1.0 {
            self.settings.font_size = (self.settings.font_size * zoom).clamp(6.0, 60.0);
        }
        if close && !self.exiting {
            match self.try_exit() {
                Ok(()) => self.exiting = true,
                Err(e) => {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    self.modal = Some(Modal::ExitFailed(e));
                }
            }
        }
        self.background(&ctx);
        self.shortcuts(&ctx);
        self.pump_closing();

        let mut out = vec![];
        hexa_ui::strip(ui, &hexa_ui::TYPES);
        let alone = self.alone && self.compare.is_none();
        if alone {
            Panel::top("alone").frame(Frame::new().fill(t.bg).inner_margin(Margin::symmetric(8, 4))).show_separator_line(false).show(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(Button::new(egui::RichText::new("Show everything").weak()).frame(false)).on_hover_text("Shift+F11").clicked() {
                        out.push(Cmd::Focus);
                    }
                });
            });
        } else {
            self.menu_bar(ui, &mut out);
        }
        let typing = self.touch && self.docs[self.active].view.typing;
        // A phone with an open keyboard has no room to spare.
        if !(typing && self.narrow) && !alone {
            self.status_bar(ui);
        }
        if self.touch && self.compare.is_none() {
            self.key_bar(ui, &mut out);
        }
        // Closed panels are called too, because they slide away first.
        if !alone {
            self.sidebar(ui, &mut out);
            self.tab_bar(ui, t, &mut out);
        }
        self.find_bar(ui);
        self.folder_find_panel(ui);
        self.update_matches();
        // Lines of about 100 letters in the middle are easy to read.
        let side = if alone { ((ctx.content_rect().width() - self.settings.font_size * 62.0) / 2.0).clamp(0.0, 1000.0) } else { 0.0 };
        let margin = egui::Margin { left: side.min(120.0) as i8, right: side.min(120.0) as i8, ..Default::default() };
        CentralPanel::default().frame(Frame::new().fill(t.bg).inner_margin(margin)).show(ui, |ui| {
            if self.compare.is_some() {
                ui.memory_mut(|m| m.surrender_focus(Id::unique("editor")));
                return self.compare_ui(ui, t, &mut out);
            }
            let d = &mut self.docs[self.active];
            let id = Id::unique("editor");
            let overlay = self.palette.is_some() || self.modal.is_some() || self.ai.is_some();
            if overlay {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            if std::mem::take(&mut self.focus_editor) && !overlay && !self.find.focus && !self.folder_find.focus {
                ui.memory_mut(|m| m.request_focus(id));
            }
            let cfg = editor::Config {
                font: FontId::monospace(self.settings.font_size),
                theme: t,
                syntax: d.syntax,
                wrap: self.settings.wrap,
                line_numbers: self.settings.line_numbers,
                whitespace: self.settings.whitespace,
                auto_close: self.settings.auto_close,
                animate: self.settings.animations,
                matches: &self.find.hits,
                touch: self.touch,
                extend: self.shift,
            };
            if ui.memory(|m| m.has_focus(id)) {
                ui.input(|i| self.steps.events(&i.events, d.view.composing()));
            }
            if *d.buf.snippets != self.settings.snippets {
                d.buf.snippets = std::sync::Arc::new(self.settings.snippets.clone());
            }
            let r = editor::show(ui, id, &mut d.buf, &mut d.view, &cfg, &mut self.line_clip);
            r.context_menu(|ui| {
                for c in [Cmd::Cut, Cmd::Copy, Cmd::Paste, Cmd::SelectAll] {
                    self.menu_item(ui, c, &mut out);
                }
                ui.separator();
                for c in [Cmd::SelectOccurrences, Cmd::Comment, Cmd::FindInFiles] {
                    self.menu_item(ui, c, &mut out);
                }
            });
        });
        for c in out {
            self.run(&ctx, c);
        }
        // Here the file dialog has been answered by now. The browser answers later.
        if let Some(c) = self.compare.as_mut().filter(|_| cfg!(not(target_arch = "wasm32"))) {
            c.wait = None;
        }
        self.palette_ui(&ctx);
        self.modal_ui(&ctx);
        self.ai_ui(&ctx);
        self.toasts_ui(&ctx);

        let d = &self.docs[self.active];
        let title = format!("{}{} - HexaTypes", if d.dirty() { "● " } else { "" }, d.title);
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

#[derive(Default)]
struct TreeAct {
    open: Option<PathBuf>,
    prompt: Option<(PromptKind, String)>,
}

/// A clickable list row with a dimmed note on the right.
fn row(ui: &mut Ui, name: &str, extra: &str, selected: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let near = theme::fade(ui, r.id.with("fade"), r.hovered());
        let c = if selected { v.selection.bg_fill } else { v.widgets.inactive.bg_fill.gamma_multiply(near) };
        ui.painter().rect_filled(rect, 4.0, c);
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let left = rect.left() + 8.0;
        let used = p.text(pos2(left, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(13.5), v.text_color());
        let p = p.with_clip_rect(p.clip_rect().with_min_x(used.right() + 12.0));
        p.text(pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, extra, FontId::proportional(12.0), v.weak_text_color());
    }
    r
}

/// One line, or as many as needed on a narrow screen.
fn flow(ui: &mut Ui, wrap: bool, add: impl FnOnce(&mut Ui)) {
    if wrap {
        ui.horizontal_wrapped(add);
    } else {
        ui.horizontal(add);
    }
}

/// Aligns to the right where there is room for it.
fn tail(ui: &mut Ui, inline: bool, add: impl FnOnce(&mut Ui)) {
    if inline {
        add(ui);
    } else {
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    }
}

/// Commands that make no sense in a browser are hidden there.
fn available(cmd: Cmd) -> bool {
    if cmd == Cmd::AskAi {
        return hexa_ai_client::HERE;
    }
    !cfg!(target_arch = "wasm32")
        || !matches!(cmd, Cmd::Exit | Cmd::Reveal | Cmd::CopyPath | Cmd::FullScreen) && (cmd != Cmd::OpenFolder || can_open_folder())
}

fn set_text_selection(ctx: &Context, id: Id, a: egui::text::CCursor, b: egui::text::CCursor) {
    let mut st = TextEdit::load_state(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(a, b)));
    st.store(ctx, id);
}

fn select_all_text(ctx: &Context, id: Id, text: &str) {
    let end = egui::text::CCursor::new(text.chars().count());
    set_text_selection(ctx, id, egui::text::CCursor::new(0), end);
}

impl eframe::App for App {
    #[cfg(target_arch = "wasm32")]
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

//! Recording what is typed and chosen, and doing it again.

use std::time::Instant;

use eframe::egui::{Context, Event, ImeEvent, Key, Modifiers};

use super::App;
use crate::commands::{self, Cmd};
use crate::editor;

#[derive(Clone, Debug)]
pub enum Step {
    Event(Event),
    Cmd(Cmd),
}

/// Longest time that repeating to the end may take.
const MOST: f64 = 4.0;

#[derive(Default)]
pub struct Steps {
    pub on: bool,
    all: Vec<Step>,
    /// What the steps copied while they are done again.
    copied: Option<String>,
}

impl Steps {
    /// A key of the bar for phones.
    pub fn key(&mut self, key: Key, shift: bool) {
        if self.on {
            let modifiers = Modifiers { shift, ..Modifiers::NONE };
            self.all.push(Step::Event(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }));
        }
    }
    pub fn text(&mut self, c: char) {
        if self.on {
            self.all.push(Step::Event(Event::Text(c.into())));
        }
    }
    /// What the editor is about to do. `composing`: an unfinished word swallows the keys.
    pub fn events(&mut self, events: &[Event], composing: bool) {
        if !self.on {
            return;
        }
        for e in events {
            let e = match e {
                Event::Ime(ImeEvent::Commit(t)) if !t.is_empty() => Event::Text(t.clone()),
                Event::Key { pressed: true, .. } if composing => continue,
                Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy | Event::Key { pressed: true, .. } => e.clone(),
                Event::Ime(ImeEvent::DeleteSurrounding { .. }) => e.clone(),
                _ => continue,
            };
            self.all.push(Step::Event(e));
        }
    }
    /// Commands that change the text or move in it. The others would do something once only.
    pub fn command(&mut self, cmd: Cmd) {
        let moves = matches!(cmd, Cmd::FindNext | Cmd::FindPrev);
        // Pasting comes back as an event with the text.
        let own = matches!(cmd, Cmd::Paste | Cmd::Undo | Cmd::Redo | Cmd::Record | Cmd::Play | Cmd::PlayAll);
        if self.on && !own && (moves || !commands::def(cmd).global) {
            self.all.push(Step::Cmd(cmd));
        }
    }
}

impl App {
    pub(super) fn record(&mut self) {
        if self.steps.on {
            self.steps.on = false;
            let text = match self.steps.all.len() {
                0 => "Nothing was recorded.".into(),
                _ => format!("Recorded. {} repeats it.", commands::def(Cmd::Play).shortcut()),
            };
            self.toast(text, false);
        } else {
            self.steps = Steps { on: true, ..Default::default() };
        }
    }

    /// Does the steps again: once, or for as long as that gets closer to the end of the file.
    pub(super) fn play(&mut self, ctx: &Context, to_end: bool) {
        self.steps.on = false;
        let steps = self.steps.all.clone();
        if steps.is_empty() {
            let text = format!("Nothing is recorded yet. {} starts and ends it.", commands::def(Cmd::Record).shortcut());
            return self.toast(text, false);
        }
        if self.cur().buf.read_only {
            return self.toast("This file is read-only.", false);
        }
        self.steps.copied = None;
        let first = self.cur().buf.history();
        let start = Instant::now();
        let mut n = 0;
        let mut late = false;
        // A search may start again at the top. Without one, the last line is done once, wherever the caret ends in it.
        let search = steps.iter().any(|s| matches!(s, Step::Cmd(Cmd::FindNext | Cmd::FindPrev)));
        let mut was_last = false;
        loop {
            let b = &mut self.cur().buf;
            let (from, sels, left) = (b.history(), (b.sels.clone(), b.primary), b.len() - b.main().head);
            let last = b.line_of(b.main().head) + 1 == b.lines();
            // All is done, or only the empty line at the end is left.
            if to_end && !search && n > 0 && last && left == 0 && (was_last || b.line_start(b.lines() - 1) == b.len()) {
                break;
            }
            let done = steps.iter().all(|s| self.step_again(ctx, s));
            let b = &mut self.cur().buf;
            b.join_history(from);
            let nearer = b.len() - b.main().head < left;
            let finish = !nearer && last && !was_last && !search;
            if to_end && (!done || !nearer && !finish) {
                // This round led nowhere, or back to the start.
                b.take_back(from);
                b.set_sels(sels.0, sels.1);
                break;
            }
            b.join_history(first);
            n += 1;
            was_last = last;
            if !to_end || finish {
                break;
            }
            late = start.elapsed().as_secs_f64() > MOST;
            if late {
                break;
            }
        }
        if let Some(t) = &self.steps.copied {
            editor::copy_to_clipboard(ctx, t);
        }
        if to_end {
            let times = if n == 1 { "once".into() } else { format!("{n} times") };
            self.toast(format!("Repeated {times}{}", if late { ", then stopped because it took long. Repeat again to go on." } else { "." }), false);
        }
        self.focus_editor = true;
        self.cur().view.reveal = true;
    }

    /// Answers whether it could be done.
    fn step_again(&mut self, ctx: &Context, s: &Step) -> bool {
        match s {
            Step::Cmd(c @ (Cmd::FindNext | Cmd::FindPrev)) => {
                self.step(*c == Cmd::FindNext);
                return !self.find.hits.is_empty();
            }
            Step::Cmd(c @ (Cmd::Cut | Cmd::Copy)) => {
                return self.step_again(ctx, &Step::Event(if *c == Cmd::Cut { Event::Cut } else { Event::Copy }));
            }
            Step::Cmd(c) => self.run(ctx, *c),
            Step::Event(e) => {
                let auto = self.settings.auto_close;
                let d = &mut self.docs[self.active];
                match e {
                    Event::Copy | Event::Cut => {
                        let (text, whole) = if *e == Event::Cut { d.buf.cut() } else { d.buf.copy() };
                        self.steps.copied = Some(text.clone());
                        self.line_clip = whole.then_some(text);
                    }
                    Event::Paste(t) => {
                        // What the steps copied themselves is newer than what was recorded.
                        let t = self.steps.copied.clone().unwrap_or_else(|| t.replace("\r\n", "\n"));
                        d.buf.paste(&t, self.line_clip.as_ref() == Some(&t));
                    }
                    e => editor::again(e, &mut d.buf, &mut d.view, d.syntax, auto),
                }
            }
        }
        true
    }
}

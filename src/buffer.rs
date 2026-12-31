//! Text storage, selections, undo history and every editing operation.
//! All positions are char offsets into the rope; line breaks are always "\n".

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use ropey::Rope;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use web_time::Instant;

use crate::layout::{self, Row};
use crate::syntax::{LexState, Syntax};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Sel {
    pub anchor: usize,
    pub head: usize,
    /// Preferred column while moving vertically.
    #[serde(skip)]
    pub goal: Option<usize>,
}

impl Sel {
    pub fn caret(p: usize) -> Self {
        Self::new(p, p)
    }
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal: None }
    }
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Typing,
    Deleting,
    Other,
}

/// Where selections go after an edit.
pub enum After {
    /// A caret behind each inserted text.
    Carets,
    /// Selections keep covering the same text.
    Map,
    Set(Vec<Sel>),
}

struct Change {
    pos: usize,
    del: String,
    ins: String,
}

struct Group {
    id: u64,
    changes: Vec<Change>,
    before: (Vec<Sel>, usize),
    after: (Vec<Sel>, usize),
    kind: Kind,
    at: Instant,
}

/// Number of visual rows of each line, with prefix sums. Only used with word wrap.
#[derive(Default)]
struct WrapMap {
    key: Option<(usize, usize)>,
    counts: Vec<u32>,
    prefix: Vec<usize>,
    stale: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up(usize),
    Down(usize),
    Home,
    End,
    DocStart,
    DocEnd,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Case {
    Upper,
    Lower,
    Title,
}

pub struct Buffer {
    rope: Rope,
    pub sels: Vec<Sel>,
    pub primary: usize,
    undo: Vec<Group>,
    redo: Vec<Group>,
    next_id: u64,
    /// History state that matches the file on disk; `None` if there is none.
    saved: Option<u64>,
    break_group: bool,
    /// Bumped on every text change.
    pub version: u64,
    pub read_only: bool,
    pub tab: usize,
    pub spaces: bool,
    /// Short words, and what the Tab key makes of them.
    pub snippets: std::sync::Arc<Vec<(String, String)>>,
    wrap: WrapMap,
    /// Lexer state at the start of each line, valid as far as it goes.
    pub lex: Vec<LexState>,
    /// Bookmarked lines, by the position where they start. Sorted.
    marks: Vec<usize>,
}

fn class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        2
    } else if c.is_whitespace() {
        0
    } else {
        1
    }
}

const PAIRS: [(char, char); 6] =
    [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\''), ('`', '`')];

impl Buffer {
    pub fn new(text: &str) -> Self {
        let mut b = Self {
            rope: Rope::from_str(text),
            sels: vec![Sel::caret(0)],
            primary: 0,
            undo: vec![],
            redo: vec![],
            next_id: 1,
            saved: Some(0),
            break_group: false,
            version: 0,
            read_only: false,
            snippets: Default::default(),
            tab: 4,
            spaces: true,
            wrap: WrapMap::default(),
            lex: vec![],
            marks: vec![],
        };
        b.detect_indent();
        b
    }

    // ---- reading -------------------------------------------------------

    pub fn rope(&self) -> &Rope {
        &self.rope
    }
    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }
    pub fn lines(&self) -> usize {
        self.rope.len_lines()
    }
    pub fn line_of(&self, pos: usize) -> usize {
        self.rope.char_to_line(pos.min(self.len()))
    }
    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.lines()))
    }
    /// End of the line, before its line break.
    pub fn line_end(&self, line: usize) -> usize {
        if line + 1 >= self.lines() { self.len() } else { self.rope.line_to_char(line + 1) - 1 }
    }
    pub fn line(&self, line: usize) -> Cow<'_, str> {
        self.rope.slice(self.line_start(line)..self.line_end(line)).into()
    }
    pub fn text(&self, r: Range<usize>) -> String {
        self.rope.slice(r).to_string()
    }
    pub fn char(&self, pos: usize) -> Option<char> {
        self.rope.get_char(pos)
    }
    pub fn main(&self) -> Sel {
        self.sels[self.primary.min(self.sels.len() - 1)]
    }
    /// 1-based line and column of the main caret.
    pub fn line_col(&self) -> (usize, usize) {
        let p = self.main().head;
        let l = self.line_of(p);
        (l + 1, layout::col_of(&self.line(l), self.tab, p - self.line_start(l)) + 1)
    }

    fn detect_indent(&mut self) {
        let (mut tabs, mut hist, mut prev) = (0, [0usize; 9], 0usize);
        let mut spaced = 0;
        for i in 0..self.lines().min(2000) {
            let line = self.line(i);
            let n = line.bytes().take_while(|b| *b == b' ').count();
            if line.starts_with('\t') {
                tabs += 1;
            } else if n > 1 && n < line.len() {
                spaced += 1;
                let d = n.abs_diff(prev);
                if d < 9 {
                    hist[d] += 1;
                }
            }
            if n < line.len() {
                prev = n;
            }
        }
        if tabs > spaced {
            self.spaces = false;
        } else if spaced > 0 {
            self.spaces = true;
            self.tab = [4, 2, 8, 3].into_iter().max_by_key(|w| (hist[*w], 8 - w)).unwrap();
        }
    }

    // ---- history -------------------------------------------------------

    /// Identifies the current point in the undo history.
    pub fn state(&self) -> u64 {
        self.undo.last().map_or(0, |g| g.id)
    }
    pub fn dirty(&self) -> bool {
        self.saved != Some(self.state())
    }
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.state());
    }
    /// Like `state`, but later edits won't merge into it.
    pub fn save_point(&mut self) -> u64 {
        self.break_group = true;
        self.state()
    }
    pub fn mark_saved_at(&mut self, state: u64) {
        self.saved = Some(state);
    }
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The bookmarked lines.
    pub fn marks(&self) -> Vec<usize> {
        let mut lines: Vec<usize> = self.marks.iter().map(|p| self.line_of(*p)).collect();
        lines.dedup();
        lines
    }
    /// Sets a bookmark on the current line or removes it.
    pub fn toggle_mark(&mut self) {
        let line = self.line_of(self.main().head);
        let old = self.marks.len();
        let rope = &self.rope;
        self.marks.retain(|p| rope.char_to_line(*p) != line);
        if self.marks.len() == old {
            self.marks.push(self.line_start(line));
            self.marks.sort_unstable();
        }
    }
    pub fn clear_marks(&mut self) {
        self.marks.clear();
    }
    /// Goes to the next bookmark, or to the first one after the last.
    pub fn to_mark(&mut self, next: bool) -> bool {
        let line = self.line_of(self.main().head);
        let marks = self.marks();
        let to = if next {
            marks.iter().find(|l| **l > line).or(marks.first())
        } else {
            marks.iter().rev().find(|l| **l < line).or(marks.last())
        };
        let Some(to) = to.map(|l| self.line_start(*l)) else { return false };
        self.select(to, to);
        true
    }

    fn apply(&mut self, pos: usize, del: usize, ins: &str) {
        // Bookmarks move with their lines. New lines put in front of one push it down.
        let n = ins.chars().count();
        for m in &mut self.marks {
            if *m > pos + del || (*m == pos + del && (del > 0 || ins.ends_with('\n'))) {
                *m = *m + n - del;
            } else if *m > pos {
                *m = pos;
            }
        }
        let l0 = self.rope.char_to_line(pos);
        let l1 = self.rope.char_to_line(pos + del);
        self.rope.remove(pos..pos + del);
        self.rope.insert(pos, ins);
        self.lex.truncate(l0 + 1);
        self.version += 1;
        if let Some((width, tab)) = self.wrap.key {
            let added = ins.bytes().filter(|b| *b == b'\n').count();
            let new: Vec<u32> =
                (l0..=l0 + added).map(|l| layout::count_rows(&self.line(l), tab, width)).collect();
            if new[..] != self.wrap.counts[l0..=l1] {
                self.wrap.counts.splice(l0..=l1, new);
                self.wrap.stale = true;
            }
        }
    }

    /// Applies replacements given in current coordinates, as one undo step.
    /// They must be sorted; overlaps are trimmed.
    pub fn edit(&mut self, edits: Vec<(usize, usize, String)>, after: After, kind: Kind) {
        if self.read_only {
            return;
        }
        let mut clean: Vec<(usize, usize, String)> = Vec::with_capacity(edits.len());
        let mut floor = 0;
        for (s, e, ins) in edits {
            let s = s.max(floor);
            let e = e.max(s);
            floor = e;
            clean.push((s, e, ins));
        }
        let mut carets = vec![];
        let mut mapped = vec![];
        match after {
            After::Map => {
                let lens: Vec<_> =
                    clean.iter().map(|(s, e, i)| (*s, *e, i.chars().count())).collect();
                mapped = self
                    .sels
                    .iter()
                    .map(|s| Sel::new(map_pos(s.anchor, &lens), map_pos(s.head, &lens)))
                    .collect();
            }
            After::Set(s) => mapped = s,
            After::Carets => {}
        }
        let before = (self.sels.clone(), self.primary);
        let mut changes = vec![];
        let mut delta = 0isize;
        for (s, e, ins) in clean {
            let pos = (s as isize + delta) as usize;
            let n = ins.chars().count();
            carets.push(Sel::caret(pos + n));
            delta += n as isize - (e - s) as isize;
            if s == e && ins.is_empty() {
                continue;
            }
            let del = self.text(pos..pos + (e - s));
            if del == ins {
                continue;
            }
            self.apply(pos, e - s, &ins);
            changes.push(Change { pos, del, ins });
        }
        self.sels = if mapped.is_empty() { carets } else { mapped };
        self.normalize();
        if changes.is_empty() {
            return;
        }
        self.redo.clear();
        let after = (self.sels.clone(), self.primary);
        let now = Instant::now();
        let saved = self.saved;
        if let Some(g) = self.undo.last_mut() {
            let word_break = kind == Kind::Typing
                && changes.iter().any(|c| c.ins.contains(char::is_whitespace));
            if kind != Kind::Other
                && g.kind == kind
                && !self.break_group
                && !word_break
                && saved != Some(g.id)
                && g.after.0 == before.0
                && now - g.at < Duration::from_secs(2)
            {
                g.changes.extend(changes);
                g.after = after;
                g.at = now;
                return;
            }
        }
        self.break_group = false;
        self.undo.push(Group { id: self.next_id, changes, before, after, kind, at: now });
        self.next_id += 1;
    }

    /// How many steps can be undone. What follows is a step of its own.
    pub fn history(&mut self) -> usize {
        self.break_group = true;
        self.undo.len()
    }
    /// Makes one step of all that follow the first `from`.
    pub fn join_history(&mut self, from: usize) {
        self.break_group = true;
        if self.undo.len() > from + 1 {
            let rest = self.undo.split_off(from + 1);
            let g = &mut self.undo[from];
            g.kind = Kind::Other;
            for r in rest {
                g.changes.extend(r.changes);
                (g.after, g.id) = (r.after, r.id);
            }
        }
    }
    /// Undoes what follows the first `from` steps, as if it had never been.
    pub fn take_back(&mut self, from: usize) {
        while self.undo.len() > from {
            self.undo();
            self.redo.pop();
        }
    }

    pub fn undo(&mut self) {
        if self.read_only {
            return;
        }
        if let Some(g) = self.undo.pop() {
            for c in g.changes.iter().rev() {
                self.apply(c.pos, c.ins.chars().count(), &c.del);
            }
            (self.sels, self.primary) = g.before.clone();
            self.redo.push(g);
            self.break_group = true;
        }
    }

    /// Shows text that an input method is still composing. Returns the state to pass to `retract`.
    pub fn compose(&mut self, text: &str) -> u64 {
        self.break_group = true;
        self.insert(text);
        self.break_group = true;
        self.state()
    }

    /// Takes the newest edit back without a trace, if it is still the given one.
    pub fn retract(&mut self, state: u64) {
        if self.state() == state && !self.read_only {
            self.undo();
            self.redo.pop();
        }
    }

    pub fn delete_around(&mut self, before: usize, after: usize) {
        if (before, after) == (1, 0) || self.sels.iter().any(|s| !s.is_empty()) {
            return self.delete(Motion::Left);
        }
        let n = self.len();
        let edits = self
            .sels
            .iter()
            .map(|s| (s.head.saturating_sub(before), (s.head + after).min(n), String::new()))
            .collect();
        self.edit(edits, After::Carets, Kind::Deleting);
    }

    pub fn redo(&mut self) {
        if self.read_only {
            return;
        }
        if let Some(g) = self.redo.pop() {
            for c in &g.changes {
                self.apply(c.pos, c.del.chars().count(), &c.ins);
            }
            (self.sels, self.primary) = g.after.clone();
            self.undo.push(g);
            self.break_group = true;
        }
    }

    /// Replaces everything, touching only the part that differs. Undoable.
    pub fn set_text(&mut self, new: &str) {
        let old = self.rope.to_string();
        let pre = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
        let (n_old, n_new) = (self.len(), new.chars().count());
        let max = n_old.min(n_new) - pre;
        let suf = old
            .chars()
            .rev()
            .zip(new.chars().rev())
            .take(max)
            .take_while(|(a, b)| a == b)
            .count();
        let ins = new.chars().skip(pre).take(n_new - pre - suf).collect();
        self.edit(vec![(pre, n_old - suf, ins)], After::Map, Kind::Other);
    }

    // ---- selections ----------------------------------------------------

    pub fn set_sels(&mut self, sels: Vec<Sel>, primary: usize) {
        self.sels = sels;
        self.primary = primary;
        self.normalize();
        self.break_group = true;
    }
    pub fn select(&mut self, anchor: usize, head: usize) {
        self.set_sels(vec![Sel::new(anchor, head)], 0);
    }

    fn normalize(&mut self) {
        let n = self.len();
        if self.sels.is_empty() {
            self.sels.push(Sel::caret(0));
        }
        for s in &mut self.sels {
            s.anchor = s.anchor.min(n);
            s.head = s.head.min(n);
        }
        let main = self.sels[self.primary.min(self.sels.len() - 1)];
        self.sels.sort_by_key(|s| (s.start(), s.end()));
        let mut out: Vec<Sel> = Vec::with_capacity(self.sels.len());
        for s in self.sels.drain(..) {
            if let Some(l) = out.last_mut() {
                let touches = s.start() < l.end()
                    || (s.start() == l.end() && (s.is_empty() || l.is_empty()));
                if touches {
                    let (a, b) = (l.start(), l.end().max(s.end()));
                    let forward = if s.is_empty() { l.head >= l.anchor } else { s.head >= s.anchor };
                    let (goal, empty) = (l.goal, a == b);
                    *l = if forward { Sel::new(a, b) } else { Sel::new(b, a) };
                    if empty {
                        l.goal = goal;
                    }
                    continue;
                }
            }
            out.push(s);
        }
        self.primary = out
            .iter()
            .position(|s| s.start() <= main.start() && main.end() <= s.end())
            .unwrap_or(out.len() - 1);
        self.sels = out;
    }

    pub fn collapse(&mut self) {
        let m = self.main();
        if self.sels.len() > 1 {
            self.set_sels(vec![m], 0);
        } else {
            self.set_sels(vec![Sel::caret(m.head)], 0);
        }
    }

    pub fn next_grapheme(&self, pos: usize) -> usize {
        if pos >= self.len() {
            return self.len();
        }
        if self.char(pos) == Some('\n') {
            return pos + 1;
        }
        let end = self.line_end(self.line_of(pos)).min(pos + 64);
        let s = self.text(pos..end);
        pos + s.graphemes(true).next().map_or(1, |g| g.chars().count())
    }

    pub fn prev_grapheme(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        let start = self.line_start(self.line_of(pos)).max(pos.saturating_sub(64));
        if start == pos {
            return pos - 1;
        }
        let s = self.text(start..pos);
        pos - s.graphemes(true).next_back().map_or(1, |g| g.chars().count())
    }

    fn word_left(&self, mut p: usize) -> usize {
        while p > 0 && class(self.rope.char(p - 1)) == 0 {
            p -= 1;
        }
        if p > 0 {
            let c = class(self.rope.char(p - 1));
            while p > 0 && class(self.rope.char(p - 1)) == c {
                p -= 1;
            }
        }
        p
    }

    fn word_right(&self, mut p: usize) -> usize {
        let n = self.len();
        if p < n {
            let c = class(self.rope.char(p));
            while p < n && c != 0 && class(self.rope.char(p)) == c {
                p += 1;
            }
        }
        while p < n && class(self.rope.char(p)) == 0 {
            p += 1;
        }
        p
    }

    pub fn word_at(&self, pos: usize) -> Range<usize> {
        let l = self.line_of(pos);
        let (ls, le) = (self.line_start(l), self.line_end(l));
        if ls == le {
            return pos..pos;
        }
        // Prefer the word to the left if the caret sits right behind one.
        let mut p = pos.min(le - 1);
        if pos > ls && class(self.rope.char(p)) != 2 && class(self.rope.char(pos - 1)) == 2 {
            p = pos - 1;
        }
        let c = class(self.rope.char(p));
        let (mut a, mut b) = (p, p + 1);
        while a > ls && class(self.rope.char(a - 1)) == c {
            a -= 1;
        }
        while b < le && class(self.rope.char(b)) == c {
            b += 1;
        }
        a..b
    }

    pub fn motion(&mut self, m: Motion, extend: bool) {
        self.break_group = true;
        let mut sels = std::mem::take(&mut self.sels);
        for s in &mut sels {
            let vertical = matches!(m, Motion::Up(_) | Motion::Down(_));
            let mut goal = None;
            let to = match m {
                Motion::Left if !extend && !s.is_empty() => s.start(),
                Motion::Right if !extend && !s.is_empty() => s.end(),
                Motion::Left => self.prev_grapheme(s.head),
                Motion::Right => self.next_grapheme(s.head),
                Motion::WordLeft => self.word_left(s.head),
                Motion::WordRight => self.word_right(s.head),
                Motion::DocStart => 0,
                Motion::DocEnd => self.len(),
                Motion::Home => {
                    let (line, r, _) = self.row_at(s.head);
                    let (ls, start) = (self.line_start(line), self.line_start(line) + r.cs);
                    let text = self.line(line);
                    let first = ls + text.chars().take_while(|c| c.is_whitespace()).count();
                    if s.head != start && (r.cs > 0 || s.head <= first) && s.head != first {
                        if r.cs > 0 { start } else { first }
                    } else if s.head == first {
                        ls
                    } else {
                        first
                    }
                }
                Motion::End => {
                    let (line, r, last) = self.row_at(s.head);
                    let e = self.line_start(line) + r.ce;
                    if last { e } else { self.prev_grapheme(e) }
                }
                Motion::Up(n) | Motion::Down(n) => {
                    let (row, col) = self.visual(s.head);
                    let g = s.goal.unwrap_or(col);
                    goal = Some(g);
                    if matches!(m, Motion::Up(_)) {
                        if row == 0 { 0 } else { self.pos_at(row.saturating_sub(n), g as f32) }
                    } else {
                        let max = self.visual_rows() - 1;
                        if row == max { self.len() } else { self.pos_at((row + n).min(max), g as f32) }
                    }
                }
            };
            s.head = to;
            if !extend {
                s.anchor = to;
            }
            s.goal = if vertical { goal } else { None };
        }
        self.sels = sels;
        self.normalize();
    }

    pub fn select_all(&mut self) {
        self.select(0, self.len());
    }

    /// Selects the word at each caret, or adds the next occurrence of the selection.
    pub fn add_next_occurrence(&mut self) {
        if self.sels.iter().any(|s| s.is_empty()) {
            let sels = self
                .sels
                .iter()
                .map(|s| {
                    if s.is_empty() {
                        let w = self.word_at(s.head);
                        Sel::new(w.start, w.end)
                    } else {
                        *s
                    }
                })
                .collect();
            let p = self.primary;
            self.set_sels(sels, p);
            return;
        }
        let m = self.main();
        let needle = self.text(m.start()..m.end());
        let n = needle.chars().count();
        let hay = self.rope.to_string();
        let from = self.rope.char_to_byte(m.end());
        let found = hay[from..]
            .match_indices(&needle)
            .map(|(i, _)| i + from)
            .chain(hay.match_indices(&needle).map(|(i, _)| i))
            .map(|b| self.rope.byte_to_char(b))
            .find(|p| !self.sels.iter().any(|s| s.start() < p + n && *p < s.end()));
        if let Some(p) = found {
            let mut sels = self.sels.clone();
            sels.push(Sel::new(p, p + n));
            let last = sels.len() - 1;
            self.set_sels(sels, last);
        }
    }

    pub fn select_all_occurrences(&mut self) {
        if self.main().is_empty() {
            let w = self.word_at(self.main().head);
            self.select(w.start, w.end);
        }
        let m = self.main();
        if m.is_empty() {
            return;
        }
        let needle = self.text(m.start()..m.end());
        let n = needle.chars().count();
        let hay = self.rope.to_string();
        let sels: Vec<Sel> = hay
            .match_indices(&needle)
            .map(|(b, _)| self.rope.byte_to_char(b))
            .map(|p| Sel::new(p, p + n))
            .collect();
        let primary = sels.iter().position(|s| s.start() == m.start()).unwrap_or(0);
        self.set_sels(sels, primary);
    }

    pub fn add_caret_vertical(&mut self, down: bool) {
        let edge = if down { self.sels[self.sels.len() - 1] } else { self.sels[0] };
        let (row, col) = self.visual(edge.head);
        let col = edge.goal.unwrap_or(col);
        if (down && row + 1 >= self.visual_rows()) || (!down && row == 0) {
            return;
        }
        let row = if down { row + 1 } else { row - 1 };
        let mut s = Sel::caret(self.pos_at(row, col as f32));
        s.goal = Some(col);
        let mut sels = self.sels.clone();
        sels.push(s);
        let last = sels.len() - 1;
        self.set_sels(sels, last);
    }

    /// One caret at the end of every selected line.
    pub fn split_into_lines(&mut self) {
        let mut out = vec![];
        for s in &self.sels {
            let (a, b) = (self.line_of(s.start()), self.line_of(s.end()));
            for l in a..=b {
                let p = Sel::new(
                    self.line_start(l).max(s.start()),
                    self.line_end(l).min(s.end()),
                );
                if a == b || !p.is_empty() {
                    out.push(p);
                }
            }
        }
        let last = out.len().saturating_sub(1);
        self.set_sels(out, last);
    }

    pub fn select_line(&mut self) {
        let sels = self
            .sels
            .iter()
            .map(|s| {
                let (a, b) = (self.line_of(s.start()), self.line_of(s.end()));
                Sel::new(self.line_start(a), self.line_start(b + 1).min(self.len()))
            })
            .collect();
        let p = self.primary;
        self.set_sels(sels, p);
    }

    /// Bracket next to the caret and its partner.
    pub fn matching_bracket(&self) -> Option<(usize, usize)> {
        const LIMIT: usize = 100_000;
        let p = self.main().head;
        for at in [Some(p), p.checked_sub(1)].into_iter().flatten() {
            let Some(c) = self.char(at) else { continue };
            let Some((o, cl)) = PAIRS[..3].iter().find(|(o, cl)| *o == c || *cl == c) else {
                continue;
            };
            let mut depth = 0;
            let mut scan = |i: usize, x: char| {
                if x == *o {
                    depth += 1;
                } else if x == *cl {
                    depth -= 1;
                }
                (depth == 0).then_some((at, i))
            };
            let hit = if c == *o {
                self.rope.chars_at(at).take(LIMIT).enumerate().find_map(|(i, x)| scan(at + i, x))
            } else {
                let mut it = self.rope.chars_at(at + 1);
                (0..LIMIT.min(at + 1)).find_map(|i| scan(at - i, it.prev()?))
            };
            if hit.is_some() {
                return hit;
            }
        }
        None
    }

    // ---- visual rows ---------------------------------------------------

    /// Sets the wrap width in columns and refreshes the row map if needed.
    pub fn set_wrap(&mut self, width: Option<usize>) {
        let key = width.map(|w| (w.max(8), self.tab));
        if key != self.wrap.key {
            self.wrap.key = key;
            self.wrap.counts = match key {
                Some((w, tab)) => (0..self.lines())
                    .map(|l| layout::count_rows(&self.line(l), tab, w))
                    .collect(),
                None => vec![],
            };
            self.wrap.stale = true;
        }
        self.sync_wrap();
    }

    fn sync_wrap(&mut self) {
        if self.wrap.stale {
            let mut sum = 0;
            self.wrap.prefix.clear();
            self.wrap.prefix.extend(self.wrap.counts.iter().map(|c| {
                let p = sum;
                sum += *c as usize;
                p
            }));
            self.wrap.prefix.push(sum);
            self.wrap.stale = false;
        }
    }

    fn first_row(&self, line: usize) -> usize {
        if self.wrap.key.is_none() {
            line
        } else if self.wrap.stale {
            self.wrap.counts[..line].iter().map(|c| *c as usize).sum()
        } else {
            self.wrap.prefix[line]
        }
    }

    pub fn visual_rows(&self) -> usize {
        self.first_row(self.lines())
    }

    /// Line shown at a visual row, and which of its rows that is.
    pub fn line_at_row(&self, row: usize) -> (usize, usize) {
        if self.wrap.key.is_none() {
            return (row.min(self.lines() - 1), 0);
        }
        let row = row.min(self.visual_rows() - 1);
        if self.wrap.stale {
            let mut left = row;
            for (l, c) in self.wrap.counts.iter().enumerate() {
                if left < *c as usize {
                    return (l, left);
                }
                left -= *c as usize;
            }
        }
        let l = self.wrap.prefix.partition_point(|p| *p <= row) - 1;
        (l, row - self.wrap.prefix[l])
    }

    pub fn rows_of(&self, text: &str) -> Vec<Row> {
        layout::rows(text, self.tab, self.wrap.key.map(|k| k.0))
    }

    /// (line, its row containing pos, whether that is the last row)
    fn row_at(&self, pos: usize) -> (usize, Row, bool) {
        let l = self.line_of(pos);
        let off = pos - self.line_start(l);
        let rows = self.rows_of(&self.line(l));
        let i = rows.partition_point(|r| r.cs <= off) - 1;
        (l, rows[i], i + 1 == rows.len())
    }

    /// Visual row and column of a position.
    pub fn visual(&self, pos: usize) -> (usize, usize) {
        let l = self.line_of(pos);
        let off = pos - self.line_start(l);
        let text = self.line(l);
        let rows = self.rows_of(&text);
        let i = rows.partition_point(|r| r.cs <= off) - 1;
        let r = rows[i];
        (self.first_row(l) + i, layout::col_of(&text[r.bs..r.be], self.tab, off - r.cs))
    }

    /// Position closest to a column on a visual row.
    pub fn pos_at(&self, row: usize, x: f32) -> usize {
        let (l, sub) = self.line_at_row(row);
        let text = self.line(l);
        let rows = self.rows_of(&text);
        let i = sub.min(rows.len() - 1);
        let r = rows[i];
        let p = self.line_start(l) + r.cs + layout::char_at(&text[r.bs..r.be], self.tab, x);
        // The end of a wrapped row is the start of the next one; stay on this row.
        if i + 1 < rows.len() && p == self.line_start(l) + r.ce { self.prev_grapheme(p) } else { p }
    }

    // ---- editing -------------------------------------------------------

    /// Replaces every selection with `f(selection)`.
    fn replace_sels(&mut self, kind: Kind, mut f: impl FnMut(&Self, Sel) -> String) {
        let edits = self.sels.iter().map(|s| (s.start(), s.end(), f(self, *s))).collect();
        self.edit(edits, After::Carets, kind);
    }

    pub fn insert(&mut self, text: &str) {
        self.replace_sels(Kind::Other, |_, _| text.to_owned());
    }

    pub fn paste(&mut self, text: &str, whole_line: bool) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if whole_line && self.sels.iter().all(|s| s.is_empty()) {
            let edits = self
                .sels
                .iter()
                .map(|s| self.line_start(self.line_of(s.head)))
                .map(|p| (p, p, text.clone()))
                .collect();
            self.edit(edits, After::Map, Kind::Other);
            return;
        }
        let parts: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
        if self.sels.len() > 1 && parts.len() == self.sels.len() {
            let mut it = parts.into_iter();
            self.replace_sels(Kind::Other, |_, _| it.next().unwrap_or("").to_owned());
        } else {
            self.insert(&text);
        }
    }

    /// Selected text; whole lines (and `true`) if nothing is selected.
    pub fn copy(&self) -> (String, bool) {
        if self.sels.iter().all(|s| s.is_empty()) {
            let mut out = String::new();
            for (a, b) in self.line_blocks() {
                for l in a..=b {
                    out.push_str(&self.line(l));
                    out.push('\n');
                }
            }
            return (out, true);
        }
        let parts: Vec<String> = self
            .sels
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| self.text(s.start()..s.end()))
            .collect();
        (parts.join("\n"), false)
    }

    pub fn cut(&mut self) -> (String, bool) {
        let c = self.copy();
        if c.1 { self.delete_lines() } else { self.replace_sels(Kind::Other, |_, _| String::new()) }
        c
    }

    pub fn type_text(&mut self, text: &str, auto_close: bool) {
        let mut it = text.chars();
        if let (true, Some(c), None) = (auto_close, it.next(), it.next()) {
            // Type over a closing character that is already there.
            if PAIRS.iter().any(|p| p.1 == c)
                && self.sels.iter().all(|s| s.is_empty() && self.char(s.head) == Some(c))
            {
                self.motion(Motion::Right, false);
                return;
            }
            if let Some((o, cl)) = PAIRS.iter().find(|p| p.0 == c) {
                if self.sels.iter().all(|s| !s.is_empty()) {
                    // Surround selections and keep them selected.
                    let edits = self
                        .sels
                        .iter()
                        .map(|s| {
                            (s.start(), s.end(), format!("{o}{}{cl}", self.text(s.start()..s.end())))
                        })
                        .collect();
                    let sels = self
                        .sels
                        .iter()
                        .enumerate()
                        .map(|(i, s)| Sel::new(s.anchor + 2 * i + 1, s.head + 2 * i + 1))
                        .collect();
                    self.edit(edits, After::Set(sels), Kind::Other);
                    return;
                }
                let quote = o == cl;
                let fits = self.sels.iter().all(|s| {
                    let next = self.char(s.end());
                    let prev = s.start().checked_sub(1).and_then(|p| self.char(p));
                    next.is_none_or(|n| n.is_whitespace() || ")]},;:".contains(n))
                        && !(quote && prev.is_some_and(|p| class(p) == 2 || p == c))
                });
                if fits {
                    let edits: Vec<_> = self
                        .sels
                        .iter()
                        .map(|s| (s.start(), s.end(), format!("{o}{cl}")))
                        .collect();
                    let mut delta = 0isize;
                    let sels = self
                        .sels
                        .iter()
                        .map(|s| {
                            let p = (s.start() as isize + delta) as usize + 1;
                            delta += 2 - (s.end() - s.start()) as isize;
                            Sel::caret(p)
                        })
                        .collect();
                    self.edit(edits, After::Set(sels), Kind::Typing);
                    return;
                }
            }
        }
        self.replace_sels(Kind::Typing, |_, _| text.to_owned());
    }

    fn indent_unit(&self) -> String {
        if self.spaces { " ".repeat(self.tab) } else { "\t".into() }
    }

    pub fn newline(&mut self, syn: &Syntax) {
        let unit = self.indent_unit();
        let mut edits = vec![];
        let mut sels = vec![];
        let mut delta = 0isize;
        for s in &self.sels {
            let l = self.line_of(s.start());
            let before = self.text(self.line_start(l)..s.start());
            let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let last = before.trim_end().chars().next_back();
            let opens = matches!(last, Some('{' | '(' | '[')) || (syn.colon_indents && last == Some(':'));
            let mut ins = format!("\n{indent}");
            let mut back = 0;
            if opens {
                ins.push_str(&unit);
                let next = self.char(s.end());
                if PAIRS[..3].iter().any(|p| Some(p.0) == last && Some(p.1) == next) {
                    let tail = format!("\n{indent}");
                    back = tail.chars().count();
                    ins.push_str(&tail);
                }
            }
            let n = ins.chars().count();
            sels.push(Sel::caret((s.start() as isize + delta) as usize + n - back));
            delta += n as isize - (s.end() - s.start()) as isize;
            edits.push((s.start(), s.end(), ins));
        }
        self.edit(edits, After::Set(sels), Kind::Other);
    }

    pub fn delete(&mut self, m: Motion) {
        let edits = self
            .sels
            .iter()
            .map(|s| {
                if !s.is_empty() {
                    return (s.start(), s.end(), String::new());
                }
                let p = s.head;
                let (a, b) = match m {
                    Motion::Left => {
                        let prev = p.checked_sub(1).and_then(|q| self.char(q));
                        let pair = PAIRS
                            .iter()
                            .any(|q| Some(q.0) == prev && Some(q.1) == self.char(p));
                        let ls = self.line_start(self.line_of(p));
                        let head = self.text(ls.max(p.saturating_sub(400))..p);
                        if pair {
                            (p - 1, p + 1)
                        } else if self.spaces
                            && p > ls
                            && p - ls <= 400
                            && head.bytes().all(|b| b == b' ')
                        {
                            // Remove one indentation step.
                            (p - ((p - ls - 1) % self.tab + 1), p)
                        } else {
                            (self.prev_grapheme(p), p)
                        }
                    }
                    Motion::WordLeft => (self.word_left(p), p),
                    Motion::WordRight => (p, self.word_right(p)),
                    Motion::End => (p, self.line_end(self.line_of(p))),
                    _ => (p, self.next_grapheme(p)),
                };
                (a, b, String::new())
            })
            .collect();
        self.edit(edits, After::Carets, Kind::Deleting);
    }

    /// Inclusive line ranges touched by selections, merged when adjacent.
    pub fn line_blocks(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = vec![];
        for s in &self.sels {
            let a = self.line_of(s.start());
            let mut b = self.line_of(s.end());
            if b > a && s.end() == self.line_start(b) {
                b -= 1;
            }
            match out.last_mut() {
                Some(l) if a <= l.1 + 1 => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    /// Turns the short word in front of every caret into its text. `$0` in it says where the caret goes.
    /// Does nothing unless all carets stand behind such a word.
    fn expand(&mut self) -> bool {
        let known = self.snippets.clone();
        if known.is_empty() || self.read_only {
            return false;
        }
        let (mut edits, mut sels, mut delta) = (vec![], vec![], 0isize);
        for s in &self.sels {
            let ls = self.line_start(self.line_of(s.head));
            let line = self.text(ls..s.head);
            // Up to the space before it, or only the letters and digits: "(for" also ends with "for".
            let space = line.rsplit(char::is_whitespace).next().unwrap_or("");
            let plain = &line[line.rfind(|c| class(c) != 2).map_or(0, |i| i + line[i..].chars().next().map_or(0, char::len_utf8))..];
            let Some((name, text)) = known.iter().find(|k| s.is_empty() && !k.0.is_empty() && k.0 == space).or_else(|| known.iter().find(|k| s.is_empty() && !k.0.is_empty() && k.0 == plain)) else { return false };
            // The next lines start as far to the right as this one.
            let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
            let mut text = text.replace("\r\n", "\n").replace('\n', &format!("\n{indent}"));
            let caret = text.find("$0").map(|i| {
                text.replace_range(i..i + 2, "");
                text[..i].chars().count()
            });
            let (n, start) = (text.chars().count(), s.head - name.chars().count());
            sels.push(Sel::caret((start as isize + delta) as usize + caret.unwrap_or(n)));
            delta += n as isize - (s.head - start) as isize;
            edits.push((start, s.head, text));
        }
        self.edit(edits, After::Set(sels), Kind::Other);
        true
    }

    pub fn tab_key(&mut self) {
        if self.expand() {
            return;
        }
        let multi = self.sels.iter().any(|s| self.line_of(s.start()) != self.line_of(s.end()));
        if multi {
            self.indent();
        } else if self.spaces {
            self.replace_sels(Kind::Typing, |b, s| {
                let l = b.line_of(s.start());
                let col = layout::col_of(&b.line(l), b.tab, s.start() - b.line_start(l));
                " ".repeat(b.tab - col % b.tab)
            });
        } else {
            self.replace_sels(Kind::Typing, |_, _| "\t".into());
        }
    }

    pub fn indent(&mut self) {
        let unit = self.indent_unit();
        let edits = self
            .block_lines()
            .filter(|l| self.line_start(*l) != self.line_end(*l))
            .map(|l| (self.line_start(l), self.line_start(l), unit.clone()))
            .collect();
        self.edit(edits, After::Map, Kind::Other);
    }

    pub fn outdent(&mut self) {
        let edits = self
            .block_lines()
            .map(|l| {
                let text = self.line(l);
                let n = if text.starts_with('\t') {
                    1
                } else {
                    text.bytes().take(self.tab).take_while(|b| *b == b' ').count()
                };
                (self.line_start(l), self.line_start(l) + n, String::new())
            })
            .collect();
        self.edit(edits, After::Map, Kind::Other);
    }

    fn block_lines(&self) -> impl Iterator<Item = usize> + use<> {
        self.line_blocks().into_iter().flat_map(|(a, b)| a..=b)
    }

    pub fn delete_lines(&mut self) {
        let edits = self
            .line_blocks()
            .into_iter()
            .map(|(a, b)| {
                if b + 1 < self.lines() {
                    (self.line_start(a), self.line_start(b + 1), String::new())
                } else {
                    // Last line: take the preceding line break instead.
                    (self.line_start(a).saturating_sub(1), self.len(), String::new())
                }
            })
            .collect();
        self.edit(edits, After::Carets, Kind::Other);
    }

    pub fn duplicate(&mut self) {
        let edits = if self.sels.iter().all(|s| s.is_empty()) {
            self.line_blocks()
                .into_iter()
                .map(|(a, b)| {
                    let (s, e) = (self.line_start(a), self.line_end(b));
                    (s, s, format!("{}\n", self.text(s..e)))
                })
                .collect()
        } else {
            self.sels.iter().map(|s| (s.start(), s.start(), self.text(s.start()..s.end()))).collect()
        };
        self.edit(edits, After::Map, Kind::Other);
    }

    pub fn move_lines(&mut self, down: bool) {
        let mut edits = vec![];
        let mut shifts = vec![];
        for (a, b) in self.line_blocks() {
            if (down && b + 1 >= self.lines()) || (!down && a == 0) {
                continue;
            }
            let block = self.text(self.line_start(a)..self.line_end(b));
            let (s, e, new, shift) = if down {
                let other = self.line(b + 1);
                let n = other.chars().count() as isize + 1;
                (self.line_start(a), self.line_end(b + 1), format!("{other}\n{block}"), n)
            } else {
                let other = self.line(a - 1);
                let n = other.chars().count() as isize + 1;
                (self.line_start(a - 1), self.line_end(b), format!("{block}\n{other}"), -n)
            };
            edits.push((s, e, new));
            shifts.push((self.line_start(a), self.line_end(b) + 1, shift));
        }
        let go = |p: usize| {
            let d = shifts.iter().find(|(a, b, _)| *a <= p && p <= *b).map_or(0, |s| s.2);
            (p as isize + d) as usize
        };
        let sels = self.sels.iter().map(|s| Sel::new(go(s.anchor), go(s.head))).collect();
        self.edit(edits, After::Set(sels), Kind::Other);
    }

    pub fn join_lines(&mut self) {
        let mut edits = vec![];
        for (a, b) in self.line_blocks() {
            for l in a..b.max(a + 1) {
                if l + 1 >= self.lines() {
                    break;
                }
                let next = self.line(l + 1);
                let ws = next.chars().take_while(|c| c.is_whitespace()).count();
                let cur = self.line(l);
                let trail = cur.chars().rev().take_while(|c| c.is_whitespace()).count();
                let glue = if ws == next.chars().count() || trail == cur.chars().count() { "" } else { " " };
                let e = self.line_end(l);
                edits.push((e - trail, e + 1 + ws, glue.to_owned()));
            }
        }
        self.edit(edits, After::Map, Kind::Other);
    }

    /// Rewrites the selected lines (or all, without a selection) as a list.
    pub fn map_lines(&mut self, f: impl Fn(&mut Vec<String>)) {
        let blocks = if self.sels.iter().all(|s| s.is_empty()) {
            // Leave a trailing empty line at the end of the file alone.
            let last = self.lines() - 1;
            let skip = last > 0 && self.line_start(last) == self.len();
            vec![(0, last - skip as usize)]
        } else {
            self.line_blocks()
        };
        let edits = blocks
            .into_iter()
            .map(|(a, b)| {
                let mut v: Vec<String> = (a..=b).map(|l| self.line(l).into_owned()).collect();
                f(&mut v);
                (self.line_start(a), self.line_end(b), v.join("\n"))
            })
            .collect();
        self.edit(edits, After::Map, Kind::Other);
    }

    pub fn trim_trailing(&mut self) {
        let mut edits = vec![];
        for l in 0..self.lines() {
            let text = self.line(l);
            let keep = text.trim_end_matches([' ', '\t']);
            if keep.len() < text.len() {
                let e = self.line_end(l);
                edits.push((e - (text.len() - keep.len()), e, String::new()));
            }
        }
        self.edit(edits, After::Map, Kind::Other);
    }

    pub fn ensure_final_newline(&mut self) {
        let n = self.len();
        if n > 0 && self.char(n - 1) != Some('\n') {
            // Keep a caret at the end of the file where it is.
            let sels = self.sels.clone();
            self.edit(vec![(n, n, "\n".into())], After::Set(sels), Kind::Other);
        }
    }

    pub fn change_case(&mut self, case: Case) {
        if self.sels.iter().all(|s| s.is_empty()) {
            let sels = self
                .sels
                .iter()
                .map(|s| {
                    let w = self.word_at(s.head);
                    Sel::new(w.start, w.end)
                })
                .collect();
            self.set_sels(sels, self.primary);
        }
        let edits = self
            .sels
            .iter()
            .map(|s| {
                let t = self.text(s.start()..s.end());
                let new = match case {
                    Case::Upper => t.to_uppercase(),
                    Case::Lower => t.to_lowercase(),
                    Case::Title => {
                        let mut start = true;
                        t.chars()
                            .flat_map(|c| {
                                let up = start && c.is_alphabetic();
                                start = !(c.is_alphanumeric() || c == '\'');
                                if up {
                                    c.to_uppercase().collect::<Vec<_>>()
                                } else {
                                    c.to_lowercase().collect()
                                }
                            })
                            .collect()
                    }
                };
                (s.start(), s.end(), new)
            })
            .collect();
        self.edit(edits, After::Map, Kind::Other);
    }

    pub fn convert_indent(&mut self, spaces: bool) {
        self.spaces = spaces;
        let mut edits = vec![];
        for l in 0..self.lines() {
            let text = self.line(l);
            let ws: String = text.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            if ws.is_empty() {
                continue;
            }
            let cols = layout::col_of(&ws, self.tab, ws.len());
            let new = if spaces {
                " ".repeat(cols)
            } else {
                "\t".repeat(cols / self.tab) + &" ".repeat(cols % self.tab)
            };
            if new != ws {
                edits.push((self.line_start(l), self.line_start(l) + ws.len(), new));
            }
        }
        self.edit(edits, After::Map, Kind::Other);
    }

    pub fn toggle_comment(&mut self, syn: &Syntax) {
        let lines: Vec<(usize, String)> = self
            .block_lines()
            .map(|l| (self.line_start(l), self.line(l).into_owned()))
            .filter(|(_, t)| !t.trim().is_empty())
            .collect();
        let lead = |t: &str| t.chars().take_while(|c| c.is_whitespace()).count();
        let mut edits = vec![];
        if let Some(tok) = syn.line_comment.first() {
            if lines.iter().all(|(_, t)| t.trim_start().starts_with(tok)) {
                for (s, t) in &lines {
                    let a = s + lead(t);
                    let space = t.trim_start()[tok.len()..].starts_with(' ') as usize;
                    edits.push((a, a + tok.chars().count() + space, String::new()));
                }
            } else {
                let col = lines.iter().map(|(_, t)| lead(t)).min().unwrap_or(0);
                for (s, _) in &lines {
                    edits.push((s + col, s + col, format!("{tok} ")));
                }
            }
        } else if let Some((o, c)) = syn.block_comment {
            let on = lines.iter().all(|(_, t)| t.trim().starts_with(o) && t.trim().ends_with(c));
            for (s, t) in &lines {
                let body = t.trim();
                let a = s + lead(t);
                let new = if on && body.len() >= o.len() + c.len() {
                    body[o.len()..body.len() - c.len()].trim().to_owned()
                } else {
                    format!("{o} {body} {c}")
                };
                edits.push((a, a + body.chars().count(), new));
            }
        }
        if !edits.is_empty() {
            self.edit(edits, After::Map, Kind::Other);
        }
    }
}

fn map_pos(p: usize, edits: &[(usize, usize, usize)]) -> usize {
    let mut delta = 0isize;
    for &(s, e, n) in edits {
        if p < s {
            break;
        }
        if p <= e {
            let off = if p == e { n } else { (p - s).min(n) };
            return (s as isize + delta) as usize + off;
        }
        delta += n as isize - (e - s) as isize;
    }
    (p as isize + delta) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax;

    fn buf(t: &str) -> Buffer {
        Buffer::new(t)
    }
    fn s(b: &Buffer) -> String {
        b.rope().to_string()
    }

    #[test]
    fn typing_coalesces_and_dirty_tracks_save() {
        let mut b = buf("");
        for c in ["a", "b", "c"] {
            b.type_text(c, true);
        }
        assert!(b.dirty());
        b.undo();
        assert_eq!(s(&b), "");
        assert!(!b.dirty());
        b.redo();
        assert_eq!(s(&b), "abc");
        b.mark_saved();
        b.type_text("d", true);
        assert!(b.dirty());
        b.undo();
        assert_eq!(s(&b), "abc");
        assert!(!b.dirty());
    }

    #[test]
    fn composition_leaves_one_undo_step() {
        let mut b = buf("ab");
        b.select(1, 1);
        let mut id = b.compose("n");
        for t in ["ni", "に"] {
            b.retract(id);
            id = b.compose(t);
        }
        assert_eq!(s(&b), "aにb");
        b.retract(id);
        assert!(!b.dirty());
        b.type_text("に", false);
        b.undo();
        assert_eq!(s(&b), "ab");
        assert!(!b.can_undo());
        b.select(2, 2);
        b.delete_around(2, 0);
        assert_eq!(s(&b), "");
    }

    #[test]
    fn auto_close() {
        let mut b = buf("");
        b.type_text("(", true);
        assert_eq!(s(&b), "()");
        b.type_text(")", true);
        assert_eq!(s(&b), "()");
        assert_eq!(b.main().head, 2);
        b.motion(Motion::Left, false);
        b.delete(Motion::Left);
        assert_eq!(s(&b), "");
        let mut b = buf("don");
        b.motion(Motion::DocEnd, false);
        b.type_text("'", true);
        assert_eq!(s(&b), "don'");
        let mut b = buf("ab cd");
        b.set_sels(vec![Sel::new(0, 2), Sel::new(5, 3)], 0);
        b.type_text("[", true);
        assert_eq!(s(&b), "[ab] [cd]");
        assert_eq!(b.copy().0, "ab\ncd");
    }

    #[test]
    fn multi_cursor() {
        let mut b = buf("foo x foo y foo");
        b.add_next_occurrence();
        b.add_next_occurrence();
        b.add_next_occurrence();
        assert_eq!(b.sels.len(), 3);
        b.type_text("z", true);
        assert_eq!(s(&b), "z x z y z");
        b.undo();
        assert_eq!(s(&b), "foo x foo y foo");
        assert_eq!(b.sels.len(), 3);
        b.paste("1\n2\n3", false);
        assert_eq!(s(&b), "1 x 2 y 3");
    }

    #[test]
    fn newline_indents() {
        let rust = syntax::by_name("Rust");
        let mut b = buf("  {}");
        b.tab = 2;
        b.select(3, 3);
        b.newline(rust);
        assert_eq!(s(&b), "  {\n    \n  }");
        assert_eq!(b.line_col(), (2, 5));
        let mut b = buf("if x:");
        b.motion(Motion::DocEnd, false);
        b.newline(syntax::by_name("Python"));
        assert_eq!(s(&b), "if x:\n    ");
    }

    #[test]
    fn line_operations() {
        let mut b = buf("a\nb\nc");
        b.select(2, 2);
        b.move_lines(false);
        assert_eq!(s(&b), "b\na\nc");
        assert_eq!(b.main().head, 0);
        b.move_lines(true);
        b.move_lines(true);
        b.move_lines(true);
        assert_eq!(s(&b), "a\nc\nb");
        b.duplicate();
        assert_eq!(s(&b), "a\nc\nb\nb");
        b.delete_lines();
        b.delete_lines();
        assert_eq!(s(&b), "a\nc");
        b.select_all();
        b.join_lines();
        assert_eq!(s(&b), "a c");
        let mut b = buf("c\na\nb\n");
        b.map_lines(|v| v.sort());
        assert_eq!(s(&b), "a\nb\nc\n");
        let mut b = buf("only");
        b.delete_lines();
        assert_eq!(s(&b), "");
    }

    #[test]
    fn bookmarks_stay_on_their_lines() {
        let mut b = buf("a\nb\nc\nd");
        for p in [2, 6] {
            b.select(p, p);
            b.toggle_mark();
        }
        assert_eq!(b.marks(), [1, 3]);
        b.select(0, 0);
        b.insert("x\ny");
        assert_eq!(b.marks(), [2, 4]);
        // Typing on the line, a new line before it and one after it.
        b.select(5, 5);
        b.insert("zz");
        assert_eq!(b.marks(), [2, 4]);
        b.select(5, 5);
        b.insert("\n");
        assert_eq!(b.marks(), [3, 5]);
        b.undo();
        assert_eq!(b.marks(), [2, 4]);
        assert!(b.to_mark(true) && b.line_col().0 == b.line_of(b.main().head) + 1);
        b.select(0, 0);
        for want in [2, 4, 2] {
            b.to_mark(true);
            assert_eq!(b.line_of(b.main().head), want);
        }
        b.to_mark(false);
        assert_eq!(b.line_of(b.main().head), 4);
        b.toggle_mark();
        assert_eq!(b.marks(), [2]);
        b.select_all();
        b.insert("");
        assert_eq!(b.marks(), [0]);
        b.clear_marks();
        assert!(!b.to_mark(true));
    }

    #[test]
    fn comments() {
        let mut b = buf("  a\n\n    b");
        b.select_all();
        b.toggle_comment(syntax::by_name("Rust"));
        assert_eq!(s(&b), "  // a\n\n  //   b");
        b.toggle_comment(syntax::by_name("Rust"));
        assert_eq!(s(&b), "  a\n\n    b");
        b.toggle_comment(syntax::by_name("HTML"));
        assert_eq!(s(&b), "  <!-- a -->\n\n    <!-- b -->");
        b.toggle_comment(syntax::by_name("HTML"));
        assert_eq!(s(&b), "  a\n\n    b");
    }

    #[test]
    fn movement() {
        let mut b = buf("  héllo wörld\nx\nlonger line");
        b.motion(Motion::End, false);
        b.motion(Motion::Down(1), false);
        assert_eq!(b.line_col(), (2, 2));
        b.motion(Motion::Down(1), false);
        assert_eq!(b.line_col(), (3, 12));
        b.motion(Motion::DocStart, false);
        b.motion(Motion::Home, false);
        assert_eq!(b.main().head, 2);
        b.motion(Motion::Home, false);
        assert_eq!(b.main().head, 0);
        b.motion(Motion::WordRight, false);
        b.motion(Motion::WordRight, true);
        assert_eq!(b.copy().0, "héllo ");
        // Family emoji is a single step.
        let mut b = buf("a👨‍👩‍👧b");
        b.motion(Motion::Right, false);
        b.motion(Motion::Right, false);
        assert_eq!(b.char(b.main().head), Some('b'));
        b.delete(Motion::Left);
        assert_eq!(s(&b), "ab");
    }

    #[test]
    fn brackets_and_indent_detection() {
        let mut b = buf("a(b[c]d)");
        b.select(1, 1);
        assert_eq!(b.matching_bracket(), Some((1, 7)));
        b.select(8, 8);
        assert_eq!(b.matching_bracket(), Some((7, 1)));
        assert!(!buf("a\n\tb\n\tc").spaces);
        assert_eq!(buf("a\n  b\n    c\n  d").tab, 2);
        let mut b = buf("\ta\n\t\tb");
        b.convert_indent(true);
        assert_eq!(s(&b), "    a\n        b");
        b.convert_indent(false);
        assert_eq!(s(&b), "\ta\n\t\tb");
    }

    #[test]
    fn set_text_is_minimal_and_undoable() {
        let mut b = buf("one two three");
        b.select(13, 13);
        b.set_text("one 2 three");
        assert_eq!(s(&b), "one 2 three");
        assert_eq!(b.main().head, 11);
        b.undo();
        assert_eq!(s(&b), "one two three");
        b.set_text("");
        b.set_text("aaa");
        b.set_text("aa");
        assert_eq!(s(&b), "aa");
    }

    /// Random edits: undo must restore every state and caches must stay exact.
    #[test]
    fn random_edits_keep_invariants() {
        let mut seed = 12345u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut b = buf("fn main() {\n    let x = \"日本語 text that wraps\";\n}\n");
        b.set_wrap(Some(9));
        let mut states = vec![s(&b)];
        let bits = ["a", "\n", "(", "wide 日本", "\t", "long words here\nand there", "é"];
        for _ in 0..1500 {
            let n = b.len() + 1;
            let sels = (0..1 + rnd(3)).map(|_| Sel::new(rnd(n), rnd(n))).collect();
            b.set_sels(sels, 0);
            match rnd(14) {
                0..=4 => b.type_text(bits[rnd(bits.len())], true),
                5 => b.delete(Motion::Left),
                6 => b.delete(Motion::WordRight),
                7 => b.move_lines(rnd(2) == 0),
                8 => b.duplicate(),
                9 => b.delete_lines(),
                10 => b.join_lines(),
                11 => b.tab_key(),
                12 => b.toggle_comment(syntax::by_name("Rust")),
                _ => b.newline(syntax::by_name("Rust")),
            }
            if b.len() > 3000 {
                b.select(200, b.len());
                b.delete(Motion::Left);
            }
            if states.last() != Some(&s(&b)) {
                states.push(s(&b));
            }
            b.sync_wrap();
            let want: Vec<u32> =
                (0..b.lines()).map(|l| layout::count_rows(&b.line(l), b.tab, 9)).collect();
            assert_eq!(b.wrap.counts, want);
            for m in [Motion::Up(1), Motion::Down(2), Motion::Home, Motion::End] {
                b.motion(m, rnd(2) == 0);
            }
            let p = rnd(b.len() + 1);
            let (row, col) = b.visual(p);
            let q = b.pos_at(row, col as f32);
            assert_eq!(b.visual(q), (row, col));
        }
        while b.can_undo() {
            assert_eq!(states.pop().unwrap(), s(&b));
            b.undo();
        }
        assert_eq!(states, vec![s(&b)]);
    }
}

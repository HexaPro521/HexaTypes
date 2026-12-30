//! Two open files next to each other, with their differences. On a phone they share one column.

use eframe::egui::{Color32, ComboBox, CursorIcon, Modifiers, Rect, TextFormat, text::LayoutJob};

use super::*;
use crate::diff::{self, Hunk, Marks, Numbers};
use crate::syntax::Tok;

pub(super) struct Compare {
    /// The two documents.
    pub side: [u64; 2],
    /// The side that gets the next file that is opened, and whether one was.
    pub wait: Option<(usize, bool)>,
    key: Option<([(u64, u64); 2], bool, bool)>,
    pub hunks: Vec<Hunk>,
    rows: Vec<Row>,
    /// Where each difference starts in `rows`.
    starts: Vec<usize>,
    cols: usize,
    ignore_spaces: bool,
    pub at: usize,
    reveal: bool,
    x: f32,
    /// Documents that changes were copied to, with their state afterwards.
    done: Vec<(u64, u64)>,
}

struct Row {
    line: [Option<usize>; 2],
    hunk: Option<usize>,
    marks: [Marks; 2],
}

impl Compare {
    pub fn new(a: u64, b: u64) -> Self {
        Self {
            side: [a, b],
            wait: None,
            key: None,
            hunks: vec![],
            rows: vec![],
            starts: vec![],
            cols: 0,
            ignore_spaces: false,
            at: 0,
            reveal: true,
            x: 0.0,
            done: vec![],
        }
    }

    fn go(&mut self, forward: bool) {
        let n = self.hunks.len().max(1);
        self.at = (self.at + if forward { 1 } else { n - 1 }) % n;
        self.reveal = true;
    }

    /// Compares again if a text changed.
    fn update(&mut self, bufs: [&Buffer; 2], one_column: bool) {
        let key = (std::array::from_fn(|i| (self.side[i], bufs[i].version)), self.ignore_spaces, one_column);
        if self.key == Some(key) {
            return;
        }
        let fresh = self.key.is_none_or(|k| [k.0[0].0, k.0[1].0] != self.side);
        self.key = Some(key);
        let mut numbers = Numbers::default();
        self.cols = 0;
        let ids = bufs.map(|b| {
            (0..b.lines())
                .map(|l| {
                    let s = b.line(l);
                    let tabs = s.bytes().filter(|c| *c == b'\t').count();
                    self.cols = self.cols.max((s.len() + tabs * (b.tab - 1)).min(MAX_COLS));
                    if self.ignore_spaces {
                        numbers.of(&s.split_whitespace().collect::<String>())
                    } else {
                        numbers.of(&s)
                    }
                })
                .collect::<Vec<_>>()
        });
        self.hunks = diff::diff(&ids[0], &ids[1]);
        self.at = if fresh { 0 } else { self.at.min(self.hunks.len().saturating_sub(1)) };
        self.reveal |= fresh;
        self.rows.clear();
        self.starts.clear();
        let same = |i: usize, j: usize| Row { line: [Some(i), Some(j)], hunk: None, marks: Default::default() };
        let (mut i, mut j) = (0, 0);
        for (n, h) in self.hunks.iter().enumerate() {
            self.rows.extend((i..h.a.start).zip(j..h.b.start).map(|(i, j)| same(i, j)));
            self.starts.push(self.rows.len());
            let pairs = h.a.len().max(h.b.len());
            let mut both: Vec<Row> = (0..pairs)
                .map(|k| {
                    let line = [&h.a, &h.b].map(|r| (k < r.len()).then_some(r.start + k));
                    let marks = match line {
                        [Some(a), Some(b)] => diff::words(&bufs[0].line(a), &bufs[1].line(b)),
                        _ => Default::default(),
                    };
                    Row { line, hunk: Some(n), marks }
                })
                .collect();
            if one_column {
                for s in [0, 1] {
                    self.rows.extend(both.iter_mut().filter(|r| r.line[s].is_some()).map(|r| {
                        let mut line = [None; 2];
                        line[s] = r.line[s];
                        Row { line, hunk: r.hunk, marks: r.marks.clone() }
                    }));
                }
            } else {
                self.rows.append(&mut both);
            }
            (i, j) = (h.a.end, h.b.end);
        }
        self.rows.extend((i..bufs[0].lines()).zip(j..bufs[1].lines()).map(|(i, j)| same(i, j)));
    }
}

const MAX_COLS: usize = 3000;

/// Makes the lines `to` of one text equal to the lines `from` of the other.
fn copy_lines(src: &Buffer, from: Range<usize>, dst: &mut Buffer, to: Range<usize>) {
    let text = from.clone().map(|l| src.line(l)).collect::<Vec<_>>().join("\n");
    let end = dst.len();
    let edit = match (from.is_empty(), to.is_empty()) {
        (false, false) => (dst.line_start(to.start), dst.line_end(to.end - 1), text),
        (false, true) if to.start < dst.lines() => (dst.line_start(to.start), dst.line_start(to.start), text + "\n"),
        (false, true) => (end, end, format!("\n{text}")),
        _ if to.end < dst.lines() => (dst.line_start(to.start), dst.line_start(to.end), text),
        _ if to.start > 0 => (dst.line_end(to.start - 1), end, text),
        _ => (0, end, text),
    };
    dst.edit(vec![edit], After::Map, Kind::Other);
}

impl App {
    pub(super) fn start_compare(&mut self) {
        let uid = |i: usize| self.docs[i].uid;
        let (i, n) = (self.active, self.docs.len());
        // With one file, the second one is still to be chosen.
        let other = if i + 1 < n { i + 1 } else { i.saturating_sub(1) };
        self.compare = Some(Compare::new(uid(i.min(other)), uid(i.max(other))));
        self.find.open = false;
    }

    /// Commands while two files are compared. Those that need the editor go back to it.
    pub(super) fn compare_run(&mut self, cmd: Cmd) -> bool {
        let Some(c) = &self.compare else { return false };
        match cmd {
            Cmd::Save => {
                for uid in c.side {
                    if let Some(i) = self.index(uid).filter(|i| self.docs[*i].dirty()) {
                        self.save(i, false, false);
                    }
                }
                true
            }
            Cmd::Close => {
                self.end_compare();
                true
            }
            Cmd::Open | Cmd::SaveAll | Cmd::Sidebar | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::ZoomReset | Cmd::FullScreen
            | Cmd::Settings | Cmd::About | Cmd::Palette | Cmd::QuickOpen | Cmd::LineNumbers | Cmd::Exit => false,
            _ => {
                self.end_compare();
                false
            }
        }
    }

    fn end_compare(&mut self) {
        self.compare = None;
        self.focus_editor = true;
    }

    /// Copies one difference from the side `from` to the other one.
    pub(super) fn copy_change(&mut self, c: &mut Compare, hunk: usize, from: usize) {
        let Some(h) = c.hunks.get(hunk) else { return };
        let (Some(i), Some(j)) = (self.index(c.side[from]), self.index(c.side[1 - from])) else { return };
        if i == j || self.docs[j].buf.read_only {
            return;
        }
        let (src, dst) = if from == 0 { (h.a.clone(), h.b.clone()) } else { (h.b.clone(), h.a.clone()) };
        let [a, b] = self.docs.get_disjoint_mut([i, j]).unwrap();
        copy_lines(&a.buf, src, &mut b.buf, dst);
        c.done.push((b.uid, b.buf.state()));
        c.at = hunk;
    }

    fn undo_change(&mut self, c: &mut Compare) {
        while let Some((uid, state)) = c.done.pop() {
            if let Some(d) = self.docs.iter_mut().find(|d| d.uid == uid && d.buf.state() == state) {
                return d.buf.undo();
            }
        }
    }

    pub(super) fn compare_ui(&mut self, ui: &mut Ui, t: &Theme, out: &mut Vec<Cmd>) {
        let Some(mut c) = self.compare.take() else { return };
        for s in 0..2 {
            if self.index(c.side[s]).is_none() {
                c.side[s] = self.docs[self.active].uid;
            }
        }
        if matches!(c.wait, Some((_, true))) {
            c.wait = None;
        }
        let [i, j] = c.side.map(|u| self.index(u).unwrap());
        if i != j {
            c.update([&self.docs[i].buf, &self.docs[j].buf], self.narrow);
        }
        let free = self.modal.is_none() && self.palette.is_none();
        let (mut close, mut undo) = (false, false);
        if free {
            ui.input_mut(|k| {
                close = k.consume_key(Modifiers::NONE, Key::Escape);
                undo = k.consume_key(Modifiers::COMMAND, Key::Z);
                if k.consume_key(Modifiers::SHIFT, Key::F7) {
                    c.go(false);
                } else if k.consume_key(Modifiers::NONE, Key::F7) {
                    c.go(true);
                }
            });
        }
        Frame::new().fill(t.panel).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                for s in 0..2 {
                    let at = [i, j][s];
                    let open = ["Left file", "Right file"][s];
                    let name = |d: &Doc| format!("{}{}", if d.dirty() { "● " } else { "" }, d.title);
                    let chosen = if s == 1 && i == j { "Choose a file".into() } else { name(&self.docs[at]) };
                    ComboBox::from_id_salt(("compare", s))
                        .width(if self.narrow { 130.0 } else { 220.0 })
                        .truncate()
                        .selected_text(chosen)
                        .show_ui(ui, |ui| {
                            for d in &self.docs {
                                let r = ui.selectable_value(&mut c.side[s], d.uid, name(d));
                                if let Some(p) = &d.path {
                                    r.on_hover_text(show_path(p));
                                }
                            }
                            if ui.button("Open File…").clicked() {
                                c.wait = Some((s, false));
                                out.push(Cmd::Open);
                                ui.close();
                            }
                        })
                        .response
                        .on_hover_text(open);
                    if s == 0 && ui.button("Swap").clicked() {
                        c.side.swap(0, 1);
                    }
                }
                if i != j {
                    let n = c.hunks.len();
                    for (name, keys, forward) in [("Previous", "Shift+F7", false), ("Next", "F7", true)] {
                        if ui.add_enabled(n > 0, Button::new(name)).on_hover_text(keys).clicked() {
                            c.go(forward);
                        }
                    }
                    ui.label(match n {
                        0 => "No differences".into(),
                        1 => "1 difference".into(),
                        n => format!("{} of {n} differences", c.at + 1),
                    });
                    ui.checkbox(&mut c.ignore_spaces, "Ignore spaces");
                    undo |= ui.add_enabled(!c.done.is_empty(), Button::new("Undo")).clicked();
                }
                close |= ui.button("Close").clicked();
            });
        });
        let mut jump = None;
        if i == j {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label("Choose two different files to compare them.");
                ui.add_space(8.0);
                if hexa_ui::primary(ui, &hexa_ui::TYPES, "Open File…").clicked() {
                    c.wait = Some((1, false));
                    out.push(Cmd::Open);
                }
            });
        } else {
            jump = self.compare_lines(ui, t, &mut c, [i, j]);
        }
        if undo {
            self.undo_change(&mut c);
        }
        if let Some((i, line)) = jump {
            self.activate(i);
            let at = self.docs[i].buf.line_start(line);
            self.goto(at..at);
        } else if close {
            self.end_compare();
        } else {
            self.compare = Some(c);
        }
    }

    /// The lines. Returns the document and line of a double click.
    fn compare_lines(&mut self, ui: &mut Ui, t: &Theme, c: &mut Compare, docs: [usize; 2]) -> Option<(usize, usize)> {
        let font = FontId::monospace(self.settings.font_size);
        let (cw, lh) = ui.ctx().fonts_mut(|f| (f.glyph_width(&font, '0'), f.row_height(&font)));
        let lh = (lh * 1.3).round();
        let one = self.narrow;
        let digits = docs.map(|d| self.docs[d].buf.lines()).into_iter().max().unwrap().to_string().len();
        let gutter = if self.settings.line_numbers { digits as f32 * cw + 14.0 } else { 8.0 };
        // Room for the two buttons between the sides.
        let mid = if one { 0.0 } else { 60.0 };
        let all = ui.available_rect_before_wrap();
        let col = (all.width() - mid - 14.0) / if one { 1.0 } else { 2.0 };
        let text_w = c.cols as f32 * cw + 20.0;
        let max_x = (text_w - (col - gutter)).max(0.0);
        let over = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| all.contains(p));
        if over {
            c.x -= ui.input(|i| i.smooth_scroll_delta().x + if i.any_touches() { i.pointer.delta().x } else { 0.0 });
        }
        c.x = c.x.clamp(0.0, max_x);
        if max_x > 0.0 {
            let r = Panel::bottom("compare_x").show_separator_line(false).show(ui, |ui| {
                ScrollArea::horizontal().horizontal_scroll_offset(c.x).show(ui, |ui| {
                    ui.allocate_space(vec2(ui.available_width() + max_x, 6.0));
                })
            });
            c.x = r.inner.state.unclamped_offset().x;
        }

        let (red, green) = (t.tok(Tok::Removed), t.tok(Tok::Added));
        let (mut lexing, mut copy, mut jump) = ([true; 2], None, None);
        let mut area = ScrollArea::vertical().id_salt("compare").auto_shrink(false);
        if std::mem::take(&mut c.reveal) {
            let row = c.starts.get(c.at).copied().unwrap_or(0) as f32;
            area = area.vertical_scroll_offset((row * lh - all.height() * 0.3).max(0.0));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let view = area.show_rows(ui, lh, c.rows.len(), |ui, range| {
            for n in range {
                let row = &c.rows[n];
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), lh), Sense::click());
                let r = r.on_hover_cursor(CursorIcon::Default);
                if row.hunk == Some(c.at) {
                    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, lh)), 0.0, t.accent);
                }
                for s in 0..2 {
                    if one && (row.line[s].is_none() || (s == 1 && row.line[0].is_some())) {
                        continue;
                    }
                    let left = rect.left() + 4.0 + if one { 0.0 } else { s as f32 * (col + mid) };
                    let place = Rect::from_min_size(pos2(left, rect.top()), vec2(col, lh));
                    let color = [red, green][s];
                    let Some(line) = row.line[s] else {
                        ui.painter().rect_filled(place, 0.0, t.faint.gamma_multiply(0.5));
                        continue;
                    };
                    if row.hunk.is_some() {
                        ui.painter().rect_filled(place, 0.0, color.gamma_multiply(0.14));
                    }
                    if self.settings.line_numbers {
                        let at = pos2(left + gutter - 8.0, rect.center().y);
                        ui.painter().text(at, Align2::RIGHT_CENTER, line + 1, font.clone(), t.dim);
                    }
                    let d = &mut self.docs[docs[s]];
                    let state = if lexing[s] { editor::state_at(&mut d.buf, d.syntax, line) } else { None };
                    lexing[s] = state.is_some();
                    let job = text(&d.buf.line(line), d.buf.tab, d.syntax, state, &row.marks[s], color, t, &font);
                    let g = ui.painter().layout_job(job);
                    let clip = Rect::from_min_max(pos2(left + gutter, rect.top()), place.max).intersect(ui.clip_rect());
                    let y = rect.center().y - g.size().y / 2.0;
                    ui.painter().with_clip_rect(clip).galley(pos2(left + gutter - c.x, y), g, t.fg);
                    if r.double_clicked() && r.interact_pointer_pos().is_some_and(|p| one || place.contains(p)) {
                        jump = Some((docs[s], line));
                    }
                }
                let Some(h) = row.hunk.filter(|h| c.starts[*h] == n) else { continue };
                let size = vec2(26.0, lh.min(26.0));
                let from = if one { rect.right() - 74.0 } else { rect.left() + 4.0 + col + 3.0 };
                for (k, (sign, hint)) in [("←", "Copy to the left"), ("→", "Copy to the right")].into_iter().enumerate() {
                    let place = Rect::from_min_size(pos2(from + k as f32 * 28.0, rect.center().y - size.y / 2.0), size);
                    let to = docs[k];
                    ui.scope(|ui| {
                        ui.spacing_mut().button_padding = vec2(2.0, 0.0);
                        ui.spacing_mut().interact_size.y = size.y;
                        ui.add_enabled_ui(!self.docs[to].buf.read_only, |ui| {
                            if ui.put(place, Button::new(sign).min_size(size)).on_hover_text(hint).clicked() {
                                copy = Some((h, 1 - k));
                            }
                        });
                    });
                }
            }
        });
        if lexing != [true; 2] {
            ui.ctx().request_repaint();
        }
        // Where the differences are in the whole file.
        let bar = view.inner_rect;
        let x = bar.right() - 5.0;
        let scale = bar.height() / (c.rows.len() as f32 * lh).max(bar.height());
        for (n, s) in c.starts.iter().enumerate() {
            let h = &c.hunks[n];
            let rows = if one { h.a.len() + h.b.len() } else { h.a.len().max(h.b.len()) };
            let (y0, y1) = (*s as f32 * lh * scale, (s + rows) as f32 * lh * scale);
            let color: Color32 = if h.b.is_empty() { red } else if h.a.is_empty() { green } else { t.accent };
            let r = Rect::from_min_max(pos2(x, bar.top() + y0), pos2(bar.right(), bar.top() + y1.max(y0 + 2.0)));
            ui.painter().rect_filled(r, 0.0, color);
        }
        if let Some((h, from)) = copy {
            self.copy_change(c, h, from);
        }
        jump
    }
}

/// One line with its colours, tabs as spaces, and changed words marked.
#[allow(clippy::too_many_arguments)]
fn text(s: &str, tab: usize, syn: &Syntax, state: Option<syntax::LexState>, marks: &Marks, mark: Color32, t: &Theme, font: &FontId) -> LayoutJob {
    let mut spans = vec![];
    if let Some(state) = state.filter(|_| s.len() < 20_000) {
        syntax::lex(syn, s, state, Some(&mut spans));
    }
    let mut job = LayoutJob::default();
    let (mut piece, mut kind) = (String::new(), (Tok::Text, false));
    let (mut span, mut cols) = (0, 0);
    let mut flush = |piece: &mut String, kind: (Tok, bool)| {
        if !piece.is_empty() {
            let background = if kind.1 { mark.gamma_multiply(0.35) } else { Color32::TRANSPARENT };
            job.append(piece, 0.0, TextFormat { font_id: font.clone(), color: t.tok(kind.0), background, ..Default::default() });
            piece.clear();
        }
    };
    for (at, c) in s.char_indices() {
        if cols >= MAX_COLS {
            break;
        }
        while span < spans.len() && spans[span].0 <= at {
            span += 1;
        }
        let k = (spans.get(span).map_or(Tok::Text, |s| s.1), marks.iter().any(|m| m.contains(&at)));
        if k != kind {
            flush(&mut piece, kind);
            kind = k;
        }
        let n = if c == '\t' { tab - cols % tab } else { 1 };
        if c == '\t' {
            piece.extend(std::iter::repeat_n(' ', n));
        } else {
            piece.push(if c < ' ' { char::from_u32(0x2400 + c as u32).unwrap_or(c) } else { c });
        }
        cols += n;
    }
    flush(&mut piece, kind);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copying every difference makes both texts equal, in both directions.
    #[test]
    fn copied_lines_make_texts_equal() {
        let all = ["", "a", "a\n", "a\nb\nc", "b\nc\n", "x\na\nb\ny\nc", "\n\n", "a\nc", "c", "a\n\nb\n"];
        for a in all {
            for b in all {
                for from in 0..2 {
                    for last_first in [false, true] {
                        let mut bufs = [Buffer::new(a), Buffer::new(b)];
                        for _ in 0..10 {
                            let mut c = Compare::new(1, 2);
                            c.update([&bufs[0], &bufs[1]], false);
                            assert_eq!(c.starts.len(), c.hunks.len());
                            let Some(h) = (if last_first { c.hunks.last() } else { c.hunks.first() }) else { break };
                            let (r, w) = if from == 0 { (h.a.clone(), h.b.clone()) } else { (h.b.clone(), h.a.clone()) };
                            let [x, y] = &mut bufs;
                            if from == 0 { copy_lines(x, r, y, w) } else { copy_lines(y, r, x, w) }
                        }
                        let want = [a, b][from];
                        assert_eq!(bufs.map(|b| b.rope().to_string()), [want, want], "{a:?} and {b:?}");
                    }
                }
            }
        }
    }
}

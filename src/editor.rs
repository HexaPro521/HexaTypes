//! The editing widget: input handling, scrolling and drawing of one buffer.

use std::ops::Range;

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, EventFilter, FontId, Id, ImeEvent, Key, Modifiers, PointerButton, Pos2,
    Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, text::LayoutJob, vec2,
};

use crate::buffer::{Buffer, Motion, Sel};
use crate::layout;
use crate::syntax::{self, LexState, Syntax, Tok};
use crate::theme::Theme;

const BAR: f32 = 12.0;
const HANDLE: f32 = 9.0;
/// Longer lines are drawn without highlighting.
const MAX_LEX_LINE: usize = 20_000;

enum Drag {
    /// Extend by this unit around the origin; other carets are kept in `base`.
    Text { origin: Range<usize>, unit: u8, base: Vec<Sel> },
    Box { row: usize, x: f32 },
}

/// What a finger on the text is doing.
#[derive(Default, Clone, Copy)]
enum Finger {
    #[default]
    None,
    /// Just put down: becomes a tap, a scroll or a long press.
    Down { at: f64, from: Pos2 },
    Scroll { last: Pos2 },
    /// Long press, or a selection handle being dragged.
    Hold,
}

#[derive(Default)]
pub struct View {
    /// First visible row; fractional while scrolling smoothly.
    pub scroll: f64,
    pub scroll_x: f32,
    max_cols: usize,
    drag: Option<Drag>,
    clicks: (u32, f64, Pos2),
    pub reveal: bool,
    /// Center the caret when revealing it from far away.
    pub center: bool,
    /// Text being composed by an input method; it is in the buffer already.
    preedit: String,
    preedit_id: u64,
    /// Buffer version and caret the input method knows about.
    ime_sync: (u64, usize),
    /// The on-screen keyboard is wanted.
    pub typing: bool,
    finger: Finger,
    /// Scroll speed in points per second after lifting the finger.
    fling: Vec2,
    /// Position and opposite end of each selection handle.
    handles: Vec<(Pos2, usize)>,
    active_at: f64,
    page: usize,
    /// Where the view is gliding to.
    target: Option<f64>,
    /// `scroll` as the last frame left it. Anything else means that somebody moved the view directly.
    left_at: Option<f64>,
    /// Row and column where the caret is drawn while it slides to its place.
    caret: Option<(f64, f32)>,
}

impl View {
    /// A word is not finished yet, as with many keyboards of phones and of Asian languages.
    pub fn composing(&self) -> bool {
        !self.preedit.is_empty()
    }
    fn glide_by(&mut self, rows: f64) {
        self.target = Some(self.target.unwrap_or(self.scroll) + rows);
    }
}

/// The part of the way to go in this frame, for a motion that slows down towards its end.
fn ease(ui: &Ui, seconds: f32) -> f32 {
    1.0 - (-ui.input(|i| i.stable_dt).clamp(0.001, 0.05) / seconds).exp()
}

pub struct Config<'a> {
    pub font: FontId,
    pub theme: &'a Theme,
    pub syntax: &'a Syntax,
    pub wrap: bool,
    pub line_numbers: bool,
    pub whitespace: bool,
    pub auto_close: bool,
    pub animate: bool,
    /// Search matches, sorted.
    pub matches: &'a [Range<usize>],
    pub touch: bool,
    /// Taps extend the selection.
    pub extend: bool,
}

pub fn copy_to_clipboard(ctx: &egui::Context, text: &str) {
    if !text.is_empty() {
        // Windows programs expect their own line breaks.
        ctx.copy_text(if cfg!(windows) { text.replace('\n', "\r\n") } else { text.to_owned() });
    }
}

/// `line_clip` remembers the last whole-line copy, which pastes above the caret line.
pub fn show(ui: &mut Ui, id: Id, buf: &mut Buffer, view: &mut View, cfg: &Config, line_clip: &mut Option<String>) -> Response {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let t = cfg.theme;
    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let probe = ui.painter().layout_no_wrap("0".repeat(64), cfg.font.clone(), t.fg);
    let cw = probe.size().x / 64.0;
    let lh = snap(probe.size().y * 1.18).max(4.0);
    let now = ui.input(|i| i.time);

    // Geometry.
    let digits = buf.lines().ilog10().max(2) as f32 + 1.0;
    let gutter = if cfg.line_numbers { snap((digits + 2.5) * cw) } else { snap(cw) };
    let text_w = rect.width() - gutter - BAR;
    let cols = ((text_w / cw).floor() as usize).saturating_sub(1).max(8);
    buf.set_wrap(cfg.wrap.then_some(cols));
    if cfg.wrap {
        view.scroll_x = 0.0;
    }
    let hbar = !cfg.wrap && view.max_cols as f32 * cw > text_w - cw;
    let body = Rect::from_min_max(pos2(rect.left() + gutter, rect.top()), rect.max - vec2(BAR, if hbar { BAR } else { 0.0 }));
    let visible = (body.height() / lh) as f64;
    view.page = (visible as usize).saturating_sub(1).max(1);

    // Keyboard.
    if resp.clicked() || resp.is_pointer_button_down_on() {
        resp.request_focus();
    }
    let focused = resp.has_focus();
    // The caret moved by other means: whatever was being composed stays as it is.
    let mut interrupt = view.ime_sync != (buf.version, buf.main().head);
    if interrupt {
        view.preedit.clear();
    }
    let before = (buf.version, buf.sels.clone());
    let last_version = view.ime_sync.0;
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
        });
        for e in ui.input(|i| i.events.clone()) {
            on_event(ui, e, buf, view, cfg, line_clip);
        }
    }
    if before.0 != buf.version || before.1 != buf.sels {
        view.reveal = true;
        view.active_at = now;
        buf.set_wrap(cfg.wrap.then_some(cols));
    }

    let known = (buf.version, buf.main().head);

    // Wheel.
    if resp.hovered() {
        let d = ui.input(|i| i.smooth_scroll_delta());
        view.scroll -= (d.y / lh) as f64;
        view.scroll_x -= d.x;
    }

    // Mouse.
    let row_x = |p: Pos2, view: &View, buf: &Buffer| {
        let row = ((p.y - body.top()) / lh) as f64 + view.scroll;
        let row = (row.max(0.0) as usize).min(buf.visual_rows() - 1);
        (row, (p.x - body.left() + view.scroll_x) / cw)
    };
    let (pointer, mods, pressed, right, middle, down) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.modifiers,
            i.pointer.button_pressed(PointerButton::Primary),
            i.pointer.button_pressed(PointerButton::Secondary),
            i.pointer.button_pressed(PointerButton::Middle),
            i.pointer.primary_down() || i.pointer.middle_down(),
        )
    });
    if cfg.touch {
        touch(ui, &resp, pointer, body, cw, lh, buf, view, cfg, now);
    }
    if let Some(p) = pointer {
        let p = if cfg.touch { p - vec2(0.0, lh * 1.3) } else { p };
        let on = !cfg.touch && resp.is_pointer_button_down_on() && resp.contains_pointer();
        if on && (pressed || middle || right) {
            view.active_at = now;
            let (row, x) = row_x(p, view, buf);
            let pos = buf.pos_at(row, x);
            if right {
                if !buf.sels.iter().any(|s| s.start() <= pos && pos <= s.end() && !s.is_empty()) {
                    buf.select(pos, pos);
                }
            } else if middle || (mods.alt && mods.shift) {
                view.drag = Some(Drag::Box { row, x });
                buf.select(pos, pos);
            } else {
                let again = now - view.clicks.1 < 0.4 && p.distance(view.clicks.2) < 5.0;
                view.clicks = (if again { view.clicks.0 % 3 + 1 } else { 1 }, now, p);
                let line = buf.line_of(pos);
                let whole = buf.line_start(line)..buf.line_start(line + 1).min(buf.len());
                let (origin, unit) = match view.clicks.0 {
                    _ if p.x < body.left() => (whole, 3),
                    1 => (pos..pos, 1),
                    2 => (buf.word_at(pos), 2),
                    _ => (whole, 3),
                };
                let base = if mods.alt || mods.command { buf.sels.clone() } else { vec![] };
                let origin = if mods.shift && unit == 1 { buf.main().anchor..buf.main().anchor } else { origin };
                view.drag = Some(Drag::Text { origin, unit, base });
            }
        }
        if !down {
            view.drag = None;
        }
        if let Some(d) = &view.drag {
            // Scroll when dragging past an edge.
            let over = (p.y - body.bottom()).max(0.0) + (p.y - body.top()).min(0.0);
            let over_x = (p.x - body.right()).max(0.0) + (p.x - body.left()).min(0.0);
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            if over != 0.0 || over_x != 0.0 {
                view.scroll += (over / lh * dt * 12.0) as f64;
                if !cfg.wrap && p.x > body.right() || view.scroll_x > 0.0 {
                    view.scroll_x += over_x * dt * 12.0;
                }
                ui.ctx().request_repaint();
            }
            let (row, x) = row_x(p, view, buf);
            let (sels, primary) = match d {
                Drag::Text { origin, unit, base } => {
                    let pos = buf.pos_at(row, x);
                    let r = match unit {
                        1 => pos..pos,
                        2 => buf.word_at(pos),
                        _ => {
                            let l = buf.line_of(pos);
                            buf.line_start(l)..buf.line_start(l + 1).min(buf.len())
                        }
                    };
                    let s = if r.start < origin.start {
                        Sel::new(origin.end, r.start)
                    } else {
                        Sel::new(origin.start, r.end.max(origin.end))
                    };
                    let mut v = base.clone();
                    v.push(s);
                    let n = v.len() - 1;
                    (v, n)
                }
                Drag::Box { row: r0, x: x0 } => {
                    let v: Vec<Sel> = (row.min(*r0)..=row.max(*r0))
                        .map(|r| Sel::new(buf.pos_at(r, *x0), buf.pos_at(r, x)))
                        .collect();
                    let n = if row < *r0 { 0 } else { v.len() - 1 };
                    (v, n)
                }
            };
            if buf.sels != sels {
                buf.set_sels(sels, primary);
                view.active_at = now;
            }
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if p.x < body.left() { CursorIcon::Default } else { CursorIcon::Text });
        }
    }

    interrupt |= known != (buf.version, buf.main().head);
    if interrupt {
        view.preedit.clear();
    }
    view.ime_sync = (buf.version, buf.main().head);

    // Edits show at once; only other movements are animated.
    let glide = cfg.animate && view.left_at.is_some() && last_version == buf.version;
    if view.left_at != Some(view.scroll) {
        view.target = None;
    }
    let now_at = view.scroll;
    view.scroll = view.target.unwrap_or(now_at);
    // Bring the caret into view.
    if std::mem::take(&mut view.reveal) {
        let (row, col) = buf.visual(buf.main().head);
        let r = row as f64;
        let far = r < view.scroll - 2.0 || r > view.scroll + visible + 2.0;
        if view.center && far {
            view.scroll = r - visible / 2.0;
        } else {
            view.scroll = view.scroll.min(r).max(r + 1.0 - visible);
        }
        view.center = false;
        if !cfg.wrap {
            let x = col as f32 * cw;
            let pad = (4.0 * cw).min(body.width() / 4.0);
            view.scroll_x = view.scroll_x.min((x - pad).max(0.0)).max(x + pad - body.width());
        }
    }
    // Leave room to scroll the last line up to the top.
    let max_row = (buf.visual_rows() - 1) as f64;
    let to = view.scroll.clamp(0.0, max_row);
    view.target = None;
    if glide && ((to - now_at) * lh as f64).abs() > 0.5 {
        // Far jumps only glide over the last part.
        let from = now_at.clamp(to - visible * 1.5, to + visible * 1.5);
        view.scroll = from + (to - from) * ease(ui, 0.03) as f64;
        view.target = Some(to);
        ui.ctx().request_repaint();
    }
    let before_bars = view.scroll;
    scrollbars(ui, id, rect, body, view, visible, max_row, cw, cfg, buf, hbar);
    if view.scroll != before_bars {
        view.target = None;
    }
    view.scroll = view.scroll.clamp(0.0, max_row);
    view.left_at = Some(view.scroll);
    if last_version != buf.version {
        view.caret = None;
    }
    let max_x = (view.max_cols as f32 * cw + 4.0 * cw - body.width()).max(0.0);
    view.scroll_x = view.scroll_x.clamp(0.0, max_x.max(0.0));

    paint(ui, buf, view, cfg, rect, body, cw, lh, focused, now, interrupt);
    resp
}

/// Tap to place the caret, drag to scroll, long press to select a word.
#[allow(clippy::too_many_arguments)]
fn touch(
    ui: &Ui, resp: &Response, pointer: Option<Pos2>, body: Rect, cw: f32, lh: f32, buf: &mut Buffer, view: &mut View,
    cfg: &Config, now: f64,
) {
    let (pressed, down, dt, fingers) = ui.input(|i| {
        let fingers = i.multi_touch().map_or(1, |m| m.num_touches);
        (i.pointer.primary_pressed(), i.pointer.primary_down(), i.stable_dt.clamp(0.001, 0.05), fingers)
    });
    let p = pointer.unwrap_or(body.min);
    let pos_of = |p: Pos2, view: &View, buf: &Buffer| {
        let row = (((p.y - body.top()) / lh) as f64 + view.scroll).max(0.0) as usize;
        buf.pos_at(row.min(buf.visual_rows() - 1), (p.x - body.left() + view.scroll_x) / cw)
    };
    if pressed && resp.is_pointer_button_down_on() {
        view.fling = Vec2::ZERO;
        let grabbed = view.handles.iter().find(|h| h.0.distance(p) < 26.0).map(|h| h.1);
        view.finger = match grabbed {
            Some(anchor) => {
                view.drag = Some(Drag::Text { origin: anchor..anchor, unit: 1, base: vec![] });
                Finger::Hold
            }
            None => Finger::Down { at: now, from: p },
        };
    }
    if fingers > 1 {
        // Pinching changes the font size.
        view.finger = Finger::Hold;
        view.drag = None;
    }
    match view.finger {
        Finger::Down { from, .. } if down && p.distance(from) > 9.0 => view.finger = Finger::Scroll { last: p },
        Finger::Down { at, from } if down => {
            if now - at > 0.45 {
                let w = buf.word_at(pos_of(from, view, buf));
                buf.select(w.start, w.end);
                view.finger = Finger::Hold;
            } else {
                ui.ctx().request_repaint();
            }
        }
        Finger::Down { from, .. } => {
            view.finger = Finger::None;
            view.active_at = now;
            view.typing = true;
            let pos = pos_of(from, view, buf);
            let again = now - view.clicks.1 < 0.35 && from.distance(view.clicks.2) < 20.0;
            view.clicks = (if again { view.clicks.0 % 3 + 1 } else { 1 }, now, from);
            if cfg.extend {
                buf.select(buf.main().anchor, pos);
            } else if from.x < body.left() || view.clicks.0 == 3 {
                buf.select(pos, pos);
                buf.select_line();
            } else if view.clicks.0 == 2 {
                let w = buf.word_at(pos);
                buf.select(w.start, w.end);
            } else {
                buf.select(pos, pos);
            }
        }
        Finger::Scroll { last } if down => {
            let d = p - last;
            view.scroll -= (d.y / lh) as f64;
            view.scroll_x -= d.x;
            view.fling = view.fling * 0.6 + d / dt * 0.4;
            view.finger = Finger::Scroll { last: p };
            ui.ctx().request_repaint();
        }
        _ if !down => view.finger = Finger::None,
        _ => {}
    }
    if matches!(view.finger, Finger::None) && view.fling.length() > 15.0 {
        view.scroll -= (view.fling.y * dt / lh) as f64;
        view.scroll_x -= view.fling.x * dt;
        view.fling *= (-3.5 * dt).exp();
        ui.ctx().request_repaint();
    }
}

/// Does something again that was recorded.
pub fn again(e: &Event, buf: &mut Buffer, view: &mut View, syn: &Syntax, auto_close: bool) {
    match e {
        Event::Text(t) => buf.type_text(t, auto_close),
        Event::Ime(ImeEvent::DeleteSurrounding { before_chars, after_chars }) => buf.delete_around(*before_chars, *after_chars),
        Event::Key { key, modifiers, .. } => on_key(*key, *modifiers, buf, view, syn),
        _ => {}
    }
}

fn on_event(ui: &Ui, e: Event, buf: &mut Buffer, view: &mut View, cfg: &Config, line_clip: &mut Option<String>) {
    let mut keep = |c: (String, bool)| {
        copy_to_clipboard(ui.ctx(), &c.0);
        *line_clip = c.1.then_some(c.0);
    };
    match e {
        Event::Copy => keep(buf.copy()),
        Event::Cut if !buf.read_only => keep(buf.cut()),
        Event::Paste(t) => {
            let t = t.replace("\r\n", "\n");
            let whole = line_clip.as_ref() == Some(&t);
            buf.paste(&t, whole);
        }
        Event::Text(t) if !t.is_empty() && !t.chars().any(char::is_control) => buf.type_text(&t, cfg.auto_close),
        // Composed text is put into the buffer, so that it pushes the rest aside,
        // and is taken back when it changes.
        Event::Ime(ImeEvent::Preedit { text, .. }) => {
            if !view.preedit.is_empty() {
                buf.retract(view.preedit_id);
            }
            if !text.is_empty() && !buf.read_only {
                view.preedit_id = buf.compose(&text);
            }
            view.preedit = text;
        }
        Event::Ime(ImeEvent::Commit(t)) => {
            if !view.preedit.is_empty() {
                buf.retract(view.preedit_id);
                view.preedit.clear();
            }
            if !t.is_empty() {
                buf.type_text(&t, cfg.auto_close);
            }
        }
        Event::Ime(ImeEvent::DeleteSurrounding { before_chars, after_chars }) => {
            buf.delete_around(before_chars, after_chars);
        }
        Event::Key { key, pressed: true, modifiers: m, .. } if view.preedit.is_empty() => {
            on_key(key, m, buf, view, cfg.syntax);
        }
        _ => {}
    }
}

fn on_key(key: Key, m: Modifiers, buf: &mut Buffer, view: &mut View, syn: &Syntax) {
    // Macs move by words with Option, and to the ends of lines with Command.
    let mac = crate::commands::mac();
    let (word, line) = if mac { (m.alt, m.command) } else { (m.ctrl, false) };
    if if mac { m.ctrl } else { m.alt } {
        return;
    }
    let (c, page) = (word || line, view.page);
    let mv = |a, b| Some(if c { a } else { b });
    let motion = match key {
        Key::ArrowUp if line => Some(Motion::DocStart),
        Key::ArrowDown if line => Some(Motion::DocEnd),
        Key::ArrowLeft if line => Some(Motion::Home),
        Key::ArrowRight if line => Some(Motion::End),
        Key::ArrowUp | Key::ArrowDown if c => {
            view.glide_by(if key == Key::ArrowUp { -1.0 } else { 1.0 });
            return;
        }
        Key::ArrowLeft => mv(Motion::WordLeft, Motion::Left),
        Key::ArrowRight => mv(Motion::WordRight, Motion::Right),
        Key::ArrowUp => Some(Motion::Up(1)),
        Key::ArrowDown => Some(Motion::Down(1)),
        Key::PageUp if !c => Some(Motion::Up(page)),
        Key::PageDown if !c => Some(Motion::Down(page)),
        Key::Home => mv(Motion::DocStart, Motion::Home),
        Key::End => mv(Motion::DocEnd, Motion::End),
        _ => None,
    };
    if let Some(motion) = motion {
        buf.motion(motion, m.shift);
        // Paging moves the view along with the caret.
        match motion {
            Motion::Up(n) if n > 1 => view.glide_by(-(n as f64)),
            Motion::Down(n) if n > 1 => view.glide_by(n as f64),
            _ => {}
        }
        view.reveal = true;
        return;
    }
    match key {
        Key::Backspace if line => buf.delete(Motion::Home),
        Key::Backspace => buf.delete(if c { Motion::WordLeft } else { Motion::Left }),
        Key::Delete => buf.delete(if c { Motion::WordRight } else { Motion::Right }),
        Key::Enter => buf.newline(syn),
        Key::Tab if !c && m.shift => buf.outdent(),
        Key::Tab if !c => buf.tab_key(),
        Key::Escape => buf.collapse(),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn scrollbars(
    ui: &Ui, id: Id, rect: Rect, body: Rect, view: &mut View, visible: f64, max_row: f64, cw: f32, cfg: &Config,
    buf: &Buffer, hbar: bool,
) {
    let t = cfg.theme;
    let paint = |r: Rect, resp: &Response| {
        let near = 0.32 + 0.23 * crate::theme::fade(ui, resp.id.with("fade"), resp.hovered());
        let a = if resp.dragged() || resp.is_pointer_button_down_on() { 0.75 } else { near };
        ui.painter().rect_filled(r.shrink(2.0), 4.0, t.dim.gamma_multiply(a));
    };
    let track = Rect::from_min_max(pos2(rect.right() - BAR, body.top()), pos2(rect.right(), body.bottom()));
    // Search matches as marks beside the scroll bar.
    if max_row > 0.0 {
        let mut last = -9.0;
        for m in cfg.matches.iter().step_by(cfg.matches.len() / 2000 + 1) {
            let line = buf.line_of(m.start) as f32 / buf.lines() as f32;
            let y = track.top() + line * track.height();
            if y - last > 2.0 {
                ui.painter().rect_filled(Rect::from_min_size(pos2(track.left(), y), vec2(BAR, 2.0)), 0.0, t.accent.gamma_multiply(0.7));
                last = y;
            }
        }
        let resp = ui.interact(track, id.with("v"), Sense::click_and_drag());
        let h = (track.height() * (visible / (max_row + visible)) as f32).clamp(24.0_f32.min(track.height()), track.height());
        let free = (track.height() - h).max(1.0);
        if let Some(p) = resp.interact_pointer_pos() {
            if resp.is_pointer_button_down_on() {
                let grab = id.with("grab");
                let top = track.top() + (view.scroll / max_row) as f32 * free;
                if ui.input(|i| i.pointer.any_pressed()) {
                    let off = if p.y >= top && p.y <= top + h { p.y - top } else { h / 2.0 };
                    ui.data_mut(|d| d.insert_temp(grab, off));
                }
                let off: f32 = ui.data(|d| d.get_temp(grab)).unwrap_or(h / 2.0);
                view.scroll = (((p.y - off - track.top()) / free) as f64).clamp(0.0, 1.0) * max_row;
            }
        }
        let top = track.top() + (view.scroll.clamp(0.0, max_row) / max_row) as f32 * free;
        paint(Rect::from_min_size(pos2(track.left(), top), vec2(BAR, h)), &resp);
    }
    if hbar {
        let track = Rect::from_min_max(pos2(body.left(), body.bottom()), pos2(body.right(), rect.bottom()));
        let total = (view.max_cols as f32 + 4.0) * cw;
        let max = (total - body.width()).max(1.0);
        let resp = ui.interact(track, id.with("h"), Sense::click_and_drag());
        let w = (track.width() * body.width() / total).clamp(24.0_f32.min(track.width()), track.width());
        let free = (track.width() - w).max(1.0);
        if resp.dragged() {
            view.scroll_x += resp.drag_delta().x / free * max;
        } else if let (true, Some(p)) = (resp.clicked(), resp.interact_pointer_pos()) {
            view.scroll_x = (p.x - w / 2.0 - track.left()) / free * max;
        }
        view.scroll_x = view.scroll_x.clamp(0.0, max);
        paint(Rect::from_min_size(pos2(track.left() + view.scroll_x / max * free, track.top()), vec2(w, BAR)), &resp);
    }
}

/// Lexer state at the start of `line`, or `None` if it takes more frames to get there.
pub fn state_at(buf: &mut Buffer, syn: &Syntax, line: usize) -> Option<LexState> {
    if buf.lex.is_empty() {
        buf.lex.push(LexState::default());
    }
    let start = web_time::Instant::now();
    while buf.lex.len() <= line {
        let l = buf.lex.len() - 1;
        let state = buf.lex[l];
        let text = buf.line(l);
        let next = if text.len() > MAX_LEX_LINE { state } else { syntax::lex(syn, &text, state, None) };
        buf.lex.push(next);
        if l % 256 == 0 && start.elapsed().as_millis() > 12 {
            return None;
        }
    }
    Some(buf.lex[line])
}

#[allow(clippy::too_many_arguments)]
fn paint(ui: &Ui, buf: &mut Buffer, view: &mut View, cfg: &Config, rect: Rect, body: Rect, cw: f32, lh: f32, focused: bool, now: f64, interrupt: bool) {
    let t = cfg.theme;
    let ppp = ui.ctx().pixels_per_point();
    let base = ui.painter_at(rect);
    let clip = ui.painter_at(Rect::from_min_max(pos2(body.left() - 2.0, body.top()), body.max));
    let window_focused = ui.input(|i| i.focused);
    let main = buf.main();
    let main_line = buf.line_of(main.head);
    let marks = buf.marks();
    let bracket = buf.matching_bracket();
    let mut caret_alpha = 0.0;
    if focused && window_focused {
        const HALF: f64 = 0.53;
        let since = now - view.active_at;
        let (visible, at) = (since % (2.0 * HALF) < HALF, since % HALF);
        let fade = if cfg.animate { 0.12 } else { 0.0 };
        // Fades at the end of each half. A few steps look smooth and keep an idle editor cheap.
        let gone = if at > HALF - fade { ((at - HALF + fade) / fade) as f32 } else { 0.0 };
        caret_alpha = if visible { 1.0 - gone } else { gone };
        let wait = if gone > 0.0 { 0.03 } else { HALF - fade - at };
        ui.ctx().request_repaint_after_secs(wait as f32 + 0.005);
    }
    // Other occurrences of a short single-line selection.
    let same = (!main.is_empty() && main.end() - main.start() < 200 && cfg.matches.is_empty())
        .then(|| buf.text(main.start()..main.end()))
        .filter(|s| s.trim().len() > 1 && !s.contains('\n'));

    let mut row = view.scroll as usize;
    let frac = (view.scroll - row as f64) as f32;
    let mut y = ((body.top() - frac * lh) * ppp).round() / ppp;
    let rows_total = buf.visual_rows();
    let left_col = (view.scroll_x / cw).floor() as usize;
    let right_col = left_col + (body.width() / cw) as usize + 2;
    let x_of = |col: usize| body.left() + col as f32 * cw - view.scroll_x;
    let mut caret_rect = None;
    let mut caret_at = None;
    let mut max_cols = 0;
    let mut behind = false;
    view.handles.clear();
    let composing = main.head.saturating_sub(view.preedit.chars().count())..main.head;

    while row < rows_total && y < rect.bottom() {
        let (line, first_sub) = buf.line_at_row(row);
        // Once the time for this frame is used up, draw the rest without context.
        let state = if behind { None } else { state_at(buf, cfg.syntax, line) };
        if state.is_none() && !behind {
            behind = true;
            ui.ctx().request_repaint();
        }
        let ls = buf.line_start(line);
        let text = buf.line(line);
        let mut spans: syntax::Spans = vec![];
        if text.len() <= MAX_LEX_LINE {
            syntax::lex(cfg.syntax, &text, state.unwrap_or_default(), Some(&mut spans));
        }
        let rows = buf.rows_of(&text);
        for (sub, r) in rows.iter().enumerate().skip(first_sub) {
            if y >= rect.bottom() {
                break;
            }
            let part = &text[r.bs..r.be];
            let last = sub + 1 == rows.len();
            let (a, b) = (ls + r.cs, ls + r.ce);
            let line_rect = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), lh));
            if line == main_line && main.is_empty() {
                base.rect_filled(Rect::from_x_y_ranges(rect.left()..=body.right(), line_rect.y_range()), 0.0, t.line);
            }
            if sub == 0 && marks.binary_search(&line).is_ok() {
                base.circle_filled(pos2(rect.left() + 0.6 * cw, y + lh / 2.0), 0.32 * cw, t.accent);
            }
            if cfg.line_numbers && sub == 0 {
                let color = if line == main_line { t.fg } else { t.dim };
                base.text(
                    pos2(body.left() - 1.5 * cw, y + lh / 2.0),
                    Align2::RIGHT_CENTER,
                    line + 1,
                    cfg.font.clone(),
                    color,
                );
            }
            // Backgrounds: matches, occurrences, selections.
            let band = |s: usize, e: usize, color: Color32, newline: bool| {
                let c0 = layout::col_of(part, buf.tab, s.max(a) - a);
                let c1 = layout::col_of(part, buf.tab, e.min(b) - a);
                let mut x1 = x_of(c1);
                if newline {
                    x1 += cw * 0.5;
                }
                clip.rect_filled(Rect::from_min_max(pos2(x_of(c0), y), pos2(x1, y + lh)), 2.0, color);
            };
            let from = cfg.matches.partition_point(|m| m.end <= a);
            for m in cfg.matches[from..].iter().take_while(|m| m.start < b) {
                band(m.start, m.end, t.hit, false);
            }
            if let Some(w) = &same {
                let n = w.chars().count();
                for (i, _) in part.match_indices(w.as_str()) {
                    let s = a + part[..i].chars().count();
                    if s != main.start() {
                        band(s, s + n, t.faint, false);
                    }
                }
            }
            let from = buf.sels.partition_point(|s| s.end() < a);
            for s in buf.sels[from..].iter().take_while(|s| s.start() <= b) {
                if !s.is_empty() && (s.end() > a || b == a) {
                    band(s.start(), s.end(), t.sel, last && s.end() > b);
                }
            }
            // Indentation guides.
            if sub == 0 && !text.trim().is_empty() {
                let ws = text.len() - text.trim_start_matches([' ', '\t']).len();
                let cols = layout::col_of(&text, buf.tab, ws);
                for c in (buf.tab..cols).step_by(buf.tab) {
                    clip.vline(x_of(c), y..=y + lh, Stroke::new(1.0, t.faint));
                }
            }
            for p in bracket.iter().flat_map(|(p, q)| [*p, *q]).filter(|p| *p >= a && *p < b) {
                let x = x_of(layout::col_of(part, buf.tab, p - a));
                clip.rect_stroke(Rect::from_min_size(pos2(x, y), vec2(cw, lh)), 2.0, Stroke::new(1.0, t.dim), StrokeKind::Inside);
            }

            // Text: ASCII in runs, everything else cell by cell so columns stay exact.
            let mut run = LayoutJob::default();
            let mut run_col = 0;
            let mut piece = String::new();
            let mut piece_tok = Tok::Text;
            let mut span = spans.partition_point(|s| s.0 <= r.bs);
            let fmt = |tok: Tok| egui::TextFormat { font_id: cfg.font.clone(), color: t.tok(tok), ..Default::default() };
            let draw = |job: LayoutJob, col: usize| {
                let g = clip.layout_job(job);
                clip.galley(pos2(x_of(col), y + (lh - g.size().y) / 2.0), g, t.fg);
            };
            let mut end_col = 0;
            layout::walk(part, buf.tab, |c| {
                end_col = c.col + c.w;
                if c.col > right_col {
                    return false;
                }
                if c.col + c.w < left_col {
                    return true;
                }
                while span < spans.len() && spans[span].0 <= r.bs + c.byte {
                    span += 1;
                }
                let tok = spans.get(span).map_or(Tok::Text, |s| s.1);
                let ch = c.s.chars().next().unwrap();
                if cfg.whitespace && (ch == ' ' || ch == '\t') {
                    let mid = pos2(x_of(c.col) + cw / 2.0, y + lh / 2.0);
                    let color = t.dim.gamma_multiply(0.6);
                    if ch == ' ' {
                        clip.circle_filled(mid, 1.0, color);
                    } else {
                        clip.hline(x_of(c.col) + 2.0..=x_of(c.col + c.w) - 2.0, mid.y, Stroke::new(1.0, color));
                    }
                }
                if (' '..='~').contains(&ch) && c.s.len() == 1 {
                    if tok != piece_tok && !piece.is_empty() {
                        run.append(&std::mem::take(&mut piece), 0.0, fmt(piece_tok));
                    }
                    if run.is_empty() && piece.is_empty() {
                        run_col = c.col;
                    }
                    piece_tok = tok;
                    piece.push(ch);
                    return true;
                }
                if !piece.is_empty() {
                    run.append(&std::mem::take(&mut piece), 0.0, fmt(piece_tok));
                }
                if !run.is_empty() {
                    draw(std::mem::take(&mut run), run_col);
                }
                if ch != '\t' {
                    // Show control characters with their symbols.
                    let sym = if ch < ' ' { char::from_u32(0x2400 + ch as u32) } else { None };
                    let s = sym.map_or(c.s.to_owned(), String::from);
                    draw(LayoutJob::single_section(s, fmt(if sym.is_some() { Tok::Comment } else { tok })), c.col);
                }
                true
            });
            if !piece.is_empty() {
                run.append(&piece, 0.0, fmt(piece_tok));
            }
            if !run.is_empty() {
                draw(run, run_col);
            }
            // The walk stops at the right edge; estimate the rest of long lines.
            max_cols = max_cols.max(if end_col > right_col { layout::col_of(part, buf.tab, r.ce - r.cs) } else { end_col });

            let from = buf.sels.partition_point(|s| s.end() < a);
            for s in buf.sels[from..].iter().take_while(|s| s.start() <= b) {
                if s.head >= a && (s.head < b || (last && s.head == b)) {
                    let x = x_of(layout::col_of(part, buf.tab, s.head - a));
                    let c = Rect::from_min_size(pos2((x * ppp).round() / ppp - 1.0, y), vec2(2.0, lh));
                    if s.head == main.head {
                        caret_rect = Some(c);
                        caret_at = Some((row as f64, (x + view.scroll_x - body.left()) / cw));
                    }
                    if caret_alpha > 0.0 && (s.head != main.head || buf.sels.len() > 1) {
                        clip.rect_filled(c, 0.0, t.accent.gamma_multiply(caret_alpha));
                    }
                }
            }
            if !composing.is_empty() && composing.start < b && composing.end > a {
                let c = |p: usize| x_of(layout::col_of(part, buf.tab, p.clamp(a, b) - a));
                clip.hline(c(composing.start)..=c(composing.end), y + lh - 1.5, Stroke::new(1.5, t.accent));
            }
            if cfg.touch && !main.is_empty() {
                for (p, other, side) in [(main.start(), main.end(), -1.0), (main.end(), main.start(), 1.0)] {
                    if p >= a && (p < b || (last && p == b)) {
                        let x = x_of(layout::col_of(part, buf.tab, p - a));
                        let c = pos2(x + side * HANDLE * 0.7, y + lh + HANDLE * 0.8);
                        view.handles.push((c, other));
                    }
                }
            }
            y += lh;
            row += 1;
        }
    }
    view.max_cols = view.max_cols.max(max_cols);
    // A single caret slides to its new place.
    let from = view.caret.filter(|_| cfg.animate && buf.sels.len() == 1);
    view.caret = caret_at;
    if let (Some(rect), Some((row, col)), 1) = (caret_rect, caret_at, buf.sels.len()) {
        let mut shift = Vec2::ZERO;
        if let Some((r, c)) = from {
            let left = 1.0 - ease(ui, 0.022);
            let d = vec2((c - col) * cw, (r - row) as f32 * lh) * left;
            if d.length() > 0.5 && d.y.abs() < body.height() {
                shift = d;
                view.caret = Some((row + (d.y / lh) as f64, col + d.x / cw));
                ui.ctx().request_repaint();
            }
        }
        clip.rect_filled(rect.translate(shift), 0.0, t.accent.gamma_multiply(caret_alpha));
    }
    for (c, _) in &view.handles {
        base.circle_filled(*c, HANDLE, t.accent);
    }

    if focused && (!cfg.touch || view.typing) {
        let cursor = caret_rect.unwrap_or(Rect::from_min_size(body.min, vec2(1.0, lh)));
        ui.ctx().output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: Default::default(),
                rect: body,
                cursor_rect: cursor,
                should_interrupt_composition: interrupt,
            })
        });
    }
}

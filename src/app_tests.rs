//! Drives the whole application without a window, using synthetic input.

use std::fs;
use std::time::Instant;

use eframe::egui::{Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect};

use super::native::tidy;
use super::*;

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;

struct Rig {
    ctx: Context,
    app: App,
    root: PathBuf,
    time: f64,
    copied: String,
    /// Seconds until the interface wants to be drawn again.
    wait: f64,
    /// Sends no input at all, which by itself makes egui draw again.
    quiet: bool,
}

fn root(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("hexatypes-ui-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(p.join("data")).unwrap();
    tidy(&p)
}

impl Rig {
    fn start(root: &Path, files: &[&str]) -> Self {
        let ctx = Context::default();
        let dir = root.join("data");
        let saved = session::load_json(&dir.join("session.json"));
        let files = files.iter().map(|f| root.join(f)).collect();
        let app = App::new(&ctx, dir, saved, files);
        let mut r = Self { ctx, app, root: root.into(), time: 1.0, copied: String::new(), wait: 0.0, quiet: false };
        r.step(vec![]);
        r.step(vec![]);
        r
    }
    fn new(name: &str) -> Self {
        Self::start(&root(name), &[])
    }
    fn frame(&mut self, mut events: Vec<Event>, modifiers: Modifiers) {
        if !self.quiet {
            events.insert(0, Event::ModifiersChanged(modifiers));
        }
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
            time: Some(self.time),
            events,
            focused: true,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.frame(ui));
        out.textures_delta.clear();
        self.wait = out.viewport_output.values().map(|v| v.repaint_delay.as_secs_f64()).fold(1e9, f64::min);
        for c in out.platform_output.commands {
            if let OutputCommand::CopyText(t) = c {
                self.copied = t;
            }
        }
    }
    fn step(&mut self, events: Vec<Event>) {
        self.frame(events, NONE);
    }
    fn key(&mut self, m: Modifiers, key: Key) {
        let e = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: m };
        self.frame(vec![e(true)], m);
        self.frame(vec![e(false)], NONE);
        self.step(vec![]);
    }
    fn text(&mut self, t: &str) {
        for c in t.chars() {
            if c == '\n' {
                self.key(NONE, Key::Enter);
            } else {
                self.step(vec![Event::Text(c.into())]);
            }
        }
    }
    fn click(&mut self, pos: Pos2, m: Modifiers) {
        let b = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: m };
        self.frame(vec![Event::PointerMoved(pos)], m);
        self.frame(vec![b(true)], m);
        self.frame(vec![b(false)], m);
    }
    fn body(&mut self) -> String {
        self.app.cur().buf.rope().to_string()
    }
    /// Runs frames in real time until the condition holds.
    fn wait(&mut self, what: &str, mut f: impl FnMut(&mut Self) -> bool) {
        let t = Instant::now();
        while !f(self) {
            assert!(t.elapsed().as_secs() < 15, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(20));
            self.step(vec![]);
        }
    }
    fn finish(mut self) {
        // Let the backup writer finish before its folder goes away.
        self.app.try_exit().unwrap();
        let root = self.root.clone();
        drop(self);
        // The watcher may be looking into the folder right now.
        for _ in 0..20 {
            if fs::remove_dir_all(&root).is_ok() || !root.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn typing_and_shortcuts() {
    let mut r = Rig::new("typing");
    r.text("fn a() {\nb");
    assert_eq!(r.body(), "fn a() {\n    b\n}");
    r.key(CTRL, Key::Z);
    r.key(CTRL, Key::Z);
    assert_eq!(r.body(), "fn a() {}");
    r.key(CTRL, Key::Y);
    r.key(CTRL, Key::A);
    r.key(NONE, Key::Delete);
    assert_eq!(r.body(), "");
    r.step(vec![Event::Paste("one\r\ntwo\r\n".into())]);
    assert_eq!(r.body(), "one\ntwo\n");
    r.key(CTRL, Key::Home);
    // Without a selection, copy takes the line and paste puts it above.
    r.step(vec![Event::Copy]);
    assert_eq!(r.copied, if cfg!(windows) { "one\r\n" } else { "one\n" });
    r.key(NONE, Key::End);
    r.step(vec![Event::Paste("one\n".into())]);
    assert_eq!(r.body(), "one\none\ntwo\n");
    r.key(ALT, Key::ArrowDown);
    assert_eq!(r.body(), "one\ntwo\none\n");
    r.step(vec![Event::Ime(egui::ImeEvent::Commit("日本".into()))]);
    assert_eq!(r.body(), "one\ntwo\none日本\n");
    r.key(CTRL, Key::N);
    assert_eq!(r.app.docs.len(), 2);
    r.key(CTRL, Key::Tab);
    assert_eq!(r.app.active, 0);
    r.finish();
}

#[test]
fn text_becomes_base64_and_back() {
    let mut r = Rig::new("coding");
    r.step(vec![Event::Paste("one ä\ntwo".into())]);
    let ctx = r.ctx.clone();
    r.app.run(&ctx, Cmd::Base64Encode);
    assert_eq!(r.body(), "b25lIMOkCnR3bw==");
    r.app.run(&ctx, Cmd::Base64Decode);
    assert_eq!(r.body(), "one ä\ntwo");
    // Not Base64: nothing is changed.
    r.app.run(&ctx, Cmd::Base64Decode);
    assert_eq!(r.body(), "one ä\ntwo");
    r.key(CTRL, Key::A);
    r.app.run(&ctx, Cmd::NumberLines);
    assert_eq!(r.body(), "1  one ä\n2  two");
    r.finish();
}

#[test]
fn json_and_bookmarks() {
    let mut r = Rig::new("json");
    r.step(vec![Event::Paste("{\"b\":[1,2],\"a\":{}}\n".into())]);
    let ctx = r.ctx.clone();
    r.app.run(&ctx, Cmd::JsonFormat);
    assert_eq!(r.body(), "{\n    \"b\": [\n        1,\n        2\n    ],\n    \"a\": {}\n}\n");
    r.app.run(&ctx, Cmd::JsonMinify);
    assert_eq!(r.body(), "{\"b\":[1,2],\"a\":{}}\n");
    r.key(CTRL, Key::Z);
    r.key(CTRL, Key::Home);
    r.key(CTRL, Key::F2);
    r.key(NONE, Key::ArrowDown);
    r.key(NONE, Key::ArrowDown);
    r.key(CTRL, Key::F2);
    assert_eq!(r.app.docs[0].buf.marks(), [0, 2]);
    r.key(NONE, Key::F2);
    assert_eq!(r.app.docs[0].buf.line_col().0, 1);
    r.key(SHIFT, Key::F2);
    assert_eq!(r.app.docs[0].buf.line_col().0, 3);
    r.finish();
}

#[test]
fn snippets() {
    let mut r = Rig::new("snippets");
    r.app.settings.auto_close = false;
    r.app.settings.snippets = vec![("fn".into(), "fn $0() {\n    todo!()\n}".into()), ("mail".into(), "Kind regards".into()), (String::new(), "never".into())];
    r.text("  fn");
    r.key(NONE, Key::Tab);
    assert_eq!(r.body(), "  fn () {\n      todo!()\n  }");
    // The caret waits at the mark, and one step back brings the word again.
    r.text("a");
    assert_eq!(r.body(), "  fn a() {\n      todo!()\n  }");
    r.key(CTRL, Key::Z);
    r.key(CTRL, Key::Z);
    assert_eq!(r.body(), "  fn");
    // Behind a sign, and with letters outside of English.
    r.key(CTRL, Key::A);
    r.step(vec![Event::Paste("é(mail".into())]);
    r.key(NONE, Key::Tab);
    assert_eq!(r.body(), "é(Kind regards");
    // Other words get a normal tab.
    r.text(" xmail");
    r.key(NONE, Key::Tab);
    assert!(r.body().starts_with("é(Kind regards xmail ") && r.body().trim_end().ends_with("xmail"));
    r.finish();
}

#[test]
fn only_the_text() {
    let mut r = Rig::new("alone");
    r.text("a");
    r.key(SHIFT, Key::F11);
    r.step(vec![]);
    assert!(r.app.alone);
    r.text("b");
    r.key(SHIFT, Key::F11);
    r.text("c");
    assert!(!r.app.alone);
    assert_eq!(r.body(), "abc");
    r.finish();
}

#[test]
fn recorded_steps() {
    let mut r = Rig::new("steps");
    let ctx = r.ctx.clone();
    r.app.settings.wrap = true;
    r.step(vec![Event::Paste("one\ntwo\n\nthree\nfour".into())]);
    r.key(CTRL, Key::Home);
    r.key(NONE, Key::F8);
    assert!(r.app.toasts.last().unwrap().text.contains("Nothing is recorded"));
    // Every line gets a sign in front and behind, also the last one.
    r.key(SHIFT, Key::F8);
    r.text("- ");
    r.key(NONE, Key::End);
    r.text("!");
    r.key(NONE, Key::ArrowDown);
    r.key(NONE, Key::Home);
    r.key(SHIFT, Key::F8);
    assert_eq!(r.body(), "- one!\ntwo\n\nthree\nfour");
    r.key(NONE, Key::F8);
    assert_eq!(r.body(), "- one!\n- two!\n\nthree\nfour");
    r.key(CTRL, Key::Z);
    assert_eq!((r.body().as_str(), r.app.docs[0].buf.line_col()), ("- one!\ntwo\n\nthree\nfour", (2, 1)));
    r.key(CTRL, Key::F8);
    assert_eq!(r.body(), "- one!\n- two!\n- !\n- three!\n- four!");
    assert_eq!(r.app.toasts.last().unwrap().text, "Repeated 4 times.");
    r.key(CTRL, Key::Z);
    assert_eq!(r.body(), "- one!\ntwo\n\nthree\nfour");
    r.key(CTRL, Key::Y);
    assert!(r.body().ends_with("- four!"));

    // The same however the steps end, and with an empty line at the end of the file.
    for (end, text) in [("home", "a\nbb\nc"), ("end", "a\nbb\nc"), ("none", "a\nbb\nc"), ("home", "a\nbb\nc\n"), ("end", "a\nbb\nc\n")] {
        r.key(CTRL, Key::A);
        r.step(vec![Event::Paste(text.into())]);
        r.key(CTRL, Key::Home);
        r.app.run(&ctx, Cmd::Record);
        if end != "none" {
            r.key(NONE, Key::End);
        }
        r.text("+");
        r.key(NONE, Key::ArrowDown);
        if end == "home" {
            r.key(NONE, Key::Home);
        }
        r.app.run(&ctx, Cmd::Record);
        r.app.run(&ctx, Cmd::PlayAll);
        let body = r.body();
        assert_eq!(body.matches('+').count(), 3, "{end}: {body:?}");
        assert!(body.lines().all(|l| l.matches('+').count() == 1), "{end}: {body:?}");
    }

    // With a search it ends at the last place found, and does not start again at the top.
    r.key(CTRL, Key::A);
    r.step(vec![Event::Paste("a cat, a cat\nno\ncat and dog and more".into())]);
    r.key(CTRL, Key::Home);
    r.app.find.query.text = "cat".into();
    r.app.run(&ctx, Cmd::Record);
    r.key(NONE, Key::F3);
    r.app.find.open = false;
    r.app.focus_editor = true;
    r.step(vec![]);
    r.text("big cat");
    r.app.run(&ctx, Cmd::Record);
    assert_eq!(r.body(), "a big cat, a cat\nno\ncat and dog and more");
    r.app.run(&ctx, Cmd::PlayAll);
    assert_eq!(r.body(), "a big cat, a big cat\nno\nbig cat and dog and more");

    // Nothing left to find: nothing happens to the rest.
    r.key(CTRL, Key::Home);
    r.app.find.query.text = "dog".into();
    r.app.run(&ctx, Cmd::Record);
    r.app.run(&ctx, Cmd::FindNext);
    r.app.find.open = false;
    r.app.focus_editor = true;
    r.step(vec![]);
    r.key(NONE, Key::Delete);
    r.app.run(&ctx, Cmd::Record);
    let now = r.body();
    assert_eq!(now, "a big cat, a big cat\nno\nbig cat and  and more");
    r.app.run(&ctx, Cmd::PlayAll);
    assert_eq!(r.body(), now);

    // What the steps copy is what they paste.
    r.key(CTRL, Key::A);
    r.step(vec![Event::Paste("a,1\nb,2\nc,3".into())]);
    r.key(CTRL, Key::Home);
    r.app.run(&ctx, Cmd::Record);
    r.key(SHIFT, Key::ArrowRight);
    r.step(vec![Event::Cut]);
    let cut = r.copied.clone();
    r.key(NONE, Key::End);
    r.step(vec![Event::Paste(cut)]);
    r.key(NONE, Key::ArrowDown);
    r.key(NONE, Key::Home);
    r.app.run(&ctx, Cmd::Record);
    r.app.run(&ctx, Cmd::PlayAll);
    assert_eq!(r.body(), ",1a\n,2b\n,3c");
    r.finish();
}

#[test]
fn mouse_selection() {
    let mut r = Rig::new("mouse");
    r.step(vec![Event::Paste("hello world\nsecond line\nthird".into())]);
    r.app.settings.sidebar = false;
    r.app.settings.line_numbers = false;
    r.step(vec![]);
    // The text area starts below menu and tabs; find the first row by clicking.
    let y = 75.0;
    r.click(Pos2::new(40.0, y), NONE);
    assert_eq!(r.app.cur().buf.line_col().0, 1);
    r.click(Pos2::new(40.0, y), NONE);
    assert_eq!(r.app.cur().buf.copy(), ("hello".into(), false));
    r.click(Pos2::new(40.0, y), NONE);
    assert_eq!(r.app.cur().buf.copy(), ("hello world\n".into(), false));
    r.time += 2.0;
    r.click(Pos2::new(900.0, 400.0), NONE);
    assert_eq!(r.app.cur().buf.main(), Sel::caret(29));
    r.click(Pos2::new(12.0, y), SHIFT);
    assert_eq!(r.app.cur().buf.main().head, 0);
    r.time += 2.0;
    r.click(Pos2::new(40.0, y), NONE);
    r.time += 2.0;
    r.click(Pos2::new(40.0, y + 22.0), ALT);
    assert_eq!(r.app.cur().buf.sels.len(), 2);
    r.key(NONE, Key::Escape);
    assert_eq!(r.app.cur().buf.sels.len(), 1);
    r.finish();
}

#[test]
fn save_and_external_changes() {
    let dir = root("disk");
    fs::write(dir.join("a.txt"), "one\r\ntwo\r\n").unwrap();
    let mut r = Rig::start(&dir, &["a.txt", "new.rs"]);
    assert_eq!(r.app.docs.len(), 2);
    r.text("x");
    r.key(CTRL, Key::S);
    assert_eq!(fs::read_to_string(dir.join("new.rs")).unwrap(), "x");
    r.key(CTRL, Key::Tab);
    r.text("0");
    assert!(r.app.cur().dirty());
    r.key(CTRL, Key::S);
    assert!(!r.app.cur().dirty());
    assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"0one\r\ntwo\r\n");
    // Clean documents follow the disk.
    fs::write(dir.join("a.txt"), "changed\n").unwrap();
    r.wait("reload", |r| r.body() == "changed\n");
    assert!(!r.app.cur().dirty());
    // Edited ones ask, and saving never overwrites silently.
    r.text("mine ");
    fs::write(dir.join("a.txt"), "theirs, again\n").unwrap();
    r.key(CTRL, Key::S);
    assert!(matches!(r.app.modal, Some(Modal::Overwrite(_) | Modal::Changed(_))));
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "theirs, again\n");
    // Typing must not reach the text behind the dialog.
    let body = r.body();
    r.text("zz");
    assert_eq!(r.body(), body);
    r.key(NONE, Key::Escape);
    assert!(r.app.modal.is_none());
    r.app.modal = None;
    r.key(CTRL, Key::W);
    assert!(matches!(r.app.modal, Some(Modal::Close(_))));
    r.key(NONE, Key::Escape);
    assert_eq!(r.app.docs.len(), 2);
    r.finish();
}

#[test]
fn unsaved_text_survives_exit_and_crash() {
    let dir = root("session");
    fs::write(dir.join("b.py"), "x = 1\n").unwrap();
    let mut r = Rig::start(&dir, &["b.py"]);
    r.text("# note\n");
    r.key(CTRL, Key::N);
    r.text("draft é");
    r.app.try_exit().unwrap();
    assert_eq!(fs::read_to_string(dir.join("b.py")).unwrap(), "x = 1\n");
    drop(r);
    let mut r = Rig::start(&dir, &[]);
    assert_eq!(r.app.docs.len(), 2);
    assert_eq!(r.app.active, 1);
    assert_eq!(r.body(), "draft é");
    assert!(r.app.docs[0].dirty() && r.app.docs[0].buf.rope() == "# note\nx = 1\n");
    assert_eq!(r.app.docs[0].syntax.name, "Python");
    // No clean exit this time: the periodic snapshot has to be enough.
    r.text("!");
    r.time += 5.0;
    r.step(vec![]);
    let uid = r.app.docs[1].uid;
    let backup = session::backup_path(&dir.join("data"), uid);
    r.wait("backup", |_| fs::read_to_string(&backup).is_ok_and(|t| t == "draft é!"));
    drop(r);
    let mut r = Rig::start(&dir, &[]);
    assert_eq!(r.body(), "draft é!");
    // Discarding removes the backup.
    r.key(CTRL, Key::W);
    assert!(matches!(r.app.modal, Some(Modal::Close(_))));
    r.app.modal = None;
    r.app.close_now(uid);
    r.app.try_exit().unwrap();
    assert!(!backup.exists());
    r.finish();
}

#[test]
fn find_replace_and_palette() {
    let mut r = Rig::new("find");
    r.step(vec![Event::Paste("cat dog cat\ncat".into())]);
    r.key(CTRL, Key::Home);
    r.key(CTRL, Key::H);
    r.text("cat");
    assert_eq!(r.app.find.hits.len(), 3);
    assert_eq!(r.app.cur().buf.main(), Sel::new(0, 3));
    r.key(NONE, Key::Enter);
    assert_eq!(r.app.cur().buf.main(), Sel::new(8, 11));
    r.key(SHIFT, Key::Enter);
    assert_eq!(r.app.cur().buf.main(), Sel::new(0, 3));
    r.app.find.with = "owl".into();
    r.app.replace(false);
    assert_eq!(r.body(), "owl dog cat\ncat");
    r.app.replace(true);
    assert_eq!(r.body(), "owl dog owl\nowl");
    r.key(NONE, Key::Escape);
    assert!(!r.app.find.open);
    // Back in the editor.
    r.key(CTRL, Key::End);
    r.text("s");
    assert_eq!(r.body(), "owl dog owl\nowls");
    r.key(CTRL, Key::G);
    r.text("1");
    r.key(NONE, Key::Enter);
    assert!(r.app.palette.is_none());
    assert_eq!(r.app.cur().buf.line_col(), (1, 1));
    r.key(Modifiers { shift: true, ..CTRL }, Key::P);
    r.text("upper");
    r.key(NONE, Key::Enter);
    assert_eq!(r.body(), "OWL dog owl\nowls");
    r.finish();
}

#[test]
fn folder_search_and_files() {
    let dir = root("folder");
    let src = dir.join("proj");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("one.txt"), "alpha\n  beta needle\n").unwrap();
    fs::write(src.join("sub").join("two.txt"), "needle needle\n").unwrap();
    fs::write(src.join("bin.dat"), b"needle\0\0").unwrap();
    let mut r = Rig::start(&dir, &["proj"]);
    assert_eq!(r.app.folder, Some(src.clone()));
    r.key(Modifiers { shift: true, ..CTRL }, Key::F);
    r.text("needle");
    r.key(NONE, Key::Enter);
    r.wait("search", |r| r.app.folder_find.job.is_none() && !r.app.folder_find.hits.is_empty());
    assert_eq!(r.app.folder_find.hits.len(), 3);
    let one = src.join("one.txt");
    r.app.open_file(&one);
    r.app.apply_prompt(&PromptKind::Rename(one.clone()), "ONE.md").unwrap();
    assert_eq!(r.app.cur().syntax.name, "Markdown");
    assert!(r.app.apply_prompt(&PromptKind::NewFile(src.clone()), "sub").is_err());
    assert!(r.app.apply_prompt(&PromptKind::NewFile(src.clone()), "..\\x").is_err());
    r.app.apply_prompt(&PromptKind::NewFile(src.clone()), "n.rs").unwrap();
    assert!(src.join("n.rs").exists());
    r.finish();
}

#[test]
fn touch_and_phone_keyboard() {
    use egui::{ImeEvent, TouchDeviceId, TouchId, TouchPhase};
    let mut r = Rig::new("touch");
    r.step(vec![Event::Paste("hello world\n".repeat(200))]);
    r.app.settings.sidebar = false;
    r.key(CTRL, Key::Home);
    let finger = |phase, pos| Event::Touch { device_id: TouchDeviceId(0), id: TouchId(0), phase, pos, force: None };
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: NONE };
    let down = |p| vec![finger(TouchPhase::Start, p), Event::PointerMoved(p), button(p, true)];
    let up = |p| vec![finger(TouchPhase::End, p), button(p, false), Event::PointerGone];
    let mv = |p| vec![finger(TouchPhase::Move, p), Event::PointerMoved(p)];
    let at = |y| Pos2::new(300.0, y);
    // The first touch switches the layout.
    r.step(down(at(400.0)));
    r.step(up(at(400.0)));
    assert!(r.app.touch);
    r.time += 1.0;
    // Dragging scrolls and leaves the caret alone.
    let before = r.app.cur().buf.main();
    r.step(down(at(500.0)));
    for i in 0..10 {
        r.step(mv(at(500.0 - 20.0 * i as f32)));
    }
    r.step(up(at(320.0)));
    assert!(r.app.cur().view.scroll > 4.0);
    assert_eq!(r.app.cur().buf.main(), before);
    // A tap places the caret, a long press selects a word.
    r.time += 3.0;
    r.step(vec![]);
    r.step(down(at(300.0)));
    r.step(up(at(300.0)));
    assert_eq!(r.app.cur().buf.line_col().1, 12);
    assert!(r.app.cur().view.typing);
    r.time += 3.0;
    let p = Pos2::new(62.0, 300.0);
    r.step(down(p));
    r.time += 0.6;
    r.step(vec![]);
    r.step(up(p));
    assert_eq!(r.app.cur().buf.copy().0, "hello");
    r.key(NONE, Key::Escape);
    // Composition as phone keyboards send it.
    r.app.cur().buf.set_text("");
    r.step(vec![]);
    let pre = |t: &str| Event::Ime(ImeEvent::Preedit { text: t.into(), active_range_chars: None });
    r.step(vec![pre("te")]);
    r.step(vec![pre("tex")]);
    assert_eq!(r.body(), "tex");
    r.step(vec![pre(""), Event::Ime(ImeEvent::Commit("tex".into()))]);
    r.step(vec![Event::Ime(ImeEvent::DeleteSurrounding { before_chars: 3, after_chars: 0 }), Event::Text("Texas".into())]);
    assert_eq!(r.body(), "Texas");
    r.finish();
}

/// Random input over every command must not panic.
fn monkey(mut seed: u64) {
    let mut r = Rig::new(&format!("monkey{seed}"));
    let mut rnd = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    // Leave out what opens dialogs or other programs, or ends the app.
    let skip = [Cmd::Open, Cmd::OpenFolder, Cmd::Save, Cmd::SaveAs, Cmd::SaveAll, Cmd::Reveal, Cmd::Exit];
    let texts = ["(", "word ", "日本", "\"", "\t", "x", "é", "/* ", "'"];
    for _ in 0..500 {

        match rnd(10) {
            0..=2 => {
                let c = commands::ALL[rnd(commands::ALL.len())].cmd;
                if !skip.contains(&c) {
                    let ctx = r.ctx.clone();
                    r.app.run(&ctx, c);
                }
            }
            3..=5 => r.step(vec![Event::Text(texts[rnd(texts.len())].into())]),
            6 => r.step(vec![Event::Paste("pasted\n\tlines here\n".into())]),
            7 => {
                let k = [Key::Enter, Key::Backspace, Key::PageDown, Key::PageUp, Key::Home, Key::Escape, Key::Tab][rnd(7)];
                r.key([NONE, SHIFT][rnd(2)], k);
            }
            8 => {
                let k = [Key::ArrowDown, Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight][rnd(4)];
                r.key([NONE, SHIFT, CTRL][rnd(3)], k);
            }
            _ => {
                let p = Pos2::new(240.0 + rnd(700) as f32, 80.0 + rnd(560) as f32);
                r.click(p, [NONE, SHIFT, ALT][rnd(3)]);
            }
        }
        if rnd(4) == 0 {
            r.app.modal = None;
            r.app.palette = None;
        }
        if r.app.cur().buf.len() > 20_000 {
            r.app.cur().buf.set_text("reset");
        }
        r.step(vec![]);
    }
    r.finish();
}

#[test]
fn monkey_1() {
    monkey(1);
}
#[test]
fn monkey_2() {
    monkey(22);
}
#[test]
fn monkey_3() {
    monkey(333);
}
#[test]
fn monkey_4() {
    monkey(4444);
}
#[test]
fn monkey_5() {
    monkey(55555);
}

/// cargo test --release big_file -- --ignored --nocapture
#[test]
#[ignore]
fn big_file() {
    let dir = root("big");
    let line = "    let value = compute(\"some text\", 12345); // comment with words\n";
    fs::write(dir.join("big.rs"), line.repeat(800_000)).unwrap();
    fs::write(dir.join("long.json"), "{\"key\": [1, 2, 3], \"b\": true}, ".repeat(160_000)).unwrap();
    let time = |what: &str, r: &mut Rig, f: &mut dyn FnMut(&mut Rig)| {
        let t = Instant::now();
        f(r);
        println!("{what:28} {:8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    };
    let t = Instant::now();
    let mut r = Rig::start(&dir, &["big.rs"]);
    println!("{:28} {:8.1} ms", "start, open 53 MB", t.elapsed().as_secs_f64() * 1000.0);
    time("idle frame", &mut r, &mut |r| r.step(vec![]));
    time("type a character", &mut r, &mut |r| r.step(vec![Event::Text("x".into())]));
    r.key(CTRL, Key::End);
    time("type at end", &mut r, &mut |r| r.step(vec![Event::Text("x".into())]));
    r.app.settings.wrap = true;
    time("turn on wrap", &mut r, &mut |r| r.step(vec![]));
    time("type with wrap", &mut r, &mut |r| r.step(vec![Event::Text("x".into())]));
    r.key(CTRL, Key::F);
    r.app.find.query.text = "compute".into();
    time("find 800,000 matches", &mut r, &mut |r| r.step(vec![]));
    r.app.find.with = "c".into();
    time("replace all", &mut r, &mut |r| r.app.replace(true));
    time("undo", &mut r, &mut |r| r.app.cur().buf.undo());
    r.app.find.open = false;
    r.app.settings.wrap = false;
    r.app.open_file(&dir.join("long.json"));
    r.step(vec![]);
    time("5 MB single line", &mut r, &mut |r| r.step(vec![Event::Text("x".into())]));
    r.app.settings.wrap = true;
    r.step(vec![]);
    time("same, wrapped", &mut r, &mut |r| r.step(vec![Event::Text("x".into())]));
    r.finish();
}

/// A long file with animations switched as given, and everything at rest.
fn at_rest(name: &str, on: bool) -> Rig {
    let dir = root(name);
    fs::write(dir.join("long.txt"), "some words\n".repeat(5000)).unwrap();
    let mut r = Rig::start(&dir, &["long.txt"]);
    r.app.settings.animations = on;
    for _ in 0..20 {
        r.step(vec![]);
    }
    r
}

#[test]
fn view_glides_but_typing_does_not() {
    let press = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: NONE };
    let mut r = at_rest("glide", true);
    r.step(vec![press(Key::PageDown)]);
    let first = r.app.cur().view.scroll;
    r.step(vec![]);
    let second = r.app.cur().view.scroll;
    for _ in 0..20 {
        r.step(vec![]);
    }
    let end = r.app.cur().view.scroll;
    assert!(0.0 < first && first < second && second < end && end.fract() == 0.0, "{first} {second} {end}");
    // Two quick presses add up.
    r.step(vec![press(Key::PageDown)]);
    r.step(vec![press(Key::PageDown)]);
    for _ in 0..20 {
        r.step(vec![]);
    }
    assert_eq!(r.app.cur().view.scroll, end * 3.0);
    // Far jumps arrive too, and typing shows its place in the same frame.
    r.frame(vec![Event::Key { key: Key::End, physical_key: None, pressed: true, repeat: false, modifiers: CTRL }], CTRL);
    r.step(vec![Event::Text("x".into())]);
    let typed = r.app.cur().view.scroll;
    for _ in 0..20 {
        r.step(vec![]);
    }
    assert!(typed > 4000.0);
    assert_eq!(r.app.cur().view.scroll, typed);
    // The wheel takes over from a glide.
    r.frame(vec![Event::Key { key: Key::Home, physical_key: None, pressed: true, repeat: false, modifiers: CTRL }], CTRL);
    r.app.cur().view.scroll = 100.0;
    r.step(vec![]);
    r.step(vec![]);
    assert_eq!(r.app.cur().view.scroll, 100.0);
    r.finish();

    let mut r = at_rest("no_glide", false);
    r.step(vec![press(Key::PageDown)]);
    assert_eq!(r.app.cur().view.scroll, end);
    r.finish();
}

#[test]
fn animations_come_to_rest() {
    for on in [true, false] {
        let mut r = at_rest(&format!("rest{on}"), on);
        let sub = r.root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("inner.txt"), "").unwrap();
        r.app.folder = Some(r.root.clone());
        r.app.expanded.insert(sub);
        r.app.toast("hello", false);
        let ctx = r.ctx.clone();
        for c in [Cmd::New, Cmd::New, Cmd::Find, Cmd::Sidebar, Cmd::Close] {
            r.app.run(&ctx, c);
            r.step(vec![]);
        }
        r.app.find.open = false;
        r.step(vec![]);
        for _ in 0..200 {
            r.step(vec![]); // 10 seconds, the message is gone as well
        }
        assert!(r.app.gaps.is_empty() && r.app.toasts.is_empty());
        assert!(r.app.docs.iter().all(|d| d.grown == 1.0));
        // Only the caret and the backups wake the editor now and then.
        r.quiet = true;
        r.step(vec![]);
        r.step(vec![]);
        let mut frames = 0;
        let mut left = 2.0;
        while left > 0.0 {
            let wait = r.wait.max(1.0 / 165.0); // the clock of a fast screen
            left -= wait;
            r.time += wait - 0.05;
            r.step(vec![]);
            frames += 1;
        }
        println!("{on}: {frames} frames in 2 seconds");
        assert!(frames < if on { 40 } else { 12 }, "{on}: {frames} frames in 2 seconds");
        r.finish();
    }
}

#[test]
fn interface_symbols_have_glyphs() {
    let r = Rig::new("glyphs");
    let font = FontId::proportional(13.0);
    let used = if cfg!(target_os = "macos") { "↑↓×•●“”…·⌘⌥⇧⌃" } else { "↑↓×•●“”…·" };
    let missing: String = used.chars().filter(|c| !r.ctx.fonts_mut(|f| f.has_glyph(&font, *c))).collect();
    assert_eq!(missing, "");
    r.finish();
}

/// Needs a desktop and replaces the clipboard: cargo test system_clipboard -- --ignored
#[test]
#[ignore]
fn system_clipboard() {
    use egui_winit::clipboard::Clipboard;
    // SAFETY: without a window handle there is nothing to outlive.
    let new = || unsafe { Clipboard::new(None) };
    let mut a = new();
    a.set_text("from HexaTypes é日".into());
    std::thread::sleep(std::time::Duration::from_millis(300));
    // A second connection, like another program has.
    assert_eq!(new().get().as_deref(), Some("from HexaTypes é日"));
}

#[test]
fn compare_and_copy() {
    let r = root("compare");
    fs::write(r.join("a.rs"), "fn main() {\n    let total = 1;\n    run();\n}\n").unwrap();
    fs::write(r.join("b.rs"), "// new\nfn main() {\n    let sum = 1;\n    run();\n}\n").unwrap();
    let mut r = Rig::start(&r, &["a.rs", "b.rs"]);
    r.wait("both files", |r| r.app.docs.len() == 2);
    let ctx = r.ctx.clone();
    r.app.run(&ctx, Cmd::Compare);
    r.step(vec![]);
    r.step(vec![]);
    let hunks = |r: &Rig| r.app.compare.as_ref().unwrap().hunks.len();
    assert_eq!(hunks(&r), 2);
    r.key(NONE, Key::F7);
    assert_eq!(r.app.compare.as_ref().unwrap().at, 1);
    // Typing goes nowhere while no editor is visible.
    let before: Vec<_> = r.app.docs.iter().map(|d| d.buf.rope().to_string()).collect();
    r.text("xyz");
    assert_eq!(before, r.app.docs.iter().map(|d| d.buf.rope().to_string()).collect::<Vec<_>>());
    // The second difference to the right, and back.
    let mut c = r.app.compare.take().unwrap();
    r.app.copy_change(&mut c, 1, 0);
    r.app.compare = Some(c);
    r.step(vec![]);
    assert_eq!(hunks(&r), 1);
    assert_eq!(r.app.docs[1].buf.rope().to_string(), "// new\nfn main() {\n    let total = 1;\n    run();\n}\n");
    r.key(CTRL, Key::Z);
    assert_eq!((hunks(&r), r.app.docs[1].dirty()), (2, false));
    // Save stores the side that changed.
    let mut c = r.app.compare.take().unwrap();
    r.app.copy_change(&mut c, 0, 0);
    r.app.compare = Some(c);
    r.key(CTRL, Key::S);
    assert!(fs::read_to_string(r.root.join("b.rs")).unwrap().starts_with("fn main"));
    assert!(r.app.compare.is_some());
    // Escape goes back to the editor, where typing works again.
    r.key(NONE, Key::Escape);
    assert!(r.app.compare.is_none());
    r.text("z");
    assert!(r.app.docs.iter().any(|d| d.dirty()));
    // One file alone asks for another.
    r.key(CTRL, Key::Z);
    let uid = r.app.docs[1].uid;
    r.app.close_now(uid);
    r.app.run(&ctx, Cmd::Compare);
    r.step(vec![]);
    r.key(NONE, Key::Escape);
    assert!(r.app.compare.is_none());
    r.finish();
}

#[test]
fn hexa_ai_changes_the_chosen_code() {
    let mut r = Rig::new("ai");
    let i = r.app.active;
    r.app.docs[i].buf.insert("let a = 1;\nlet b = 2;\n");
    r.app.docs[i].buf.select(11, 21);
    r.app.ask_ai();
    let (at, asked) = hexa_ai_client::stand_in(hexa_ai_client::said("```js\nlet b = 3;\n```"));
    r.app.ai.as_mut().unwrap().0.at = Some(at);
    r.step(vec![]);
    r.step(vec![Event::Text("Three".into())]);
    r.step(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: NONE }]);
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        r.step(vec![]);
        if r.app.ai.as_ref().is_some_and(|a| !a.0.busy()) {
            break;
        }
    }
    assert!(asked.recv_timeout(std::time::Duration::from_secs(2)).unwrap().contains("let b = 2;"));
    // Nothing of what was typed went into the file.
    assert_eq!(r.app.docs[i].buf.text(0..r.app.docs[i].buf.len()), "let a = 1;\nlet b = 2;\n");
}

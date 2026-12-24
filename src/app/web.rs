//! Browser and Android: files, storage and clipboard go through `web/host.js`.
//!
//! The page can only answer later, so requests are sent here and `poll` picks
//! up the replies. File paths look like `f12/name.txt` or `d3/folder/name.txt`;
//! the page knows which file each of them stands for.

use std::cell::RefCell;

use js_sys::{Array, Reflect, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::*;

pub const SNAPSHOT_SECONDS: f64 = 1.0;
/// Files can't be read again without asking the user, so every text is stored.
pub const KEEP_ALL_TEXTS: bool = true;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = host)]
    fn take() -> Array;
    #[wasm_bindgen(js_namespace = host)]
    fn open();
    #[wasm_bindgen(js_namespace = host, js_name = openPath)]
    fn open_path(path: &str);
    #[wasm_bindgen(js_namespace = host)]
    fn read(path: &str, tag: &str);
    #[wasm_bindgen(js_namespace = host)]
    fn save(uid: f64, path: &str, bytes: Vec<u8>, force: bool, ms: f64, size: f64);
    #[wasm_bindgen(js_namespace = host, js_name = saveAs)]
    fn save_as(uid: f64, name: &str, bytes: Vec<u8>);
    #[wasm_bindgen(js_namespace = host)]
    fn check(paths: Array);
    #[wasm_bindgen(js_namespace = host, js_name = canFolder)]
    fn can_folder() -> bool;
    #[wasm_bindgen(js_namespace = host, js_name = pickFolder)]
    fn pick_folder();
    #[wasm_bindgen(js_namespace = host)]
    fn reconnect(path: &str, ask: bool);
    #[wasm_bindgen(js_namespace = host)]
    fn create(dir: &str, name: &str, folder: bool);
    #[wasm_bindgen(js_namespace = host)]
    fn store(session: &str, settings: &str, ids: Array, texts: Array);
    #[wasm_bindgen(js_namespace = host)]
    fn paste();
    #[wasm_bindgen(js_namespace = host)]
    fn leave();
    #[wasm_bindgen(js_namespace = host)]
    fn dark(on: bool);
}

#[derive(Default)]
pub struct Platform {
    /// Everything in the open folder; `true` marks folders.
    entries: Vec<(PathBuf, bool)>,
    offline: bool,
    /// Latest known file versions.
    disk: HashMap<PathBuf, Stamp>,
    /// History state of each running save.
    saves: HashMap<u64, u64>,
    /// Encoding to use for the next reload.
    force: Option<Encoding>,
    searches: u32,
    dark: Option<bool>,
}

pub fn can_open_folder() -> bool {
    can_folder()
}

pub fn reveal(_: &Path) {}

/// The path without the part that only the page understands.
pub fn show_path(p: &Path) -> String {
    p.components().skip(1).collect::<PathBuf>().display().to_string()
}

fn text(v: &JsValue, key: &str) -> String {
    Reflect::get(v, &key.into()).ok().and_then(|v| v.as_string()).unwrap_or_default()
}
fn number(v: &JsValue, key: &str) -> f64 {
    Reflect::get(v, &key.into()).ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
}
fn bytes(v: &JsValue) -> Vec<u8> {
    Reflect::get(v, &"bytes".into()).ok().and_then(|b| b.dyn_into::<Uint8Array>().ok()).map_or(vec![], |b| b.to_vec())
}

thread_local! {
    static RUNNER: RefCell<Option<eframe::WebRunner>> = const { RefCell::new(None) };
}

/// Starts the editor with what `host.boot()` found in the browser's storage.
#[wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement, boot: JsValue) -> Result<(), JsValue> {
    let runner = eframe::WebRunner::new();
    RUNNER.with(|r| *r.borrow_mut() = Some(runner.clone()));
    let create = Box::new(move |cc: &eframe::CreationContext<'_>| {
        let ctx = cc.egui_ctx.clone();
        let app: Box<dyn eframe::App> = Box::new(App::new(&ctx, &boot));
        CONTEXT.with(|c| *c.borrow_mut() = Some(ctx));
        Ok(app)
    });
    runner.start(canvas, eframe::WebOptions::default(), create).await
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// Called by the page when there is something to `take`.
#[wasm_bindgen]
pub fn wake() {
    CONTEXT.with(|c| {
        if let Some(c) = &*c.borrow() {
            c.request_repaint();
        }
    });
}

/// Stores everything at once, because the page is about to be hidden or closed.
#[wasm_bindgen]
pub fn flush() {
    RUNNER.with(|r| {
        if let Some(mut app) = r.borrow().as_ref().and_then(|r| r.app_mut::<App>()) {
            app.snapshot(None);
        }
    });
}

#[wasm_bindgen]
pub fn crash_report() -> Option<String> {
    RUNNER.with(|r| r.borrow().as_ref().and_then(|r| r.panic_summary()).map(|p| p.message()))
}

impl App {
    fn new(ctx: &Context, boot: &JsValue) -> Self {
        let first = text(boot, "settings").is_empty();
        let settings: Settings = serde_json::from_str(&text(boot, "settings")).unwrap_or_default();
        let saved: Session = serde_json::from_str(&text(boot, "session")).unwrap_or_default();
        let mut app = Self::build(ctx, settings, &saved, Platform::default());
        commands::set_mac(ctx.os().is_mac());
        app.touch = number(boot, "touch") > 0.0;
        theme::set_touch(ctx, app.touch);
        if number(boot, "width") < 600.0 || first {
            app.settings.sidebar = false;
        }
        if first && app.touch {
            app.settings.wrap = true;
        }
        let texts = Reflect::get(boot, &"texts".into()).unwrap_or_default();
        for d in saved.docs {
            match Reflect::get(&texts, &d.uid.to_string().into()).ok().and_then(|t| t.as_string()) {
                Some(t) => app.restore_text(d, &t),
                None => app.toast(format!("The text of {} could not be restored.", d.title), true),
            }
        }
        app.active = saved.active.min(app.docs.len().saturating_sub(1));
        if app.docs.is_empty() {
            app.new_doc();
        }
        if let Some(f) = &app.folder {
            app.platform.offline = true;
            reconnect(&f.to_string_lossy(), false);
        }
        app
    }

    /// Asks the page for the file; it arrives in `poll`.
    pub(super) fn open_file(&mut self, path: &Path) -> bool {
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(path)) {
            self.activate(i);
            return true;
        }
        open_path(&path.to_string_lossy());
        false
    }

    pub(super) fn open_paths(&mut self, _: &[PathBuf]) {}

    pub(super) fn open_dialog(&mut self) {
        open();
    }

    pub(super) fn open_folder_dialog(&mut self) {
        pick_folder();
    }

    pub(super) fn paste(&mut self, _: &Context) {
        paste();
    }

    pub(super) fn save(&mut self, i: usize, ask_path: bool, overwrite: bool) -> Saved {
        if self.docs[i].buf.read_only {
            let title = &self.docs[i].title;
            self.toast(format!("{title} is read-only because saving it as text would damage it."), true);
            return Saved::Failed;
        }
        let data = match self.prepare_save(i) {
            Ok(b) => b,
            Err(e) => {
                self.toast(e, true);
                return Saved::Failed;
            }
        };
        let d = &mut self.docs[i];
        self.platform.saves.insert(d.uid, d.buf.save_point());
        match &d.path {
            Some(p) if !ask_path => {
                let (ms, size) = d.stamp.map_or((0.0, 0.0), |s| s.parts());
                save(d.uid as f64, &p.to_string_lossy(), data, overwrite, ms, size);
            }
            _ => {
                let name = if d.title.contains('.') { d.title.clone() } else { format!("{}.txt", d.title) };
                save_as(d.uid as f64, &name, data);
            }
        }
        Saved::Pending
    }

    pub(super) fn reload(&mut self, i: usize, force: Option<Encoding>) {
        if let Some(p) = &self.docs[i].path {
            self.platform.force = force;
            read(&p.to_string_lossy(), "reload");
        }
    }

    pub(super) fn try_exit(&mut self) -> Result<(), String> {
        self.snapshot(None);
        Ok(())
    }

    pub(super) fn send_job(&mut self, job: Job) {
        let session = serde_json::to_string(&job.session).unwrap_or_default();
        let settings = serde_json::to_string(&self.settings).unwrap_or_default();
        let (ids, texts) = (Array::new(), Array::new());
        for (uid, rope) in &job.texts {
            ids.push(&uid.to_string().into());
            texts.push(&rope.to_string().into());
        }
        store(&session, &settings, ids, texts);
    }

    pub(super) fn store_settings(&self) -> std::io::Result<()> {
        let settings = serde_json::to_string(&self.settings).unwrap_or_default();
        store("", &settings, Array::new(), Array::new());
        Ok(())
    }

    pub(super) fn disk_stamp(&self, path: &Path) -> Option<Stamp> {
        self.platform.disk.get(path).copied()
    }

    pub(super) fn list_dir(&self, dir: &Path) -> Vec<(PathBuf, bool)> {
        self.platform.entries.iter().filter(|(p, _)| p.parent() == Some(dir)).cloned().collect()
    }

    pub(super) fn list_files(&self, _: &Context) -> (Vec<PathBuf>, Option<Receiver<Vec<PathBuf>>>) {
        let files = self.platform.entries.iter().filter(|e| !e.1).map(|e| e.0.clone());
        (files.collect(), None)
    }

    pub(super) fn folder_offline(&self) -> bool {
        self.platform.offline
    }

    pub(super) fn reconnect_folder(&mut self) {
        if let Some(f) = &self.folder {
            reconnect(&f.to_string_lossy(), true);
        }
    }

    pub(super) fn refresh_folder(&mut self) {
        self.reconnect_folder();
    }

    pub(super) fn apply_prompt(&mut self, kind: &PromptKind, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            return Err("Enter a name without \\ / : * ? \" < > |".into());
        }
        let (dir, folder) = match kind {
            PromptKind::NewFile(d) => (d, false),
            PromptKind::NewFolder(d) => (d, true),
            PromptKind::Rename(_) => return Err("Not possible here".into()),
        };
        if self.list_dir(dir).iter().any(|(p, _)| file_name(p).to_lowercase() == name.to_lowercase()) {
            return Err(format!("{name} already exists"));
        }
        self.expanded.insert(dir.clone());
        create(&dir.to_string_lossy(), name, folder);
        Ok(())
    }

    pub(super) fn start_folder_search(&mut self, _: &Context) {
        let f = &mut self.folder_find;
        f.hits.clear();
        f.job = None;
        if self.folder.is_none() {
            f.status = "Open a folder first".into();
            return;
        }
        match f.query.compile() {
            Ok(Some(re)) => {
                self.platform.searches += 1;
                let left = self.platform.entries.iter().rev().filter(|e| !e.1).map(|e| e.0.clone()).collect();
                f.job = Some(FolderSearch { re, left, files: 0, waiting: 0, id: self.platform.searches });
                // A few at a time, so that the page stays responsive.
                for _ in 0..8 {
                    self.search_next();
                }
            }
            Ok(None) => f.status.clear(),
            Err(e) => f.status = e,
        }
    }

    /// Requests the next file, or finishes when no reply is missing.
    fn search_next(&mut self) {
        let f = &mut self.folder_find;
        let Some(job) = &mut f.job else { return };
        if let Some(p) = job.left.pop() {
            job.files += 1;
            job.waiting += 1;
            read(&p.to_string_lossy(), &format!("search{}", job.id));
        } else if job.waiting == 0 {
            f.status = format!("{} matches, {} files searched", f.hits.len(), job.files);
            f.job = None;
        }
    }

    fn search_reply(&mut self, path: &Path, tag: &str, bytes: &[u8]) {
        let open = self.docs.iter().find(|d| d.path.as_deref() == Some(path)).map(|d| d.buf.rope().to_string());
        let f = &mut self.folder_find;
        let Some(job) = &mut f.job else { return };
        if tag != format!("search{}", job.id) {
            return;
        }
        job.waiting -= 1;
        let l = fileio::decode(bytes, None);
        let hits = &mut f.hits;
        let more = (open.is_none() && l.lossy)
            || search::scan(path, open.as_ref().unwrap_or(&l.text), &job.re, |h| {
                hits.push(h);
                hits.len() < search::MAX_HITS
            });
        if more {
            self.search_next();
        } else {
            f.status = format!("Showing the first {} matches", f.hits.len());
            f.job = None;
        }
    }

    pub(super) fn poll(&mut self, ctx: &Context) {
        let dark_now = ctx.global_style().visuals.dark_mode;
        if self.platform.dark != Some(dark_now) {
            self.platform.dark = Some(dark_now);
            dark(dark_now);
        }
        for e in take().iter() {
            let path = PathBuf::from(text(&e, "path"));
            let uid = number(&e, "uid") as u64;
            let stamp = Stamp::new(number(&e, "ms"), number(&e, "size"));
            match text(&e, "t").as_str() {
                "open" => {
                    if !self.docs.iter().any(|d| d.path.as_ref() == Some(&path)) {
                        let (doc, mixed) = self.doc_from_bytes(&path, &bytes(&e), Some(stamp), None);
                        self.add_opened(doc, mixed);
                        if self.narrow {
                            self.settings.sidebar = false;
                        }
                    } else {
                        self.open_file(&path);
                    }
                    self.apply_goto();
                }
                "read" => {
                    let tag = text(&e, "tag");
                    if tag != "reload" {
                        self.search_reply(&path, &tag, &bytes(&e));
                    } else if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&path)) {
                        let force = self.platform.force.take();
                        let (doc, _) = self.doc_from_bytes(&path, &bytes(&e), Some(stamp), force);
                        self.finish_reload(i, doc);
                    }
                }
                "saved" => {
                    let point = self.platform.saves.remove(&uid);
                    if let (Some(i), Some(point)) = (self.index(uid), point) {
                        self.finish_save(i, path, Some(stamp), point);
                        if number(&e, "download") > 0.0 {
                            self.toast("Saved to your downloads. This browser can't change files in place.", false);
                        }
                        if self.close_after == Some(uid) {
                            self.close_after = None;
                            if !self.docs[i].dirty() {
                                self.close_now(uid);
                            }
                        }
                    }
                }
                "conflict" => {
                    self.close_after = None;
                    self.closing.clear();
                    self.platform.disk.insert(path, stamp);
                    self.modal = Some(Modal::Overwrite(uid));
                }
                "failed" => {
                    self.platform.saves.remove(&uid);
                    self.close_after = None;
                    self.closing.clear();
                    self.pending_goto = None;
                    let message = text(&e, "text");
                    if !message.is_empty() {
                        self.toast(message, true);
                    }
                }
                "version" => {
                    self.platform.disk.insert(path.clone(), stamp);
                    let found = self.docs.iter().position(|d| d.path.as_ref() == Some(&path) && d.stamp != Some(stamp));
                    let Some(i) = found.filter(|i| !self.platform.saves.contains_key(&self.docs[*i].uid)) else {
                        continue;
                    };
                    if !self.docs[i].dirty() {
                        let enc = self.docs[i].encoding.sticky();
                        self.reload(i, enc);
                    } else if self.modal.is_none() {
                        self.modal = Some(Modal::Changed(self.docs[i].uid));
                    }
                }
                "focus" => {
                    let paths = Array::new();
                    for p in self.docs.iter().filter_map(|d| d.path.as_ref()) {
                        paths.push(&(&*p.to_string_lossy()).into());
                    }
                    check(paths);
                }
                "folder" => {
                    let list = Reflect::get(&e, &"list".into()).ok().and_then(|l| l.dyn_into::<Array>().ok());
                    self.platform.entries = list
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|n| n.as_string())
                        .map(|n| (path.join(n.trim_end_matches('/')), n.ends_with('/')))
                        .collect();
                    if self.folder.as_ref() != Some(&path) {
                        self.expanded.clear();
                        self.settings.sidebar = true;
                        self.folder = Some(path);
                    }
                    self.platform.offline = false;
                    self.tree.clear();
                    if number(&e, "cut") > 0.0 {
                        self.toast("This folder is very large; only the first 5000 entries are shown.", false);
                    }
                }
                "paste" => {
                    self.focus_editor = true;
                    let t = text(&e, "text");
                    let whole = self.line_clip.as_ref() == Some(&t);
                    let d = &mut self.docs[self.active];
                    d.buf.paste(&t, whole);
                    d.view.reveal = true;
                }
                "keyboard" => {
                    let v = &mut self.docs[self.active].view;
                    v.typing = false;
                }
                "back" => {
                    if self.modal.is_some() {
                        self.modal = None;
                        self.closing.clear();
                    } else if self.palette.take().is_some() {
                    } else if self.find.open {
                        self.find.open = false;
                        self.find.scope = None;
                    } else if self.folder_find.open {
                        self.folder_find.open = false;
                    } else if self.narrow && self.settings.sidebar {
                        self.settings.sidebar = false;
                    } else {
                        self.snapshot(None);
                        leave();
                    }
                }
                "storeFailed" => {
                    self.toast(format!("Can't back up your text: {}", text(&e, "text")), true);
                }
                _ => {}
            }
        }
    }
}

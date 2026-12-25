//! Windows, macOS and Linux: files, dialogs, the session writer and the file watcher.

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use super::*;
use crate::search::Msg;

/// How often changes are backed up.
pub const SNAPSHOT_SECONDS: f64 = 3.0;
/// Unchanged files are read from disk again at the next start.
pub const KEEP_ALL_TEXTS: bool = false;
/// A 32-bit program can only address 2 to 4 GB, and opening needs several copies of the text.
const MAX_FILE: u64 = if cfg!(target_pointer_width = "32") { 200 << 20 } else { 1 << 30 };

pub struct Platform {
    dir: PathBuf,
    watched: Arc<Mutex<Vec<PathBuf>>>,
    events: Receiver<session::Event>,
    writer: Sender<Job>,
    writer_errors: Receiver<String>,
    /// What draws the window.
    pub(super) graphics: String,
    marker: crate::graphics::Marker,
    frames: u32,
}

pub fn can_open_folder() -> bool {
    true
}

pub fn show_path(p: &Path) -> String {
    p.display().to_string()
}

/// A path without the \\?\ prefix, with drive and links resolved when possible.
pub fn tidy(p: &Path) -> PathBuf {
    let full = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    let s = full.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{r}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(r) if r.as_bytes().get(1) == Some(&b':') => PathBuf::from(r),
        _ => full,
    }
}

pub fn reveal(p: &Path) {
    use std::process::Command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer needs its own quoting: /select,"path"
        let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg("-R").arg(p).spawn();
    #[cfg(target_os = "linux")]
    {
        // File managers offer this over D-Bus. Without one, just open the folder.
        let p = p.to_owned();
        std::thread::spawn(move || {
            let shown = Command::new("dbus-send")
                .args(["--session", "--print-reply", "--reply-timeout=5000", "--dest=org.freedesktop.FileManager1"])
                .args(["/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
                .args([&format!("array:string:{}", file_uri(&p)), "string:"])
                .output();
            if !shown.is_ok_and(|o| o.status.success()) {
                let _ = Command::new("xdg-open").arg(p.parent().unwrap_or(&p)).status();
            }
        });
    }
}

#[cfg(target_os = "linux")]
fn file_uri(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        // Commas would separate list items.
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Whether two paths name one file, as they do when only the case differs on most systems.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
        id(a).is_some() && id(a) == id(b)
    }
    #[cfg(windows)]
    {
        file_name(a).to_lowercase() == file_name(b).to_lowercase()
    }
}

impl App {
    pub fn new(ctx: &Context, dir: PathBuf, saved: Session, files: Vec<PathBuf>) -> Self {
        let settings: Settings = session::load_json(&dir.join("settings.json"));
        let watched = Arc::new(Mutex::new(vec![]));
        let wake = ctx.clone();
        let events = session::start_watcher(dir.clone(), watched.clone(), move || wake.request_repaint());
        let (writer, writer_errors) = session::start_writer(dir.clone());
        let marker = crate::graphics::Marker::new(&dir);
        let platform = Platform { dir, watched, events, writer, writer_errors, graphics: String::new(), marker, frames: 0 };
        let mut app = Self::build(ctx, settings, &saved, platform);
        app.folder = app.folder.filter(|f| f.is_dir());
        for d in saved.docs {
            app.restore(d);
        }
        app.active = saved.active.min(app.docs.len().saturating_sub(1));
        app.open_paths(&files);
        if app.docs.is_empty() {
            app.new_doc();
        }
        app
    }

    pub fn set_graphics(&mut self, name: String, crashed: bool) {
        self.platform.graphics = name;
        if crashed {
            self.toast("The graphics driver failed at the last start. Now using OpenGL; see Settings.", true);
        }
    }

    pub(super) fn load(&self, path: &Path, force: Option<Encoding>) -> Result<(Doc, bool), String> {
        let fail = |e: String| format!("Can't open {}: {e}", path.display());
        let meta = std::fs::metadata(path).map_err(|e| fail(e.to_string()))?;
        if meta.is_dir() {
            return Err(fail("it is a folder".into()));
        }
        if meta.len() > MAX_FILE {
            return Err(fail(format!("files over {} MB are not supported", MAX_FILE >> 20)));
        }
        let stamp = fileio::stamp(path);
        let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
        Ok(self.doc_from_bytes(path, &bytes, stamp, force))
    }

    pub(super) fn open_file(&mut self, path: &Path) -> bool {
        let path = tidy(path);
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&path)) {
            self.activate(i);
            return true;
        }
        match self.load(&path, None) {
            Ok((doc, mixed)) => {
                self.add_opened(doc, mixed);
                true
            }
            Err(e) => {
                self.recent.retain(|p| *p != path || p.exists());
                self.toast(e, true);
                false
            }
        }
    }

    pub(super) fn open_paths(&mut self, paths: &[PathBuf]) {
        for p in paths {
            if p.is_dir() {
                self.set_folder(p);
            } else if p.exists() {
                self.open_file(p);
            } else {
                // Like "notepad new.txt": the file is created by saving.
                self.new_doc();
                let p = tidy(p);
                let d = self.cur();
                d.title = file_name(&p);
                d.syntax = syntax::detect(&d.title, "");
                d.path = Some(p);
            }
        }
    }

    pub(super) fn set_folder(&mut self, p: &Path) {
        self.folder = Some(tidy(p));
        self.tree.clear();
        self.expanded.clear();
        self.settings.sidebar = true;
    }

    pub(super) fn restore(&mut self, s: SavedDoc) {
        if s.backup {
            match std::fs::read_to_string(session::backup_path(&self.platform.dir, s.uid)) {
                Ok(text) => self.restore_text(s, &text),
                Err(_) => self.toast(format!("The unsaved changes of {} could not be read.", s.title), true),
            }
        } else if let Some(p) = &s.path {
            let force = if fileio::stamp(p) == s.stamp { Some(s.encoding) } else { s.encoding.sticky() };
            match self.load(p, force) {
                Ok((d, _)) => self.restore_view(d, s),
                Err(_) if s.stamp.is_none() => {}
                Err(e) => self.toast(e, true),
            }
        }
    }

    /// Saves a document; returns whether the text is now on disk.
    pub(super) fn save(&mut self, i: usize, ask_path: bool, overwrite: bool) -> Saved {
        let d = &self.docs[i];
        if d.buf.read_only {
            self.toast(format!("{} is read-only because saving it as text would damage it.", d.title), true);
            return Saved::Failed;
        }
        let same = d.path.clone().filter(|_| !ask_path);
        let path = match same {
            Some(p) => {
                let now = fileio::stamp(&p);
                if !overwrite && now.is_some() && now != d.stamp {
                    self.modal = Some(Modal::Overwrite(d.uid));
                    return Saved::Failed;
                }
                p
            }
            // Tests press keys at random; a dialog of the system would wait for a person.
            None if cfg!(test) => return Saved::Failed,
            None => {
                let mut dlg = rfd::FileDialog::new().set_file_name(if d.path.is_some() || d.title.contains('.') {
                    d.title.clone()
                } else {
                    format!("{}.txt", d.title)
                });
                if let Some(dir) = d.path.as_deref().and_then(Path::parent).or(self.folder.as_deref()) {
                    dlg = dlg.set_directory(dir);
                }
                let Some(p) = dlg.add_filter("All files", &["*"]).add_filter("Text", &["txt"]).save_file() else {
                    return Saved::Failed;
                };
                p
            }
        };
        if self.write(i, path) { Saved::Done } else { Saved::Failed }
    }

    fn write(&mut self, i: usize, path: PathBuf) -> bool {
        let result = self.prepare_save(i).and_then(|b| {
            fileio::write_atomic(&path, &b).map_err(|e| format!("Can't save {}: {e}", path.display()))
        });
        if let Err(e) = result {
            self.toast(e, true);
            return false;
        }
        let path = tidy(&path);
        let point = self.docs[i].buf.save_point();
        self.finish_save(i, path.clone(), fileio::stamp(&path), point);
        true
    }

    /// Replaces the text with the file's, as an undoable edit.
    pub(super) fn reload(&mut self, i: usize, force: Option<Encoding>) {
        let Some(p) = self.docs[i].path.clone() else { return };
        match self.load(&p, force) {
            Ok((new, _)) => self.finish_reload(i, new),
            Err(e) => self.toast(e, true),
        }
    }

    pub(super) fn send_job(&mut self, job: Job) {
        let _ = self.platform.writer.send(job);
    }

    pub(super) fn store_settings(&self) -> std::io::Result<()> {
        session::save_json(&self.platform.dir.join("settings.json"), &self.settings)
    }

    pub(super) fn disk_stamp(&self, path: &Path) -> Option<Stamp> {
        fileio::stamp(path)
    }

    pub(super) fn list_dir(&self, dir: &Path) -> Vec<(PathBuf, bool)> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.path(), e.path().is_dir()))
            .filter(|(p, _)| p.file_name().is_some_and(|n| n != ".git"))
            .collect()
    }

    /// Lists the folder's files for the palette, in the background.
    pub(super) fn list_files(&self, ctx: &Context) -> (Vec<PathBuf>, Option<Receiver<Vec<PathBuf>>>) {
        let rx = self.folder.clone().map(|root| {
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(search::walk(&root).take(50_000).collect());
                ctx.request_repaint();
            });
            rx
        });
        (vec![], rx)
    }

    pub(super) fn folder_offline(&self) -> bool {
        false
    }
    pub(super) fn reconnect_folder(&mut self) {}
    pub(super) fn refresh_folder(&mut self) {}

    pub(super) fn open_dialog(&mut self) {
        if cfg!(test) {
            return;
        }
        let mut dlg = rfd::FileDialog::new();
        let here = self.docs[self.active].path.as_deref().and_then(Path::parent);
        if let Some(d) = here.or(self.folder.as_deref()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(files) = dlg.pick_files() {
            self.open_paths(&files);
        }
    }

    pub(super) fn open_folder_dialog(&mut self) {
        if cfg!(test) {
            return;
        }
        if let Some(d) = rfd::FileDialog::new().pick_folder() {
            self.set_folder(&d);
        }
    }

    pub(super) fn paste(&mut self, ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
    }

    pub(super) fn try_exit(&mut self) -> Result<(), String> {
        for d in &mut self.docs {
            d.backed_up = None;
        }
        let (tx, rx) = channel();
        self.snapshot(Some(tx));
        rx.recv_timeout(Duration::from_secs(60)).map_err(|e| e.to_string())?
    }

    pub(super) fn poll(&mut self, ctx: &Context) {
        // In the third frame, two have reached the screen.
        self.platform.frames += 1;
        match self.platform.frames {
            1 | 2 => ctx.request_repaint(),
            3 => self.platform.marker.clear(),
            _ => {}
        }
        while let Ok(e) = self.platform.events.try_recv() {
            match e {
                session::Event::Open(paths) => {
                    self.open_paths(&paths);
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                session::Event::Disk(p) => self.disk_event(&p),
            }
        }
        #[cfg(target_os = "macos")]
        {
            let paths = crate::macos::opened(ctx);
            self.open_paths(&paths);
        }
        while let Ok(e) = self.platform.writer_errors.try_recv() {
            self.toast(format!("Can't back up unsaved changes: {e}"), true);
            self.last_session = None;
            for d in &mut self.docs {
                d.backed_up = None;
            }
        }
        *self.platform.watched.lock().unwrap() = self.docs.iter().filter_map(|d| d.path.clone()).collect();

        // Folder search results.
        let ff = &mut self.folder_find;
        if let Some(job) = &ff.job {
            let mut finished = false;
            for m in job.rx.try_iter() {
                match m {
                    Msg::Hit(h) => ff.hits.push(h),
                    Msg::Done { files, truncated } => {
                        let n = ff.hits.len();
                        ff.status = if truncated {
                            format!("Showing the first {n} matches")
                        } else {
                            format!("{n} matches, {files} files searched")
                        };
                        finished = true;
                    }
                }
            }
            if finished {
                ff.job = None;
            }
        }
    }

    pub(super) fn disk_event(&mut self, p: &Path) {
        let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(p)) else { return };
        let now = fileio::stamp(p);
        let d = &mut self.docs[i];
        if now == d.stamp {
            return;
        }
        if now.is_none() {
            d.stamp = None;
            d.buf.mark_unsaved();
            let text = format!("{} was deleted or moved. Save to create it again.", d.title);
            self.toast(text, false);
        } else if d.dirty() {
            if self.modal.is_none() {
                self.modal = Some(Modal::Changed(d.uid));
            }
        } else {
            let enc = d.encoding.sticky();
            self.reload(i, enc);
        }
    }

    pub(super) fn start_folder_search(&mut self, ctx: &Context) {
        let f = &mut self.folder_find;
        f.hits.clear();
        f.job = None;
        let Some(root) = self.folder.clone() else {
            f.status = format!("Open a folder first ({})", commands::def(Cmd::OpenFolder).shortcut());
            return;
        };
        match f.query.compile() {
            Ok(Some(re)) => {
                let open = self.docs.iter().filter_map(|d| Some((d.path.clone()?, d.buf.rope().clone()))).collect();
                let ctx = ctx.clone();
                f.job = Some(search::search_folder(root, re, open, move || ctx.request_repaint()));
            }
            Ok(None) => f.status.clear(),
            Err(e) => f.status = e,
        }
    }

    pub(super) fn apply_prompt(&mut self, kind: &PromptKind, name: &str) -> Result<(), String> {
        let name = name.trim();
        let bad: &[char] = if cfg!(windows) { &['\\', '/', ':', '*', '?', '"', '<', '>', '|'] } else { &['\\', '/'] };
        if name.is_empty() || name.contains(bad) || [".", ".."].contains(&name) {
            let list: Vec<_> = bad.iter().map(char::to_string).collect();
            return Err(format!("Enter a name without {}", list.join(" ")));
        }
        let msg = |e: std::io::Error| e.to_string();
        let (target, parent) = match kind {
            PromptKind::NewFile(d) | PromptKind::NewFolder(d) => (d.join(name), d.clone()),
            PromptKind::Rename(p) => (p.with_file_name(name), p.parent().unwrap_or(p).to_owned()),
        };
        // Allow a rename that only changes the case.
        let same = matches!(kind, PromptKind::Rename(p) if same_file(p, &target));
        if target.exists() && !same {
            return Err(format!("{name} already exists"));
        }
        match kind {
            PromptKind::NewFile(d) => {
                std::fs::File::create_new(&target).map_err(msg)?;
                self.expanded.insert(d.clone());
                self.open_file(&target);
            }
            PromptKind::NewFolder(d) => {
                std::fs::create_dir(&target).map_err(msg)?;
                self.expanded.insert(d.clone());
            }
            PromptKind::Rename(p) => {
                std::fs::rename(p, &target).map_err(msg)?;
                // Open documents follow the file, also inside a renamed folder.
                for d in &mut self.docs {
                    let Some(rest) = d.path.as_deref().and_then(|x| x.strip_prefix(p).ok()) else { continue };
                    let new = if rest.as_os_str().is_empty() { target.clone() } else { target.join(rest) };
                    d.title = file_name(&new);
                    d.syntax = syntax::detect(&d.title, "");
                    d.buf.lex.clear();
                    d.path = Some(new);
                }
            }
        }
        self.tree.remove(&parent);
        Ok(())
    }
}

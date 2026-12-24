//! Find and replace in a buffer, and searching a folder in the background.

use std::ops::Range;
use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};
use ropey::Rope;

use crate::buffer::{After, Buffer, Kind, Sel};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

impl Query {
    pub fn compile(&self) -> Result<Option<Regex>, String> {
        if self.text.is_empty() {
            return Ok(None);
        }
        let mut p = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        if self.word {
            p = format!(r"\b(?:{p})\b");
        }
        RegexBuilder::new(&p)
            .case_insensitive(!self.case)
            .multi_line(true)
            .build()
            .map(Some)
            .map_err(|e| match e {
                regex::Error::Syntax(s) => {
                    s.lines().last().unwrap_or("Invalid pattern").trim_start_matches("error: ").to_owned()
                }
                e => e.to_string(),
            })
    }
}

/// All matches as char ranges.
pub fn find_all(rope: &Rope, re: &Regex) -> Vec<Range<usize>> {
    let text = rope.to_string();
    let ascii = text.len() == rope.len_chars();
    let c = |b: usize| if ascii { b } else { rope.byte_to_char(b) };
    re.find_iter(&text).filter(|m| !m.is_empty()).map(|m| c(m.start())..c(m.end())).collect()
}

/// Replaces matches within `scope` and returns how many there were.
pub fn replace(buf: &mut Buffer, q: &Query, re: &Regex, with: &str, scope: Range<usize>, all: bool) -> usize {
    let text = buf.rope().to_string();
    let mut edits = vec![];
    for caps in re.captures_iter(&text) {
        let m = caps.get(0).unwrap();
        let (s, e) = (buf.rope().byte_to_char(m.start()), buf.rope().byte_to_char(m.end()));
        if m.is_empty() || s < scope.start || e > scope.end {
            continue;
        }
        let new = if q.regex {
            let mut out = String::new();
            caps.expand(&unescape(with), &mut out);
            out
        } else {
            with.to_owned()
        };
        edits.push((s, e, new));
        if !all {
            break;
        }
    }
    let n = edits.len();
    if let [(s, _, new)] = &edits[..] {
        let caret = s + new.chars().count();
        buf.edit(edits, After::Set(vec![Sel::caret(caret)]), Kind::Other);
    } else if n > 0 {
        buf.edit(edits, After::Map, Kind::Other);
    }
    n
}

/// Supports \n, \t and \\ in regex replacements.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') | None => out.push('\\'),
                Some(o) => out.extend(['\\', o]),
            },
            _ => out.push(c),
        }
    }
    out
}

pub struct Hit {
    pub path: PathBuf,
    /// 0-based line; columns are char offsets in that line.
    pub line: usize,
    pub cols: Range<usize>,
    pub preview: String,
}

pub const MAX_HITS: usize = 5000;
/// Reports every match in a text until `f` returns false; tells whether it got to the end.
pub fn scan(path: &Path, text: &str, re: &Regex, mut f: impl FnMut(Hit) -> bool) -> bool {
    for (i, line) in text.split('\n').enumerate() {
        for m in re.find_iter(line).filter(|m| !m.is_empty()) {
            let chars = |b: usize| line[..b].chars().count();
            let lead = line.len() - line.trim_start().len();
            let hit = Hit {
                path: path.to_owned(),
                line: i,
                cols: chars(m.start())..chars(m.end()),
                preview: line[lead..].chars().take(200).collect(),
            };
            if !f(hit) {
                return false;
            }
        }
    }
    true
}

#[cfg(not(target_arch = "wasm32"))]
pub use folder::*;

#[cfg(not(target_arch = "wasm32"))]
mod folder {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, channel};

    use super::*;
    use crate::fileio;

    pub enum Msg {
        Hit(Hit),
        Done { files: usize, truncated: bool },
    }

    pub struct FolderSearch {
        pub rx: Receiver<Msg>,
        stop: Arc<AtomicBool>,
    }

    impl Drop for FolderSearch {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    const MAX_FILE: u64 = 50 << 20;

    /// Files below `root`, honouring .gitignore and skipping hidden ones.
    pub fn walk(root: &Path) -> impl Iterator<Item = PathBuf> + use<> {
        ignore::WalkBuilder::new(root)
            .require_git(false)
            .build()
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
            .map(|e| e.into_path())
    }

    /// Starts a search. `open` holds the unsaved content of open documents.
    pub fn search_folder(root: PathBuf, re: Regex, open: Vec<(PathBuf, Rope)>, wake: impl Fn() + Send + 'static) -> FolderSearch {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let (mut hits, mut files) = (0, 0);
            for path in walk(&root) {
                if flag.load(Ordering::Relaxed) {
                    return;
                }
                let text = if let Some((_, r)) = open.iter().find(|(p, _)| *p == path) {
                    r.to_string()
                } else {
                    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE) {
                        continue;
                    }
                    let Ok(bytes) = std::fs::read(&path) else { continue };
                    let l = fileio::decode(&bytes, None);
                    if l.lossy {
                        continue;
                    }
                    l.text
                };
                files += 1;
                let more = scan(&path, &text, &re, |hit| {
                    hits += 1;
                    tx.send(Msg::Hit(hit)).is_ok() && hits < MAX_HITS
                });
                if !more {
                    let _ = tx.send(Msg::Done { files, truncated: true });
                    wake();
                    return;
                }
                if files % 50 == 0 {
                    wake();
                }
            }
            let _ = tx.send(Msg::Done { files, truncated: false });
            wake();
        });
        FolderSearch { rx, stop }
    }
}

/// The files still to be read by a search in the browser.
#[cfg(target_arch = "wasm32")]
pub struct FolderSearch {
    pub re: Regex,
    pub left: Vec<PathBuf>,
    pub files: usize,
    /// Requested, but not answered yet.
    pub waiting: usize,
    /// Tells replies of this search from those of an earlier one.
    pub id: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_and_replace() {
        let mut b = Buffer::new("Foo föo foobar\nfoo");
        let mut q = Query { text: "foo".into(), ..Default::default() };
        let re = q.compile().unwrap().unwrap();
        assert_eq!(find_all(b.rope(), &re), vec![0..3, 8..11, 15..18]);
        q.word = true;
        let re = q.compile().unwrap().unwrap();
        assert_eq!(replace(&mut b, &q, &re, "$1", 0..18, true), 2);
        assert_eq!(b.rope().to_string(), "$1 föo foobar\n$1");
        b.undo();
        let q = Query { text: r"(\w)oo$".into(), regex: true, ..Default::default() };
        let re = q.compile().unwrap().unwrap();
        assert_eq!(replace(&mut b, &q, &re, r"${1}\n", 0..18, true), 1);
        assert_eq!(b.rope().to_string(), "Foo föo foobar\nf\n");
        assert!(Query { text: "(".into(), regex: true, ..Default::default() }.compile().is_err());
    }
}

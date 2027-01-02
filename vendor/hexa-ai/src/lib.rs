//! Lets the Hexa apps ask HexaAI, which runs on the same computer. Nothing goes over the internet.
//! [`ask`] sends a question and gives the answer piece by piece; [`Helper`] is the window around it.
//! Not in browsers: a website may not talk to programs on the computer.

mod helper;
pub use helper::{Helper, Kind, Put};

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::Duration;

/// Whether this kind of app can ask HexaAI at all.
pub const HERE: bool = cfg!(not(any(target_arch = "wasm32", target_os = "android")));

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Text(String),
    Done,
    Failed(String),
}
/// An answer on its way. Dropping it stops it.
pub struct Answer {
    pub news: Receiver<News>,
    stop: Arc<AtomicBool>,
}
impl Drop for Answer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Where HexaAI listens. It writes that down when it starts.
pub fn address() -> String {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    let said = base.and_then(|b| std::fs::read_to_string(b.join("HexaAI/address.txt")).ok()).unwrap_or_default();
    // 0.0.0.0 means "on all networks"; this computer is one of them.
    let said = said.trim().replace("0.0.0.0", "127.0.0.1");
    if said.is_empty() { "127.0.0.1:8080".into() } else { said }
}

/// Asks the model "chat" or "code". `wake` is called whenever there is news.
pub fn ask(address: String, model: &str, system: &str, user: &str, wake: impl Fn() + Send + 'static) -> Answer {
    let (tx, news) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let body = json!({ "model": model, "stream": true, "temperature": 0.3, "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }] }).to_string();
    let halt = stop.clone();
    std::thread::spawn(move || {
        let end = match talk(&address, &body, &halt, &tx, &wake) {
            Ok(()) => News::Done,
            Err(e) => News::Failed(e),
        };
        let _ = tx.send(end);
        wake();
    });
    Answer { news, stop }
}
fn talk(address: &str, body: &str, stop: &AtomicBool, tx: &Sender<News>, wake: &impl Fn()) -> Result<(), String> {
    let missing = || "HexaAI is not running. Start it in HexaHub, and then try again.".to_string();
    let to = address.to_socket_addrs().ok().and_then(|mut a| a.next()).ok_or_else(missing)?;
    let mut s = TcpStream::connect_timeout(&to, Duration::from_secs(2)).map_err(|_| missing())?;
    // The first answer can take long, because the model is read from the drive.
    let _ = s.set_read_timeout(Some(Duration::from_secs(180)));
    // With the old version 1.0, the answer comes in one piece without marks in between, and its end is the end.
    let head = format!("POST /v1/chat/completions HTTP/1.0\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
    let broken = |e: std::io::Error| format!("HexaAI stopped answering: {e}");
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).map_err(broken)?;
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).map_err(broken)?;
    let code: u16 = line.split(' ').nth(1).and_then(|c| c.parse().ok()).ok_or("Something else than HexaAI answers at its address.")?;
    while !line.trim().is_empty() {
        line.clear();
        if r.read_line(&mut line).map_err(broken)? == 0 {
            break;
        }
    }
    if code != 200 {
        let mut all = String::new();
        let _ = r.take(20_000).read_to_string(&mut all);
        let v: Value = serde_json::from_str(&all).unwrap_or_default();
        let said = v["error"].as_str().or_else(|| v["error"]["message"].as_str());
        return Err(said.map_or_else(|| if code == 404 { "This HexaAI is too old, or something else answers at its address.".into() } else { format!("HexaAI said no ({code}).") }, String::from));
    }
    loop {
        line.clear();
        if stop.load(Ordering::Relaxed) || r.read_line(&mut line).map_err(broken)? == 0 {
            return Ok(());
        }
        let Some(data) = line.trim().strip_prefix("data:") else { continue };
        if data.trim() == "[DONE]" {
            return Ok(());
        }
        let v: Value = serde_json::from_str(data).unwrap_or_default();
        if let Some(e) = v["error"]["message"].as_str() {
            return Err(e.into());
        }
        if let Some(t) = v["choices"][0]["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
            let _ = tx.send(News::Text(t.into()));
            wake();
        }
    }
}

/// For tests: a stand-in for HexaAI that gives one fixed answer. Returns its address, and what it was asked.
#[doc(hidden)]
pub fn stand_in(answer: String) -> (String, Receiver<String>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (tx, rx) = channel();
    let at = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let (mut head, mut n) = (String::new(), 0);
        while !head.ends_with("\r\n\r\n") {
            let from = head.len();
            r.read_line(&mut head).unwrap();
            if let Some(l) = head[from..].strip_prefix("Content-Length: ") {
                n = l.trim().parse().unwrap();
            }
        }
        let mut b = vec![0; n];
        r.read_exact(&mut b).unwrap();
        tx.send(String::from_utf8(b).unwrap()).unwrap();
        s.write_all(answer.as_bytes()).unwrap();
    });
    (at, rx)
}
/// For tests: what HexaAI sends when it says this.
#[doc(hidden)]
pub fn said(t: &str) -> String {
    format!("HTTP/1.0 200 OK\r\n\r\ndata: {}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": { "content": t } }] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn all(a: Answer) -> Vec<News> {
        a.news.iter().collect()
    }

    #[test]
    fn answers_arrive_in_pieces() {
        let (at, asked) = stand_in("HTTP/1.0 200 OK\r\ncontent-type: text/event-stream\r\n\r\ndata: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":null}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Grü\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"ße\\n\"}}]}\n\ndata: [DONE]\n\n".into());
        assert_eq!(all(ask(at, "chat", "Be kind", "Say \"hi\"", || {})), [News::Text("Grü".into()), News::Text("ße\n".into()), News::Done]);
        let v: Value = serde_json::from_str(&asked.recv().unwrap()).unwrap();
        assert_eq!((&v["model"], &v["messages"][1]["content"]), (&json!("chat"), &json!("Say \"hi\"")));
    }
    #[test]
    fn says_what_is_wrong() {
        let (at, _asked) = stand_in("HTTP/1.0 404 Not Found\r\n\r\n{\"error\":\"The model is missing.\"}".into());
        assert_eq!(all(ask(at, "chat", "", "", || {})), [News::Failed("The model is missing.".into())]);
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
        assert!(matches!(&all(ask(free, "chat", "", "", || {}))[..], [News::Failed(e)] if e.contains("not running")));
    }
    /// cargo test real -- --ignored --nocapture, with HexaAI running. HEXA_AI says where, if not at the usual place.
    #[test]
    #[ignore]
    fn real() {
        let at = std::env::var("HEXA_AI").unwrap_or_else(|_| address());
        let news = all(ask(at, "chat", "You work on the text between <text> and </text>. Answer only with the result.", "Correct spelling. Change nothing else.\n\n<text>\nHelo wrold, how are yuo?\n</text>", || {}));
        println!("{news:?}");
        assert_eq!(news.last(), Some(&News::Done));
    }
}

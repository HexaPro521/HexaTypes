// Drives the built website in headless Chrome: node tools/test-web.mjs [screenshot folder]
import { spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";

const shots = process.argv[2] ?? join(tmpdir(), "hexatypes-shots");
mkdirSync(shots, { recursive: true });
const PORT = 8123;
const profile = mkdtempSync(join(tmpdir(), "hexatypes-chrome-"));
const server = spawn(process.execPath, ["tools/serve.mjs", "dist/web", PORT], { stdio: "ignore" });
const chrome = spawn(process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", [
  "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run",
  "--enable-unsafe-swiftshader", "--window-size=1100,720", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const quit = async (code) => {
  chrome.kill(); server.kill();
  await sleep(800);
  try { rmSync(profile, { recursive: true, force: true, maxRetries: 5 }); } catch { /* still in use */ }
  process.exit(code);
};
setTimeout(() => { console.error("timed out"); quit(1); }, 100000).unref();

const endpoint = await new Promise((ok) => {
  let s = "";
  chrome.stderr.on("data", (d) => { s += d; const m = s.match(/ws:\S+/); if (m) ok(m[0]); });
});
const base = endpoint.replace("ws:", "http:").replace(/\/devtools.*/, "");

class Tab {
  static async open(url) {
    const t = new Tab();
    const info = await (await fetch(`${base}/json/new?about:blank`, { method: "PUT" })).json();
    t.ws = new WebSocket(info.webSocketDebuggerUrl);
    t.n = 0; t.wait = new Map(); t.log = [];
    await new Promise((r) => t.ws.onopen = r);
    t.ws.onmessage = (m) => {
      const d = JSON.parse(m.data);
      if (d.id) { const [ok, no] = t.wait.get(d.id); t.wait.delete(d.id); d.error ? no(new Error(d.error.message)) : ok(d.result); }
      else if (d.method === "Runtime.exceptionThrown") t.log.push(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text);
      else if (d.method === "Runtime.consoleAPICalled" && d.params.type === "error") t.log.push(d.params.args.map((a) => a.value ?? a.description).join(" "));
    };
    await t.send("Runtime.enable"); await t.send("Page.enable");
    if (url) await t.go(url);
    return t;
  }
  send(method, params = {}) {
    return new Promise((ok, no) => { this.wait.set(++this.n, [ok, no]); this.ws.send(JSON.stringify({ id: this.n, method, params })); });
  }
  async js(expression) {
    const r = await this.send("Runtime.evaluate", { expression: `(async()=>{${expression}})()`, awaitPromise: true, returnByValue: true, userGesture: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description);
    return r.result.value;
  }
  async until(what, expression) {
    for (let i = 0; i < 100; i++) {
      const v = await this.js(expression).catch(() => null);
      if (v) return v;
      await sleep(150);
    }
    await this.shot("failure");
    throw new Error(`waited in vain: ${what}\n${this.log.join("\n")}`);
  }
  async go(url) { await this.send("Page.navigate", { url }); await sleep(300); await this.until("start", "return window.ready"); await sleep(400); }
  async type(text) { for (const c of text) { await this.send("Input.insertText", { text: c }); await sleep(25); } await sleep(150); }
  async key(key, code, vk, modifiers = 0) {
    const e = { key, code, windowsVirtualKeyCode: vk, modifiers };
    await this.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...e }); await sleep(40);
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", ...e }); await sleep(200);
  }
  async touch(points) { // a list of positions of one finger
    const p = (at) => at ? [{ x: at[0], y: at[1] }] : [];
    await this.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: p(points[0]) }); await sleep(50);
    for (const at of points.slice(1)) { await this.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: p(at) }); await sleep(25); }
    await this.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); await sleep(200);
  }
  async shot(name) { const r = await this.send("Page.captureScreenshot"); writeFileSync(join(shots, name + ".png"), Buffer.from(r.data, "base64")); }
  /** The stored session with its texts, once it satisfies the condition. */
  stored(what, condition) {
    return this.until(what, `
      const db = await new Promise((ok) => { const r = indexedDB.open("hexatypes"); r.onsuccess = () => ok(r.result); });
      const t = db.transaction(["kv", "texts"]);
      const get = (r) => new Promise((ok) => r.onsuccess = () => ok(r.result));
      const session = JSON.parse(await get(t.objectStore("kv").get("session")) || "null");
      if (!session) { db.close(); return null; }
      const texts = [];
      for (const d of session.docs) texts.push(await get(t.objectStore("texts").get(String(d.uid))));
      db.close();
      const s = { ...session, texts };
      return (${condition}) ? s : null;`);
  }
}
const CTRL = 2;
const opfs = `const root = await navigator.storage.getDirectory();
  const file = async (dir, name, text) => { const h = await dir.getFileHandle(name, { create: true });
    if (text !== undefined) { const w = await h.createWritable(); await w.write(text); await w.close(); } return h; };
  const read = async (name) => (await (await root.getFileHandle(name)).getFile()).text();`;
const step = (s) => console.log("ok  " + s);

try {
  const url = `http://localhost:${PORT}/`;
  const t = await Tab.open(url);
  assert.deepEqual(t.log, []);
  await t.type("fn main() {");
  await t.key("Enter", "Enter", 13);
  await t.type("let x = 1; // 日本");
  let s = await t.stored("typing", "s.texts[0]?.includes('日本')");
  assert.equal(s.texts[0], "fn main() {\n    let x = 1; // 日本\n}");
  step("typing, auto-indent, storage");

  await t.js(`${opfs} const h = await file(root, "out.rs"); window.showSaveFilePicker = async () => h;`);
  await t.key("s", "KeyS", 83, CTRL);
  s = await t.stored("save", "s.docs[0].clean && s.docs[0].path?.endsWith('/out.rs')");
  assert.equal(s.docs[0].syntax, "Rust");
  assert.equal(await t.js(`${opfs} return read("out.rs")`), "fn main() {\n    let x = 1; // 日本\n}");
  step("save as");

  await t.js(`${opfs} const h = await file(root, "in.txt", "one\\ntwo\\n"); window.showOpenFilePicker = async () => [h];`);
  await t.key("o", "KeyO", 79, CTRL);
  await t.stored("open", "s.docs.length === 2 && s.texts[1] === 'one\\ntwo\\n'");
  await t.type("0");
  await t.key("s", "KeyS", 83, CTRL);
  await t.stored("save in place", "s.docs[1].clean && s.texts[1].startsWith('0one')");
  assert.equal(await t.js(`${opfs} return read("in.txt")`), "0one\ntwo\n");
  await t.js(`${opfs} await file(root, "in.txt", "from outside\\n"); host.push({ t: "focus" });`);
  await t.stored("reload", "s.texts[1] === 'from outside\\n' && s.docs[1].clean");
  // A new time alone is no conflict.
  await sleep(50);
  await t.js(`${opfs} await file(root, "in.txt", "from outside\\n");`);
  await t.type("x");
  await t.key("s", "KeyS", 83, CTRL);
  await t.stored("save after touch", "s.docs[1].clean && s.texts[1].includes('x')");
  await t.key("Backspace", "Backspace", 8);
  await t.key("s", "KeyS", 83, CTRL);
  await t.stored("save again", "s.docs[1].clean && s.texts[1] === 'from outside\\n'");
  step("open, save in place, follow outside changes");

  await t.key("Home", "Home", 36);
  await t.type("mine ");
  await t.js(`${opfs} await file(root, "in.txt", "theirs, longer\\n");`);
  await t.key("s", "KeyS", 83, CTRL);
  await sleep(500);
  await t.shot("conflict");
  assert.equal(await t.js(`${opfs} return read("in.txt")`), "theirs, longer\n");
  await t.key("Escape", "Escape", 27);
  step("no silent overwriting");

  await t.js(`${opfs} const d = await root.getDirectoryHandle("proj", { create: true });
    await file(d, "a.txt", "needle one\\n"); await file(d, "b.py", "x = 'needle'\\n"); await d.getDirectoryHandle("sub", { create: true });
    await file(await d.getDirectoryHandle("sub"), "c.txt", "no\\nneedle\\n");
    window.showDirectoryPicker = async () => d;`);
  await t.key("O", "KeyO", 79, CTRL | 8);
  await t.stored("folder", "s.folder?.endsWith('/proj')");
  await t.key("F", "KeyF", 70, CTRL | 8);
  await t.type("needle");
  await t.key("Enter", "Enter", 13);
  await sleep(1200);
  await t.shot("folder");
  step("folder and search (see folder.png)");

  await t.go(url);
  s = await t.stored("restart", "s.docs.length === 2");
  assert.equal(s.texts[1], "mine from outside\n");
  assert.equal(s.docs[1].clean, false);
  step("everything is back after a restart");

  // A second tab waits, then takes over.
  const u = await Tab.open();
  await u.send("Page.navigate", { url });
  await u.until("second tab", "return document.getElementById('text').textContent.includes('another tab') && !document.getElementById('note').hidden");
  await u.js("document.getElementById('act').click()");
  await u.until("take over", "return window.ready");
  await t.until("first tab stops", "return document.getElementById('text').textContent.includes('continued')");
  step("one tab at a time");

  // Phone.
  await u.send("Emulation.setDeviceMetricsOverride", { width: 400, height: 800, deviceScaleFactor: 1, mobile: true });
  await u.send("Emulation.setTouchEmulationEnabled", { enabled: true });
  await u.js(`const r = indexedDB.open("hexatypes"); await new Promise((ok) => r.onsuccess = ok);`);
  await u.go(url);
  await u.js(`${opfs} const h = await file(root, "long.txt", Array.from({ length: 300 }, (_, i) => "line " + (i + 1) + " of a longer text").join("\\n"));
    window.showOpenFilePicker = async () => [h]; host.open();`);
  await u.stored("open on phone", "s.docs.at(-1).title === 'long.txt'");
  await u.js(`host.push({ t: "focus" })`);
  await sleep(1000);
  await u.touch([[249, 440]]); // "Keep Mine": in.txt still conflicts with its file
  await sleep(500);
  await u.touch(Array.from({ length: 12 }, (_, i) => [200, 600 - i * 30]));
  s = await u.stored("scroll", "s.docs.at(-1).scroll > 8");
  assert.equal(s.docs.at(-1).sels[0].head, 0);
  await sleep(1500);
  await u.touch([[150, 300]]);
  s = await u.stored("tap", "s.docs.at(-1).sels[0].head > 0");
  await u.type("tapped");
  await u.stored("type on phone", "s.texts.at(-1).includes('tapped')");
  await sleep(600);
  await u.shot("phone");
  // Composition as sent by phone keyboards.
  await u.send("Input.imeSetComposition", { text: "ka", selectionStart: 2, selectionEnd: 2 });
  await u.send("Input.imeSetComposition", { text: "か", selectionStart: 1, selectionEnd: 1 });
  await u.send("Input.insertText", { text: "か" });
  s = await u.stored("composition", "s.texts.at(-1).includes('tappedか')");
  assert(!s.texts.at(-1).includes("ka"));
  step("phone: scroll, tap, type, compose");

  // Offline through the service worker.
  await u.until("service worker", "return !!(await navigator.serviceWorker.ready) && !!(await (await caches.open('hexatypes')).match('pkg/hexatypes_bg.wasm'))");
  server.kill();
  await u.go(url);
  step("works offline");
  assert.deepEqual([...t.log, ...u.log], []);
  // Two files next to each other.
  const old = "fn area(w: f32, h: f32) -> f32 {\n    w * h\n}\n\n// Draws the picture.\nfn draw() {\n    let size = 10;\n    println!(\"{size}\");\n}\n\nfn old() {}\n";
  const now = "// Sizes\nfn area(w: f32, h: f32) -> f32 {\n    w * h\n}\n\n// Draws the whole picture.\nfn draw() {\n    let size = 12;\n    println!(\"{size}\");\n}\n";
  for (const [name, w, h] of [["compare-phone", 390, 844], ["compare", 1100, 720]]) {
    const c = u;
    await c.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: w < 600 });
    await sleep(500);
    for (const [f, text] of [["old.rs", old], ["new.rs", now]]) {
      await c.js(`${opfs} const h = await file(root, "${f}", ${JSON.stringify(text)}); window.showOpenFilePicker = async () => [h];`);
      await c.js("host.open()");
      await c.stored("open " + f, `s.docs.at(-1).path?.endsWith("${f}") || s.docs[s.active].path?.endsWith("${f}")`);
    }
    await c.key("P", "KeyP", 80, CTRL | 8);
    await c.type("Compare");
    await c.key("Enter", "Enter", 13);
    await c.key("F7", "F7", 118);
    await sleep(400);
    await c.shot(name);
    assert.deepEqual(c.log, []);
    await c.key("Escape", "Escape", 27);
  }
  step("comparing two files");

  console.log("all passed; screenshots in " + shots);
  await quit(0);
} catch (e) {
  console.error(e);
  await quit(1);
}

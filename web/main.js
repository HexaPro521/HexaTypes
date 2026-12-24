// Loads the editor and makes sure only one tab uses the stored session.
import init, { start, wake, flush, crash_report } from "./pkg/hexatypes.js";

const $ = (id) => document.getElementById(id);
const canvas = $("editor");

function note(text, button, action) {
  $("note").hidden = !text;
  $("text").textContent = text || "";
  $("act").hidden = !button;
  $("act").textContent = button || "";
  $("act").onclick = action;
}

// The canvas covers what an on-screen keyboard leaves free.
function fit() {
  const v = window.visualViewport;
  const h = v ? v.height : innerHeight;
  if (v && v.scale === 1) canvas.style.height = h + "px";
  scrollTo(0, 0);
  if (h > fit.last + 120) host.push({ t: "keyboard" });
  fit.last = h;
}
fit.last = 1e9;
(window.visualViewport || window).addEventListener("resize", fit);

const ours = new Set("s o p f h g d l j b n w t y z a / [ ] , = - + 0".split(" "));
const mac = /Mac|iPhone|iPad/.test(navigator.platform);
addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase();
  if (((e.ctrlKey || e.metaKey) && !e.altKey && ours.has(k)) || ["f1", "f3"].includes(k)
    || (e.altKey && !e.ctrlKey && !mac && "nwtz".includes(k)) || (mac && e.metaKey && e.altKey && e.code === "KeyF")) e.preventDefault();
}, true);

const save = () => { try { flush(); } catch { /* not running */ } };

async function run() {
  const [, boot] = await Promise.all([init({ module_or_path: "./pkg/hexatypes_bg.wasm" }), host.boot()]);
  await start(canvas, boot);
  host.wake = wake;
  wake();
  fit();
  for (const i of document.querySelectorAll("input")) {
    i.autocomplete = "off";
    i.spellcheck = false;
    i.enterKeyHint = "enter";
    i.setAttribute("autocorrect", "off");
    i.setAttribute("aria-label", "Editor");
  }
  document.addEventListener("visibilitychange", () => document.hidden ? save() : host.push({ t: "focus" }));
  addEventListener("pagehide", save);
  addEventListener("focus", () => host.push({ t: "focus" }));
  setInterval(() => {
    const crash = crash_report();
    if (crash) {
      console.error(crash);
      note("HexaTypes ran into a problem and had to stop. Your text is stored.", "Restart", () => location.reload());
    }
  }, 2000);
  note();
  window.ready = true;
}

const bus = "BroadcastChannel" in window ? new BroadcastChannel("hexatypes") : null;
function begin(options) {
  if (host.android || !navigator.locks) return run().catch(failed);
  navigator.locks.request("hexatypes", options, async (lock) => {
    if (!lock) {
      note("HexaTypes is already open in another tab.", "Use it here", () => {
        // The other tab stores its text first, then this one takes over.
        note("Starting HexaTypes…");
        const go = () => begin({ steal: true });
        const timer = setTimeout(go, 1500);
        bus.onmessage = (e) => { if (e.data === "stored") { clearTimeout(timer); go(); } };
        bus.postMessage("hand over");
      });
      return;
    }
    if (bus) bus.onmessage = async (e) => {
      if (e.data !== "hand over") return;
      save();
      await host.idle();
      host.closed = true;
      bus.postMessage("stored");
    };
    await run().catch(failed);
    await new Promise(() => {}); // keep the lock
  }).catch((e) => {
    if (e.name !== "AbortError") return failed(e);
    host.closed = true;
    canvas.style.display = "none";
    note("HexaTypes continued in another tab.", "Use it here", () => location.reload());
  });
}
function failed(e) {
  console.error(e);
  note("HexaTypes could not start. It needs a browser with WebAssembly and WebGL.\n" + (e?.message || e), "Try again", () => location.reload());
}
begin({ ifAvailable: true });

if ("serviceWorker" in navigator && !host.android) navigator.serviceWorker.register("sw.js").catch(() => {});

// Everything the editor needs from its surroundings: files, folders, storage, clipboard.
// Requests return at once; answers are queued and fetched by the editor with host.take().
"use strict";
const host = (() => {
  const queue = [];
  const droid = window.Droid;
  const h = {
    android: !!droid,
    closed: false,
    wake() {},
    take: () => queue.splice(0),
    push(e) { queue.push(e); h.wake(); },
  };
  const fail = (text, uid = 0) => h.push({ t: "failed", uid, text });
  const guard = (fn, uid) => async (...a) => {
    try { await fn(...a); } catch (e) {
      // Closing a dialog is not an error.
      fail(e?.name === "AbortError" ? "" : explain(e), uid?.(...a));
    }
  };
  const explain = (e) => ({
    NotFoundError: "The file no longer exists. Use Save As to keep your text.",
    NotAllowedError: "Access to the file was not allowed.",
    NoModificationAllowedError: "The file can't be changed.",
  })[e?.name] || String(e?.message || e);

  // ---- storage ----
  let dbp;
  const db = () => dbp ??= new Promise((ok, no) => {
    const r = indexedDB.open("hexatypes", 1);
    r.onupgradeneeded = () => ["kv", "texts", "files"].forEach((s) => r.result.createObjectStore(s));
    r.onsuccess = () => ok(r.result);
    r.onerror = () => no(r.error);
  });
  const wait = (r) => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
  const all = async (name) => {
    const s = (await db()).transaction(name).objectStore(name);
    const [k, v] = await Promise.all([wait(s.getAllKeys()), wait(s.getAll())]);
    return new Map(k.map((x, i) => [x, v[i]]));
  };
  const put = async (name, key, value) => {
    const t = (await db()).transaction(name, "readwrite");
    t.objectStore(name).put(value, key);
  };
  let last = Promise.resolve();
  h.idle = () => last;
  h.store = (session, settings, ids, texts) => {
    if (h.closed) return;
    last = last.then(async () => {
      const t = (await db()).transaction(["kv", "texts", "files"], "readwrite");
      const done = new Promise((ok, no) => { t.oncomplete = ok; t.onabort = t.onerror = () => no(t.error); });
      if (settings) t.objectStore("kv").put(settings, "settings");
      if (session) {
        t.objectStore("kv").put(session, "session");
        const s = JSON.parse(session);
        const T = t.objectStore("texts");
        ids.forEach((id, i) => T.put(texts[i], id));
        // Drop what the session no longer refers to.
        const keep = new Set(s.docs.map((d) => String(d.uid)));
        T.getAllKeys().onsuccess = (e) => e.target.result.forEach((k) => keep.has(k) || T.delete(k));
        const paths = new Set([...s.docs.map((d) => d.path), ...s.recent]);
        const F = t.objectStore("files");
        F.getAllKeys().onsuccess = (e) => e.target.result.forEach((k) => paths.has(k) || recentlyAdded.has(k) || F.delete(k));
      }
      await done;
    }).catch((e) => h.push({ t: "storeFailed", text: explain(e) }));
  };
  h.boot = async () => {
    const out = { session: "", settings: "", texts: {}, width: innerWidth,
      touch: matchMedia("(pointer: coarse)").matches ? 1 : 0 };
    try {
      const [kv, texts, saved] = await Promise.all([all("kv"), all("texts"), all("files")]);
      out.session = kv.get("session") || "";
      out.settings = kv.get("settings") || "";
      out.texts = Object.fromEntries(texts);
      for (const [k, v] of saved) files.set(k, v);
      folder = kv.get("folder") || null;
      // Ask the browser not to clear the texts when space runs low.
      navigator.storage?.persist?.();
    } catch (e) {
      h.push({ t: "storeFailed", text: explain(e) });
    }
    return out;
  };

  // ---- files ----
  /** path -> file: {h: handle} in browsers, {u: uri} on Android, {} for downloads */
  const files = new Map();
  const recentlyAdded = new Set();
  /** {path, h | u} */
  let folder = null;
  const fresh = (kind) => kind + Date.now().toString(36) + Math.random().toString(36).slice(2, 5);
  const add = async (entry, name) => {
    for (const [path, f] of files) {
      if (droid ? f.u && f.u === entry.u : f.h && entry.h && await f.h.isSameEntry(entry.h).catch(() => false)) return path;
    }
    const path = `${fresh("f")}/${name.replaceAll("/", "_")}`;
    remember(path, entry);
    return path;
  };
  const remember = (path, entry) => {
    files.set(path, entry);
    recentlyAdded.add(path);
    if (entry.h || entry.u) put("files", path, entry).catch(() => {});
  };
  const allowed = async (handle, mode, ask) => {
    if (!handle.queryPermission) return true;
    if (await handle.queryPermission({ mode }) === "granted") return true;
    return ask && await handle.requestPermission({ mode }) === "granted";
  };
  const need = async (handle, mode) => {
    if (!await allowed(handle, mode, true)) throw new DOMException("", "NotAllowedError");
  };

  /** Where the files are: the browser, or Android's document providers. */
  const disk = droid ? {
    async stat(f) { return call("stat", { u: f.u }); },
    async read(f) {
      const s = await disk.stat(f);
      const r = await fetch("/file?u=" + encodeURIComponent(f.u));
      if (!r.ok) throw new Error("The file can't be read.");
      return { ...s, bytes: new Uint8Array(await r.arrayBuffer()) };
    },
    async write(f, bytes) {
      // Text goes over in pieces, because one call can't carry a large file.
      const STEP = 3 << 18;
      const id = ++calls;
      for (let i = 0; i < bytes.length; i += STEP) droid.chunk(id, base64(bytes.subarray(i, i + STEP)));
      return call("write", { u: f.u, data: id });
    },
  } : {
    async stat(f) {
      if (f.file) return { ms: f.file.lastModified, size: f.file.size };
      const x = await f.h.getFile();
      return { ms: x.lastModified, size: x.size };
    },
    async read(f) {
      if (!f.file && !f.h) throw new Error("This browser can't read the file again. Open it once more.");
      if (f.h) await need(f.h, "read");
      const x = f.file || await f.h.getFile();
      return { ms: x.lastModified, size: x.size, bytes: new Uint8Array(await x.arrayBuffer()) };
    },
    async write(f, bytes) {
      const w = await f.h.createWritable();
      await w.write(bytes);
      await w.close();
      return disk.stat(f);
    },
  };

  const same = (a, b) => a && b && a.ms === b.ms && a.size === b.size;
  const digest = async (bytes) => window.crypto?.subtle
    ? base64(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))) : null;
  /** Remembers the version the editor gets to know: seen is what it was told, real what the storage says. */
  const know = async (path, s, bytes) => {
    const f = files.get(path);
    if (!f?.h && !f?.u) return;
    f.seen = f.real = { ms: s.ms, size: s.size };
    f.hash = await digest(bytes);
    put("files", path, f).catch(() => {});
  };
  /** The current version. Android corrects times some seconds after writing, and sync programs
   *  touch files, so a new time with the same content still counts as the version seen. */
  const version = async (path, f) => {
    const now = await disk.stat(f);
    if (!f.hash || same(now, f.seen)) return now;
    if (same(now, f.real)) return f.seen;
    if (now.size !== f.seen.size) return now;
    const r = await disk.read(f);
    if (await digest(r.bytes) !== f.hash) return now;
    f.real = { ms: r.ms, size: r.size };
    put("files", path, f).catch(() => {});
    return f.seen;
  };

  const opened = async (entry, name) => {
    const r = await disk.read(entry);
    const path = await add(entry, name);
    await know(path, r, r.bytes);
    h.push({ t: "open", path, ...r });
  };
  h.open = guard(async () => {
    if (droid) {
      for (const f of await call("open", {})) await opened({ u: f.u }, f.name);
    } else if (window.showOpenFilePicker) {
      for (const x of await showOpenFilePicker({ multiple: true })) await opened({ h: x }, x.name);
    } else {
      const i = Object.assign(document.createElement("input"), { type: "file", multiple: true });
      i.onchange = guard(async () => { for (const x of i.files) await opened({ file: x }, x.name); });
      i.click();
    }
  });
  h.openPath = guard(async (path) => {
    const f = files.get(path);
    if (!f) throw new Error("The file is no longer available. Open it again.");
    const r = await disk.read(f);
    remember(path, f);
    await know(path, r, r.bytes);
    h.push({ t: "open", path, ...r });
  });
  h.read = async (path, tag) => {
    try {
      const r = await disk.read(files.get(path) || {});
      if (tag === "reload") await know(path, r, r.bytes);
      h.push({ t: "read", path, tag, ...r });
    } catch (e) {
      // A search has to get an answer for every file.
      if (tag !== "reload") h.push({ t: "read", path, tag, ms: 0, size: 0, bytes: new Uint8Array() });
      else fail(explain(e));
    }
  };
  h.check = async (paths) => {
    for (const path of paths) {
      const f = files.get(path);
      try {
        if (!f || f.file || !(f.u || f.h && await allowed(f.h, "read", false))) continue;
        h.push({ t: "version", path, ...await version(path, f) });
      } catch { /* unplugged or deleted; saving will tell */ }
    }
  };
  const download = (uid, name, bytes) => {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
    const path = `${fresh("f")}/${name}`;
    files.set(path, {});
    h.push({ t: "saved", uid, path, ms: 0, size: bytes.length, download: 1 });
  };
  h.save = guard(async (uid, path, bytes, force, ms, size) => {
    const f = files.get(path);
    if (!f || !(f.u || f.h?.createWritable)) return download(uid, path.split("/").pop(), bytes);
    if (f.h) await need(f.h, "readwrite");
    if (!force) {
      const now = await version(path, f);
      if (!same(now, { ms, size })) return h.push({ t: "conflict", uid, path, ...now });
    }
    const s = await disk.write(f, bytes);
    await know(path, s, bytes);
    h.push({ t: "saved", uid, path, ...s });
  }, (uid) => uid);
  h.saveAs = guard(async (uid, name, bytes) => {
    let entry;
    if (droid) {
      const f = await call("saveAs", { name });
      [entry, name] = [{ u: f.u }, f.name];
    } else if (window.showSaveFilePicker) {
      const x = await showSaveFilePicker({ suggestedName: name });
      [entry, name] = [{ h: x }, x.name];
    } else {
      return download(uid, name, bytes);
    }
    const s = await disk.write(entry, bytes);
    const path = await add(entry, name);
    await know(path, s, bytes);
    h.push({ t: "saved", uid, path, ...s });
  }, (uid) => uid);

  // ---- folders ----
  const MAX = 5000;
  const SKIP = new Set([".git", "node_modules", "target"]);
  h.canFolder = () => !!droid || !!window.showDirectoryPicker;
  const list = async () => {
    const out = [];
    if (droid) {
      for (const e of await call("list", { u: folder.u, max: MAX })) {
        const path = `${folder.path}/${e.p}`;
        files.set(path, { ...files.get(path), u: e.u, dir: e.d });
        out.push(e.d ? e.p + "/" : e.p);
      }
    } else {
      const todo = [[folder.h, ""]];
      files.set(folder.path, { h: folder.h, dir: true });
      while (todo.length && out.length < MAX) {
        const [dir, at] = todo.shift();
        for await (const x of dir.values()) {
          if (out.length >= MAX) break;
          const p = at + x.name;
          const path = `${folder.path}/${p}`;
          files.set(path, { ...files.get(path), h: x, dir: x.kind === "directory" });
          out.push(x.kind === "directory" ? p + "/" : p);
          if (x.kind === "directory" && !SKIP.has(x.name)) todo.push([x, p + "/"]);
        }
      }
    }
    h.push({ t: "folder", path: folder.path, list: out, cut: out.length >= MAX ? 1 : 0 });
  };
  h.pickFolder = guard(async () => {
    const f = droid ? await call("folder", {}) : await showDirectoryPicker();
    folder = { path: `${fresh("d")}/${f.name}`, ...(droid ? { u: f.u } : { h: f }) };
    await put("kv", "folder", folder);
    await list();
  });
  h.reconnect = guard(async (path, ask) => {
    if (folder?.path !== path) return;
    if (folder.u || await allowed(folder.h, "read", ask)) await list();
  });
  h.create = guard(async (dir, name, isFolder) => {
    const at = dir === folder.path ? { ...folder, dir: true } : files.get(dir);
    let path = `${dir}/${name}`;
    if (droid) {
      const f = await call("create", { u: at.u, name, folder: isFolder });
      path = `${dir}/${f.name}`;
      files.set(path, { u: f.u });
    } else {
      await need(at.h, "readwrite");
      files.set(path, { h: await (isFolder ? at.h.getDirectoryHandle(name, { create: true }) : at.h.getFileHandle(name, { create: true })) });
    }
    await list();
    if (!isFolder) await h.openPath(path);
  });

  // Files dropped onto the page.
  addEventListener("dragover", (e) => e.preventDefault());
  addEventListener("drop", guard(async (e) => {
    e.preventDefault();
    e.stopImmediatePropagation();
    const items = [...e.dataTransfer.items].filter((i) => i.kind === "file");
    // The data is only readable during the event, so ask for everything first.
    const got = items.map((i) => [i.getAsFile(), i.getAsFileSystemHandle?.()]);
    for (const [file, handle] of got) {
      const x = await handle;
      if (x?.kind === "directory") {
        folder = { path: `${fresh("d")}/${x.name}`, h: x };
        await put("kv", "folder", folder);
        await list();
      } else if (x || file) await opened(x ? { h: x } : { file }, (x || file).name);
    }
  }), true);
  // Files opened with the installed web app.
  window.launchQueue?.setConsumer(guard(async (p) => { for (const x of p.files) await opened({ h: x }, x.name); }));

  // ---- the rest ----
  h.paste = guard(async () => {
    const text = droid ? await call("paste", {}) : await navigator.clipboard.readText();
    h.push({ t: "paste", text: text.replaceAll("\r\n", "\n") });
  });
  h.leave = () => droid && call("leave", {});
  h.dark = (on) => {
    document.documentElement.style.background = document.body.style.background = on ? "#23272e" : "#f2f4f6";
    if (droid) call("dark", { on });
  };

  // ---- Android bridge ----
  let calls = 0;
  const waiting = new Map();
  const call = (what, args) => new Promise((ok, no) => {
    waiting.set(++calls, [ok, no]);
    droid.call(calls, what, JSON.stringify(args));
  });
  const base64 = (b) => {
    let s = "";
    for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192));
    return btoa(s);
  };
  h.answer = (id, value, error) => {
    const [ok, no] = waiting.get(id) || [];
    waiting.delete(id);
    if (error === "cancelled") no?.(new DOMException("", "AbortError"));
    else if (error) no?.(new Error(error));
    else ok?.(value);
  };
  h.incoming = guard(async (list) => { for (const f of list) await opened({ u: f.u }, f.name); });
  if (droid) navigator.clipboard.writeText = (text) => call("copy", { text });
  return h;
})();
window.host = host;

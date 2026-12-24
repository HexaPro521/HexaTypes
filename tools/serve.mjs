// Minimal local web server for trying out the website.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, resolve, sep } from "node:path";
const root = resolve(process.argv[2] ?? "dist/web");
const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".webmanifest": "application/manifest+json" };
createServer(async (q, r) => {
  const path = decodeURIComponent(new URL(q.url, "http://x").pathname);
  const file = resolve(root, "." + (path.endsWith("/") ? path + "index.html" : path));
  try {
    if (!file.startsWith(root + sep)) throw 0;
    const body = await readFile(file);
    r.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" }).end(body);
  } catch { r.writeHead(404).end("Not found"); }
}).listen(+(process.argv[3] ?? 8080), "127.0.0.1", () => console.log("http://localhost:" + (process.argv[3] ?? 8080)));

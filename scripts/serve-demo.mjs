#!/usr/bin/env node
// Serves demo/ (the speed test, bench.html) with the cross-origin isolation headers the threads build needs (COOP / COEP).
//   node scripts/serve-demo.mjs [port]      -> http://localhost:8080/bench.html
import { createServer } from "node:http";
import { readFile, stat } from "node:fs/promises";
import { extname, join, normalize, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "demo");
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm", ".json": "application/json", ".jpg": "image/jpeg", ".png": "image/png", ".css": "text/css", ".ts": "text/plain" };

export function serve(port = 8080, onPost) {
  const server = createServer(async (req, res) => {
    const headers = { "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp", "Cache-Control": "no-store" };
    if (req.method === "POST" && onPost) {
      let body = ""; for await (const c of req) body += c;
      res.writeHead(204, headers).end(); onPost(req.url, body); return;
    }
    let path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
    let file = join(root, path);
    try { if ((await stat(file)).isDirectory()) file = join(file, "index.html"); const data = await readFile(file);
      res.writeHead(200, { ...headers, "Content-Type": types[extname(file)] || "application/octet-stream" }).end(data);
    } catch { res.writeHead(404, headers).end("not found"); }
  });
  return new Promise((r) => server.listen(port, "127.0.0.1", () => r(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const port = Number(process.argv[2]) || 8080;
  await serve(port);
  console.log(`http://localhost:${port}/bench.html`);
}

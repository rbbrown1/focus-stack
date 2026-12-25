#!/usr/bin/env node
// Speed test, native vs WebAssembly, on the same synthetic bracket (docs/wasm.md). Needs `nix develop .#wasm` and
// scripts/build-wasm.sh plain simd threads first.
//   node scripts/wasm-bench.mjs [configs...]     config = WxH:N:method, e.g. 4000x3000:8:pmax (default: the doc's set)
// Prints a JSON line per run: native (all cores and 1 thread) and the plain, simd and threads builds in headless Chromium.
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { serve } from "./serve-demo.mjs";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const crate = join(repo, "crates/focus-stack-wasm");
const configs = (process.argv.slice(2).length ? process.argv.slice(2) : ["4000x3000:8:pmax", "4000x3000:15:pmax", "6000x4000:8:pmax", "6000x4000:15:pmax", "4000x3000:8:hybrid"])
  .map((c) => { const [s, n, method] = c.split(":"); const [w, h] = s.split("x").map(Number); return { w, h, n: Number(n), method: method || "pmax" }; });
const variants = (process.env.VARIANTS || "native,native1,plain,simd,threads").split(",");
const port = 8800 + Math.floor(Math.random() * 100);

let pending, child;
for (const s of ["SIGINT", "SIGTERM"]) process.on(s, () => { child && child.kill("SIGKILL"); process.exit(1); });
const server = await serve(port, (url, body) => pending && pending(JSON.parse(body)));

function browser(c, variant) {
  const profile = mkdtempSync(join(tmpdir(), "fs-bench-"));
  const url = `http://localhost:${port}/bench.html?report=1&variant=${variant}&w=${c.w}&h=${c.h}&n=${c.n}&method=${c.method}`;
  const p = child = spawn(process.env.CHROMIUM || "chromium", ["--headless=new", "--no-first-run", "--disable-gpu", `--user-data-dir=${profile}`, url], { stdio: "ignore" });
  return new Promise((resolve) => {
    const done = (r) => { pending = null; clearTimeout(t); p.kill("SIGKILL"); setTimeout(() => rmSync(profile, { recursive: true, force: true }), 500); resolve(r); };
    const t = setTimeout(() => done({ ok: false, error: "timeout" }), 30 * 60e3);
    pending = done;
    p.on("exit", () => pending === done && done({ ok: false, error: "browser exited" }));
  });
}

function native(c, threads) {
  const env = { ...process.env, ...(threads ? { RAYON_NUM_THREADS: String(threads) } : {}) };
  const out = execFileSync("cargo", ["run", "-q", "--release", "--example", "bench", "--", c.w, c.h, c.n, c.method].map(String), { cwd: crate, env, encoding: "utf8" });
  return { ok: true, ...JSON.parse(out.trim().split("\n").pop()) };
}

for (const c of configs) {
  for (const v of variants) {
    const r = v === "native" ? native(c) : v === "native1" ? native(c, 1) : await browser(c, v);
    const mem = r.peak_mb ?? (r.memory ? Math.round(r.memory / 2 ** 20) : undefined);
    console.log(JSON.stringify({ variant: v, size: `${c.w}x${c.h}`, n: c.n, method: c.method, ok: r.ok, s: r.ms ? +(r.ms / 1000).toFixed(2) : undefined, mem_mb: mem, threads: r.threads, isolated: r.isolated, error: r.error }));
  }
}
server.close();

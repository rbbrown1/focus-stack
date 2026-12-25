#!/usr/bin/env node
// Inline the wasm-bindgen glue and the gzipped, base64 module into the demo page template (scripts/build-demo.sh).
//   node scripts/inline-demo.mjs GLUE.js MODULE.wasm TEMPLATE.html OUT.html VERSION LICENSE CRATES.txt
import { readFileSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { createHash } from "node:crypto";

const [glueFile, wasmFile, template, outFile, version, licenseFile, cratesFile] = process.argv.slice(2);
if (!cratesFile) { console.error("usage: inline-demo.mjs GLUE.js MODULE.wasm TEMPLATE.html OUT.html VERSION LICENSE CRATES.txt"); process.exit(2); }
const license = readFileSync(licenseFile, "utf8").trim().split("\n").map((l) => ("  " + l).trimEnd()).join("\n");
const crates = readFileSync(cratesFile, "utf8").trim().split("\n").join(", ").replace(/(.{1,110})(, |$)/g, "$1$2\n  ").split("\n").map((l) => l.trimEnd()).join("\n").trim();
const glue = readFileSync(glueFile, "utf8");
const wasm = readFileSync(wasmFile);
if (/<\/script/i.test(glue)) throw new Error("the glue contains </script");
for (const bad of ["/home/", "/Users/", "C:\\"]) if (wasm.includes(bad)) throw new Error(`the module contains a build path (${bad})`);
const b64 = gzipSync(wasm, { level: 9 }).toString("base64");
let html = readFileSync(template, "utf8");
for (const [k, v] of [["/*__GLUE__*/", glue.trim()], ['"__WASM__"', JSON.stringify(b64)], ["__VERSION__", version], ["__LICENSE__", license], ["__CRATES__", crates]]) {
  if (!html.includes(k)) throw new Error(`template has no ${k}`);
  html = html.split(k).join(v);
}
writeFileSync(outFile, html);
const kb = (n) => `${Math.round(n / 1024)} KB`;
console.log(`${outFile}: ${kb(html.length)} (module ${kb(wasm.length)}, gzipped ${kb(b64.length * 3 / 4)}), sha256 ${createHash("sha256").update(html).digest("hex").slice(0, 16)}`);

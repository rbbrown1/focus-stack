// The speed test's worker (bench.html): loads one of the scripts/build-wasm.sh builds and stacks a synthetic bracket.
// Messages in:  {type: "init", variant}                 -> {type: "ready", build, threads}
//               {type: "bench", w, h, n, method, align}  -> {type: "progress", done, total, pass}, then {type: "bench", ms, memory, ...}
//               any failure                              -> {type: "error", message}
let mod;

async function init(variant) {
  mod = await import(`./pkg/${variant}/focus_stack_wasm.js`);
  await mod.default();
  if (variant === "threads") await mod.initThreadPool(navigator.hardwareConcurrency || 4);
  return { type: "ready", build: mod.build(), threads: mod.threads() };
}

// A synthetic bracket made in the module (not timed), the same calls as stacking photos.
function bench({ w, h, n, method, align }) {
  const o = new mod.StackOptions(); o.method = method; o.align = align || "ecc";
  const st = new mod.Stack(w, h, o);
  let busy = 0, pass = 1;
  for (;;) {
    for (let k = 0; k < n; k++) {
      const f = mod.synthFrame(w, h, k, n);
      const t = performance.now(); st.addRgba(f); busy += performance.now() - t;
      postMessage({ type: "progress", done: k + 1, total: n, pass });
    }
    const t = performance.now(); const again = st.endPass(); busy += performance.now() - t;
    if (!again) break;
    pass++;
  }
  const t = performance.now(); st.finish(); busy += performance.now() - t;
  st.free();
  return { type: "bench", w, h, n, method, build: mod.build(), threads: mod.threads(), ms: busy, memory: mod.memoryBytes() };
}

onmessage = async ({ data }) => {
  try {
    if (data.type === "init") postMessage(await init(data.variant));
    else if (data.type === "bench") postMessage(bench(data));
  } catch (e) {
    // out of memory aborts the module (a Rust panic is a trap: "unreachable")
    const m = String((e && e.message) || e);
    postMessage({ type: "error", message: /unreachable|memory/i.test(m) ? "out of memory" : m });
  }
};

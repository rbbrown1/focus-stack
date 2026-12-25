// The speed test (bench.html): picks the fastest build this browser can run and starts it in a worker.
//   threads: SIMD + a thread per core; needs a cross-origin isolated page (COOP/COEP headers: scripts/serve-demo.mjs)
//   simd:    one thread, SIMD
//   plain:   one thread (browsers without wasm SIMD)
const simdProbe = new Uint8Array([0,97,115,109,1,0,0,0,1,5,1,96,0,1,123,3,2,1,0,10,10,1,8,0,65,0,253,15,253,98,11]);

export function bestVariant() {
  if (!WebAssembly.validate(simdProbe)) return "plain";
  return globalThis.crossOriginIsolated && typeof SharedArrayBuffer !== "undefined" ? "threads" : "simd";
}

export async function startEngine(variant = bestVariant()) {
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
  const ready = await call(worker, { type: "init", variant });
  return { worker, variant, ...ready };
}

// One request; `onProgress` sees the progress messages, the promise the final one.
export function call(worker, msg, onProgress) {
  return new Promise((resolve, reject) => {
    worker.onmessage = ({ data }) => {
      if (data.type === "progress") onProgress && onProgress(data);
      else if (data.type === "error") reject(new Error(data.message));
      else resolve(data);
    };
    worker.onerror = (e) => reject(new Error(e.message || "worker failed"));
    worker.postMessage(msg);
  });
}

"""Drive demo/focus-stack.html from file:// in headless browsers (scripts/test-demo.sh sets up the frames)."""
import math, os, sys, time
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright

page_file, out = sys.argv[1], sys.argv[2]
url = "file://" + page_file
frames = sorted(os.path.join(out, "frames", f) for f in os.listdir(os.path.join(out, "frames")))
browsers = os.environ.get("BROWSERS", "chromium firefox webkit").split()


def load8(p):
    a = np.asarray(Image.open(p))
    if a.dtype == np.uint16 or a.dtype == np.int32 or a.max() > 255:
        a = np.round(a.astype(np.float64) / 257.0)
    return a[..., :3].astype(np.float64)


def compare(a, b):
    d = np.abs(a - b)
    mse = float((d**2).mean())
    return {"mean": float(d.mean()), "max": float(d.max()), "psnr": 99.0 if mse == 0 else 10 * math.log10(255**2 / mse)}


def start(page, fmt):
    page.goto("about:blank")
    page.goto(url + ("#png" if fmt == "png" else ""))
    page.wait_for_function("document.getElementById('engine').textContent.startsWith('WebAssembly')", timeout=60000)


def run(page, name, method, fmt, files=None):
    start(page, fmt)
    if files:
        page.set_input_files("#input", files)
    else:
        page.click("#sample")
    page.select_option("#method", method)
    t = time.time()
    page.click("#go")
    page.wait_for_function(
        "document.getElementById('result').style.display === 'block' || document.getElementById('status').textContent.startsWith('Failed')",
        timeout=600000,
    )
    secs = time.time() - t
    if page.inner_text("#status").startswith("Failed"):
        raise RuntimeError(page.inner_text("#status"))
    with page.expect_download() as dl:
        page.click("#save")
    path = os.path.join(out, f"{name}-{method}-{'files' if files else 'sample'}.{fmt}")
    dl.value.save_as(path)
    return path, secs, page.inner_text("#status")


ok = True
with sync_playwright() as p:
    for name in browsers:
        exe = os.environ.get(name.upper() + "_PATH")
        b = getattr(p, name).launch(**({"executable_path": exe} if exe else {}))
        page = b.new_page(viewport={"width": 900, "height": 1100}, accept_downloads=True)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("requestfailed", lambda r: errors.append("request " + r.url[:80]))
        page.on("request", lambda r: r.url.startswith(("http:", "https:")) and errors.append("network " + r.url))
        print(f"== {name} {b.version}")
        runs = [("pmax", "png", frames), ("hybrid", "png", frames), ("pmax", "png", None), ("pmax", "jpg", frames)]
        for method, fmt, files in runs:
            path, secs, status = run(page, name, method, fmt, files)
            r = compare(load8(path), load8(os.path.join(out, f"cli-{method}.png")))
            # (mean, max, PSNR) limits. Files: the same frames through the same code. Sample: frames made in wasm
            # (its own sin / exp). JPEG adds its own error.
            lim = {"png": (0.05, 2, 60), "jpg": (2.0, 64, 38)}[fmt] if files else (0.1, 4, 55)
            good = r["mean"] <= lim[0] and r["max"] <= lim[1] and r["psnr"] >= lim[2]
            ok &= good
            print(f"  {method:6} {'files ' if files else 'sample'} {fmt}: {secs:5.1f} s  vs CLI mean {r['mean']:.3f}  max {r['max']:.0f}  "
                  f"PSNR {r['psnr']:.1f} dB  [{status}]  {'ok' if good else 'FAIL'}")
        page.screenshot(path=os.path.join(out, f"{name}.png"), full_page=True)
        # a failure (frames of different sizes) is reported, and the next stack still works (a fresh module)
        start(page, "png")
        odd = sorted(os.path.join(out, "odd", f) for f in os.listdir(os.path.join(out, "odd")))
        page.set_input_files("#input", odd)
        page.click("#go")
        page.wait_for_function("document.getElementById('status').textContent.startsWith('Failed')", timeout=60000)
        msg = page.inner_text("#status")
        page.wait_for_function("!document.getElementById('go').disabled", timeout=60000)
        page.set_input_files("#input", frames)
        page.click("#go")
        page.wait_for_selector("#result", state="visible", timeout=600000)
        good = "the first photo is" in msg
        ok &= good
        print(f"  error path: [{msg}], then [{page.inner_text('#status')}]  {'ok' if good else 'FAIL'}")
        if errors:
            ok = False
            print("  errors:", errors)
        b.close()
print("all ok" if ok else "FAILED")
sys.exit(0 if ok else 1)

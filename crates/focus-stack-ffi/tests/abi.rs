//! The C ABI end to end (called as Rust), and the header's constants against the Rust ones.
use focus_stack_ffi::*;
use std::ffi::CStr;

#[test]
fn header_matches() {
    let h = include_str!("../include/focus_stack.h");
    for (name, v) in [
        ("FS_OK", FS_OK),
        ("FS_AGAIN", FS_AGAIN),
        ("FS_ERR_ARGUMENT", FS_ERR_ARGUMENT),
        ("FS_ERR_SIZE", FS_ERR_SIZE),
        ("FS_ERR_ORDER", FS_ERR_ORDER),
        ("FS_ERR_FRAMES", FS_ERR_FRAMES),
        ("FS_ERR_INTERNAL", FS_ERR_INTERNAL),
        ("FS_METHOD_PMAX", 0),
        ("FS_METHOD_DMAP", 1),
        ("FS_METHOD_HYBRID", 2),
        ("FS_METHOD_HL", 3),
        ("FS_ALIGN_NONE", 0),
        ("FS_ALIGN_SHIFT", 1),
        ("FS_ALIGN_ECC", 2),
        ("FS_PIXEL_RGBA8", FS_PIXEL_RGBA8 as i32),
        ("FS_PIXEL_BGRA8", FS_PIXEL_BGRA8 as i32),
        ("FS_PIXEL_RGB8", FS_PIXEL_RGB8 as i32),
        ("FS_PIXEL_RGBA16", FS_PIXEL_RGBA16 as i32),
        ("FS_PIXEL_RGB16", FS_PIXEL_RGB16 as i32),
    ] {
        assert!(h.contains(&format!("{name} = {v}")), "{name} = {v} not in the header");
    }
    // FSOptions: field order and types as in the header
    let fields = "uint32_t method; uint32_t levels; float power; float blur; float hl_threshold; uint32_t hl_rim; uint32_t align; uint32_t align_width; uint32_t srgb;";
    let s = h.split("typedef struct {").nth(1).unwrap().split("} FSOptions;").next().unwrap();
    let got: Vec<String> =
        s.lines().map(|l| l.split("/*").next().unwrap().trim().to_string()).filter(|l| !l.is_empty()).collect();
    assert_eq!(got.join(" "), fields);
    assert_eq!(fs_options_size(), 36);
    for f in [
        "fs_options_default",
        "fs_options_size",
        "fs_version",
        "fs_begin",
        "fs_add_frame",
        "fs_end_pass",
        "fs_finish",
        "fs_last_error",
        "fs_free",
    ] {
        assert!(h.contains(&format!("{f}(")), "{f}");
    }
}

/// A small bracket in BGRA: left part sharp in frame 0, right part sharp in frame 1, a flat gap between (so Hl sees two
/// separate highlights, not one).
fn frames(w: usize, h: usize, stride: usize) -> Vec<Vec<u8>> {
    (0..2)
        .map(|k| {
            let mut b = vec![0u8; stride * h];
            for y in 0..h {
                for x in 0..w {
                    let sharp = if k == 0 { x + 10 < w / 2 } else { x >= w / 2 + 10 };
                    let v = if sharp { if (x / 2 + y / 2) % 2 == 0 { 230 } else { 30 } } else { 130 };
                    b[y * stride + 4 * x..y * stride + 4 * x + 4].copy_from_slice(&[v, v, v, 255]);
                }
            }
            b
        })
        .collect()
}

#[test]
fn stack_through_the_c_abi() {
    unsafe {
        let (w, h, stride) = (96usize, 64usize, 96 * 4 + 16);
        let fr = frames(w, h, stride);
        for method in 0..4u32 {
            let mut o = std::mem::zeroed::<FSOptions>();
            fs_options_default(&mut o);
            o.method = method;
            o.align = 0;
            let s = fs_begin(w as u32, h as u32, &o);
            assert!(!s.is_null());
            loop {
                for f in &fr {
                    assert_eq!(fs_add_frame(s, f.as_ptr(), stride, 1), FS_OK);
                }
                match fs_end_pass(s) {
                    FS_AGAIN => continue,
                    FS_OK => break,
                    e => panic!("end_pass {e}"),
                }
            }
            let mut out = vec![0u8; stride * h];
            assert_eq!(fs_finish(s, out.as_mut_ptr(), stride, 1), FS_OK, "{:?}", CStr::from_ptr(fs_last_error(s)));
            // both halves keep their checkerboard
            let px = |x: usize, y: usize| out[y * stride + 4 * x] as i32;
            let contrast = |x0: usize| (8..56).map(|y| (px(x0, y) - px(x0 + 2, y)).abs()).sum::<i32>() / 48;
            assert!(
                contrast(20) > 120 && contrast(70) > 120,
                "method {method}: contrast {} {}",
                contrast(20),
                contrast(70)
            );
            assert_eq!(out[3], 255);
            assert_eq!(fs_finish(s, out.as_mut_ptr(), stride, 1), FS_ERR_ORDER);
            fs_free(s);
        }
    }
}

#[test]
fn errors_through_the_c_abi() {
    unsafe {
        assert!(fs_begin(0, 10, std::ptr::null()).is_null());
        let mut o = std::mem::zeroed::<FSOptions>();
        fs_options_default(&mut o);
        o.method = 9;
        assert!(fs_begin(10, 10, &o).is_null());
        let s = fs_begin(10, 10, std::ptr::null());
        let buf = vec![0u8; 400];
        assert_eq!(fs_add_frame(s, buf.as_ptr(), 39, 0), FS_ERR_ARGUMENT);
        assert_eq!(fs_add_frame(s, buf.as_ptr(), 40, 7), FS_ERR_ARGUMENT);
        assert!(!CStr::from_ptr(fs_last_error(s)).to_bytes().is_empty());
        assert_eq!(fs_end_pass(s), FS_ERR_ORDER);
        assert_eq!(fs_add_frame(s, buf.as_ptr(), 40, 0), FS_OK);
        assert!(CStr::from_ptr(fs_last_error(s)).to_bytes().is_empty());
        fs_free(s);
        assert_eq!(fs_add_frame(std::ptr::null_mut(), buf.as_ptr(), 40, 0), FS_ERR_ARGUMENT);
        assert_eq!(CStr::from_ptr(fs_version()).to_str().unwrap(), env!("CARGO_PKG_VERSION"));
    }
}

/// Run a whole stack through the C ABI: `add` gives each frame, `finish` reads the result.
unsafe fn c_stack(w: usize, h: usize, method: u32, n: usize, add: impl Fn(*mut FSStack, usize) -> i32) -> *mut FSStack {
    unsafe {
        let mut o = std::mem::zeroed::<FSOptions>();
        fs_options_default(&mut o);
        o.method = method;
        let s = fs_begin(w as u32, h as u32, &o);
        assert!(!s.is_null());
        loop {
            for k in 0..n {
                assert_eq!(add(s, k), FS_OK, "{:?}", CStr::from_ptr(fs_last_error(s)));
            }
            match fs_end_pass(s) {
                FS_AGAIN => continue,
                FS_OK => break,
                e => panic!("end_pass {e}"),
            }
        }
        s
    }
}

/// 16-bit frames in (RGBA16, native-endian u16, byte stride) and out (RGBA16 and RGB16): the same picture as the 8-bit
/// path given the same frames widened (x 257), to within one 8-bit level.
#[test]
fn sixteen_bit_through_the_c_abi() {
    unsafe {
        let (w, h, stride8) = (96usize, 64usize, 96 * 4 + 16);
        let stride16 = w * 8 + 24; // bytes
        let fr = frames(w, h, stride8);
        // RGBA16 copies of the BGRA frames (grey, so the channel order does not matter), alpha left 0 (ignored)
        let fr16: Vec<Vec<u16>> = fr
            .iter()
            .map(|b| {
                let mut v = vec![0u16; stride16 / 2 * h];
                for y in 0..h {
                    for x in 0..w {
                        for c in 0..3 {
                            v[y * stride16 / 2 + 4 * x + c] = b[y * stride8 + 4 * x + c] as u16 * 257;
                        }
                    }
                }
                v
            })
            .collect();
        for method in 0..4u32 {
            let s8 = c_stack(w, h, method, 2, |s, k| fs_add_frame(s, fr[k].as_ptr(), stride8, FS_PIXEL_BGRA8));
            let mut out8 = vec![0u8; stride8 * h];
            assert_eq!(fs_finish(s8, out8.as_mut_ptr(), stride8, FS_PIXEL_BGRA8), FS_OK);
            fs_free(s8);
            for (fmt, spp) in [(FS_PIXEL_RGBA16, 4usize), (FS_PIXEL_RGB16, 3)] {
                let s = c_stack(w, h, method, 2, |s, k| {
                    fs_add_frame(s, fr16[k].as_ptr() as *const u8, stride16, FS_PIXEL_RGBA16)
                });
                let mut out = vec![0u16; stride16 / 2 * h];
                assert_eq!(fs_finish(s, out.as_mut_ptr() as *mut u8, stride16, fmt), FS_OK);
                fs_free(s);
                let mut worst = 0f32;
                for y in 0..h {
                    for x in 0..w {
                        let p = &out[y * stride16 / 2 + spp * x..][..spp];
                        if spp == 4 {
                            assert_eq!(p[3], 65535);
                        }
                        let v8 = out8[y * stride8 + 4 * x] as i32;
                        worst = worst.max((p[0] as f32 / 257.0 - v8 as f32).abs());
                    }
                }
                assert!(worst <= 1.0, "method {method} format {fmt}: {worst} 8-bit levels from the 8-bit stack");
            }
        }
    }
}

/// One RGB16 frame in, RGB16 out: every sample back to within one 16-bit level (rows padded, stride in bytes).
#[test]
fn sixteen_bit_round_trip_through_the_c_abi() {
    unsafe {
        let (w, h) = (37usize, 11usize);
        let stride = w * 6 + 10;
        let buf: Vec<u16> = (0..stride / 2 * h).map(|i| (i * 7919 % 65536) as u16).collect();
        let s = c_stack(w, h, 0, 1, |s, _| fs_add_frame(s, buf.as_ptr() as *const u8, stride, FS_PIXEL_RGB16));
        let mut out = vec![0u16; stride / 2 * h];
        assert_eq!(fs_finish(s, out.as_mut_ptr() as *mut u8, stride, FS_PIXEL_RGB16), FS_OK);
        fs_free(s);
        for y in 0..h {
            for i in 0..w * 3 {
                let (a, b) = (buf[y * stride / 2 + i] as i32, out[y * stride / 2 + i] as i32);
                assert!((a - b).abs() <= 1, "({i}, {y}): {a} -> {b}");
            }
            assert_eq!(out[y * stride / 2 + w * 3], 0, "the padding is left alone");
        }
        // errors: unknown format, stride too small, odd stride, odd address
        let s = fs_begin(w as u32, h as u32, std::ptr::null());
        let p = buf.as_ptr() as *const u8;
        assert_eq!(fs_add_frame(s, p, stride, 5), FS_ERR_ARGUMENT);
        assert_eq!(fs_add_frame(s, p, w * 6 - 2, FS_PIXEL_RGB16), FS_ERR_ARGUMENT);
        assert_eq!(fs_add_frame(s, p, w * 6 + 1, FS_PIXEL_RGB16), FS_ERR_ARGUMENT);
        assert_eq!(fs_add_frame(s, p.add(1), stride - 2, FS_PIXEL_RGB16), FS_ERR_ARGUMENT);
        assert!(CStr::from_ptr(fs_last_error(s)).to_str().unwrap().contains("even"));
        assert_eq!(fs_add_frame(s, p, stride, FS_PIXEL_RGB16), FS_OK);
        fs_free(s);
    }
}

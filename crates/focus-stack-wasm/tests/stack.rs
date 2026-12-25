use focus_stack::Options;
use focus_stack_wasm::{parse_method, stack_rgba, synth};

/// Each method stacks the synthetic bracket to an image of the right size that keeps more fine detail than any slice.
#[test]
fn synthetic_bracket_stacks_sharper() {
    let (w, h, n) = (320, 240, 5);
    let frames: Vec<Vec<u8>> = (0..n).map(|k| synth::frame(w, h, k, n)).collect();
    let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
    // detail: mean absolute horizontal step of the green channel, away from the edges
    let detail = |p: &[u8]| {
        let mut s = 0u64;
        for y in 20..h - 20 {
            for x in 20..w - 21 {
                s += (p[(y * w + x) * 4 + 1] as i64 - p[(y * w + x + 1) * 4 + 1] as i64).unsigned_abs();
            }
        }
        s
    };
    let best = refs.iter().map(|f| detail(f)).max().unwrap();
    for m in ["pmax", "hybrid", "dmap", "hl"] {
        let out = stack_rgba(&refs, w, h, Options { method: parse_method(m).unwrap(), ..Default::default() }).unwrap();
        assert_eq!(out.len(), w * h * 4);
        assert!(detail(&out) > best, "{m}: {} <= {best}", detail(&out));
    }
}

/// The demo's sample (synthetic marbles on tilted graph paper) stacks to something sharper than any of its slices.
#[test]
fn sample_scene_stacks_sharper() {
    let (w, h, n) = (360, 240, 5);
    let s = focus_stack_wasm::Sample::new(w as u32, h as u32);
    let frames: Vec<Vec<u8>> = (0..n).map(|k| s.frame(k as u32, n as u32)).collect();
    let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
    let detail = |p: &[u8]| {
        let mut s = 0u64;
        for y in 10..h - 10 {
            for x in 10..w - 11 {
                s += (p[(y * w + x) * 4 + 1] as i64 - p[(y * w + x + 1) * 4 + 1] as i64).unsigned_abs();
            }
        }
        s
    };
    let best = refs.iter().map(|f| detail(f)).max().unwrap();
    let out = stack_rgba(&refs, w, h, Options::default()).unwrap();
    assert!(detail(&out) > best, "{} <= {best}", detail(&out));
}

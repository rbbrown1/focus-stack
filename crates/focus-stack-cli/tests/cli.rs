//! Smoke test of the focus-stack command on synthetic brackets written as PNG / JPEG / 16-bit TIFF.
#[path = "../../focus-stack/tests/common/mod.rs"]
mod common;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_focus-stack"))
}
fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Write a bracket of n slices (sRGB-encoded) as files with extension `ext`, 8 or 16 bit; each slice drifts a little.
fn write_bracket(d: &Path, w: usize, h: usize, n: usize, ext: &str, deep: bool) -> Vec<PathBuf> {
    common::bracket(w, h, n, 77)
        .iter()
        .enumerate()
        .map(|(k, f)| {
            let f = common::moved(f, 1.0 + 0.002 * k as f64, 0.8 * k as f64, -0.5 * k as f64);
            let p = d.join(format!("slice{k}.{ext}"));
            if deep {
                let v: Vec<u16> =
                    f.px.iter()
                        .flat_map(|q| q.map(|c| (focus_stack::linear_to_srgb(c) * 65535.0 + 0.5) as u16))
                        .collect();
                image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(w as u32, h as u32, v).unwrap().save(&p).unwrap();
            } else {
                let mut b = vec![0u8; w * h * 3];
                f.to_u8(&mut b, w * 3, focus_stack::PixelFormat::Rgb8, true);
                image::RgbImage::from_raw(w as u32, h as u32, b).unwrap().save(&p).unwrap();
            }
            p
        })
        .collect()
}

#[test]
fn stacks_png_jpeg_and_tiff() {
    let d = dir("ok");
    let (w, h) = (320, 240);
    for (ext, deep, out, method) in [
        ("png", false, "out.jpg", "pmax"),
        ("jpg", false, "out.tif", "hybrid"),
        ("tif", true, "out.png", "hl"),
        ("png", false, "dmap.jpg", "dmap"),
    ] {
        let ins = write_bracket(&d, w, h, 5, ext, deep);
        let o = d.join(out);
        let r = bin().args(["-m", method, "-p", "1.5", "-b", "1.2", "-v", "-o"]).arg(&o).args(&ins).output().unwrap();
        assert!(r.status.success(), "{ext} -> {out}: {}", String::from_utf8_lossy(&r.stderr));
        let img = image::open(&o).unwrap();
        assert_eq!((img.width(), img.height()), (w as u32, h as u32));
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(err.contains("frame 4: warp"), "alignment ran: {err}");
    }
    // 16-bit output really is 16-bit
    assert!(matches!(image::open(d.join("out.tif")).unwrap(), image::DynamicImage::ImageRgb16(_)));
}

#[test]
fn keeps_the_first_frame_s_colour_profile() {
    use image::{ImageDecoder, ImageEncoder};
    let d = dir("icc");
    let (w, h) = (96, 64);
    // not a real profile: the command copies the bytes, it never reads them
    let icc: Vec<u8> = (0..700u32).map(|i| (i * 31 % 251) as u8).collect();
    let ins = write_bracket(&d, w, h, 3, "png", false);
    let first = d.join("first.png");
    let img = image::open(&ins[0]).unwrap().into_rgb8();
    let mut enc = image::codecs::png::PngEncoder::new(std::fs::File::create(&first).unwrap());
    enc.set_icc_profile(icc.clone()).unwrap();
    img.write_with_encoder(enc).unwrap();
    for out in ["out.png", "out.tif", "out.jpg"] {
        let o = d.join(out);
        let r = bin().arg("-o").arg(&o).arg(&first).args(&ins[1..]).output().unwrap();
        assert!(r.status.success(), "{out}: {}", String::from_utf8_lossy(&r.stderr));
        let mut dec = image::ImageReader::open(&o).unwrap().with_guessed_format().unwrap().into_decoder().unwrap();
        assert_eq!(dec.icc_profile().unwrap().as_deref(), Some(&icc[..]), "{out}");
    }
    // no profile in, none out
    let o = d.join("plain.png");
    assert!(bin().arg("-o").arg(&o).args(&ins).status().unwrap().success());
    let mut dec = image::ImageReader::open(&o).unwrap().into_decoder().unwrap();
    assert_eq!(dec.icc_profile().unwrap(), None);
}

#[test]
fn fails_cleanly() {
    let d = dir("bad");
    let ins = write_bracket(&d, 64, 48, 2, "png", false);
    let other = write_bracket(&dir("bad2"), 60, 48, 1, "png", false);
    let run = |args: &[&std::ffi::OsStr]| {
        let r = bin().args(args).output().unwrap();
        (r.status.code(), String::from_utf8_lossy(&r.stderr).to_string())
    };
    let o = d.join("o.jpg");
    // usage errors: 2
    assert_eq!(run(&[ins[0].as_os_str()]).0, Some(2));
    assert_eq!(run(&["-o".as_ref(), o.as_os_str(), "-m".as_ref(), "nope".as_ref(), ins[0].as_os_str()]).0, Some(2));
    assert_eq!(run(&["-o".as_ref(), d.join("o.bmp").as_os_str(), ins[0].as_os_str()]).0, Some(2));
    // runtime errors: 1, with the file named
    let (c, e) = run(&["-o".as_ref(), o.as_os_str(), ins[0].as_os_str(), d.join("missing.png").as_os_str()]);
    assert_eq!(c, Some(1));
    assert!(e.contains("missing.png"), "{e}");
    let (c, e) = run(&["-o".as_ref(), o.as_os_str(), ins[0].as_os_str(), ins[1].as_os_str(), other[0].as_os_str()]);
    assert_eq!(c, Some(1));
    assert!(e.contains("60x48"), "{e}");
    std::fs::write(d.join("junk.jpg"), b"not a jpeg").unwrap();
    assert_eq!(run(&["-o".as_ref(), o.as_os_str(), ins[0].as_os_str(), d.join("junk.jpg").as_os_str()]).0, Some(1));
    assert!(!o.exists());
    // help and version: 0
    assert_eq!(run(&["--help".as_ref()]).0, Some(0));
    assert_eq!(run(&["-V".as_ref()]).0, Some(0));
}

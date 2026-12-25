//! Stack every JPEG or PNG in a folder (sorted by name = focus order) into one image.
//!
//!   cargo run --release -p focus-stack-cli --example scene -- sample      # a synthetic bracket to try it on
//!   cargo run --release -p focus-stack --example stack_folder -- sample out.jpg
use focus_stack::{FocusStack, Options, Pass, PixelFormat};
use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, out] = args.as_slice() else {
        return Err("usage: stack_folder DIR OUTPUT.jpg".into());
    };

    let mut frames: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| ["jpg", "jpeg", "png"].iter().any(|e| x.eq_ignore_ascii_case(e))))
        .collect();
    frames.sort();
    let Some(first) = frames.first() else { return Err(format!("no JPEG or PNG files in {dir}").into()) };

    let (w, h) = image::image_dimensions(first)?;
    let (w, h) = (w as usize, h as usize);
    let mut stack = FocusStack::new(w, h, Options::default())?;

    // Frames are decoded one at a time; two-pass methods read them again.
    loop {
        for path in &frames {
            stack.add_u8(&load(path, w, h)?, w * 3, PixelFormat::Rgb8, true)?;
        }
        if stack.end_pass()? == Pass::Done {
            break;
        }
    }

    let result = stack.finish()?;
    let mut rgb = vec![0u8; w * h * 3];
    result.to_u8(&mut rgb, w * 3, PixelFormat::Rgb8, true);
    image::save_buffer(out, &rgb, w as u32, h as u32, image::ColorType::Rgb8)?;
    println!("stacked {} frames into {out}", frames.len());
    Ok(())
}

fn load(path: &Path, w: usize, h: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let img = image::open(path)?.into_rgb8();
    if (img.width() as usize, img.height() as usize) != (w, h) {
        return Err(format!("{}: {}x{}, expected {w}x{h}", path.display(), img.width(), img.height()).into());
    }
    Ok(img.into_raw())
}

//! focus-stack: align and stack a focus bracket.
//!   focus-stack -o out.jpg slice1.jpg slice2.jpg ...
//! Frames are read one at a time (twice for dmap / hybrid / hl), so memory stays near the output size.
use focus_stack::{AlignMode, FocusStack, Method, Options, Pass, PixelFormat, PixelFormat16, Rgb};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "usage: focus-stack [options] -o OUTPUT INPUT...

Aligns and focus-stacks INPUT frames (JPEG, PNG or TIFF, 8 or 16 bit, all the same size, in focus order).
The output keeps the first frame's colour profile (ICC), if it has one.

  -o, --output FILE     .jpg / .jpeg (8 bit), .tif / .tiff or .png (16 bit)
  -m, --method NAME     pmax (default) | dmap | hybrid | hl
  -p, --power X         pmax soft-select power (default 1.5)
  -b, --blur X          sharpness blur sigma in px (default 1.2)
      --levels N        pyramid levels (default 6)
  -a, --align MODE      ecc (default) | shift | none
      --align-width N   fit the alignment on copies N px wide (default 1600)
  -q, --quality N       JPEG quality 1-100 (default 95)
      --linear          frames are linear light (no sRGB curve in or out)
  -v, --verbose         timings and alignment on stderr
  -h, --help            this text
  -V, --version         version";

struct Args {
    out: PathBuf,
    inputs: Vec<PathBuf>,
    opts: Options,
    quality: u8,
    linear: bool,
    verbose: bool,
}

fn parse(args: Vec<String>) -> Result<Option<Args>, String> {
    let mut a = Args {
        out: PathBuf::new(),
        inputs: vec![],
        opts: Options::default(),
        quality: 95,
        linear: false,
        verbose: false,
    };
    let mut it = args.into_iter();
    fn num<T: std::str::FromStr>(flag: &str, v: Option<String>) -> Result<T, String> {
        let v = v.ok_or(format!("{flag} needs a value"))?;
        v.parse().map_err(|_| format!("{flag}: bad value '{v}'"))
    }
    while let Some(x) = it.next() {
        match x.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("focus-stack {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-o" | "--output" => a.out = it.next().ok_or("-o needs a file")?.into(),
            "-m" | "--method" => {
                a.opts.method = match it.next().as_deref() {
                    Some("pmax") => Method::Pmax,
                    Some("dmap") => Method::Dmap,
                    Some("hybrid") => Method::Hybrid,
                    Some("hl") => Method::Hl,
                    v => return Err(format!("--method: unknown '{}' (pmax, dmap, hybrid, hl)", v.unwrap_or(""))),
                }
            }
            "-a" | "--align" => {
                a.opts.align = match it.next().as_deref() {
                    Some("ecc") => AlignMode::Ecc,
                    Some("shift") => AlignMode::Shift,
                    Some("none") => AlignMode::None,
                    v => return Err(format!("--align: unknown '{}' (ecc, shift, none)", v.unwrap_or(""))),
                }
            }
            "-p" | "--power" => a.opts.power = num(&x, it.next())?,
            "-b" | "--blur" => a.opts.blur = num(&x, it.next())?,
            "--levels" => a.opts.levels = num(&x, it.next())?,
            "--align-width" => a.opts.align_width = num(&x, it.next())?,
            "-q" | "--quality" => a.quality = num(&x, it.next())?,
            "--linear" => a.linear = true,
            "-v" | "--verbose" => a.verbose = true,
            s if s.starts_with('-') && s.len() > 1 => return Err(format!("unknown option {s}")),
            _ => a.inputs.push(x.into()),
        }
    }
    if a.out.as_os_str().is_empty() {
        return Err("no output file (-o)".into());
    }
    if a.inputs.is_empty() {
        return Err("no input frames".into());
    }
    if !(a.opts.power > 0.0 && a.opts.power.is_finite()) {
        return Err("--power must be > 0".into());
    }
    if !(a.opts.blur > 0.0 && a.opts.blur.is_finite()) {
        return Err("--blur must be > 0".into());
    }
    if a.opts.levels == 0 {
        return Err("--levels must be at least 1".into());
    }
    if !(1..=100).contains(&a.quality) {
        return Err("--quality must be 1-100".into());
    }
    kind(&a.out)?;
    Ok(Some(a))
}

#[derive(PartialEq)]
enum Kind {
    Jpeg,
    Tiff,
    Png,
}
fn kind(p: &Path) -> Result<Kind, String> {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("jpg" | "jpeg") => Ok(Kind::Jpeg),
        Some("tif" | "tiff") => Ok(Kind::Tiff),
        Some("png") => Ok(Kind::Png),
        _ => Err(format!("{}: output must be .jpg, .tif or .png", p.display())),
    }
}

/// A decoded frame and its ICC profile.
type Decoded = (DynamicImage, Option<Vec<u8>>);

/// One frame as linear RGB, turned upright by its EXIF orientation, and its colour profile.
fn load(p: &Path, linear: bool) -> Result<(Rgb, Option<Vec<u8>>), String> {
    let (img, icc) = decode(p)?;
    Ok((linear_rgb(img, linear), icc))
}

/// One frame decoded (8 or 16 bit) and turned upright, and its ICC profile: the part of load() that runs ahead, beside
/// the stacking.
fn decode(p: &Path) -> Result<Decoded, String> {
    let e = |x: image::ImageError| format!("{}: {x}", p.display());
    let mut dec = ImageReader::open(p)
        .map_err(|x| format!("{}: {x}", p.display()))?
        .with_guessed_format()
        .map_err(|x| format!("{}: {x}", p.display()))?
        .into_decoder()
        .map_err(e)?;
    let orient = dec.orientation().map_err(e)?;
    let icc = dec.icc_profile().map_err(e)?;
    let mut img = DynamicImage::from_decoder(dec).map_err(e)?;
    img.apply_orientation(orient);
    Ok((img, icc))
}

fn linear_rgb(img: DynamicImage, linear: bool) -> Rgb {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let deep = matches!(
        img,
        DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageRgb32F(_)
            | DynamicImage::ImageRgba32F(_)
    );
    if !deep {
        let b = img.into_rgb8();
        return Rgb::from_u8(b.as_raw(), w, h, w * 3, PixelFormat::Rgb8, !linear);
    }
    Rgb::from_u16(img.into_rgb16().as_raw(), w, h, w * 3, PixelFormat16::Rgb16, !linear)
}

/// Write the stacked image: JPEG at 8 bit, TIFF / PNG at 16; `icc` (the first frame's profile) goes in as it is.
fn save(img: &Rgb, p: &Path, quality: u8, linear: bool, icc: Option<&[u8]>) -> Result<(), String> {
    let (w, h) = (img.w, img.h);
    let e = |x: &dyn std::fmt::Display| format!("{}: {x}", p.display());
    let k = kind(p)?;
    if k == Kind::Jpeg {
        let mut buf = vec![0u8; w * h * 3];
        img.to_u8(&mut buf, w * 3, PixelFormat::Rgb8, !linear);
        if w > u16::MAX as usize || h > u16::MAX as usize {
            return Err("JPEG is limited to 65535 px a side: write .tif".into());
        }
        let mut enc = jpeg_encoder::Encoder::new_file(p, quality).map_err(|x| e(&x))?;
        if let Some(icc) = icc {
            enc.add_icc_profile(icc).map_err(|x| e(&x))?;
        }
        return enc.encode(&buf, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).map_err(|x| e(&x));
    }
    let mut v = vec![0u16; w * h * 3];
    img.to_u16(&mut v, w * 3, PixelFormat16::Rgb16, !linear);
    let b = image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(w as u32, h as u32, v).ok_or("image buffer")?;
    let file = std::io::BufWriter::new(std::fs::File::create(p).map_err(|x| e(&x))?);
    let r = if k == Kind::Png {
        let mut enc = image::codecs::png::PngEncoder::new(file);
        if let Some(icc) = icc {
            enc.set_icc_profile(icc.to_vec()).map_err(|x| e(&x))?;
        }
        b.write_with_encoder(enc)
    } else {
        let mut enc = image::codecs::tiff::TiffEncoder::new(file);
        if let Some(icc) = icc {
            enc.set_icc_profile(icc.to_vec()).map_err(|x| e(&x))?;
        }
        b.write_with_encoder(enc)
    };
    r.map_err(|x| e(&x))
}

fn run(a: Args) -> Result<(), String> {
    let t0 = Instant::now();
    let (first, icc) = load(&a.inputs[0], a.linear)?;
    let (w, h) = (first.w, first.h);
    let mut st = FocusStack::new(w, h, a.opts).map_err(|e| e.to_string())?;
    let mut pending = Some(first);
    let mut pass = 1;
    loop {
        // the next frame is read and decoded on a thread of its own while this one is aligned and stacked (+ one 8-bit frame)
        let mut ahead: Option<std::thread::JoinHandle<Result<Decoded, String>>> = None;
        for (i, p) in a.inputs.iter().enumerate() {
            let f = match (pending.take(), ahead.take()) {
                (Some(f), _) => f,
                (None, Some(d)) => {
                    linear_rgb(d.join().map_err(|_| format!("{}: could not decode", p.display()))??.0, a.linear)
                }
                (None, None) => load(p, a.linear)?.0,
            };
            if let Some(q) = a.inputs.get(i + 1).cloned() {
                ahead = Some(std::thread::spawn(move || decode(&q)));
            }
            if (f.w, f.h) != (w, h) {
                return Err(format!("{}: {}x{}, the first frame is {w}x{h}", p.display(), f.w, f.h));
            }
            st.add_frame(f).map_err(|e| format!("{}: {e}", p.display()))?;
            if a.verbose && pass == 1 {
                let m = st.aligner().transforms().get(i).copied().flatten();
                eprintln!(
                    "frame {i}: {}  {:.2} s",
                    m.map_or("as is".into(), |m| format!(
                        "warp [{:.5} {:.5} {:.2}; {:.5} {:.5} {:.2}]",
                        m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2]
                    )),
                    t0.elapsed().as_secs_f64()
                );
            }
        }
        if st.end_pass().map_err(|e| e.to_string())? == Pass::Done {
            break;
        }
        pass += 1;
        if a.verbose {
            eprintln!("second pass  {:.2} s", t0.elapsed().as_secs_f64());
        }
    }
    let out = st.finish().map_err(|e| e.to_string())?;
    if a.verbose {
        eprintln!("stacked {} frames {w}x{h}  {:.2} s", a.inputs.len(), t0.elapsed().as_secs_f64());
    }
    save(&out, &a.out, a.quality, a.linear, icc.as_deref())?;
    if a.verbose {
        eprintln!("wrote {}  {:.2} s", a.out.display(), t0.elapsed().as_secs_f64());
    }
    Ok(())
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1).collect()) {
        Ok(None) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("focus-stack: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Ok(Some(a)) => match run(a) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("focus-stack: {e}");
                ExitCode::FAILURE
            }
        },
    }
}

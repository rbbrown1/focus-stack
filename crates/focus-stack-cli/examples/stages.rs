//! Benchmark harness: time and peak heap per stage (decode, align, fuse, encode) of a whole stack, run the way the
//! `focus-stack` command runs it (frames decoded one at a time, aligned, fused, the result encoded as JPEG q97).
//!   stages synth DIR W H N         write a synthetic focus bracket (JPEG, sRGB) of N frames W x H into DIR
//!   stages run [-m METHOD] [-a ALIGN] [--dump OUT.f32] [--serial] FRAME...
//!   stages cmp A.f32 B.f32         bit-identical, or how many values differ and by how much
//! `scripts/bench.sh` drives it. Peak heap is counted by a wrapping global allocator (per stage: the most the heap
//! grew above where it stood when that stage started).
#[path = "../../focus-stack/tests/common/mod.rs"]
mod common;
use focus_stack::{AlignMode, Aligner, Method, Options, Pass, PixelFormat, Rgb, Stacker, ops};
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::Instant;

struct Count;
static CUR: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let c = CUR.fetch_add(l.size() as isize, Relaxed) + l.size() as isize;
            PEAK.fetch_max(c, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        CUR.fetch_sub(l.size() as isize, Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() {
            let c = CUR.fetch_add(n as isize - l.size() as isize, Relaxed) + n as isize - l.size() as isize;
            PEAK.fetch_max(c, Relaxed);
        }
        q
    }
}
#[global_allocator]
static A: Count = Count;

#[derive(Default, Clone, Copy)]
struct Stage {
    secs: f64,
    peak: isize,
}
fn timed<T>(s: &mut Stage, f: impl FnOnce() -> T) -> T {
    let base = CUR.load(Relaxed);
    PEAK.store(base, Relaxed);
    let t = Instant::now();
    let r = f();
    s.secs += t.elapsed().as_secs_f64();
    s.peak = s.peak.max(PEAK.load(Relaxed) - base);
    r
}

/// The command's own loader (focus-stack-cli/src/main.rs `load`), 8-bit or 16-bit, sRGB decoded.
fn load(p: &Path) -> Rgb {
    linear(decode(p))
}
fn decode(p: &Path) -> DynamicImage {
    let mut dec = ImageReader::open(p).unwrap().with_guessed_format().unwrap().into_decoder().unwrap();
    let orient = dec.orientation().unwrap();
    let mut img = DynamicImage::from_decoder(dec).unwrap();
    img.apply_orientation(orient);
    img
}
fn linear(img: DynamicImage) -> Rgb {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if matches!(img, DynamicImage::ImageRgb16(_) | DynamicImage::ImageRgba16(_) | DynamicImage::ImageLuma16(_)) {
        let lut: Vec<f32> = (0..65536u32).map(|v| focus_stack::srgb_to_linear(v as f32 / 65535.0)).collect();
        let b = img.into_rgb16();
        let raw = b.as_raw();
        return Rgb {
            w,
            h,
            px: (0..w * h)
                .map(|i| [lut[raw[3 * i] as usize], lut[raw[3 * i + 1] as usize], lut[raw[3 * i + 2] as usize]])
                .collect(),
        };
    }
    let b = img.into_rgb8();
    Rgb::from_u8(b.as_raw(), w, h, w * 3, PixelFormat::Rgb8, true)
}

fn synth(dir: &Path, w: usize, h: usize, n: usize) {
    std::fs::create_dir_all(dir).unwrap();
    let (s, d) = common::scene(w, h, 7);
    let blur = |sg: f32| {
        let c: Vec<_> = (0..3).map(|c| ops::gaussian(&ops::channel(&s, c), sg)).collect();
        ops::from_channels(&c[0], &c[1], &c[2])
    };
    let (b1, b2) = (blur(1.5), blur(4.0));
    for k in 0..n {
        let mut f = Rgb::new(w, h);
        for i in 0..w * h {
            let z = (d.v[i] * (n.max(2) - 1) as f32 - k as f32).abs();
            for c in 0..3 {
                f.px[i][c] = if z < 1.0 {
                    s.px[i][c] * (1.0 - z) + b1.px[i][c] * z
                } else {
                    let t = ((z - 1.0) / 3.0).min(1.0);
                    b1.px[i][c] * (1.0 - t) + b2.px[i][c] * t
                };
            }
        }
        // focus breathing and a little drift, as a lens racking through the bracket does
        let f = common::moved(&f, 1.0 + 0.0008 * k as f64, 0.6 * k as f64, -0.3 * k as f64);
        let mut buf = vec![0u8; w * h * 3];
        f.to_u8(&mut buf, w * 3, PixelFormat::Rgb8, true);
        jpeg_encoder::Encoder::new_file(dir.join(format!("slice{k:02}.jpg")), 95)
            .unwrap()
            .encode(&buf, w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        eprintln!("wrote slice {k}");
    }
}

fn run(args: &[String]) {
    let mut o = Options::default();
    let mut dump: Option<PathBuf> = None;
    let mut serial = false;
    let mut files = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-m" => {
                o.method = match it.next().unwrap().as_str() {
                    "pmax" => Method::Pmax,
                    "dmap" => Method::Dmap,
                    "hybrid" => Method::Hybrid,
                    "hl" => Method::Hl,
                    m => panic!("method {m}"),
                }
            }
            "-a" => {
                o.align = match it.next().unwrap().as_str() {
                    "ecc" => AlignMode::Ecc,
                    "shift" => AlignMode::Shift,
                    "none" => AlignMode::None,
                    m => panic!("align {m}"),
                }
            }
            "--dump" => dump = Some(it.next().unwrap().into()),
            "--serial" => serial = true,
            f => files.push(PathBuf::from(f)),
        }
    }
    let (mut dec, mut al, mut fu, mut en) = (Stage::default(), Stage::default(), Stage::default(), Stage::default());
    PEAK.store(0, Relaxed);
    let t0 = Instant::now();
    let first = timed(&mut dec, || load(&files[0]));
    let (w, h) = (first.w, first.h);
    let mut aligner = Aligner::new(w, h, o.align, o.align_width);
    let mut st = Stacker::new(w, h, o).unwrap();
    let mut pending = Some(first);
    let mut overall = 0isize;
    loop {
        // as the command does: the next frame decodes on its own thread meanwhile ("decode" is the wait for it, unless --serial)
        let mut ahead: Option<std::thread::JoinHandle<DynamicImage>> = None;
        for (i, p) in files.iter().enumerate() {
            let f = match (pending.take(), ahead.take()) {
                (Some(f), _) => f,
                (None, Some(d)) => timed(&mut dec, || linear(d.join().unwrap())),
                (None, None) => timed(&mut dec, || load(p)),
            };
            if !serial && let Some(q) = files.get(i + 1).cloned() {
                ahead = Some(std::thread::spawn(move || decode(&q)));
            }
            st.more_coming();
            let a = timed(&mut al, || aligner.align(f));
            timed(&mut fu, || st.push(a).unwrap());
            overall = overall.max(PEAK.load(Relaxed));
        }
        let pass = timed(&mut fu, || st.end_pass().unwrap());
        if pass == Pass::Done {
            break;
        }
        aligner.rewind();
    }
    let out = timed(&mut fu, || st.finish().unwrap());
    overall = overall.max(PEAK.load(Relaxed));
    let jpeg = timed(&mut en, || {
        let mut buf = vec![0u8; w * h * 3];
        out.to_u8(&mut buf, w * 3, PixelFormat::Rgb8, true);
        let mut v = vec![];
        jpeg_encoder::Encoder::new(&mut v, 97).encode(&buf, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
        v
    });
    overall = overall.max(PEAK.load(Relaxed));
    let total = t0.elapsed().as_secs_f64();
    let mb = |b: isize| b as f64 / 1e6;
    println!(
        "frames {} {}x{} ({:.1} MP) {:?} align {:?} threads {}",
        files.len(),
        w,
        h,
        (w * h) as f64 / 1e6,
        o.method,
        o.align,
        rayon::current_num_threads()
    );
    for (name, s) in [("decode", dec), ("align", al), ("fuse", fu), ("encode", en)] {
        println!("  {name:<7} {:>8.2} s   peak +{:>7.0} MB", s.secs, mb(s.peak));
    }
    println!("  total   {total:>8.2} s   peak heap {:>6.0} MB", mb(overall));
    let hash = |b: &mut dyn Iterator<Item = u32>| {
        b.fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
    };
    println!(
        "  output f32 fnv {:016x}  jpeg fnv {:016x}",
        hash(&mut out.px.iter().flatten().map(|v| v.to_bits())),
        hash(&mut jpeg.iter().map(|b| *b as u32))
    );
    if let Some(p) = dump {
        let mut b = Vec::with_capacity(12 + w * h * 12);
        for v in [w as u32, h as u32, 3] {
            b.extend(v.to_le_bytes());
        }
        for v in out.px.iter().flatten() {
            b.extend(v.to_le_bytes());
        }
        std::fs::write(p, b).unwrap();
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("synth") => synth(Path::new(&a[1]), a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap()),
        Some("run") => run(&a[1..]),
        Some("cmp") => cmp(Path::new(&a[1]), Path::new(&a[2])),
        _ => eprintln!(
            "usage: stages synth DIR W H N | stages run [-m METHOD] [-a ALIGN] [--dump OUT.f32] [--serial] FRAME... | stages cmp A.f32 B.f32"
        ),
    }
}

/// Two --dump files: bit-identical, or how far apart.
fn cmp(a: &Path, b: &Path) {
    let f = |p: &Path| {
        let b = std::fs::read(p).unwrap();
        b[12..].chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect::<Vec<f32>>()
    };
    let (x, y) = (f(a), f(b));
    assert_eq!(x.len(), y.len(), "sizes differ");
    let diff = x.iter().zip(&y).filter(|(p, q)| p.to_bits() != q.to_bits()).count();
    let max = x.iter().zip(&y).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max);
    if diff == 0 {
        println!("identical (bit for bit)");
    } else {
        println!(
            "{diff} of {} values differ ({:.4} %), max abs diff {max:.3e} (8-bit step 3.9e-3)",
            x.len(),
            100.0 * diff as f64 / x.len() as f64
        );
        // the outputs as the command writes them: sRGB, 8 bit (JPEG) and 16 bit (TIFF / PNG)
        for (bits, scale) in [(8, 255.0f32), (16, 65535.0)] {
            let q = |v: f32| (focus_stack::linear_to_srgb(v) * scale + 0.5) as i64;
            let (mut worst, mut off, mut se) = (0i64, 0usize, 0f64);
            for (p, r) in x.iter().zip(&y) {
                let d = (q(*p) - q(*r)).abs();
                worst = worst.max(d);
                off += (d > 0) as usize;
                se += (d * d) as f64;
            }
            let mse = se / x.len() as f64;
            let psnr = if mse == 0.0 { f64::INFINITY } else { 10.0 * (scale as f64 * scale as f64 / mse).log10() };
            println!("  {bits}-bit: max diff {worst} levels, {off} values differ, PSNR {psnr:.1} dB");
        }
    }
}

//! Write the synthetic sample bracket (the demo's "Try the sample": marbles on tilted graph paper) as 8-bit PNGs.
//!   cargo run --release -p focus-stack-cli --example scene -- DIR [WIDTH HEIGHT SLICES]     (default 1500 1000 5)
//! Then: `focus-stack -o out.png DIR/slice-*.png`.
#[path = "../../focus-stack-wasm/src/scene.rs"]
mod scene;
use focus_stack::PixelFormat;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.is_empty() || a.len() > 4 {
        eprintln!("usage: scene DIR [WIDTH HEIGHT SLICES]");
        std::process::exit(2);
    }
    let num = |i: usize, d: usize| a.get(i).map(|s| s.parse().expect("a number")).unwrap_or(d);
    let (w, h, n) = (num(1, 1500), num(2, 1000), num(3, 5));
    let dir = std::path::Path::new(&a[0]);
    std::fs::create_dir_all(dir).unwrap();
    let s = scene::Scene::new(w, h);
    for k in 0..n {
        let mut buf = vec![0u8; w * h * 3];
        s.slice(k, n).to_u8(&mut buf, w * 3, PixelFormat::Rgb8, true);
        let p = dir.join(format!("slice-{}.png", k + 1));
        image::save_buffer(&p, &buf, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
        println!("{}", p.display());
    }
}

//! Draws the project's icon: `cargo run -p vice_tube_radio_app --example make_icons` writes assets/icon.png (the
//! station's icon on the wheel), assets/app.ico and logo.png. A sunset disc, a play triangle and radio waves.
use image::{imageops, Rgba, RgbaImage};

fn draw(size: u32) -> RgbaImage {
    let n = size * 4; // smoothed by drawing it four times as large
    let mut i = RgbaImage::new(n, n);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);
    for (x, y, p) in i.enumerate_pixels_mut() {
        let (u, v) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
        let r = u.hypot(v);
        let t = (v + 1.0) / 2.0;
        let c = if t < 0.55 { mix([112.0, 46.0, 190.0], [255.0, 62.0, 142.0], t / 0.55) } else { mix([255.0, 62.0, 142.0], [255.0, 164.0, 74.0], (t - 0.55) / 0.45) };
        let triangle = (-0.24..=0.36).contains(&u) && v.abs() <= (0.36 - u) * 0.58;
        let waves = [0.56f32, 0.76].iter().any(|w| (r - w).abs() < 0.045) && u.abs() > v.abs() * 1.15;
        // the clear part has the disc's colour too, so smoothing leaves no dark rim
        let c = if (triangle || waves) && r < 0.96 { [255.0, 255.0, 255.0] } else { c };
        *p = Rgba([c[0] as u8, c[1] as u8, c[2] as u8, if r > 0.96 { 0 } else { 255 }]);
    }
    imageops::resize(&i, size, size, imageops::FilterType::Triangle)
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    draw(256).save(root.join("assets/icon.png")).unwrap();
    draw(256).save(root.join("assets/app.ico")).unwrap();
    draw(512).save(root.join("logo.png")).unwrap();
}

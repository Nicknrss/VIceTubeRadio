//! Draws the project's logo: `cargo run --release -p vice_tube_radio_app --example make_icons` writes logo.png,
//! assets/icon.png (the station's icon on the wheel) and assets/app.ico. A ring and a play triangle, outlined in neon,
//! over a sunset with palm trees. The look follows GTA VI Spotify Radio's logo; the drawing is this project's own.
use image::{imageops, Rgba, RgbaImage};

type P = (f32, f32);
type C = [f32; 3];
const DARK: [(f32, C); 2] = [(0.0, [46.0, 0.0, 78.0]), (1.0, [108.0, 0.0, 108.0])];
const NEON: [(f32, C); 4] = [(0.0, [255.0, 186.0, 40.0]), (0.22, [255.0, 92.0, 140.0]), (0.45, [240.0, 36.0, 176.0]), (1.0, [150.0, 0.0, 120.0])];
const SKY: [(f32, C); 5] = [(0.0, [46.0, 94.0, 226.0]), (0.25, [134.0, 76.0, 206.0]), (0.5, [182.0, 62.0, 146.0]), (0.72, [232.0, 100.0, 124.0]), (1.0, [232.0, 146.0, 66.0])];

fn mix(a: C, b: C, t: f32) -> C { [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t) }
fn ramp(s: &[(f32, C)], t: f32) -> C {
    let t = t.clamp(0.0, 1.0);
    let i = s.windows(2).position(|w| t <= w[1].0).unwrap_or(s.len() - 2);
    mix(s[i].1, s[i + 1].1, (t - s[i].0) / (s[i + 1].0 - s[i].0))
}

/// One frond: an arc from the crown that droops, its lower edge cut into leaves.
fn frond(at: P, dir: f32, len: f32, droop: f32) -> Vec<P> {
    let spine = |t: f32| (at.0 + dir.cos() * len * t, at.1 + dir.sin() * len * t + droop * t * t);
    let n = 9;
    let mut out: Vec<P> = (0..=n).map(|i| { let t = i as f32 / n as f32; let p = spine(t); (p.0, p.1 - 0.02 * (1.0 - t)) }).collect();
    for i in (0..n).rev() {
        let t = i as f32 / n as f32;
        let (a, b) = (spine(t + 0.08), spine(t));
        let w = len * 0.34 * (1.0 - t * 0.75) * (t * 6.0).min(1.0);
        out.push((a.0 + dir.cos() * w * 0.35, a.1 + w));
        out.push((b.0, b.1 + w * 0.35));
    }
    out
}

/// A palm: the trunk bends from `foot` to `crown`.
fn palm(foot: P, crown: P, size: f32) -> Vec<Vec<P>> {
    let bend = (foot.0 + (crown.0 - foot.0) * 0.15, (foot.1 + crown.1) / 2.0);
    let curve = |t: f32| { let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t); (a * foot.0 + b * bend.0 + c * crown.0, a * foot.1 + b * bend.1 + c * crown.1) };
    let side = |s: f32| (0..=12).map(move |i| { let t = i as f32 / 12.0; let p = curve(t); (p.0 + s * size * (0.075 - 0.04 * t), p.1) });
    let mut all = vec![side(-1.0).chain(side(1.0).rev()).collect::<Vec<P>>()];
    for (deg, len, droop) in [(-172.0, 1.0, 0.5), (-148.0, 0.95, 0.35), (-118.0, 0.75, 0.2), (-80.0, 0.7, 0.18), (-45.0, 0.85, 0.3), (-15.0, 1.0, 0.45), (15.0, 0.8, 0.6), (165.0, 0.8, 0.6)] {
        all.push(frond(crown, f32::to_radians(deg), len * size, droop * size));
    }
    all
}

fn inside(poly: &[P], p: P) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 { c = !c; }
        j = i;
    }
    c
}

/// Distance to the play triangle with round corners (negative inside).
fn triangle(p: P) -> f32 {
    const V: [P; 3] = [(-0.135, -0.215), (0.235, 0.0), (-0.135, 0.215)];
    let (mut d, mut within) = (f32::MAX, true);
    for i in 0..3 {
        let (a, b) = (V[i], V[(i + 1) % 3]);
        let (e, w) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
        let t = ((w.0 * e.0 + w.1 * e.1) / (e.0 * e.0 + e.1 * e.1)).clamp(0.0, 1.0);
        d = d.min((w.0 - e.0 * t).hypot(w.1 - e.1 * t));
        within &= e.0 * w.1 - e.1 * w.0 >= 0.0;
    }
    (if within { -d } else { d }) - 0.045
}

fn draw(n: u32) -> RgbaImage {
    let palms = [palm((-0.66, 0.75), (-0.60, -0.42), 0.40), palm((0.74, 0.75), (0.56, -0.52), 0.46), palm((0.50, 0.9), (0.80, 0.0), 0.26), palm((-0.9, 0.7), (-0.82, 0.08), 0.22)];
    RgbaImage::from_fn(n, n, |x, y| {
        // the disc fills 0.97 of the picture
        let p = (((x as f32 + 0.5) / n as f32 * 2.0 - 1.0) / 0.97, ((y as f32 + 0.5) / n as f32 * 2.0 - 1.0) / 0.97);
        let (r, t) = (p.0.hypot(p.1), (p.1 + 1.0) / 2.0);
        let glyph = ((r - 0.55).abs() - 0.062).min(triangle(p));
        let c = if r > 0.972 { ramp(&DARK, t) }
            else if r > 0.945 { ramp(&NEON, t) }
            else if glyph < 0.0 { [255.0; 3] }
            else if glyph < 0.028 { ramp(&DARK, t) }
            else if glyph < 0.054 { ramp(&NEON, t + 0.12) }
            else {
                let sky = ramp(&SKY, t);
                // the trees: shadows against the sky, lit pink further down, gone at the horizon
                if palms.iter().flatten().any(|f| inside(f, p)) {
                    let tint = mix([62.0, 52.0, 160.0], [240.0, 84.0, 190.0], ((t - 0.3) / 0.25).clamp(0.0, 1.0));
                    mix(sky, tint, 0.62 * (1.0 - ((t - 0.5) / 0.3).clamp(0.0, 1.0)))
                } else { sky }
            };
        // the clear part keeps the outline's colour, so smoothing leaves no rim of another one
        Rgba([c[0] as u8, c[1] as u8, c[2] as u8, if r > 1.0 { 0 } else { 255 }])
    })
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let big = draw(3072);
    let at = |size| imageops::resize(&big, size, size, imageops::FilterType::Triangle);
    at(1024).save(root.join("logo.png")).unwrap();
    at(256).save(root.join("assets/icon.png")).unwrap();
    at(256).save(root.join("assets/app.ico")).unwrap();
}

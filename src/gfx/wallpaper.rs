//! Built-in wallpapers, generated at the exact screen resolution instead of shipped as image files.
use super::{mix, rgb, Color, Image};
use super::image;

struct Style { sky: [Color; 4], layers: &'static [(f32, f32, f32, Color, Color)] }
pub const NAMES: [(&str, &str); 6] = [("meridian", "Meridian"), ("dusk", "Dusk"), ("lagoon", "Lagoon"), ("dune", "Dune"), ("graphite", "Graphite"), ("paper", "Paper")];

// layer: (base height, amplitude, phase, left color, right color)
fn style(n: &str) -> Style {
    match n {
        "dusk" => Style { sky: [rgb(0x1b1035), rgb(0x5a2560), rgb(0xc04f6c), rgb(0xffa468)], layers: &[(0.52, 0.07, 0.4, 0xff8d3560, 0xffc4553f), (0.64, 0.08, 2.1, 0xff5c2350, 0xff943a4a), (0.78, 0.07, 4.0, 0xff341640, 0xff5b2546), (0.90, 0.05, 5.2, 0xff1a0c2a, 0xff2d1433)] },
        "lagoon" => Style { sky: [rgb(0x06222f), rgb(0x0e5a68), rgb(0x4aa79b), rgb(0xbdf0d4)], layers: &[(0.50, 0.08, 1.2, 0xff3fae9f, 0xff7fd0ae), (0.62, 0.07, 3.0, 0xff1b7d83, 0xff3da192), (0.76, 0.08, 4.6, 0xff0d525f, 0xff1b7478), (0.90, 0.05, 0.2, 0xff062c39, 0xff0c4450)] },
        "dune" => Style { sky: [rgb(0x7fa8c9), rgb(0xb9c9d2), rgb(0xefdcc0), rgb(0xfdeed6)], layers: &[(0.50, 0.06, 0.9, 0xffe6b27e, 0xfff0c795), (0.62, 0.08, 2.6, 0xffd08f58, 0xffe5ae76), (0.77, 0.07, 4.4, 0xffa9643b, 0xffcb8551), (0.91, 0.05, 1.8, 0xff74402a, 0xff9a5a37)] },
        "graphite" => Style { sky: [rgb(0x15171c), rgb(0x20242b), rgb(0x2f343e), rgb(0x434a57)], layers: &[(0.48, 0.09, 0.3, 0xff30353f, 0xff3e4550), (0.62, 0.08, 2.4, 0xff252a32, 0xff323842), (0.78, 0.07, 4.2, 0xff1b1f26, 0xff262b34), (0.91, 0.05, 5.6, 0xff121419, 0xff1a1d24)] },
        "paper" => Style { sky: [rgb(0xf6f7f9), rgb(0xf0f2f6), rgb(0xe9ecf2), rgb(0xf4e9ec)], layers: &[(0.50, 0.09, 0.7, 0xffd9e1ed, 0xffe6e5ee), (0.63, 0.08, 2.9, 0xffcbd6e6, 0xffdcdbe8), (0.78, 0.07, 4.5, 0xffbccade, 0xffcfd0e2), (0.91, 0.05, 1.1, 0xffaebed6, 0xffc2c5db)] },
        _ => Style { sky: [rgb(0x0a1033), rgb(0x2a3a9c), rgb(0x8f5cc4), rgb(0xffa893)], layers: &[(0.46, 0.10, 0.2, 0xff5a5fd0, 0xffe58a96), (0.58, 0.09, 2.2, 0xff3546b8, 0xffa562b8), (0.73, 0.09, 4.1, 0xff1f2f8f, 0xff5b46ae), (0.88, 0.06, 5.5, 0xff121b5c, 0xff2b2c86)] },
    }
}

/// `name` is a built-in name, a `#rrggbb` color, or the path of a PNG file.
pub fn render(name: &str, w: i32, h: i32) -> Vec<u32> {
    if let Some(c) = name.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok()) { return vec![rgb(c & 0xffffff); (w * h) as usize]; }
    if name.starts_with('/') { if let Some(i) = image::load(name) { return cover(&i, w, h); } }
    let st = style(name);
    let mut px = vec![0u32; (w * h) as usize];
    let (fw, fh) = (w as f32, h as f32);
    let curves: Vec<Vec<f32>> = st.layers.iter().map(|&(b, a, p, _, _)| (0..w).map(|x| {
        let t = x as f32 / fw * std::f32::consts::TAU;
        fh * (b + a * ((t * 0.55 + p).sin() * 0.75 + (t * 1.3 + p * 1.7).sin() * 0.25) )
    }).collect()).collect();
    for y in 0..h {
        let v = (y as f32 / fh / 0.54 * 3.0).min(2.999); let k = v as usize; let f = v - k as f32;
        let sky = mix(st.sky[k], st.sky[k + 1], f);
        for x in 0..w {
            let u = x as f32 / fw;
            let mut c = f3(sky);
            for (i, &(_, _, _, l, r)) in st.layers.iter().enumerate() {
                let d = y as f32 - curves[i][x as usize];
                let cov = (d + 0.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    // soft contact shadow cast upwards by the layer in front
                    let s = (1.0 + d / (fh * 0.09)).clamp(0.0, 1.0); let k = 1.0 - 0.16 * s * s;
                    c = [c[0] * k, c[1] * k, c[2] * k];
                    continue;
                }
                let depth = (d / (fh * 0.30)).min(1.0);
                let (a, b) = (f3(l), f3(r));
                let glow = 1.10 - 0.28 * depth;
                for j in 0..3 { let q = (a[j] + (b[j] - a[j]) * u) * glow; c[j] += (q - c[j]) * cov; }
            }
            // ordered dither hides gradient banding
            let n = ((x * 7 + y * 13) ^ (x * 3 + y * 5)) & 7;
            let q = |v: f32| ((v + n as f32 / 8.0) as u32).min(255);
            px[(y * w + x) as usize] = 0xff000000 | q(c[0]) << 16 | q(c[1]) << 8 | q(c[2]);
        }
    }
    px
}
fn f3(c: Color) -> [f32; 3] { [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32] }
fn cover(i: &Image, w: i32, h: i32) -> Vec<u32> {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (iw, ih) = (i.w as f32 * k, i.h as f32 * k);
    let mut c = super::Canvas::new(w, h, 1.0); c.clear(rgb(0));
    c.image(&i.px, i.w, i.h, super::rect((w as f32 - iw) / 2.0, (h as f32 - ih) / 2.0, iw, ih), 0.0, 1.0);
    c.px
}

//! A plain RGBA image and the icon scaler.

/// An image with premultiplied RGBA pixels, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub pix: Vec<u8>,
}

impl Rgba {
    pub fn new(w: u32, h: u32) -> Rgba {
        Rgba {
            w,
            h,
            pix: vec![0; w as usize * h as usize * 4],
        }
    }

    /// Decodes a PNG file into premultiplied RGBA.
    pub fn from_png(b: &[u8]) -> Option<Rgba> {
        let mut d = png::Decoder::new(std::io::Cursor::new(b));
        d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = d.read_info().ok()?;
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).ok()?;
        let (w, h) = (info.width, info.height);
        let n = w as usize * h as usize;
        let mut pix = Vec::with_capacity(n * 4);
        let src = &buf[..info.buffer_size()];
        match info.color_type {
            png::ColorType::Rgba => {
                for p in src.chunks_exact(4) {
                    let a = p[3] as u32;
                    let pm = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                    pix.extend_from_slice(&[pm(p[0]), pm(p[1]), pm(p[2]), p[3]]);
                }
            }
            png::ColorType::Rgb => {
                for p in src.chunks_exact(3) {
                    pix.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for p in src.chunks_exact(2) {
                    let g = ((p[0] as u32 * p[1] as u32 + 127) / 255) as u8;
                    pix.extend_from_slice(&[g, g, g, p[1]]);
                }
            }
            png::ColorType::Grayscale => {
                for &g in src {
                    pix.extend_from_slice(&[g, g, g, 255]);
                }
            }
            png::ColorType::Indexed => return None, // EXPAND turns these into RGB(A)
        }
        (pix.len() == n * 4).then_some(Rgba { w, h, pix })
    }

    /// Encodes the image as a PNG file (straight alpha), for previews.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, self.w, self.h);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            let straight: Vec<u8> = self
                .pix
                .chunks_exact(4)
                .flat_map(|p| {
                    let a = p[3] as u32;
                    if a == 0 {
                        [0, 0, 0, 0]
                    } else {
                        let un = |c: u8| ((c as u32 * 255 + a / 2) / a).min(255) as u8;
                        [un(p[0]), un(p[1]), un(p[2]), p[3]]
                    }
                })
                .collect();
            w.write_image_data(&straight).unwrap();
        }
        out
    }
}

fn catmull_rom(t: f64) -> f64 {
    let t = t.abs();
    if t < 1.0 {
        (1.5 * t - 2.5) * t * t + 1.0
    } else if t < 2.0 {
        ((-0.5 * t + 2.5) * t - 4.0) * t + 2.0
    } else {
        0.0
    }
}

/// For each destination index, the source indexes and normalized weights.
/// When shrinking, the kernel is widened so every source pixel counts.
fn weights(src: u32, dst: u32) -> Vec<Vec<(usize, f64)>> {
    let scale = src as f64 / dst as f64;
    let wide = scale.max(1.0);
    let half = 2.0 * wide;
    (0..dst)
        .map(|d| {
            let center = (d as f64 + 0.5) * scale - 0.5;
            let lo = (center - half).ceil().max(0.0) as i64;
            let hi = ((center + half).floor() as i64).min(src as i64 - 1);
            let mut ws: Vec<(usize, f64)> = (lo..=hi)
                .map(|i| (i as usize, catmull_rom((i as f64 - center) / wide)))
                .filter(|w| w.1 != 0.0)
                .collect();
            let total: f64 = ws.iter().map(|w| w.1).sum();
            if total != 0.0 {
                for w in &mut ws {
                    w.1 /= total;
                }
            }
            ws
        })
        .collect()
}

/// src scaled to w x h with a Catmull-Rom filter, in premultiplied space.
pub fn scale_catmull_rom(src: &Rgba, w: u32, h: u32) -> Rgba {
    if w == 0 || h == 0 || src.w == 0 || src.h == 0 {
        return Rgba::new(w, h);
    }
    let (sw, sh) = (src.w as usize, src.h as usize);
    let xw = weights(src.w, w);
    let yw = weights(src.h, h);
    // Horizontal pass into floats.
    let mut tmp = vec![0f64; w as usize * sh * 4];
    for y in 0..sh {
        for (x, ws) in xw.iter().enumerate() {
            let mut acc = [0f64; 4];
            for &(i, k) in ws {
                let p = &src.pix[(y * sw + i) * 4..][..4];
                for c in 0..4 {
                    acc[c] += p[c] as f64 * k;
                }
            }
            tmp[(y * w as usize + x) * 4..][..4].copy_from_slice(&acc);
        }
    }
    // Vertical pass, clamped so color never exceeds alpha.
    let mut out = Rgba::new(w, h);
    for (y, ws) in yw.iter().enumerate() {
        for x in 0..w as usize {
            let mut acc = [0f64; 4];
            for &(i, k) in ws {
                let p = &tmp[(i * w as usize + x) * 4..][..4];
                for c in 0..4 {
                    acc[c] += p[c] * k;
                }
            }
            let a = acc[3].clamp(0.0, 255.0);
            let o = &mut out.pix[(y * w as usize + x) * 4..][..4];
            for c in 0..3 {
                o[c] = acc[c].clamp(0.0, a).round() as u8;
            }
            o[3] = a.round() as u8;
        }
    }
    out
}

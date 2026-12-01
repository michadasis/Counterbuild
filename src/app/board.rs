//! Reads the augments on the Tab scoreboard (ARAM Mayhem). It shows them as
//! icons only, so each one is matched against the augment icons: a white
//! glyph the game tints by tier.
//!
//! Mayhem draws most augments with a few shared glyphs (an anvil for item
//! augments, a starburst for damage, a shield for resilience) inside a ring
//! that differs from augment to augment. At scoreboard size the ring is a
//! couple of pixels wide, so it counts double, and icons that still look
//! alike are never named: about half of them can be read.

use crate::meta::AugIcon;
use crate::render::Rgba;

/// Glyphs are compared at this size.
const N: usize = 16;
type Vector = [f32; N * N];
/// How much more the ring around the glyph counts than the glyph.
const RING_WEIGHT: f32 = 2.0;
/// A slot matches an icon above this correlation, and only with a clear lead
/// over the next best icon.
const MIN_SCORE: f32 = 0.72;
const MIN_LEAD: f32 = 0.06;
/// Icons of one tier this alike can't be told apart.
const ALIKE: f32 = 0.92;

struct Glyph {
    name: String,
    tier: u8,
    /// Another icon of its tier looks the same.
    alike: bool,
    v: Vector,
}

/// The icons to match against, ready for comparing.
pub struct IconSet {
    glyphs: Vec<Glyph>,
    /// The average icon: what they all share says nothing about which one it is.
    mean: Vector,
}

fn dot(a: &Vector, b: &Vector) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// a minus b, scaled to unit length; None when nothing is left.
fn unit_diff(a: &Vector, b: &Vector) -> Option<Vector> {
    let mut v: Vector = std::array::from_fn(|i| a[i] - b[i]);
    let norm = dot(&v, &v).sqrt();
    if norm < 1e-6 {
        return None;
    }
    for x in &mut v {
        *x /= norm;
    }
    Some(v)
}

/// The square of side size at (x0, y0), sampled into an N x N grid of
/// brightness, its ring weighted, made zero mean and unit length.
fn sample(
    w: u32,
    h: u32,
    at: impl Fn(u32, u32) -> f32,
    x0: f64,
    y0: f64,
    size: f64,
) -> Option<Vector> {
    // A few points per cell, so thin strokes aren't missed.
    const K: usize = 3;
    let cell = size / N as f64;
    let mut v = [0f32; N * N];
    for gy in 0..N {
        for gx in 0..N {
            let mut sum = 0.0;
            for sy in 0..K {
                for sx in 0..K {
                    let x = x0 + (gx as f64 + (sx as f64 + 0.5) / K as f64) * cell;
                    let y = y0 + (gy as f64 + (sy as f64 + 0.5) / K as f64) * cell;
                    if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                        return None;
                    }
                    sum += at(x as u32, y as u32);
                }
            }
            let (dx, dy) = (
                gx as f32 + 0.5 - N as f32 / 2.0,
                gy as f32 + 0.5 - N as f32 / 2.0,
            );
            let ring = (dx * dx + dy * dy).sqrt() > 0.3 * N as f32;
            v[gy * N + gx] = sum / (K * K) as f32 * if ring { RING_WEIGHT } else { 1.0 };
        }
    }
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    for x in &mut v {
        *x -= mean;
    }
    unit_diff(&v, &[0.0; N * N])
}

fn luma(img: &Rgba, x: u32, y: u32) -> f32 {
    let o = ((y * img.w + x) * 4) as usize;
    let p = &img.pix[o..o + 3];
    (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0
}

/// The pixels of a square around (cx, cy).
fn pixels(img: &Rgba, cx: f64, cy: f64, size: f64) -> Vec<[f32; 3]> {
    let (x0, y0) = (
        (cx - size / 2.0).max(0.0) as u32,
        (cy - size / 2.0).max(0.0) as u32,
    );
    let (x1, y1) = (
        ((cx + size / 2.0) as u32).min(img.w),
        ((cy + size / 2.0) as u32).min(img.h),
    );
    let mut px = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let o = ((y * img.w + x) * 4) as usize;
            let p = &img.pix[o..o + 3];
            px.push([p[0] as f32, p[1] as f32, p[2] as f32]);
        }
    }
    px
}

fn lum(p: &[f32; 3]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

impl IconSet {
    pub fn new(icons: &[AugIcon]) -> IconSet {
        let mut glyphs: Vec<Glyph> = icons
            .iter()
            .filter_map(|a| {
                // Premultiplied, so a white glyph's brightness is its coverage.
                let img = Rgba::from_png(&a.png)?;
                let side = img.w.min(img.h) as f64;
                let v = sample(img.w, img.h, |x, y| luma(&img, x, y), 0.0, 0.0, side)?;
                Some(Glyph {
                    name: a.name.clone(),
                    tier: a.tier,
                    alike: a.shared,
                    v,
                })
            })
            .collect();
        let mut mean = [0f32; N * N];
        for g in &glyphs {
            for (m, x) in mean.iter_mut().zip(&g.v) {
                *m += x / glyphs.len() as f32;
            }
        }
        glyphs.retain_mut(|g| match unit_diff(&g.v, &mean) {
            Some(v) => {
                g.v = v;
                true
            }
            None => false,
        });
        let alike: Vec<bool> = glyphs
            .iter()
            .map(|g| {
                glyphs
                    .iter()
                    .any(|o| o.tier == g.tier && o.name != g.name && dot(&o.v, &g.v) > ALIKE)
            })
            .collect();
        for (g, a) in glyphs.iter_mut().zip(alike) {
            g.alike |= a;
        }
        IconSet { glyphs, mean }
    }

    /// How many icons can be told apart from the others.
    pub fn readable(&self) -> usize {
        self.glyphs.iter().filter(|g| !g.alike).count()
    }

    /// The augment whose icon is in the square of side size around (cx, cy)
    /// of img, searching a few pixels around it, or None when no icon matches
    /// clearly. Only icons of the tier the slot's color shows are compared.
    pub fn read_slot(&self, img: &Rgba, cx: f64, cy: f64, size: f64) -> Option<&str> {
        let tier = slot_tier(img, cx, cy, size)?;
        // Brightness as a share of the glyph's, whatever its tint.
        let mut ls: Vec<f32> = pixels(img, cx, cy, size).iter().map(lum).collect();
        ls.sort_by(|a, b| b.total_cmp(a));
        let top = (ls.get(ls.len() / 20).copied()? / 255.0).max(0.05);
        let at = |x: u32, y: u32| (luma(img, x, y) / top).min(1.0);
        let r = (size * 0.2).round() as i32;
        let mut samples = Vec::new();
        for dy in -r..=r {
            for dx in -r..=r {
                for s in [0.92, 1.0] {
                    let sz = size * s;
                    let (x0, y0) = (cx + dx as f64 - sz / 2.0, cy + dy as f64 - sz / 2.0);
                    if let Some(v) =
                        sample(img.w, img.h, at, x0, y0, sz).and_then(|v| unit_diff(&v, &self.mean))
                    {
                        samples.push(v);
                    }
                }
            }
        }
        // The best score of each icon over the positions tried.
        let mut best: Vec<(f32, &Glyph)> = self
            .glyphs
            .iter()
            .filter(|g| g.tier == tier)
            .map(|g| {
                let s = samples
                    .iter()
                    .map(|v| dot(v, &g.v))
                    .fold(f32::MIN, f32::max);
                (s, g)
            })
            .collect();
        best.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (s1, g1) = *best.first()?;
        // The runner-up with another picture (a shared one scores the same).
        let s2 = best
            .iter()
            .skip(1)
            .find(|(_, g)| g.v != g1.v)
            .map_or(0.0, |b| b.0);
        (s1 >= MIN_SCORE && s1 - s2 >= MIN_LEAD && !g1.alike).then_some(g1.name.as_str())
    }
}

/// The tier a slot's tint shows: grey for silver, beige for gold, pink or
/// purple for prismatic. None when the slot has no bright glyph of those
/// colors on a dark square.
fn slot_tier(img: &Rgba, cx: f64, cy: f64, size: f64) -> Option<u8> {
    let mut px = pixels(img, cx, cy, size);
    if px.len() < 16 {
        return None;
    }
    px.sort_by(|a, b| lum(b).total_cmp(&lum(a)));
    let glyph = &px[..px.len() / 6];
    let n = glyph.len() as f32;
    let [r, g, b] = glyph
        .iter()
        .fold([0.0; 3], |s, p| [s[0] + p[0], s[1] + p[1], s[2] + p[2]])
        .map(|c| c / n);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let dark = lum(&px[px.len() * 3 / 4]);
    if mx < 90.0 || mx - dark < 50.0 {
        return None;
    }
    if (mx - mn) / mx < 0.12 {
        return Some(0);
    }
    let hue = if mx == r {
        60.0 * ((g - b) / (mx - mn)).rem_euclid(6.0)
    } else if mx == g {
        60.0 * ((b - r) / (mx - mn) + 2.0)
    } else {
        60.0 * ((r - g) / (mx - mn) + 4.0)
    };
    match hue {
        h if (15.0..=65.0).contains(&h) => Some(1),
        h if (250.0..=345.0).contains(&h) => Some(2),
        _ => None,
    }
}

/// Where each team's side of the scoreboard is captured, in pixels of a
/// 1080p screen: x from the screen's center, blue team first.
pub const PANEL_X: [f64; 2] = [-850.0, 410.0];
pub const PANEL_Y: f64 = 340.0;
pub const PANEL_W: f64 = 150.0;
pub const PANEL_H: f64 = 420.0;
/// The first row of icons, the step between rows of players, and where the
/// icons sit in a row: three on top and one below, about 24 px each.
const FIRST_ROW: f64 = 372.0;
const ROW_STEP: f64 = 76.0;
const ICON_X: f64 = 30.0;
const ICON: f64 = 24.0;
const ICON_STEP: f64 = 31.0;
const ROWS: usize = 5;

/// The augments on one side of the scoreboard, captured at PANEL_* and
/// scaled to 1080p: for each row of players, the names read in it. Empty
/// when the scoreboard isn't up.
pub fn read_panel(img: &Rgba, set: &IconSet) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut found = 0;
    for r in 0..ROWS {
        let top = FIRST_ROW + r as f64 * ROW_STEP - PANEL_Y;
        let mut names: Vec<String> = Vec::new();
        // The icon below may sit under any of the three.
        let slots = (0..3)
            .map(|i| (i, top))
            .chain((0..3).map(|i| (i, top + ICON + 4.0)));
        for (i, y) in slots {
            let cx = ICON_X + i as f64 * ICON_STEP + ICON / 2.0;
            if let Some(n) = set.read_slot(img, cx, y + ICON / 2.0, ICON * 0.8) {
                if !names.iter().any(|m| m == n) {
                    names.push(n.to_string());
                }
            }
        }
        found += names.len();
        rows.push(names);
    }
    // One match could be chance; a scoreboard shows several.
    if found < 2 {
        return Vec::new();
    }
    rows
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn icon(name: &str, tier: u8, file: &str) -> AugIcon {
        let p = format!(
            "{}/testdata/augment_icons/{file}_small.png",
            env!("CARGO_MANIFEST_DIR")
        );
        AugIcon {
            id: 0,
            name: name.into(),
            tier,
            png: std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}")),
            shared: false,
        }
    }

    pub(crate) fn test_icons() -> Vec<AugIcon> {
        vec![
            icon("Courage of the Colossus", 2, "courageofthecolossus"),
            icon("Goliath", 2, "goliath"),
            icon("Eureka", 2, "eureka"),
            icon("Blunt Force", 0, "bluntforce"),
            icon("Deft", 0, "deft"),
            icon("Don't Blink", 0, "dontblink"),
            icon("ADAPt", 0, "adapt"),
            icon("Upgrade Zhonya's", 0, "upgradezh"),
            icon("Heavy Hitter", 0, "heavyhitter"),
            icon("Big Brain", 1, "bigbrain"),
            icon("Perseverance", 1, "perseverance"),
            icon("Typhoon", 0, "typhoon"),
        ]
    }

    fn tint(tier: u8) -> [f64; 3] {
        match tier {
            0 => [190.0, 195.0, 200.0],
            1 => [225.0, 200.0, 150.0],
            _ => [220.0, 130.0, 230.0],
        }
    }

    /// Draws an icon the way the scoreboard does: tinted, shrunk to side s,
    /// on a dark square.
    pub(crate) fn draw(img: &mut Rgba, a: &AugIcon, x: f64, y: f64, s: f64) {
        let src = Rgba::from_png(&a.png).unwrap();
        for yy in (y - 3.0) as u32..(y + s + 3.0) as u32 {
            for xx in (x - 3.0) as u32..(x + s + 3.0) as u32 {
                let o = ((yy * img.w + xx) * 4) as usize;
                img.pix[o..o + 3].copy_from_slice(&[22, 20, 26]);
            }
        }
        let c = tint(a.tier);
        let step = src.w as f64 / s;
        for py in 0..s.ceil() as u32 {
            for px in 0..s.ceil() as u32 {
                // The average coverage of the source pixels under this one.
                let (sx, sy) = (px as f64 * step, py as f64 * step);
                let (mut cov, mut k) = (0.0, 0.0);
                let mut yy = sy;
                while yy < (sy + step).min(src.h as f64) {
                    let mut xx = sx;
                    while xx < (sx + step).min(src.w as f64) {
                        cov += src.pix[((yy as u32 * src.w + xx as u32) * 4) as usize] as f64;
                        k += 1.0;
                        xx += 1.0;
                    }
                    yy += 1.0;
                }
                let cov = if k > 0.0 { cov / k / 255.0 } else { 0.0 };
                let o = (((y as u32 + py) * img.w + x as u32 + px) * 4) as usize;
                for ch in 0..3 {
                    let d = img.pix[o + ch] as f64;
                    img.pix[o + ch] = (d + (c[ch] - d) * cov).round() as u8;
                }
            }
        }
    }

    /// A noisy dark blue background, like the scoreboard's.
    pub(crate) fn backdrop(w: u32, h: u32, seed: u64) -> Rgba {
        let mut img = Rgba::new(w, h);
        let mut s = seed;
        for p in img.pix.chunks_exact_mut(4) {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let n = (s % 12) as u8;
            p.copy_from_slice(&[38 + n, 44 + n, 60 + n, 255]);
        }
        img
    }

    #[test]
    fn reads_icons_and_skips_lookalikes() {
        let icons = test_icons();
        let set = IconSet::new(&icons);
        let mut read = 0;
        for (i, a) in icons.iter().enumerate() {
            let mut img = backdrop(80, 80, i as u64 + 1);
            let (x, y) = (
                30.0 + (i % 3) as f64 * 0.5 - 0.5,
                30.0 - (i % 2) as f64 * 0.7,
            );
            draw(&mut img, a, x, y, 19.0);
            if let Some(n) = set.read_slot(&img, 40.0, 40.0, 19.2) {
                assert_eq!(n, a.name, "misread");
                read += 1;
            }
        }
        assert!(read >= icons.len() / 2, "read only {read}");
        // The anchor is unlike anything else.
        let mut img = backdrop(80, 80, 99);
        draw(&mut img, &icons[0], 30.0, 30.0, 19.0);
        assert_eq!(
            set.read_slot(&img, 40.0, 40.0, 19.2),
            Some("Courage of the Colossus")
        );
        // A slot in another tier's color is only compared with that tier.
        let mut gold = icons[0].clone();
        gold.tier = 1;
        let mut img = backdrop(80, 80, 7);
        draw(&mut img, &gold, 30.0, 30.0, 19.0);
        assert_eq!(set.read_slot(&img, 40.0, 40.0, 19.2), None);
        // Nothing there: no tier, no match.
        assert_eq!(set.read_slot(&backdrop(80, 80, 3), 40.0, 40.0, 19.2), None);
    }

    /// A scoreboard side with augments in two rows.
    #[test]
    fn reads_a_panel() {
        let icons = test_icons();
        let set = IconSet::new(&icons);
        let mut img = backdrop(PANEL_W as u32, PANEL_H as u32, 5);
        for (row, i, below, a) in [(0, 0, false, 0), (0, 1, false, 11), (2, 0, true, 2)] {
            let x = ICON_X + i as f64 * ICON_STEP + 2.5;
            let y = FIRST_ROW - PANEL_Y + row as f64 * ROW_STEP + 2.5;
            let y = if below { y + ICON + 4.0 } else { y };
            draw(&mut img, &icons[a], x, y, 19.0);
        }
        let rows = read_panel(&img, &set);
        assert_eq!(rows.len(), ROWS);
        assert_eq!(rows[0], ["Courage of the Colossus", "Typhoon"]);
        assert_eq!(rows[2], ["Eureka"]);
        assert!(rows[1].is_empty() && rows[3].is_empty());
        let empty = backdrop(PANEL_W as u32, PANEL_H as u32, 6);
        assert!(read_panel(&empty, &set).is_empty());
    }
}

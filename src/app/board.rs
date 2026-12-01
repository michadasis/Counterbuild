//! Reads the augments on the Tab scoreboard (ARAM Mayhem). It shows them as
//! icons only, so each one is matched against the augment icons.
//!
//! The scoreboard draws only an icon's glyph, tinted by tier: the ring
//! around it in the icon files is almost invisible there. Mayhem reuses its
//! glyphs (an anvil for item augments, a starburst for damage, a shield for
//! resilience), so a slot often shows one of a few augments that look the
//! same. Then it reads as that group, which still says what kind of augment
//! it is; the card you picked it from tells your own ones apart.

use crate::meta::AugIcon;
use crate::render::Rgba;

/// Glyphs are compared at this size.
const N: usize = 16;
type Vector = [f32; N * N];
/// The dim ring around a glyph is cut away below this share of its brightness.
const CUT: f32 = 0.55;
/// A slot matches above this correlation, and only with a clear lead over
/// the best icon that doesn't look the same.
const MIN_SCORE: f32 = 0.72;
const MIN_LEAD: f32 = 0.06;
/// Icons of one tier this alike look the same on the scoreboard.
const ALIKE: f32 = 0.92;

struct Glyph {
    name: String,
    tier: u8,
    v: Vector,
    /// The icons of its tier that look the same, itself included.
    group: Vec<usize>,
}

/// The icons to match against, ready for comparing.
pub struct IconSet {
    glyphs: Vec<Glyph>,
    /// The average glyph: what they all share says nothing about which one it is.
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
/// glyph coverage (0..1), made zero mean and unit length.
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
            v[gy * N + gx] = sum / (K * K) as f32;
        }
    }
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    for x in &mut v {
        *x -= mean;
    }
    unit_diff(&v, &[0.0; N * N])
}

/// Brightness 0..1 as glyph coverage: top is the glyph's own brightness.
fn coverage(l: f32, top: f32) -> f32 {
    ((l / top - CUT) / (1.0 - CUT)).clamp(0.0, 1.0)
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
                let at = |x, y| coverage(luma(&img, x, y), 1.0);
                let v = sample(img.w, img.h, at, 0.0, 0.0, side)?;
                Some(Glyph {
                    name: a.name.clone(),
                    tier: a.tier,
                    v,
                    group: Vec::new(),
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
        let groups: Vec<Vec<usize>> = glyphs
            .iter()
            .map(|g| {
                (0..glyphs.len())
                    .filter(|&j| glyphs[j].tier == g.tier && dot(&glyphs[j].v, &g.v) > ALIKE)
                    .collect()
            })
            .collect();
        for (g, group) in glyphs.iter_mut().zip(groups) {
            g.group = group;
        }
        IconSet { glyphs, mean }
    }

    /// How many icons look like no other.
    pub fn unique(&self) -> usize {
        self.glyphs.iter().filter(|g| g.group.len() == 1).count()
    }

    /// The augments the icon in the box of side size around (cx, cy) of img
    /// can be: one name, or the few whose icons look the same. None when no
    /// icon matches clearly. A few pixels around it are searched, and only
    /// icons of the tier the box shows are compared.
    pub fn read_slot(&self, img: &Rgba, cx: f64, cy: f64, size: f64) -> Option<Vec<String>> {
        let tier = slot_tier(img, cx, cy, size)?;
        let size = size * GLYPH;
        let mut ls: Vec<f32> = pixels(img, cx, cy, size).iter().map(lum).collect();
        ls.sort_by(|a, b| b.total_cmp(a));
        let top = (ls.get(ls.len() / 20).copied()? / 255.0).max(0.05);
        let at = |x: u32, y: u32| coverage(luma(img, x, y), top);
        let mut samples = Vec::new();
        for dy in -2..=2 {
            for dx in -2..=2 {
                for s in [0.9, 1.0, 1.1] {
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
        let scores: Vec<(usize, f32)> = (0..self.glyphs.len())
            .filter(|&i| self.glyphs[i].tier == tier)
            .map(|i| {
                let v = &self.glyphs[i].v;
                let s = samples.iter().map(|x| dot(x, v)).fold(f32::MIN, f32::max);
                (i, s)
            })
            .collect();
        let &(best, s1) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        let group = &self.glyphs[best].group;
        let s2 = scores
            .iter()
            .filter(|(i, _)| !group.contains(i))
            .map(|s| s.1)
            .fold(0.0, f32::max);
        (s1 >= MIN_SCORE && s1 - s2 >= MIN_LEAD)
            .then(|| group.iter().map(|&i| self.glyphs[i].name.clone()).collect())
    }
}

/// The tier of the icon in the box of side size around (cx, cy): prismatic
/// boxes have a purple frame, and the glyph's tint tells silver (grey) from
/// gold (beige). None when the box has no bright glyph on a dark square.
fn slot_tier(img: &Rgba, cx: f64, cy: f64, size: f64) -> Option<u8> {
    let frame: Vec<[f32; 3]> = pixels(img, cx, cy, size)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| {
            let side = size as usize;
            let (x, y) = (i % side, i / side);
            x.min(y).min(side - 1 - x).min(side - 1 - y) < 2
        })
        .map(|p| p.1)
        .collect();
    let n = frame.len().max(1) as f32;
    let [fr, fg, fb] = frame
        .iter()
        .fold([0.0; 3], |s, p| [s[0] + p[0], s[1] + p[1], s[2] + p[2]])
        .map(|c| c / n);
    let purple = fb > 45.0 && fb - fg > 10.0 && fr >= fg - 2.0;
    let mut px = pixels(img, cx, cy, size * GLYPH);
    if px.len() < 16 {
        return None;
    }
    px.sort_by(|a, b| lum(b).total_cmp(&lum(a)));
    let glyph = &px[..px.len() / 12];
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
    if purple {
        return Some(2);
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
    (15.0..=65.0).contains(&hue).then_some(1)
}

/// Where each team's side of the scoreboard is captured, in pixels of a
/// 1080p screen: x from the screen's center, blue team first.
pub const PANEL_X: [f64; 2] = [-850.0, 410.0];
pub const PANEL_Y: f64 = 340.0;
pub const PANEL_W: f64 = 150.0;
pub const PANEL_H: f64 = 420.0;
/// Each player's augments are in a grid of 3 x 2 boxes, 27 px wide and 29 px
/// apart: the first three on top, the fourth under the first. FIRST_ROW is
/// the top of the first player's boxes, ICON_X their left edge in the panel.
/// Measured on a 1080p screenshot.
const FIRST_ROW: f64 = 368.0;
const ROW_STEP: f64 = 76.0;
const ICON_X: f64 = 30.0;
const ICON: f64 = 27.0;
const ICON_STEP: f64 = 29.0;
const BELOW: f64 = 31.0;
const ROWS: usize = 5;
/// The glyph's square inside its box, as a share of the box.
const GLYPH: f64 = 0.8;

/// What one side of the scoreboard (captured at PANEL_* and scaled to 1080p)
/// shows: for each row of players, each augment read, as the names it can
/// be. Empty when the scoreboard isn't up.
pub fn read_panel(img: &Rgba, set: &IconSet) -> Vec<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut found = 0;
    for r in 0..ROWS {
        let top = FIRST_ROW + r as f64 * ROW_STEP - PANEL_Y;
        let slots = (0..3).map(|i| (i, top)).chain([(0, top + BELOW)]);
        let mut augs = Vec::new();
        for (i, y) in slots {
            let cx = ICON_X + i as f64 * ICON_STEP + ICON / 2.0;
            if let Some(names) = set.read_slot(img, cx, y + ICON / 2.0, ICON) {
                augs.push(names);
            }
        }
        found += augs.len();
        rows.push(augs);
    }
    // One match could be chance; a scoreboard shows several.
    if found < 2 {
        return Vec::new();
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testdata(f: &str) -> Vec<u8> {
        let p = format!("{}/testdata/{f}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
    }

    /// Every ARAM Mayhem augment icon, as CommunityDragon has them.
    fn all_icons() -> Vec<AugIcon> {
        #[derive(serde::Deserialize)]
        struct E {
            id: i32,
            name: String,
            tier: u8,
            file: String,
        }
        let list: Vec<E> = serde_json::from_slice(&testdata("augment_icons/list.json")).unwrap();
        list.into_iter()
            .map(|e| AugIcon {
                id: e.id,
                name: e.name,
                tier: e.tier,
                png: testdata(&format!("augment_icons/{}", e.file)),
            })
            .collect()
    }

    fn panel(side: &str) -> Rgba {
        Rgba::from_png(&testdata(&format!("scoreboard_{side}.png"))).unwrap()
    }

    fn set() -> &'static IconSet {
        static SET: std::sync::OnceLock<IconSet> = std::sync::OnceLock::new();
        SET.get_or_init(|| IconSet::new(&all_icons()))
    }

    fn read(side: &str, row: usize, slot: usize) -> Option<Vec<String>> {
        let top = FIRST_ROW + row as f64 * ROW_STEP - PANEL_Y;
        let (i, y) = if slot == 3 {
            (0, top + BELOW)
        } else {
            (slot, top)
        };
        let cx = ICON_X + i as f64 * ICON_STEP + ICON / 2.0;
        set().read_slot(&panel(side), cx, y + ICON / 2.0, ICON)
    }

    /// A real scoreboard (a 1456x819 screenshot scaled back to 1080p): the
    /// augments whose glyph is their own read as one name, and the anchor
    /// that four prismatic augments share reads as all four.
    #[test]
    fn real_scoreboard() {
        let one = |n: &str| Some(vec![n.to_string()]);
        assert_eq!(read("left", 0, 0), one("Stackosaurus Rex"));
        assert_eq!(read("left", 2, 2), one("Ultimate Unstoppable"));
        assert_eq!(read("right", 2, 3), one("Jeweled Gauntlet"));
        assert_eq!(read("right", 3, 3), one("Jeweled Gauntlet"));
        let mut anchor = read("right", 3, 2).unwrap();
        anchor.sort();
        assert_eq!(
            anchor,
            [
                "Courage of the Colossus",
                "Dimension Shift",
                "Prom Queen",
                "Squishy Slappy Grab"
            ]
        );
        // The hourglass is one of the prismatic augments drawn with it.
        let hourglass = read("left", 0, 3).unwrap();
        assert!(hourglass.contains(&"Archmage".to_string()), "{hourglass:?}");
        // A pale glyph in a purple frame is prismatic, not silver.
        let pale = read("left", 4, 3).unwrap();
        assert!(pale.contains(&"Master of Duality".to_string()), "{pale:?}");
        for side in ["left", "right"] {
            let rows = read_panel(&panel(side), set());
            assert_eq!(rows.len(), ROWS, "{side}");
            let n: usize = rows.iter().map(|r| r.len()).sum();
            assert!(n >= 10, "{side}: read {n} of 20: {rows:?}");
        }
        assert!(set().unique() > 20, "{}", set().unique());
    }

    /// No glyph, or a glyph in a color no tier has: nothing is read.
    #[test]
    fn empty_slots() {
        let img = panel("left");
        // The empty boxes right of each player's fourth augment.
        let top = FIRST_ROW - PANEL_Y + BELOW;
        for i in 1..3 {
            let cx = ICON_X + i as f64 * ICON_STEP + ICON / 2.0;
            assert_eq!(set().read_slot(&img, cx, top + ICON / 2.0, ICON), None);
        }
        let mut dark = Rgba::new(PANEL_W as u32, PANEL_H as u32);
        for p in dark.pix.chunks_exact_mut(4) {
            p.copy_from_slice(&[30, 36, 50, 255]);
        }
        assert!(read_panel(&dark, set()).is_empty());
    }
}

//! Draws the overlay into an RGBA image (premultiplied alpha), independent
//! of the windowing system.

mod image;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ab_glyph::{point, Font, FontVec, Glyph, PxScale};

pub use self::image::{scale_catmull_rom, Rgba};
use crate::engine::{AugmentCard, BuyAdvice, Result};

static GO_REGULAR: &[u8] = include_bytes!("fonts/Go-Regular.ttf");
static GO_BOLD: &[u8] = include_bytes!("fonts/Go-Bold.ttf");

/// Supplies item and champion pictures; None means "not loaded yet".
pub trait Icons {
    fn item(&self, id: i32) -> Option<Arc<Rgba>>;
    fn champion(&self, id: &str) -> Option<Arc<Rgba>>;
}

/// Controls size and look.
#[derive(Clone, Debug, Default)]
pub struct Style {
    pub scale: f64,
    pub opacity: f64,
    pub hotkey: String,
}

/// A color with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nrgba(pub u8, pub u8, pub u8, pub u8);

const C_BG: Nrgba = Nrgba(4, 12, 22, 226);
const C_BORDER: Nrgba = Nrgba(200, 170, 110, 130);
const C_GOLD: Nrgba = Nrgba(200, 170, 110, 255);
const C_LIGHT: Nrgba = Nrgba(240, 230, 210, 255);
const C_MUTED: Nrgba = Nrgba(165, 160, 145, 255);
const C_DIM: Nrgba = Nrgba(105, 104, 98, 255);
const C_PHYS: Nrgba = Nrgba(232, 108, 71, 255);
const C_MAGIC: Nrgba = Nrgba(91, 163, 232, 255);
const C_TEAL: Nrgba = Nrgba(10, 200, 185, 255);
const C_WARN: Nrgba = Nrgba(236, 142, 64, 255);
const C_ROW_HI: Nrgba = Nrgba(200, 170, 110, 22);
const C_SLOT: Nrgba = Nrgba(30, 35, 40, 255);
const C_RULE: Nrgba = Nrgba(200, 170, 110, 55);

const W_REGULAR: usize = 0;
const W_SEMI: usize = 1;
const W_BOLD: usize = 2;

/// Caches fonts and scaled icons.
pub struct Renderer {
    fonts: [Arc<FontVec>; 3],
    icons: HashMap<IconKey, Rgba>,
}

/// An icon image at a size. Holding the image in the key keeps it alive, so
/// its address can't be reused by another image.
struct IconKey(Arc<Rgba>, u32, u32);

impl PartialEq for IconKey {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0) && self.1 == o.1 && self.2 == o.2
    }
}
impl Eq for IconKey {}
impl std::hash::Hash for IconKey {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (Arc::as_ptr(&self.0) as usize, self.1, self.2).hash(h);
    }
}

fn load_font(b: Vec<u8>) -> Option<Arc<FontVec>> {
    FontVec::try_from_vec(b).ok().map(Arc::new)
}

impl Renderer {
    /// Loads Segoe UI when available (Windows) and falls back to the embedded Go fonts.
    pub fn new(font_dirs: &[&Path]) -> Renderer {
        let tr = |names: &[&str]| {
            for d in font_dirs {
                for n in names {
                    if let Some(f) = std::fs::read(d.join(n)).ok().and_then(load_font) {
                        return Some(f);
                    }
                }
            }
            None
        };
        let regular = tr(&["segoeui.ttf", "SegoeUI.ttf", "arial.ttf", "DejaVuSans.ttf"])
            .unwrap_or_else(|| load_font(GO_REGULAR.to_vec()).unwrap());
        let semi = tr(&[
            "seguisb.ttf",
            "segoeuib.ttf",
            "arialbd.ttf",
            "DejaVuSans-Bold.ttf",
        ]);
        let bold = tr(&[
            "segoeuib.ttf",
            "seguisb.ttf",
            "arialbd.ttf",
            "DejaVuSans-Bold.ttf",
        ]);
        let semi = semi.unwrap_or_else(|| load_font(GO_BOLD.to_vec()).unwrap());
        let bold = bold.unwrap_or_else(|| semi.clone());
        Renderer {
            fonts: [regular, semi, bold],
            icons: HashMap::new(),
        }
    }

    /// src scaled to w x h, reusing earlier results: scaling the icons with a
    /// high-quality filter was about half the cost of a redraw.
    fn scaled(&mut self, src: &Arc<Rgba>, w: u32, h: u32) -> &Rgba {
        let k = IconKey(src.clone(), w, h);
        if !self.icons.contains_key(&k) {
            if self.icons.len() >= 256 {
                self.icons.clear();
            }
            let img = scale_catmull_rom(src, w, h);
            self.icons.insert(IconKey(src.clone(), w, h), img);
        }
        &self.icons[&k]
    }

    fn canvas(&mut self, h: f64, st: &Style) -> Canvas<'_> {
        let s = if st.scale <= 0.0 { 1.0 } else { st.scale };
        let op = if st.opacity <= 0.0 || st.opacity > 1.0 {
            1.0
        } else {
            st.opacity
        };
        let img = Rgba::new((PANEL_W * s).ceil() as u32, (h * s).ceil() as u32);
        Canvas {
            img,
            s,
            opacity: op,
            r: self,
        }
    }

    /// A small one-line panel (loading, errors).
    pub fn status(&mut self, msg: &str, st: &Style) -> Rgba {
        let mut c = self.canvas(46.0, st);
        c.fill_rrect(0.5, 0.5, PANEL_W - 1.0, 45.0, 8.0, C_BG);
        c.stroke_rrect(0.5, 0.5, PANEL_W - 1.0, 45.0, 8.0, 1.0, C_BORDER);
        c.text("COUNTERBUILD", 12.0, 18.0, W_BOLD, 10.0, C_GOLD, 1.2);
        let m = c.fit(msg, W_REGULAR, 12.0, PANEL_W - 24.0);
        c.text(&m, 12.0, 36.0, W_REGULAR, 12.0, C_MUTED, 0.0);
        c.img
    }

    /// The full overlay for a recommendation.
    pub fn render(&mut self, res: &Result, ic: Option<&dyn Icons>, st: &Style) -> Rgba {
        const PAD: f64 = 12.0;
        let inner = PANEL_W - 2.0 * PAD;

        // Height pass.
        let mut h = PAD + 16.0 + 18.0 + 26.0 + 50.0 + 12.0 + 16.0;
        h += res.picks.len() as f64 * 50.0;
        if !res.augments.is_empty() {
            h += 12.0 + 16.0 + res.augments.len() as f64 * 24.0 + 6.0;
        }
        if res.boots.is_some() {
            h += 34.0;
        }
        if res.buy_now.is_some() {
            h += 46.0;
        }
        if res.counter.is_some() {
            h += 46.0;
        }
        h += PAD - 4.0;
        let mut c = self.canvas(h, st);
        c.fill_rrect(0.5, 0.5, PANEL_W - 1.0, h - 1.0, 9.0, C_BG);
        c.stroke_rrect(0.5, 0.5, PANEL_W - 1.0, h - 1.0, 9.0, 1.0, C_BORDER);

        let mut y = PAD;
        // Header: brand + gold.
        c.text("COUNTERBUILD", PAD, y + 10.0, W_BOLD, 10.0, C_GOLD, 1.4);
        let gs = format!("{} g", gold(res.gold));
        let gw = c.measure(&gs, W_SEMI, 12.0);
        c.text(
            &gs,
            PANEL_W - PAD - gw,
            y + 11.0,
            W_SEMI,
            12.0,
            C_LIGHT,
            0.0,
        );
        c.fill_circle(PANEL_W - PAD - gw - 8.0, y + 7.0, 4.0, C_GOLD);
        y += 16.0;
        let sub = format!(
            "{}  ·  {}  ·  Lv {}",
            res.champion, res.archetype, res.level
        );
        let sub = c.fit(&sub, W_REGULAR, 12.0, inner);
        c.text(&sub, PAD, y + 12.0, W_REGULAR, 12.0, C_MUTED, 0.0);
        y += 18.0;

        // Enemy damage split.
        let ad = (res.enemy_phys * 100.0).round() as i64;
        c.text(
            &format!("AD {ad}%"),
            PAD,
            y + 9.0,
            W_SEMI,
            10.0,
            C_PHYS,
            0.0,
        );
        let ap_s = format!("AP {}%", 100 - ad);
        let apw = c.measure(&ap_s, W_SEMI, 10.0);
        c.text(
            &ap_s,
            PANEL_W - PAD - apw,
            y + 9.0,
            W_SEMI,
            10.0,
            C_MAGIC,
            0.0,
        );
        let lbl = "ENEMY DAMAGE";
        let lw = c.measure(lbl, W_BOLD, 9.0);
        c.text(
            lbl,
            PAD + inner / 2.0 - lw / 2.0 - 3.0,
            y + 9.0,
            W_BOLD,
            9.0,
            C_DIM,
            0.6,
        );
        let by = y + 14.0;
        c.fill_rrect(PAD, by, inner, 5.0, 2.5, C_MAGIC);
        if res.enemy_phys > 0.01 {
            c.fill_rrect(PAD, by, (inner * res.enemy_phys).max(5.0), 5.0, 2.5, C_PHYS);
        }
        y += 26.0;

        // Enemy strip.
        let n = res.enemies.len();
        if n > 0 {
            let sz = 30.0;
            let gap = if n == 1 {
                0.0
            } else {
                (inner - n as f64 * sz) / (n as f64 - 1.0).max(1.0)
            };
            for (i, e) in res.enemies.iter().enumerate() {
                let x = PAD + i as f64 * (sz + gap);
                let (bc, bw) = if e.fed {
                    (C_GOLD, 2.0)
                } else {
                    (mix(C_PHYS, C_MAGIC, 1.0 - e.phys), 1.5)
                };
                let img = ic.and_then(|ic| ic.champion(&e.champ_id));
                c.icon(img.as_ref(), x, y, sz, bc, bw, &e.name);
                if e.fed {
                    c.fill_circle(x + sz - 2.0, y + 2.0, 4.5, C_GOLD);
                    c.text(
                        "!",
                        x + sz - 3.6,
                        y + 5.6,
                        W_BOLD,
                        8.0,
                        Nrgba(20, 16, 8, 255),
                        0.0,
                    );
                }
                let kda = format!("{}/{}/{}", e.k, e.d, e.a);
                let kw = c.measure(&kda, W_REGULAR, 10.0);
                let kc = if e.fed { C_GOLD } else { C_MUTED };
                c.text(
                    &kda,
                    x + sz / 2.0 - kw / 2.0,
                    y + sz + 12.0,
                    W_REGULAR,
                    10.0,
                    kc,
                    0.0,
                );
            }
        }
        y += 50.0;

        // Augment cards on screen (ARAM Mayhem), shown first while the choice is open.
        if !res.augments.is_empty() {
            c.fill_rrect(PAD, y, inner, 1.0, 0.0, C_RULE);
            y += 12.0;
            c.text("AUGMENT PICK", PAD, y + 9.0, W_BOLD, 9.0, C_DIM, 1.2);
            let src = "OP.GG tier";
            let sw = c.measure(src, W_REGULAR, 9.5);
            c.text(src, PANEL_W - PAD - sw, y + 9.0, W_REGULAR, 9.5, C_DIM, 0.0);
            y += 16.0;
            for a in &res.augments {
                let vc = match a.verdict.as_str() {
                    "Take" => {
                        c.fill_rrect(PAD - 6.0, y - 2.0, inner + 12.0, 22.0, 5.0, C_ROW_HI);
                        C_TEAL
                    }
                    "Reroll" => C_WARN,
                    _ => C_MUTED,
                };
                c.text(
                    &a.verdict.to_uppercase(),
                    PAD,
                    y + 13.0,
                    W_BOLD,
                    9.5,
                    vc,
                    0.8,
                );
                let score = augment_tier(a);
                let sw = c.measure(&score, W_SEMI, 11.0);
                c.text(
                    &score,
                    PANEL_W - PAD - sw,
                    y + 13.0,
                    W_SEMI,
                    11.0,
                    C_MUTED,
                    0.0,
                );
                let tx = PAD + 54.0;
                let name = c.fit(&a.name, W_SEMI, 12.5, PANEL_W - PAD - sw - 8.0 - tx);
                c.text(&name, tx, y + 13.0, W_SEMI, 12.5, C_LIGHT, 0.0);
                y += 24.0;
            }
            y += 6.0;
        }

        // Divider + section label.
        c.fill_rrect(PAD, y, inner, 1.0, 0.0, C_RULE);
        y += 12.0;
        c.text("BUILD NEXT", PAD, y + 9.0, W_BOLD, 9.0, C_DIM, 1.2);
        if !res.meta_source.is_empty() {
            let src = format!("with {} stats", res.meta_source);
            let sw = c.measure(&src, W_REGULAR, 9.5);
            c.text(
                &src,
                PANEL_W - PAD - sw,
                y + 9.0,
                W_REGULAR,
                9.5,
                C_DIM,
                0.0,
            );
        }
        y += 16.0;

        for (i, p) in res.picks.iter().enumerate() {
            let row_h = 46.0;
            if i == 0 {
                c.fill_rrect(PAD - 6.0, y - 3.0, inner + 12.0, row_h + 2.0, 6.0, C_ROW_HI);
                c.fill_rrect(PAD - 6.0, y + 6.0, 2.0, row_h - 16.0, 1.0, C_GOLD);
            }
            let img = ic.and_then(|ic| ic.item(p.id));
            c.icon(img.as_ref(), PAD, y, 38.0, C_GOLD, 1.0, &p.name);
            let tx = PAD + 38.0 + 10.0;
            let cost = format!("{} g", gold(p.remaining));
            let cw = c.measure(&cost, W_SEMI, 12.0);
            let cost_col = if p.remaining <= res.gold {
                C_TEAL
            } else {
                C_GOLD
            };
            c.text(
                &cost,
                PANEL_W - PAD - cw,
                y + 15.0,
                W_SEMI,
                12.0,
                cost_col,
                0.0,
            );
            let name = c.fit(&p.name, W_SEMI, 13.5, PANEL_W - PAD - cw - 8.0 - tx);
            c.text(&name, tx, y + 15.0, W_SEMI, 13.5, C_LIGHT, 0.0);
            let why = c.fit(
                &p.reasons.join("  ·  "),
                W_REGULAR,
                11.0,
                PANEL_W - PAD - tx,
            );
            c.text(&why, tx, y + 33.0, W_REGULAR, 11.0, C_MUTED, 0.0);
            y += row_h + 4.0;
        }

        if let Some(b) = &res.boots {
            let img = ic.and_then(|ic| ic.item(b.id));
            c.icon(img.as_ref(), PAD, y, 26.0, C_GOLD, 1.0, &b.name);
            let tx = PAD + 26.0 + 10.0;
            let cost = format!("{} g", gold(b.remaining));
            let cw = c.measure(&cost, W_SEMI, 11.0);
            c.text(
                &cost,
                PANEL_W - PAD - cw,
                y + 11.0,
                W_SEMI,
                11.0,
                C_GOLD,
                0.0,
            );
            let lw = c.text("Boots  ", tx, y + 11.0, W_BOLD, 11.0, C_DIM, 0.0);
            let name = c.fit(&b.name, W_SEMI, 12.0, PANEL_W - PAD - cw - 8.0 - tx - lw);
            c.text(&name, tx + lw, y + 11.0, W_SEMI, 12.0, C_LIGHT, 0.0);
            if let Some(r) = b.reasons.first() {
                let r = c.fit(r, W_REGULAR, 10.5, PANEL_W - PAD - tx);
                c.text(&r, tx, y + 24.0, W_REGULAR, 10.5, C_MUTED, 0.0);
            }
            y += 34.0;
        }

        if let Some(a) = &res.buy_now {
            let (mut title, acc) = if a.short > 0 || !a.note.is_empty() {
                ("NEXT COMPONENT", C_GOLD)
            } else {
                ("BUY NOW", C_TEAL)
            };
            if a.complete {
                title = "COMPLETE NOW";
            }
            c.advice_box(a, acc, title, ic, &mut y);
        }
        if let Some(a) = &res.counter {
            c.advice_box(
                a,
                C_WARN,
                &format!("{} NOW", a.label.to_uppercase()),
                ic,
                &mut y,
            );
        }
        c.img
    }

    /// The tray and window icon at the given pixel size.
    pub fn app_icon(&mut self, px: u32) -> Rgba {
        let s = px as f64 / 32.0;
        let mut c = Canvas {
            img: Rgba::new(px, px),
            s,
            opacity: 1.0,
            r: self,
        };
        c.fill_rrect(1.0, 1.0, 30.0, 30.0, 7.0, Nrgba(4, 12, 22, 255));
        c.stroke_rrect(1.0, 1.0, 30.0, 30.0, 7.0, 2.0, C_GOLD);
        // Stylized up-arrow: "build up / counter".
        c.fill_rrect(14.0, 10.0, 4.0, 14.0, 1.0, C_GOLD);
        for i in 0..7 {
            let i = i as f64;
            c.fill_rrect(16.0 - i - 1.0, 8.0 + i, 2.0 * i + 2.0, 1.2, 0.0, C_GOLD);
        }
        c.img
    }
}

const PANEL_W: f64 = 304.0;

/// The right-hand label of an augment card: OP.GG's tier letter and the
/// card's place in OP.GG's list for the champion ("A · #12"). OP.GG's tiers
/// below B all mean reroll, so they share one label.
fn augment_tier(a: &AugmentCard) -> String {
    if a.no_data {
        return "no data".into();
    }
    if a.top {
        return "S to B tier".into();
    }
    let t = if a.tier < 3 {
        ["S", "A", "B"][a.tier.max(0) as usize]
    } else {
        "below B"
    };
    if a.rank > 0 {
        format!("{t} · #{}", a.rank)
    } else {
        format!("{t} tier")
    }
}

/// n with thousands separators: 1,400.
pub fn gold(n: i32) -> String {
    let s = n.unsigned_abs().to_string();
    let mut b = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            b.push(',');
        }
        b.push(ch);
    }
    if n < 0 {
        format!("-{b}")
    } else {
        b
    }
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn mix(a: Nrgba, b: Nrgba, t: f64) -> Nrgba {
    let t = clamp01(t);
    let m = |x: u8, y: u8| (x as f64 * (1.0 - t) + y as f64 * t) as u8;
    Nrgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3))
}

/// The signed distance from (px,py) to a rounded rectangle.
fn rrect_sdf(px: f64, py: f64, x0: f64, y0: f64, x1: f64, y1: f64, rad: f64) -> f64 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (hx, hy) = ((x1 - x0) / 2.0 - rad, (y1 - y0) / 2.0 - rad);
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let (ox, oy) = (dx.max(0.0), dy.max(0.0));
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - rad
}

/// An image with scale-aware drawing helpers.
struct Canvas<'a> {
    img: Rgba,
    s: f64,
    opacity: f64,
    r: &'a mut Renderer,
}

impl Canvas<'_> {
    fn px(&self, v: f64) -> i64 {
        (v * self.s).round() as i64
    }

    fn col(&self, mut n: Nrgba) -> Nrgba {
        n.3 = (n.3 as f64 * self.opacity) as u8;
        n
    }

    /// Paints color n with coverage a (0..1) over pixel x,y.
    fn blend(&mut self, x: i64, y: i64, n: Nrgba, a: f64) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.img.w as i64 || y >= self.img.h as i64 {
            return;
        }
        let sa = n.3 as f64 / 255.0 * a.min(1.0);
        let i = (y as usize * self.img.w as usize + x as usize) * 4;
        let p = &mut self.img.pix[i..i + 4];
        let inv = 1.0 - sa;
        p[0] = (n.0 as f64 * sa + p[0] as f64 * inv + 0.5) as u8;
        p[1] = (n.1 as f64 * sa + p[1] as f64 * inv + 0.5) as u8;
        p[2] = (n.2 as f64 * sa + p[2] as f64 * inv + 0.5) as u8;
        p[3] = (255.0 * sa + p[3] as f64 * inv + 0.5) as u8;
    }

    fn rows_cols(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> (i64, i64, i64, i64) {
        let (w, h) = (self.img.w as i64, self.img.h as i64);
        (
            (y0.floor() as i64).max(0),
            (y1.ceil() as i64).min(h),
            (x0.floor() as i64).max(0),
            (x1.ceil() as i64).min(w),
        )
    }

    /// Fills a rounded rectangle given in unscaled units. Interior pixels take
    /// a fast path; only the anti-aliased edge band evaluates the distance field.
    fn fill_rrect(&mut self, x: f64, y: f64, w: f64, h: f64, rad: f64, n: Nrgba) {
        let n = self.col(n);
        let s = self.s;
        let (x0, y0, x1, y1) = (x * s, y * s, (x + w) * s, (y + h) * s);
        let rr = rad * s;
        let edge_y = rr + 1.5;
        let (ys, ye, xs, xe) = self.rows_cols(x0, y0, x1, y1);
        let sa = n.3 as f64 / 255.0;
        let (pr, pg, pb, inv) = (n.0 as f64 * sa, n.1 as f64 * sa, n.2 as f64 * sa, 1.0 - sa);
        let stride = self.img.w as usize;
        for py in ys..ye {
            let fy = py as f64 + 0.5;
            let near_y = fy < y0 + edge_y || fy > y1 - edge_y;
            for px in xs..xe {
                let fx = px as f64 + 0.5;
                if !near_y && fx > x0 + 1.5 && fx < x1 - 1.5 {
                    let i = (py as usize * stride + px as usize) * 4;
                    let p = &mut self.img.pix[i..i + 4];
                    p[0] = (pr + p[0] as f64 * inv + 0.5) as u8;
                    p[1] = (pg + p[1] as f64 * inv + 0.5) as u8;
                    p[2] = (pb + p[2] as f64 * inv + 0.5) as u8;
                    p[3] = (255.0 * sa + p[3] as f64 * inv + 0.5) as u8;
                    continue;
                }
                self.blend(
                    px,
                    py,
                    n,
                    clamp01(0.5 - rrect_sdf(fx, fy, x0, y0, x1, y1, rr)),
                );
            }
        }
    }

    /// Draws a rounded rectangle outline of width bw (unscaled), visiting only
    /// the pixels in the border band.
    #[allow(clippy::too_many_arguments)]
    fn stroke_rrect(&mut self, x: f64, y: f64, w: f64, h: f64, rad: f64, bw: f64, n: Nrgba) {
        let n = self.col(n);
        let s = self.s;
        let (x0, y0, x1, y1) = (x * s, y * s, (x + w) * s, (y + h) * s);
        let (rr, bb) = (rad * s, (bw * s).max(1.0));
        let band = bb + 1.5;
        let edge_y = rr + band;
        let (ys, ye, xs, xe) = self.rows_cols(x0, y0, x1, y1);
        for py in ys..ye {
            let fy = py as f64 + 0.5;
            let near_y = fy < y0 + edge_y || fy > y1 - edge_y;
            let mut px = xs;
            while px < xe {
                let fx = px as f64 + 0.5;
                if !near_y && fx > x0 + band && fx < x1 - band {
                    let skip = (x1 - band) as i64 - 1;
                    if skip > px {
                        px = skip;
                    }
                    px += 1;
                    continue;
                }
                let d = rrect_sdf(fx, fy, x0, y0, x1, y1, rr);
                self.blend(px, py, n, clamp01(0.5 - d) - clamp01(0.5 - (d + bb)));
                px += 1;
            }
        }
    }

    fn fill_circle(&mut self, cx: f64, cy: f64, rad: f64, n: Nrgba) {
        self.fill_rrect(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, n);
    }

    /// The font scale and the rounded advance of each character at size px:
    /// whole-pixel advances, like full hinting, and no pair kerning (kerning
    /// on top of rounded advances made pairs like "Ta" overlap).
    fn face(&self, w: usize, px: f64) -> (Arc<FontVec>, PxScale, f64) {
        let f = self.r.fonts[w].clone();
        let size = (px * 4.0).round() / 4.0;
        let upem = f.units_per_em().unwrap_or(1000.0) as f64;
        let scale = PxScale::from((size * f.height_unscaled() as f64 / upem) as f32);
        (f, scale, size / upem)
    }

    fn advance(f: &FontVec, per_unit: f64, ch: char) -> f64 {
        (f.h_advance_unscaled(f.glyph_id(ch)) as f64 * per_unit).round()
    }

    fn glyph(&mut self, f: &FontVec, scale: PxScale, ch: char, x: f64, y: f64, n: Nrgba) {
        let g: Glyph = f
            .glyph_id(ch)
            .with_scale_and_position(scale, point(x as f32, y as f32));
        let Some(og) = f.outline_glyph(g) else { return };
        let b = og.px_bounds();
        let (bx, by) = (b.min.x as i64, b.min.y as i64);
        og.draw(|gx, gy, cov| self.blend(bx + gx as i64, by + gy as i64, n, cov as f64));
    }

    /// Draws s with its baseline at (x, y) in unscaled units; returns the
    /// advance (unscaled).
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        s: &str,
        x: f64,
        y: f64,
        w: usize,
        size: f64,
        n: Nrgba,
        tracking: f64,
    ) -> f64 {
        let (f, scale, per_unit) = self.face(w, size * self.s);
        let n = self.col(n);
        let by = (y * self.s).round();
        if tracking == 0.0 {
            let mut dx = (x * self.s).round();
            for ch in s.chars() {
                self.glyph(&f, scale, ch, dx, by, n);
                dx += Self::advance(&f, per_unit, ch);
            }
            return (dx - (x * self.s).round()) / self.s;
        }
        let mut dx = x * self.s;
        for ch in s.chars() {
            // Glyphs are placed in 1/64 pixel steps.
            let gx = (dx * 64.0).trunc() / 64.0;
            self.glyph(&f, scale, ch, gx, by, n);
            dx += Self::advance(&f, per_unit, ch) + tracking * self.s;
        }
        dx / self.s - x
    }

    fn measure(&self, s: &str, w: usize, size: f64) -> f64 {
        let (f, _, per_unit) = self.face(w, size * self.s);
        s.chars()
            .map(|ch| Self::advance(&f, per_unit, ch))
            .sum::<f64>()
            / self.s
    }

    /// s shortened with an ellipsis so it fits max_w (unscaled).
    fn fit(&self, s: &str, w: usize, size: f64, max_w: f64) -> String {
        if self.measure(s, w, size) <= max_w {
            return s.to_string();
        }
        let mut r: Vec<char> = s.chars().collect();
        while r.len() > 1 {
            r.pop();
            let t: String = r.iter().collect();
            let t = format!("{}…", t.trim_end_matches([' ', ',', '.', '·']));
            if self.measure(&t, w, size) <= max_w {
                return t;
            }
        }
        "…".into()
    }

    /// Draws src scaled into a square at (x,y) size sz, with a border.
    #[allow(clippy::too_many_arguments)]
    fn icon(
        &mut self,
        src: Option<&Arc<Rgba>>,
        x: f64,
        y: f64,
        sz: f64,
        border: Nrgba,
        bw: f64,
        label: &str,
    ) {
        self.fill_rrect(x, y, sz, sz, 3.0, C_SLOT);
        if let Some(src) = src {
            let (dx0, dy0, dx1, dy1) = (self.px(x), self.px(y), self.px(x + sz), self.px(y + sz));
            let (w, h) = ((dx1 - dx0).max(0) as u32, (dy1 - dy0).max(0) as u32);
            let sc = self.r.scaled(src, w, h).clone();
            let (x0, y0, x1, y1) = (dx0 as f64, dy0 as f64, dx1 as f64, dy1 as f64);
            // Apply opacity and rounded corners while copying.
            for py in 0..h as i64 {
                for px in 0..w as i64 {
                    let (ax, ay) = (dx0 + px, dy0 + py);
                    let cov = clamp01(
                        0.5 - rrect_sdf(
                            ax as f64 + 0.5,
                            ay as f64 + 0.5,
                            x0,
                            y0,
                            x1,
                            y1,
                            3.0 * self.s,
                        ),
                    );
                    let i = ((py as u32 * w + px as u32) * 4) as usize;
                    let o = &sc.pix[i..i + 4];
                    if o[3] == 0 {
                        continue;
                    }
                    let n = if o[3] == 255 {
                        Nrgba(o[0], o[1], o[2], 255)
                    } else {
                        let a = o[3] as u32;
                        let un = |c: u8| ((c as u32 * 255 + a / 2) / a).min(255) as u8;
                        Nrgba(un(o[0]), un(o[1]), un(o[2]), o[3])
                    };
                    let n = self.col(n);
                    self.blend(ax, ay, n, cov);
                }
            }
        } else if !label.is_empty() {
            let t: String = label.chars().take(2).collect::<String>().to_uppercase();
            let tw = self.measure(&t, W_BOLD, sz * 0.36);
            self.text(
                &t,
                x + (sz - tw) / 2.0,
                y + sz * 0.62,
                W_BOLD,
                sz * 0.36,
                C_MUTED,
                0.0,
            );
        }
        if bw > 0.0 {
            self.stroke_rrect(x, y, sz, sz, 3.0, bw, border);
        }
    }

    fn advice_box(
        &mut self,
        a: &BuyAdvice,
        accent: Nrgba,
        title: &str,
        ic: Option<&dyn Icons>,
        y: &mut f64,
    ) {
        const PAD: f64 = 12.0;
        let inner = PANEL_W - 2.0 * PAD;
        let yy = *y;
        self.fill_rrect(
            PAD - 2.0,
            yy,
            inner + 4.0,
            40.0,
            6.0,
            Nrgba(accent.0, accent.1, accent.2, 26),
        );
        self.stroke_rrect(
            PAD - 2.0,
            yy,
            inner + 4.0,
            40.0,
            6.0,
            1.0,
            Nrgba(accent.0, accent.1, accent.2, 110),
        );
        let img = ic.and_then(|ic| ic.item(a.id));
        self.icon(
            img.as_ref(),
            PAD + 5.0,
            yy + 7.0,
            26.0,
            accent,
            1.0,
            &a.name,
        );
        let tx = PAD + 5.0 + 26.0 + 9.0;
        self.text(title, tx, yy + 16.0, W_BOLD, 9.0, accent, 1.1);
        let (right, rc) = if !a.note.is_empty() {
            (a.note.clone(), C_WARN)
        } else if a.short > 0 {
            (format!("need {} g", gold(a.short)), C_WARN)
        } else {
            (format!("{} g", gold(a.cost)), C_LIGHT)
        };
        let rw = self.measure(&right, W_SEMI, 11.0);
        self.text(
            &right,
            PANEL_W - PAD - 4.0 - rw,
            yy + 16.0,
            W_SEMI,
            11.0,
            rc,
            0.0,
        );
        let mut name = a.name.clone();
        if !a.complete && !a.target.is_empty() && a.target != a.name {
            name += &format!("  →  {}", a.target);
        }
        let name = self.fit(&name, W_SEMI, 12.0, PANEL_W - PAD - 4.0 - tx);
        self.text(&name, tx, yy + 32.0, W_SEMI, 12.0, C_LIGHT, 0.0);
        *y += 46.0;
    }
}

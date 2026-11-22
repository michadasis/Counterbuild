use std::sync::Arc;

use super::*;
use crate::engine::{AugmentCard, BuyAdvice, EnemyView, Pick};

pub(crate) fn sample_result() -> Result {
    let ev = |id: &str, threat: f64, phys: f64, fed: bool, k: i32, d: i32, a: i32| EnemyView {
        champ_id: id.into(),
        name: id.into(),
        threat,
        phys,
        fed,
        k,
        d,
        a,
        ..Default::default()
    };
    let pick = |id: i32, name: &str, cost: i32, rem: i32, why: &[&str]| Pick {
        id,
        name: name.into(),
        cost,
        remaining: rem,
        reasons: why.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    Result {
        supported: true,
        champ_id: "Ahri".into(),
        champion: "Ahri".into(),
        archetype: "Mage".into(),
        level: 11,
        gold: 1400,
        game_time: 1020.0,
        enemy_phys: 0.88,
        enemies: vec![
            ev("Zed", 0.44, 1.0, true, 8, 1, 2),
            ev("Talon", 0.18, 1.0, false, 4, 2, 3),
            ev("Jinx", 0.16, 1.0, false, 2, 3, 1),
            ev("Malphite", 0.16, 0.2, false, 1, 2, 4),
            ev("Leona", 0.06, 0.1, false, 0, 4, 7),
        ],
        picks: vec![
            pick(
                3157,
                "Zhonya's Hourglass",
                3250,
                3250,
                &["stasis vs Zed, Talon", "vs 88% physical dmg"],
            ),
            pick(3118, "Malignance", 2700, 2700, &["core Mage stats"]),
            pick(4645, "Shadowflame", 3200, 3200, &["pen: avg 41 MR"]),
        ],
        boots: Some(pick(
            3047,
            "Plated Steelcaps",
            1200,
            900,
            &["vs auto-attacks: Jinx, Zed"],
        )),
        buy_now: Some(BuyAdvice {
            id: 1058,
            name: "Needlessly Large Rod".into(),
            cost: 1200,
            target: "Zhonya's Hourglass".into(),
            label: "Buy now".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn sample_two() -> Result {
    let mut r = sample_result();
    r.counter = Some(BuyAdvice {
        id: 3123,
        name: "Executioner's Calling".into(),
        cost: 800,
        short: 150,
        target: "Mortal Reminder".into(),
        label: "Anti-heal".into(),
        ..Default::default()
    });
    r.buy_now = Some(BuyAdvice {
        id: 1058,
        name: "Needlessly Large Rod".into(),
        cost: 1200,
        short: 300,
        target: "Zhonya's Hourglass".into(),
        label: "Next".into(),
        ..Default::default()
    });
    let card = |name: &str, tier: i32, rank: i32, verdict: &str| AugmentCard {
        name: name.into(),
        tier,
        rank,
        verdict: verdict.into(),
        ..Default::default()
    };
    r.augments = vec![
        card("Tank Engine", 0, 2, "Take"),
        card("Titan's Resolve", 1, 13, "Reroll"),
        card("Upgrade Zhonya's", 5, 138, "Reroll"),
    ];
    r
}

/// Draws img over dst at (x, y).
#[allow(clippy::needless_range_loop)]
fn over(dst: &mut Rgba, img: &Rgba, x: u32, y: u32) {
    for py in 0..img.h {
        for px in 0..img.w {
            let s = &img.pix[((py * img.w + px) * 4) as usize..][..4];
            let i = (((y + py) * dst.w + x + px) * 4) as usize;
            let inv = 255 - s[3] as u32;
            for c in 0..4 {
                dst.pix[i + c] = (s[c] as u32 + (dst.pix[i + c] as u32 * inv + 127) / 255) as u8;
            }
        }
    }
}

/// Writes a preview PNG when PREVIEW_OUT is set, laid out like the Go
/// version's preview so the two can be compared.
#[test]
fn preview() {
    let Ok(out) = std::env::var("PREVIEW_OUT") else {
        return;
    };
    let mut r = Renderer::new(&[]);
    let a = r.render(
        &sample_result(),
        None,
        &Style {
            scale: 1.0,
            opacity: 1.0,
            ..Default::default()
        },
    );
    let b = r.render(
        &sample_two(),
        None,
        &Style {
            scale: 1.25,
            opacity: 0.92,
            ..Default::default()
        },
    );
    let st = r.status(
        "Waiting for a game...",
        &Style {
            scale: 1.0,
            ..Default::default()
        },
    );
    let (w, h) = (a.w + b.w + 60, b.h + 120);
    let mut bg = Rgba::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            bg.pix[i..i + 4].copy_from_slice(&[
                (40 + (x * 3 + y) % 60) as u8,
                (70 + (x + y * 2) % 50) as u8,
                (40 + (x * y) % 40) as u8,
                255,
            ]);
        }
    }
    over(&mut bg, &a, 20, 20);
    over(&mut bg, &b, 40 + a.w, 20);
    over(&mut bg, &st, 20, 40 + a.h);
    std::fs::write(out, bg.to_png()).unwrap();
}

#[test]
fn render_scales() {
    let mut r = Renderer::new(&[]);
    let mut res = sample_result();
    res.counter = sample_two().counter;
    let mut s = 0.6;
    while s <= 3.0 {
        let img = r.render(
            &res,
            None,
            &Style {
                scale: s,
                opacity: 0.9,
                ..Default::default()
            },
        );
        assert!(
            img.w >= 100 && img.h >= 100,
            "scale {s:.2}: bad size {}x{}",
            img.w,
            img.h
        );
        let _ = r.status(
            "Waiting",
            &Style {
                scale: s,
                ..Default::default()
            },
        );
        let _ = r.app_icon((16.0 * s) as u32);
        s += 0.07;
    }
}

struct OneIcon(Arc<Rgba>);

impl Icons for OneIcon {
    fn item(&self, _: i32) -> Option<Arc<Rgba>> {
        Some(self.0.clone())
    }
    fn champion(&self, _: &str) -> Option<Arc<Rgba>> {
        Some(self.0.clone())
    }
}

#[test]
fn icons_are_cached_and_drawn() {
    let mut src = Rgba::new(64, 64);
    for p in src.pix.chunks_exact_mut(4) {
        p.copy_from_slice(&[200, 30, 30, 255]);
    }
    let ic = OneIcon(Arc::new(src));
    let mut r = Renderer::new(&[]);
    let img = r.render(
        &sample_result(),
        Some(&ic),
        &Style {
            scale: 1.0,
            opacity: 1.0,
            ..Default::default()
        },
    );
    // The first pick's icon is at (12, y) with its middle well inside.
    let red = img
        .pix
        .chunks_exact(4)
        .filter(|p| p[0] > 180 && p[1] < 60)
        .count();
    assert!(red > 38 * 38 * 3, "icons not drawn: {red} red pixels");
    let n = r.icons.len();
    r.render(
        &sample_result(),
        Some(&ic),
        &Style {
            scale: 1.0,
            opacity: 1.0,
            ..Default::default()
        },
    );
    assert_eq!(r.icons.len(), n, "icons scaled again instead of reused");
}

#[test]
fn png_round_trip() {
    let mut img = Rgba::new(3, 2);
    img.pix[..4].copy_from_slice(&[128, 64, 0, 128]);
    img.pix[4..8].copy_from_slice(&[10, 20, 30, 255]);
    let back = Rgba::from_png(&img.to_png()).unwrap();
    assert_eq!((back.w, back.h), (3, 2));
    assert_eq!(&back.pix[4..8], &[10, 20, 30, 255]);
    assert!((back.pix[0] as i32 - 128).abs() <= 1 && back.pix[3] == 128);
}

#[test]
fn gold_format() {
    assert_eq!(gold(0), "0");
    assert_eq!(gold(1400), "1,400");
    assert_eq!(gold(-1234567), "-1,234,567");
}

#[test]
fn scaler_matches_go() {
    let Ok(out) = std::env::var("SCALE_OUT") else {
        return;
    };
    let src = Rgba::from_png(
        &std::fs::read(format!(
            "{}/testdata/mayhem_cards.png",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap();
    for w in [97u32, 301] {
        let h = w * src.h / src.w;
        let mine = scale_catmull_rom(&src, w, h);
        let name = format!("{out}_{}.png", (b'a' + (w % 26) as u8) as char);
        let go = Rgba::from_png(&std::fs::read(name).unwrap()).unwrap();
        assert_eq!((go.w, go.h), (w, h));
        let diff: Vec<i32> = mine
            .pix
            .iter()
            .zip(&go.pix)
            .map(|(a, b)| (*a as i32 - *b as i32).abs())
            .collect();
        let max = diff.iter().max().unwrap();
        let mean = diff.iter().sum::<i32>() as f64 / diff.len() as f64;
        eprintln!("width {w}: max diff {max}, mean {mean:.3}");
        assert!(
            mean < 1.0 && *max < 40,
            "scaler differs from Go's: max {max}, mean {mean}"
        );
    }
}

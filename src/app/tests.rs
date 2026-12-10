use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::*;
use crate::testserver::{serve, temp_dir, Resp};

fn setup_data(dir: &Path) {
    let v = dir.join("ddragon/16.21.1");
    std::fs::create_dir_all(&v).unwrap();
    for f in ["item.json", "champion.json"] {
        std::fs::copy(
            format!("{}/testdata/{f}", env!("CARGO_MANIFEST_DIR")),
            v.join(f),
        )
        .unwrap();
    }
}

fn live_json() -> Vec<u8> {
    let p = |champ: &str, team: &str, pos: &str, items: &[i32]| {
        let its: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, id)| json!({"itemID": id, "count": 1, "slot": i}))
            .collect();
        json!({"championName": champ, "rawChampionName": format!("game_character_displayname_{champ}"), "level": 9,
            "position": pos, "team": team, "riotId": format!("{champ}#T"), "summonerName": format!("{champ}#T"), "items": its})
    };
    json!({
        "activePlayer": {"riotId": "Jinx#T", "level": 9, "currentGold": 950.0,
            "championStats": {"attackDamage": 120.0, "attackSpeed": 0.9, "maxHealth": 1500.0, "armor": 60.0, "magicResist": 40.0}},
        "allPlayers": [
            p("Jinx", "ORDER", "BOTTOM", &[3032, 3006]),
            p("Soraka", "CHAOS", "UTILITY", &[3869, 6617]),
            p("Aatrox", "CHAOS", "TOP", &[6692]),
            p("Vladimir", "CHAOS", "MIDDLE", &[4633]),
            p("Zed", "CHAOS", "JUNGLE", &[3142]),
            p("Caitlyn", "CHAOS", "BOTTOM", &[3031]),
        ],
        "gameData": {"gameMode": "CLASSIC", "gameTime": 900.0, "mapNumber": 11},
    })
    .to_string()
    .into_bytes()
}

#[test]
fn step_end_to_end() {
    let url = serve(|_| Resp::ok("application/json", live_json()));
    let dir = temp_dir();
    setup_data(&dir);
    let (mut cfg, err) = Config::load(&dir.join("config.json"));
    assert!(err.is_none());
    cfg.live_url = url;
    cfg.data_url = "http://127.0.0.1:1".into(); // unreachable: must fall back to the cache
    cfg.meta_source = "off".into(); // tests never contact OP.GG
    let a = App::new(cfg, &dir, &[], None);
    a.data.refresh();
    assert!(
        a.data.catalog().is_some(),
        "catalog not loaded from cache: {:?}",
        a.data.err()
    );
    let f = a.step();
    let img = f.img.as_ref().expect("expected a frame");
    assert!(f.show && f.in_game);
    assert!(
        img.w >= 200 && img.h >= 200,
        "frame too small: {}x{}",
        img.w,
        img.h
    );
    a.hist.save();
    assert!(dir.join("history.json").exists(), "history not saved");
}

#[test]
fn no_game() {
    let dir = temp_dir();
    let (mut cfg, _) = Config::load(&dir.join("config.json"));
    cfg.live_url = "https://127.0.0.1:1/liveclientdata/allgamedata".into();
    cfg.meta_source = "off".into();
    let a = App::new(cfg, &dir, &[], None);
    let f = a.step();
    assert!(
        !f.show && !f.in_game,
        "expected an empty frame without a game"
    );
}

#[test]
fn config_bad_json_is_kept() {
    let dir = temp_dir();
    let p = dir.join("config.json");
    let bad = br#"{"hotkey": "F8","#;
    std::fs::write(&p, bad).unwrap();
    let (c, err) = Config::load(&p);
    assert!(err.is_some() && c.hotkey == Config::default().hotkey);
    assert_eq!(
        std::fs::read(&p).unwrap(),
        bad,
        "broken config was overwritten"
    );
}

#[test]
fn config_reads_go_files() {
    // A config.json the Go version wrote, with keys in other case and a null.
    let dir = temp_dir();
    let p = dir.join("config.json");
    std::fs::write(
        &p,
        r#"{"Hotkey": "F8", "position": "LEFT", "scale": 1, "opacity": null, "maxItems": 9,
        "core": {"Jinx": ["Infinity Edge"]}, "unknown": true}"#,
    )
    .unwrap();
    let (c, err) = Config::load(&p);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(c.hotkey, "F8");
    assert_eq!(c.position, "left");
    assert_eq!(c.opacity, 0.94);
    assert_eq!(
        c.max_items, 3,
        "out of range values fall back to the default"
    );
    assert_eq!(c.core["Jinx"], ["Infinity Edge"]);
    assert!(
        !c.file_changed(),
        "the file was rewritten with the new options"
    );
    let (again, _) = Config::load(&p);
    assert_eq!(again, c);
}

fn unix(y_m_d_h_m_s: (i64, i64, i64, i64, i64, i64)) -> i64 {
    let (y, mo, d, h, mi, s) = y_m_d_h_m_s;
    let t =
        crate::timeutil::parse(&format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")).unwrap();
    crate::timeutil::unix(t)
}

#[test]
fn history_affinity() {
    let h = History::load(&temp_dir().join("h.json"));
    let base = unix((2026, 11, 1, 20, 0, 0));
    for g in 0..3 {
        let start = base + g * 40 * 60;
        h.observe("Jinx", start, &[3031]);
        h.observe("Jinx", start, &[3031, 3036]); // same game: 3031 not double counted
    }
    let a = h.affinity("Jinx");
    assert!(a[&3031] == 0.5 && a[&3036] == 0.5, "{a:?}");
}

#[test]
fn mode_name_skips_unsupported_modes() {
    for m in ["CHERRY", "TFT", "STRAWBERRY"] {
        assert_eq!(mode_name(m, 30), "", "{m}");
    }
    for (m, want) in [("CLASSIC", "ranked"), ("ARAM", "aram"), ("ARURF", "urf")] {
        assert_eq!(mode_name(m, 11), want);
    }
    assert_eq!(mode_name("KIWI", 12), "aram");
}

#[test]
fn history_keys() {
    for (mode, want) in [
        ("ranked", "Soraka"),
        ("", "Soraka"),
        ("aram", "Soraka@aram"),
        ("urf", "Soraka@urf"),
    ] {
        assert_eq!(history_key("Soraka", mode), want);
    }
    let h = History::load(&temp_dir().join("history.json"));
    h.observe(
        &history_key("Soraka", "aram"),
        crate::timeutil::unix(SystemTime::now()),
        &[3083],
    );
    assert!(
        h.affinity(&history_key("Soraka", "ranked")).is_empty(),
        "an ARAM build must not count on the Rift"
    );
}

#[test]
fn scan_intervals() {
    let mut st = AugState::default();
    assert_eq!(scan_interval(&st), SCAN_IDLE);
    st.offer_at = Some(Instant::now());
    assert_eq!(scan_interval(&st), SCAN_OFFER);
}

/// The computed game start jitters by a few hundred milliseconds between
/// polls and drifts with lag. That must not look like a new game, or every
/// completed item would be counted again.
#[test]
fn history_same_game_despite_jitter() {
    let p = temp_dir().join("h.json");
    let h = History::load(&p);
    // Right at a 30 s boundary.
    let start = UNIX_EPOCH
        + Duration::from_secs(unix((2026, 11, 1, 20, 0, 29)) as u64)
        + Duration::from_millis(900);
    for i in 0..200i64 {
        let jitter = (i % 7 - 3) * 150;
        let drift = i * 200; // 40 s of lag over the game
        let t = if jitter + drift >= 0 {
            start + Duration::from_millis((jitter + drift) as u64)
        } else {
            start - Duration::from_millis((-(jitter + drift)) as u64)
        };
        h.observe("Jinx", crate::timeutil::unix(t), &[3031, 3036]);
    }
    h.save();
    // The app restarting mid-game must not count the items again either.
    let h = History::load(&p);
    h.observe(
        "Jinx",
        crate::timeutil::unix(start + Duration::from_secs(41)),
        &[3031, 3036, 3072],
    );
    let a = h.affinity("Jinx");
    assert!(
        a[&3031] == 0.25 && a[&3036] == 0.25 && a[&3072] == 0.25,
        "items counted more than once in one game: {a:?}"
    );
    // A later game on the same champion counts again.
    h.observe(
        "Jinx",
        crate::timeutil::unix(start + Duration::from_secs(35 * 60)),
        &[3031],
    );
    assert_eq!(h.count("Jinx", 3031), 2, "next game not counted");
}

#[test]
fn reads_go_history() {
    let p = temp_dir().join("history.json");
    std::fs::write(&p, r#"{"champs":{"Jinx":{"3031":4}},"lastGame":{"champ":"Jinx","start":1790000000,"seen":[3031]}}"#).unwrap();
    let h = History::load(&p);
    assert_eq!(h.count("Jinx", 3031), 4);
    h.observe("Jinx", 1790000030, &[3031]);
    assert_eq!(h.count("Jinx", 3031), 4, "same game as the one saved");
}

#[test]
fn run_stops_and_saves() {
    let dir = temp_dir();
    let (mut cfg, _) = Config::load(&dir.join("config.json"));
    // No game: answer right away. A closed port takes up to the connect
    // timeout to refuse on Windows, which would leave fewer polls than the
    // test counts.
    cfg.live_url = serve(|_| Resp::status(404));
    cfg.meta_source = "off".into();
    cfg.poll_ms = 250;
    let a = App::new(cfg, &dir, &[], None);
    let b = a.clone();
    let frames = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let f2 = frames.clone();
    let t = std::thread::spawn(move || {
        b.run(|_| {
            f2.fetch_add(1, Ordering::SeqCst);
        })
    });
    std::thread::sleep(Duration::from_millis(700));
    a.wake();
    std::thread::sleep(Duration::from_millis(100));
    a.stop();
    t.join().unwrap();
    let n = frames.load(Ordering::SeqCst);
    assert!(
        (3..=6).contains(&n),
        "expected a frame per poll and one for the wake, got {n}"
    );
}

#[test]
fn panel_stays_through_a_failed_poll() {
    use std::sync::atomic::AtomicUsize;
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    // Every second request fails, like a connection the game just closed.
    let url = serve(move |_| {
        if n2.fetch_add(1, Ordering::SeqCst) % 2 == 1 {
            Resp::status(500)
        } else {
            Resp::ok("application/json", live_json())
        }
    });
    let dir = temp_dir();
    setup_data(&dir);
    let (mut cfg, _) = Config::load(&dir.join("config.json"));
    cfg.live_url = url;
    cfg.data_url = "http://127.0.0.1:1".into();
    cfg.meta_source = "off".into();
    let a = App::new(cfg, &dir, &[], None);
    a.data.refresh();
    for i in 0..4 {
        assert!(a.step().show, "panel gone on poll {i}");
    }
}

/// A panel dragged into place keeps its spot, as a share of the game window.
#[test]
fn config_custom_position() {
    let dir = temp_dir();
    let p = dir.join("config.json");
    std::fs::write(
        &p,
        r#"{"position": "Custom", "customX": 1.4, "customY": 0.25}"#,
    )
    .unwrap();
    let (c, err) = Config::load(&p);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(
        (c.position.as_str(), c.custom_x, c.custom_y),
        ("custom", 1.0, 0.25)
    );
    std::fs::write(&p, r#"{"position": "middle"}"#).unwrap();
    assert_eq!(Config::load(&p).0.position, "right");
}

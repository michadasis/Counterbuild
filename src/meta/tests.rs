use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::augments::{parse_augment_names, parse_augment_page, parse_augment_result};
use super::extract::extract_result;
use super::opgg::{match_enum, mode_aliases, position_aliases, prune_versions};
use super::repr::parse_repr;
use super::*;
use crate::engine::Catalog;
use crate::testserver::{serve, temp_dir, Resp};

fn cat() -> Arc<Catalog> {
    static CAT: std::sync::OnceLock<Arc<Catalog>> = std::sync::OnceLock::new();
    CAT.get_or_init(|| {
        let d = |f: &str| {
            std::fs::read(format!("{}/testdata/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()
        };
        Arc::new(Catalog::load(&d("item.json"), &d("champion.json")).unwrap())
    })
    .clone()
}

fn testdata(f: &str) -> Vec<u8> {
    std::fs::read(format!("{}/testdata/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[derive(Default)]
struct Seen {
    calls: Vec<Value>,
    headers: Vec<HashMap<String, String>>,
    deleted: bool,
}

/// Imitates an MCP server over Streamable HTTP. handle answers tools/call
/// arguments with a tool result.
fn fake_server(
    sse: bool,
    schema: Value,
    handle: impl Fn(&Value) -> Value + Send + Sync + 'static,
) -> (String, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let s = seen.clone();
    let url = serve(move |r| {
        s.lock().unwrap().headers.push(r.headers.clone());
        if r.method == "DELETE" {
            s.lock().unwrap().deleted = true;
            return Resp::status(200);
        }
        let Ok(req) = serde_json::from_slice::<Value>(&r.body) else {
            return Resp::status(400);
        };
        let Some(id) = req.get("id").cloned() else {
            return Resp::status(202);
        };
        let mut sid = None;
        let result = match req["method"].as_str().unwrap_or("") {
            "initialize" => {
                sid = Some("sess-123");
                json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}})
            }
            "tools/list" => json!({"tools": [
                {"name": "lol_list_champions", "description": "list", "inputSchema": {"type": "object"}},
                {"name": "lol_get_champion_analysis", "description": "Champion analysis with builds.", "inputSchema": schema},
            ]}),
            "tools/call" => {
                let args = req["params"]["arguments"].clone();
                s.lock().unwrap().calls.push(args.clone());
                handle(&args)
            }
            _ => json!({}),
        };
        let body = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
        let mut resp = if sse {
            Resp::ok(
                "text/event-stream",
                format!("event: message\ndata: {body}\n\n"),
            )
        } else {
            Resp::ok("application/json", body)
        };
        if let Some(sid) = sid {
            resp = resp.header("Mcp-Session-Id", sid);
        }
        resp
    });
    (url, seen)
}

fn schema(with_fields: bool, field_desc: &str) -> Value {
    let mut props = json!({
        "champion": {"type": "string", "enum": ["AHRI", "JINX", "MONKEY_KING", "EZREAL"]},
        "position": {"type": "string", "enum": ["TOP", "JUNGLE", "MID", "ADC", "SUPPORT"]},
        "game_mode": {"type": "string", "enum": ["RANKED", "ARAM"]},
        "lang": {"type": "string", "enum": ["ko_KR", "en_US"]},
    });
    let mut req = vec!["champion", "position", "game_mode", "lang"];
    if with_fields {
        props["desired_output_fields"] =
            json!({"type": "array", "items": {"type": "string"}, "description": field_desc});
        req.push("desired_output_fields");
    }
    json!({"type": "object", "properties": props, "required": req})
}

fn text_result(s: &str) -> Value {
    json!({"content": [{"type": "text", "text": s}]})
}

const BUILD_JSON: &str = r#"{"data":{"summary":{"win_rate":0.51},
 "runes":[{"primary_rune_ids":[8010,8009,9104,8014],"pick_rate":0.6}],
 "core_items":[{"ids":[6655,3020,3089],"play":5200,"win":2800,"pick_rate":0.34},
               {"ids":[3118,3020,3089],"play":2100,"win":1100,"pick_rate":0.14}],
 "boots":[{"ids":[3020],"play":9000,"win":4700,"pick_rate":0.78}],
 "last_items":[{"ids":[3157],"play":3000,"win":1650},{"ids":[3135],"play":2500,"win":1300}]}}"#;

/// A provider whose on_ready and log lines go to channels.
fn provider(url: &str, dir: &Path) -> (Arc<Provider>, mpsc::Receiver<()>, Arc<Mutex<Vec<String>>>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let l = logs.clone();
    let p = Provider::new(
        url,
        dir,
        "test",
        Some(Arc::new(move |s: &str| {
            l.lock().unwrap().push(s.to_string())
        })),
        Some(Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        })),
    );
    (Arc::new(p), rx, logs)
}

fn req(champ: &str, pos: &str) -> Request {
    Request {
        champ_id: champ.into(),
        champ_name: champ.into(),
        position: pos.into(),
        mode: "ranked".into(),
        version: "16.21.1".into(),
    }
}

fn run_fetch(url: &str, r: &Request) -> (Arc<Provider>, crate::engine::Meta) {
    let dir = temp_dir();
    let (p, ready, logs) = provider(url, &dir);
    assert!(
        p.lookup(r, &cat()).is_none(),
        "expected nothing before the first fetch"
    );
    if ready.recv_timeout(Duration::from_secs(10)).is_err() {
        panic!("fetch did not finish; logs: {:?}", logs.lock().unwrap());
    }
    let m = p
        .lookup(r, &cat())
        .unwrap_or_else(|| panic!("no meta after fetch; logs: {:?}", logs.lock().unwrap()));
    (p, m)
}

fn pop(m: &crate::engine::Meta, id: i32) -> f64 {
    m.pop.get(&id).copied().unwrap_or(0.0)
}

#[test]
fn fetch_json_builds_over_sse() {
    let (url, seen) = fake_server(
        true,
        schema(true, "Fields: data.core_items[].{ids,play,win,pick_rate}, data.boots[].{ids,play,win}, data.runes[]"),
        |_| text_result(BUILD_JSON),
    );
    let r = req("Ahri", "mid");
    let (p, m) = run_fetch(&url, &r);
    // Rabadon's is in both core builds, Luden's in the most picked one, Sorc in all.
    assert!(
        pop(&m, 3089) >= 0.99 && pop(&m, 3020) >= 0.99 && pop(&m, 6655) >= 0.6,
        "core items not on top: {:?}",
        m.pop
    );
    assert!(
        pop(&m, 3157) > 0.0 && pop(&m, 3157) < pop(&m, 6655),
        "late items should count, but less than core: {:?}",
        m.pop
    );
    assert!(
        !m.pop.contains_key(&8010),
        "rune id 8010 counted as Bloodletter's Curse"
    );
    let wr = m.wr[&6655];
    assert!(
        (0.53..=0.54).contains(&wr),
        "unexpected Luden's win rate {wr}"
    );
    let seen = seen.lock().unwrap();
    let call = &seen.calls[0];
    assert!(
        call["champion"] == "AHRI"
            && call["position"] == "MID"
            && call["game_mode"] == "RANKED"
            && call["lang"] == "en_US",
        "{call}"
    );
    let fields = call["desired_output_fields"].to_string();
    assert!(
        fields.contains("core_items") && !fields.contains("runes"),
        "expected build fields from the schema hints, got {fields}"
    );
    let after = &seen.headers[1..];
    assert!(
        after
            .iter()
            .any(|h| h.get("mcp-session-id").is_some_and(|v| v == "sess-123")),
        "session header not sent"
    );
    assert!(
        after.iter().any(|h| h
            .get("mcp-protocol-version")
            .is_some_and(|v| v == "2025-06-18")),
        "protocol header not sent"
    );
    assert!(seen.deleted, "session not closed");
    // Cached on disk for the next run.
    let p2 = Arc::new(Provider::new(
        "http://127.0.0.1:1",
        p.dir.parent().unwrap(),
        "test",
        None,
        None,
    ));
    let m2 = p2.lookup(&r, &cat()).expect("disk cache not used");
    assert!(pop(&m2, 3089) >= 0.99);
}

#[test]
fn retries_with_fields_from_error() {
    let (url, seen) = fake_server(false, schema(true, "Fields to return."), |args| {
        if !args["desired_output_fields"]
            .to_string()
            .contains("core_items")
        {
            return json!({"isError": true, "content": [{"type": "text",
                "text": "Invalid field 'data'. Available fields include data.core_items[].{ids,pick_rate,win_rate}, data.boots[].{ids,pick_rate}"}]});
        }
        text_result(
            r#"{"data":{"core_items":[{"ids":[3078,3004],"pick_rate":42.1,"win_rate":52.3}],"boots":[{"ids":[3158],"pick_rate":61}]}}"#,
        )
    });
    let (_, m) = run_fetch(&url, &req("Ezreal", "adc"));
    assert!(
        pop(&m, 3078) >= 0.99 && pop(&m, 3004) >= 0.99 && pop(&m, 3158) > 0.0,
        "{:?}",
        m.pop
    );
    let wr = m.wr[&3078];
    assert!(
        (0.52..=0.53).contains(&wr),
        "percent win rate not normalized: {wr}"
    );
    assert_eq!(seen.lock().unwrap().calls.len(), 2, "expected one retry");
}

#[test]
fn text_names_fallback() {
    let (url, seen) = fake_server(false, schema(false, ""), |_| {
        text_result("Jinx ADC build: Yun Tal Wildarrows, then Infinity Edge, Berserker's Greaves, later Lord Dominik's Regards.")
    });
    let (_, m) = run_fetch(&url, &req("Jinx", "adc"));
    assert!(
        pop(&m, 3032) >= 0.99 && pop(&m, 3031) > 0.0 && pop(&m, 3036) > 0.0 && pop(&m, 3006) > 0.0,
        "{:?}",
        m.pop
    );
    assert!(
        pop(&m, 3032) > pop(&m, 3036),
        "earlier mentions should rank higher"
    );
    assert!(
        seen.lock().unwrap().calls[0]
            .get("desired_output_fields")
            .is_none(),
        "sent field selection to a tool without it"
    );
}

#[test]
fn enum_matching() {
    let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        match_enum(
            &s(&["AHRI", "MONKEY_KING", "NUNU_WILLUMP"]),
            &["MonkeyKing", "Wukong"]
        ),
        "MONKEY_KING"
    );
    assert_eq!(
        match_enum(&s(&["AHRI", "WUKONG"]), &["MonkeyKing", "Wukong"]),
        "WUKONG"
    );
    assert_eq!(
        match_enum(&s(&["NUNU_WILLUMP"]), &["Nunu", "Nunu & Willump"]),
        "NUNU_WILLUMP"
    );
    assert_eq!(
        match_enum(
            &s(&["top", "jungle", "middle", "bottom", "utility"]),
            position_aliases("adc")
        ),
        "bottom"
    );
    assert_eq!(
        match_enum(&s(&["RANKED_SOLO_5x5", "ARAM"]), mode_aliases("ranked")),
        "RANKED_SOLO_5x5"
    );
    assert_eq!(match_enum(&s(&["VI", "VIEGO"]), &["Vi"]), "VI");
}

#[test]
fn failure_is_quiet_and_retried_later() {
    let dir = temp_dir();
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let p = Arc::new(Provider::new(
        "http://127.0.0.1:1/mcp",
        &dir,
        "test",
        Some(Arc::new(move |s: &str| {
            let _ = tx.lock().unwrap().send(s.to_string());
        })),
        None,
    ));
    let r = req("Ahri", "mid");
    assert!(p.lookup(&r, &cat()).is_none());
    rx.recv_timeout(Duration::from_secs(20))
        .expect("no failure logged");
    std::thread::sleep(Duration::from_millis(50));
    let st = p.state();
    let next = st.retry_at[&format!("{}/{}", r.version, r.key())];
    assert!(
        !st.inflight
            && next.saturating_duration_since(std::time::Instant::now()) > Duration::from_secs(600),
        "expected a delayed retry"
    );
    drop(st);
    assert!(
        !dir.join("meta/opgg/16.21.1")
            .join(format!("{}_v2.json", r.key()))
            .exists(),
        "failure should not write a cache file"
    );
}

#[test]
fn old_patch_caches_are_pruned() {
    let dir = temp_dir();
    for v in ["16.20.1", "16.21.1"] {
        std::fs::create_dir_all(dir.join("opgg").join(v)).unwrap();
        std::fs::write(dir.join("opgg").join(v).join("Ahri_mid_ranked.json"), "{}").unwrap();
    }
    prune_versions(&dir.join("opgg"), "16.21.1");
    assert!(!dir.join("opgg/16.20.1").exists(), "old patch cache kept");
    assert!(
        dir.join("opgg/16.21.1/Ahri_mid_ranked.json").exists(),
        "current patch cache removed"
    );
}

#[test]
fn reads_go_cache_files() {
    // A cache written by the Go version: its time has nanoseconds and an offset.
    let dir = temp_dir();
    let f = dir.join("meta/opgg/16.21.1/Ahri_mid_ranked_v2.json");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let now =
        crate::timeutil::format(std::time::SystemTime::now()).replace('Z', ".123456789+00:00");
    std::fs::write(&f, format!(r#"{{"pop":{{"3089":1}},"wr":{{"3089":0.52}},"slot":{{"3089":2}},"how":"json","fetched":"{now}"}}"#)).unwrap();
    let p = Arc::new(Provider::new(
        "http://127.0.0.1:1",
        &dir,
        "test",
        None,
        None,
    ));
    let m = p
        .lookup(&req("Ahri", "mid"), &cat())
        .expect("Go cache not read");
    assert!(m.pop[&3089] == 1.0 && m.slot[&3089] == 2.0);
    assert!(
        !p.state().inflight,
        "a fresh cache must not be fetched again"
    );
}

// Augments.

/// A trimmed copy of a real lol_list_aram_augments answer for Ezreal.
const AUG_TEXT: &str = r#"class LolListAramAugments: data
class Data: augments
class Augment: id,name,tier,performance,popular

LolListAramAugments(Data([Augment(2123,"Overloaded",3,69.87,0.43),Augment(1402,"Stats on Stats on Stats!",4,81.42,0.15),Augment(1404,"Stats!",4,76.66,0.13),Augment(1337,"King Me",4,58.64,0.1),Augment(1250,null,5,74.73,0),Augment(9001,"Odd \"Name\", (with) commas",5,70,0.02)]))"#;

#[test]
fn parse_augment_text() {
    let augs = parse_augment_result(&text_result(AUG_TEXT)).unwrap();
    assert_eq!(augs.len(), 6, "{augs:?}");
    let a = &augs[1];
    assert!(
        a.id == 1402
            && a.name == "Stats on Stats on Stats!"
            && a.tier == 4
            && a.score == 81.42
            && a.pop == 0.15,
        "{a:?}"
    );
    assert!(
        augs[4].name.is_empty() && augs[4].id == 1250,
        "null name should be empty: {:?}",
        augs[4]
    );
    assert_eq!(augs[5].name, r#"Odd "Name", (with) commas"#);
}

#[test]
fn parse_augment_json_and_percent() {
    let raw: Value = serde_json::from_str(r#"{"content":[{"type":"text","text":"{\"data\":{\"augments\":[{\"id\":1,\"name\":\"A\",\"tier\":3,\"performance\":70.5,\"popular\":43},{\"id\":2,\"name\":null,\"tier\":4,\"performance\":60,\"popular\":5}]}}"}]}"#).unwrap();
    let augs = parse_augment_result(&raw).unwrap();
    assert_eq!(augs.len(), 2);
    assert!(
        augs[0].pop == 0.43 && augs[1].pop == 0.05 && augs[0].score == 70.5,
        "percentages not normalized: {augs:?}"
    );
}

#[test]
fn fetch_augments() {
    let (url, seen) = fake_server(false, schema(false, ""), |_| text_result(AUG_TEXT));
    let dir = temp_dir();
    let (tx, ready) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut p = Provider::new(
        &url,
        &dir,
        "test",
        None,
        Some(Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        })),
    );
    p.augment_page_url = format!("{url}/no-such-page/{{}}"); // the page fails: fall back to the data feed
    let p = Arc::new(p);
    assert!(p.augments(81, "Ezreal", "16.21.1").is_none());
    ready
        .recv_timeout(Duration::from_secs(10))
        .expect("fetch did not finish");
    let augs = p.augments(81, "Ezreal", "16.21.1").unwrap();
    assert!(
        augs.len() == 6 && augs[0].known && augs[0].rank == 0,
        "{augs:?}"
    );
    let call = seen.lock().unwrap().calls[0].clone();
    assert!(
        call["champion_id"] == 81 && call["lang"] == "en_US",
        "{call}"
    );
    // Cached on disk for the next run.
    let p2 = Arc::new(Provider::new(
        "http://127.0.0.1:1",
        &dir,
        "test",
        None,
        None,
    ));
    assert_eq!(
        p2.augments(81, "Ezreal", "16.21.1").map(|a| a.len()),
        Some(6),
        "disk cache not used"
    );
}

#[test]
fn parse_augment_names_and_merge() {
    let names = parse_augment_names(
        br#"[{"id":205,"nameTRA":"ADAPt"},{"id":1205,"nameTRA":"ADAPt"},{"id":1037,"nameTRA":"First-Aid Kit"},{"id":1250,"nameTRA":"Slow And Steady"},{"id":1999,"nameTRA":""}]"#,
    )
    .unwrap()
    .names;
    assert!(
        names.len() == 3 && names[&1205] == "ADAPt" && !names.contains_key(&205),
        "{names:?}"
    );
    let stats = vec![
        Augment {
            id: 1250,
            score: 74.7,
            ..Default::default()
        },
        Augment {
            id: 7777,
            name: "Only On OPGG".into(),
            score: 70.0,
            ..Default::default()
        },
        Augment {
            id: 8888,
            ..Default::default()
        },
    ];
    let merged = merge_augments(&stats, &names);
    let by_id: HashMap<i32, &Augment> = merged.iter().map(|a| (a.id, a)).collect();
    assert!(
        merged.len() == 4 && by_id[&1250].name == "Slow And Steady" && by_id[&1250].score == 74.7,
        "{merged:?}"
    );
    assert!(
        by_id[&1037].score == 0.0 && by_id[&7777].name == "Only On OPGG",
        "{merged:?}"
    );
    assert!(
        by_id[&1037].top && !by_id[&1250].top,
        "augments missing from OP.GG's data feed are S to B: {merged:?}"
    );
    assert!(
        merge_augments(&[], &names)
            .iter()
            .all(|a| !a.top && !a.known),
        "without OP.GG data nothing is known about tiers"
    );
    // With the augment page, which lists every tier, a missing augment is unknown.
    let page = vec![Augment {
        id: 1250,
        known: true,
        tier: 0,
        rank: 1,
        ..Default::default()
    }];
    assert!(merge_augments(&page, &names)
        .iter()
        .all(|a| a.id == 1250 || !a.top && !a.known));
}

#[test]
fn fetch_augment_names() {
    let url = serve(|_| {
        Resp::ok(
            "application/json",
            r#"[{"id":1037,"nameTRA":"First-Aid Kit"},{"id":1205,"nameTRA":"ADAPt"}]"#,
        )
    });
    let dir = temp_dir();
    let (tx, ready) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut p = Provider::new(
        "http://127.0.0.1:1",
        &dir,
        "test",
        None,
        Some(Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        })),
    );
    p.names_url = url;
    let p = Arc::new(p);
    assert!(p.augment_names().is_none());
    ready
        .recv_timeout(Duration::from_secs(10))
        .expect("fetch did not finish");
    let n = p.augment_names().unwrap();
    assert!(n[&1037] == "First-Aid Kit" && n.len() == 2, "{n:?}");
    let mut p2 = Provider::new("http://127.0.0.1:1", &dir, "test", None, None);
    p2.names_url = "http://127.0.0.1:1".into();
    assert_eq!(
        Arc::new(p2).augment_names().map(|n| n.len()),
        Some(2),
        "disk cache not used"
    );
}

/// The augment list names each icon and its tier; the icons are fetched
/// once and read from disk after that. Eureka and Archmage share a picture,
/// fetched once. A list saved by an older version, without icons, is not
/// taken for an empty set of icons.
#[test]
fn fetch_augment_icons() {
    let list = r#"[
        {"id":1030,"nameTRA":"Eureka","rarity":"kPrismatic","augmentSmallIconPath":"/lol-game-data/assets/ASSETS/UX/Cherry/Augments/Icons/Eureka_small.png"},
        {"id":2087,"nameTRA":"Archmage","rarity":"kPrismatic","augmentSmallIconPath":"/lol-game-data/assets/ASSETS/UX/Cherry/Augments/Icons/Eureka_small.png"},
        {"id":1022,"nameTRA":"Deft","rarity":"kSilver","augmentSmallIconPath":"/lol-game-data/assets/ASSETS/UX/Cherry/Augments/Icons/Deft_small.png"},
        {"id":30,"nameTRA":"Eureka","rarity":"kGold","augmentSmallIconPath":"/lol-game-data/assets/x.png"}
    ]"#;
    let got = parse_augment_names(list.as_bytes()).unwrap();
    assert!(
        got.icons.len() == 3
            && got.icons[&1022].tier == 0
            && got.icons[&1030].path == "assets/ux/cherry/augments/icons/eureka_small.png",
        "{:?}",
        got.icons
    );
    let hits = Arc::new(Mutex::new(Vec::new()));
    let h = hits.clone();
    let url = serve(move |r| {
        h.lock().unwrap().push(r.path.clone());
        if r.path == "/list" {
            return Resp::ok("application/json", list);
        }
        let f = if r.path.contains("eureka") {
            "eureka"
        } else {
            "deft"
        };
        Resp::ok(
            "image/png",
            testdata(&format!(
                "augment_icons/assets_ux_cherry_augments_icons_{f}_small.png"
            )),
        )
    });
    let dir = temp_dir();
    std::fs::create_dir_all(dir.join("meta")).unwrap();
    std::fs::write(
        dir.join("meta").join("augment_names.json"),
        r#"{"names":{"1030":"Eureka"}}"#,
    )
    .unwrap();
    let (tx, ready) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut p = Provider::new(
        "http://127.0.0.1:1",
        &dir,
        "test",
        None,
        Some(Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        })),
    );
    p.names_url = format!("{url}/list");
    p.icons_url = format!("{url}/");
    let p = Arc::new(p);
    assert!(p.augment_icons().is_none());
    let mut icons = None;
    for _ in 0..3 {
        ready
            .recv_timeout(Duration::from_secs(10))
            .expect("fetch did not finish");
        icons = p.augment_icons();
        if icons.is_some() {
            break;
        }
    }
    let icons = icons.expect("icons not loaded");
    let by: HashMap<&str, &AugIcon> = icons.iter().map(|a| (a.name.as_str(), a)).collect();
    assert!(
        icons.len() == 3 && by["Eureka"].png == by["Archmage"].png && by["Deft"].tier == 0,
        "{icons:?}"
    );
    assert_eq!(&by["Deft"].png[1..4], b"PNG");
    let n = hits.lock().unwrap().len();
    assert_eq!(
        n,
        3,
        "the list and two pictures: {:?}",
        hits.lock().unwrap()
    );
    assert!(p.augment_icons().is_some());
    assert_eq!(hits.lock().unwrap().len(), n, "fetched again");
}

/// An excerpt of OP.GG's real ARAM Mayhem augment page for Braum: its S tier
/// first (Armored Impact, Tank Engine), down to tier 5.
#[test]
fn augment_page() {
    let b = testdata("opgg_braum_augments.txt");
    let augs = parse_augment_page(&b);
    assert_eq!(augs.len(), 55);
    let a = &augs[0];
    assert!(
        a.id == 3049
            && a.tier == 0
            && a.rank == 1
            && a.known
            && a.score == 85.85
            && a.pop == 0.0512,
        "Armored Impact: {a:?}"
    );
    assert!(
        augs[1].id == 1353 && augs[1].tier == 0 && augs[1].rank == 2,
        "Tank Engine: {:?}",
        augs[1]
    );
    for i in 1..augs.len() {
        assert!(
            augs[i].tier >= augs[i - 1].tier && augs[i].rank == i as i32 + 1,
            "not in page order at {i}"
        );
    }
    assert_eq!(augs.last().unwrap().tier, 5);

    // Fetched from the page, the data feed isn't asked.
    let url = serve(move |r| {
        if r.path == "/braum" {
            Resp::ok("text/html", b.clone())
        } else {
            Resp::status(404)
        }
    });
    let (tx, ready) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut p = Provider::new(
        "http://127.0.0.1:1",
        &temp_dir(),
        "test",
        None,
        Some(Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        })),
    );
    p.augment_page_url = format!("{url}/{{}}");
    let p = Arc::new(p);
    p.augments(201, "Braum", "16.22.1");
    ready
        .recv_timeout(Duration::from_secs(10))
        .expect("fetch did not finish");
    let got = p.augments(201, "Braum", "16.22.1").unwrap();
    assert!(got.len() == 55 && got[0].rank == 1);
}

// OP.GG's text form.

#[test]
fn parse_repr_values() {
    let v = parse_repr("class Top: data\nclass Data: name,items,empty,flag\nclass It: ids,rate\n\nTop(Data(\"A \\\"b\\\", (c)\",[It([1,2],0.5),It([3],-1e-2)],[],null))").expect("not parsed");
    let data = &v["data"];
    assert!(
        data["name"] == r#"A "b", (c)"#
            && data["flag"].is_null()
            && data["empty"].as_array().unwrap().is_empty(),
        "{data}"
    );
    let items = data["items"].as_array().unwrap();
    assert!(
        items.len() == 2 && items[1]["rate"].as_f64() == Some(-0.01),
        "{items:?}"
    );
    for bad in [
        "",
        "no classes here",
        "class A: x\n\nA(1,",
        "class A: x\n\nA(1 2)",
    ] {
        assert!(parse_repr(bad).is_none(), "{bad:?} should not parse");
    }
}

/// OP.GG's real answer for Kayn in the jungle: Scorchclaw Pup and a Health
/// Potion to start, Voltaic Cyclosword first.
#[test]
fn opgg_text_starter() {
    let text = String::from_utf8(testdata("opgg_kayn_jungle.txt")).unwrap();
    let ex = extract_result(&cat(), &text_result(&text)).0.unwrap();
    assert_eq!(ex.starter, [1101, 2003]);
    assert_eq!(ex.slot.get(&6699), Some(&1.0));
}

/// OP.GG's real ARAM answer for Soraka, where Moonstone Renewer is the first
/// item, Warmog's comes in the core build and Redemption is a 4th/5th item.
#[test]
fn opgg_text_build_order() {
    let text = String::from_utf8(testdata("opgg_soraka_aram.txt")).unwrap();
    let (ex, _, is_err) = extract_result(&cat(), &text_result(&text));
    let ex = ex.unwrap();
    assert!(
        !is_err && ex.how == "opgg text",
        "not read as OP.GG text: {ex:?}"
    );
    let near = |id: i32, want: f64| {
        let got = ex.slot.get(&id).copied();
        assert!(
            got.is_some_and(|g| (g - want).abs() <= 0.05),
            "slot of {id} = {got:?}, want {want}; all {:?}",
            ex.slot
        );
    };
    near(6617, 1.0); // Moonstone Renewer: first core item
    near(2526, 2.0); // Whispering Circlet, listed as Diadem of Songs (what it turns into)
    near(3083, 3.19); // Warmog's: 3rd core item, sometimes 4th
    near(3065, 4.35); // Spirit Visage: 4th or 5th
    near(3107, 4.66); // Redemption: 4th or 5th
    near(3504, 5.0); // Ardent Censer
    for id in [3070, 2530] {
        assert!(!ex.slot.contains_key(&id), "{id} holds no build slot");
    }
    assert!(
        ex.pop[&6617] >= 0.99 && ex.pop[&3107] < ex.pop[&3083],
        "{:?}",
        ex.pop
    );
    let wr = ex.wr[&6617];
    assert!((0.5..=0.55).contains(&wr), "Moonstone win rate {wr}");
}

#[test]
fn names_map_keeps_ids_sorted() {
    // merge_augments goes through names in id order, so the result is the
    // same on every run.
    let names: BTreeMap<i32, String> = [(1002, "B".to_string()), (1001, "A".to_string())].into();
    let ids: Vec<i32> = merge_augments(&[], &names).iter().map(|a| a.id).collect();
    assert_eq!(ids, [1001, 1002]);
}

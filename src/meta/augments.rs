//! ARAM Mayhem augment tiers from OP.GG and augment names from CommunityDragon.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Instant, SystemTime};

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::extract::{result_text, to_float};
use super::opgg::{epoch, fresh, save_json, spawn_logged, write_atomic, Provider, RETRY_AFTER};
use super::repr::unquote;
use crate::net::truncate;
use crate::timeutil::rfc3339;

/// One ARAM Mayhem augment's stats on a champion, from OP.GG.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Augment {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub name: String,
    /// OP.GG has data on it for this champion.
    #[serde(default)]
    pub known: bool,
    /// OP.GG tier when known: 0 = S, 1 = A, 2 = B, 3 to 5 lower.
    #[serde(default)]
    pub tier: i32,
    /// Place in OP.GG's list for the champion, 1 = best; 0 if unknown.
    #[serde(default)]
    pub rank: i32,
    /// OP.GG performance score, higher is better.
    #[serde(default)]
    pub score: f64,
    /// How often it is picked, 0..1.
    #[serde(default)]
    pub pop: f64,
    /// Guessed to be S to B: missing from OP.GG's data feed, which leaves those out.
    #[serde(skip)]
    pub top: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct AugCache {
    #[serde(default)]
    pub augs: Vec<Augment>,
    #[serde(default = "epoch", with = "rfc3339")]
    pub fetched: SystemTime,
}

/// CommunityDragon's copy of the game's augment list. It names every
/// augment, including the ones OP.GG has no stats or no name for.
pub const DEFAULT_NAMES_URL: &str =
    "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/cherry-augments.json";

/// OP.GG's ARAM Mayhem augment page for a champion; {} is the champion's
/// Data Dragon id in lowercase ("monkeyking"). Its robots.txt allows it; it
/// is read once per champion per day.
pub const DEFAULT_AUGMENT_PAGE_URL: &str = "https://op.gg/lol/modes/aram-mayhem/{}/augments";

/// CommunityDragon's copy of the game files, where the icon paths in the
/// augment list point (lowercased, without "/lol-game-data/assets/").
pub const DEFAULT_ICONS_URL: &str =
    "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/";

/// An augment's icon: a white glyph the game tints by tier.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IconRef {
    /// Path under the icons URL, lowercased.
    pub path: String,
    /// 0 = silver, 1 = gold, 2 = prismatic.
    pub tier: u8,
}

/// The cache layout. Older caches have no icons and are fetched again.
const NAMES_CACHE_VERSION: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct NamesCache {
    #[serde(default)]
    pub v: u32,
    #[serde(default)]
    pub names: BTreeMap<i32, String>,
    #[serde(default)]
    pub icons: BTreeMap<i32, IconRef>,
    #[serde(default = "epoch", with = "rfc3339")]
    pub fetched: SystemTime,
}

const AUG_TOOL: &str = "lol_list_aram_augments";
const LIMIT: u64 = 16 << 20;

/// What cherry-augments.json lists.
pub(crate) struct AugmentList {
    pub names: BTreeMap<i32, String>,
    pub icons: BTreeMap<i32, IconRef>,
}

/// Reads cherry-augments.json. Arena augments have ids below 1000; ARAM
/// Mayhem ones are 1000 and up, the same ids OP.GG uses.
pub(crate) fn parse_augment_names(b: &[u8]) -> Result<AugmentList, String> {
    #[derive(Deserialize)]
    struct A {
        #[serde(default)]
        id: i32,
        #[serde(default, rename = "nameTRA")]
        name: Option<String>,
        #[serde(default, rename = "augmentSmallIconPath")]
        icon: String,
        #[serde(default)]
        rarity: String,
    }
    let list: Vec<A> = serde_json::from_slice(b).map_err(|e| e.to_string())?;
    let mut names = BTreeMap::new();
    let mut icons = BTreeMap::new();
    for a in list {
        let Some(n) = a.name.map(|n| n.trim().to_string()) else {
            continue;
        };
        if a.id < 1000 || n.is_empty() {
            continue;
        }
        let tier = match a.rarity.as_str() {
            "kSilver" => Some(0),
            "kGold" => Some(1),
            "kPrismatic" => Some(2),
            _ => None,
        };
        let path = a.icon.to_lowercase();
        if let (Some(path), Some(tier)) = (path.strip_prefix("/lol-game-data/assets/"), tier) {
            icons.insert(
                a.id,
                IconRef {
                    path: path.into(),
                    tier,
                },
            );
        }
        names.insert(a.id, n);
    }
    if names.is_empty() {
        return Err("no ARAM Mayhem augments in the list".into());
    }
    Ok(AugmentList { names, icons })
}

/// One augment's icon, read from the cache.
#[derive(Clone, Debug)]
pub struct AugIcon {
    pub id: i32,
    pub name: String,
    pub tier: u8,
    pub png: Vec<u8>,
    /// Other augments of its tier use the same picture, so it can't tell
    /// them apart.
    pub shared: bool,
}

/// Combines the full name list with OP.GG's stats: every augment gets a name
/// (the game's own, which is what the cards show).
///
/// Stats from OP.GG's augment page list every tier, so an augment missing
/// from them is unknown. Stats from OP.GG's data feed (the fallback) only
/// have tiers 3 to 5 ("only tier 3 or higher") while the website lists the
/// champion's S, A and B augments (tiers 0 to 2) above them, so an augment
/// missing from the feed is marked top: somewhere in S to B.
pub fn merge_augments(stats: &[Augment], names: &BTreeMap<i32, String>) -> Vec<Augment> {
    let ranked = stats.iter().any(|a| a.rank > 0);
    let mut out = Vec::with_capacity(names.len() + stats.len());
    let mut seen = HashSet::new();
    for a in stats {
        let mut a = a.clone();
        if let Some(n) = names.get(&a.id).filter(|n| !n.is_empty()) {
            a.name = n.clone();
        }
        if a.name.is_empty() {
            continue;
        }
        seen.insert(a.id);
        out.push(a);
    }
    for (&id, n) in names {
        if !seen.contains(&id) {
            out.push(Augment {
                id,
                name: n.clone(),
                top: !stats.is_empty() && !ranked,
                ..Default::default()
            });
        }
    }
    out
}

/// One augment in the data embedded in OP.GG's augment page:
/// {"id":3049,"tier":0,"performance":85.85,"popular":5.12,...}, with the
/// quotes escaped inside the page's script data.
static RE_AUG_ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\\?"id\\?":(\d+),\\?"tier\\?":(\d+),\\?"performance\\?":([\d.]+),\\?"popular\\?":([\d.]+)"#).unwrap()
});

/// Reads the champion's augments from OP.GG's augment page in the order the
/// page lists them: by tier (S first), then by popularity.
pub(crate) fn parse_augment_page(b: &[u8]) -> Vec<Augment> {
    let text = String::from_utf8_lossy(b);
    let mut out: Vec<Augment> = Vec::new();
    let mut seen = HashSet::new();
    for m in RE_AUG_ROW.captures_iter(&text) {
        let id: i32 = m[1].parse().unwrap_or(0);
        if id <= 0 || !seen.insert(id) {
            continue;
        }
        let rank = out.len() as i32 + 1;
        out.push(Augment {
            id,
            known: true,
            tier: m[2].parse().unwrap_or(0),
            rank,
            score: m[3].parse().unwrap_or(0.0),
            pop: m[4].parse::<f64>().unwrap_or(0.0) / 100.0,
            ..Default::default()
        });
    }
    out
}

/// Reads a tools/call result as JSON when it is JSON, else as the compact
/// text form OP.GG returns:
///
/// ```text
/// class Augment: id,name,tier,performance,popular
/// LolListAramAugments(Data([Augment(2123,"Overloaded",3,69.87,0.43),...]))
/// ```
pub(crate) fn parse_augment_result(raw: &Value) -> Result<Vec<Augment>, String> {
    if !raw.is_object() {
        return Err("tools/call result is not an object".into());
    }
    let (text, is_err) = result_text(raw);
    if is_err {
        return Err(truncate(text.trim(), 400));
    }
    let mut augs = Vec::new();
    if let Some(sc) = raw.get("structuredContent").filter(|v| !v.is_null()) {
        augs = parse_augment_json(sc);
    }
    if augs.is_empty() {
        if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
            augs = parse_augment_json(&v);
        }
    }
    if augs.is_empty() {
        augs = parse_augment_text(&text);
    }
    for a in &mut augs {
        a.known = true;
    }
    Ok(normalize_pop(augs))
}

fn parse_augment_json(v: &Value) -> Vec<Augment> {
    let mut out = Vec::new();
    for a in v
        .pointer("/data/augments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let num = |k: &str| a.get(k).and_then(to_float).unwrap_or(0.0);
        let id = num("id") as i32;
        if id <= 0 {
            continue;
        }
        out.push(Augment {
            id,
            name: a
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            tier: num("tier") as i32,
            score: num("performance"),
            pop: num("popular"),
            ..Default::default()
        });
    }
    out
}

fn parse_augment_text(text: &str) -> Vec<Augment> {
    let mut order: Vec<String> = ["id", "name", "tier", "performance", "popular"]
        .map(String::from)
        .to_vec();
    if let Some(i) = text.find("class Augment:") {
        let line = &text[i + "class Augment:".len()..];
        let line = line.split('\n').next().unwrap_or("");
        let f: Vec<String> = line.split(',').map(|s| s.trim().to_string()).collect();
        if f.len() > 1 {
            order = f;
        }
    }
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("Augment(") {
        rest = &rest[i + "Augment(".len()..];
        let Some((args, n)) = split_args(rest) else {
            continue;
        };
        rest = &rest[n..];
        let mut a = Augment::default();
        for (k, name) in order.iter().enumerate() {
            let Some(Some(v)) = args.get(k) else { continue };
            match name.as_str() {
                "id" => a.id = v.parse().unwrap_or(0),
                "name" => a.name = v.clone(),
                "tier" => a.tier = v.parse().unwrap_or(0),
                "performance" => a.score = v.parse().unwrap_or(0.0),
                "popular" => a.pop = v.parse().unwrap_or(0.0),
                _ => {}
            }
        }
        if a.id > 0 {
            out.push(a);
        }
    }
    out
}

/// Reads comma separated values up to the closing parenthesis. Quoted values
/// may contain commas and parentheses; null becomes None. Returns the values
/// and how many bytes it consumed.
fn split_args(s: &str) -> Option<(Vec<Option<String>>, usize)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            if j >= b.len() {
                return None;
            }
            let q = &s[i..=j];
            out.push(Some(
                unquote(q).unwrap_or_else(|| q[1..q.len() - 1].to_string()),
            ));
            i = j + 1;
        } else {
            let mut j = i;
            while j < b.len() && b[j] != b',' && b[j] != b')' {
                j += 1;
            }
            let v = s[i..j].trim();
            out.push(if v == "null" || v == "None" || v.is_empty() {
                None
            } else {
                Some(v.to_string())
            });
            i = j;
        }
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        match b[i] {
            b')' => return Some((out, i + 1)),
            b',' => i += 1,
            _ => return None,
        }
    }
}

/// Turns percentages into 0..1 if the source used 0..100.
fn normalize_pop(mut augs: Vec<Augment>) -> Vec<Augment> {
    if augs.iter().any(|a| a.pop > 1.0) {
        for a in &mut augs {
            a.pop /= 100.0;
        }
    }
    augs
}

impl Provider {
    fn names_path(&self) -> PathBuf {
        self.dir.join("augment_names.json")
    }

    /// The names of all ARAM Mayhem augments by id (None until loaded),
    /// refreshing them in the background once a day.
    pub fn augment_names(self: &Arc<Self>) -> Option<BTreeMap<i32, String>> {
        let mut st = self.state();
        if st.names.is_none() {
            if let Ok(b) = std::fs::read(self.names_path()) {
                if let Ok(d) = serde_json::from_slice::<NamesCache>(&b) {
                    if !d.names.is_empty() {
                        st.names = Some(d);
                    }
                }
            }
        }
        let is_fresh = st
            .names
            .as_ref()
            .is_some_and(|c| fresh(c.fetched) && c.v == NAMES_CACHE_VERSION);
        let start = !is_fresh && !st.names_busy && st.may_retry("names");
        if start {
            st.names_busy = true;
        }
        let names = st.names.as_ref().map(|c| c.names.clone());
        drop(st);
        if start {
            let p = self.clone();
            spawn_logged(self.logf.clone(), "augment names", move || p.fetch_names());
        }
        names
    }

    fn fetch_names(&self) {
        let res = crate::net::get(&self.http, &self.names_url, &self.agent, LIMIT)
            .and_then(|b| parse_augment_names(&b));
        let mut st = self.state();
        st.names_busy = false;
        match res {
            Err(e) => {
                st.retry_at
                    .insert("names".into(), Instant::now() + RETRY_AFTER);
                drop(st);
                self.log(&format!("augment names: {e}"));
            }
            Ok(AugmentList { names, icons }) => {
                let n = names.len();
                let c = NamesCache {
                    v: NAMES_CACHE_VERSION,
                    names,
                    icons,
                    fetched: SystemTime::now(),
                };
                let _ = std::fs::create_dir_all(&self.dir);
                save_json(&self.names_path(), &c);
                st.names = Some(c);
                drop(st);
                self.log(&format!("augment names: {n} ARAM Mayhem augments"));
                self.ready();
            }
        }
    }

    fn icon_file(&self, path: &str) -> PathBuf {
        self.dir.join("augment_icons").join(path.replace('/', "_"))
    }

    /// Every augment's icon (None until they are all downloaded). They are
    /// fetched once, in the background, and kept with the other data.
    pub fn augment_icons(self: &Arc<Self>) -> Option<Vec<AugIcon>> {
        self.augment_names()?;
        let mut st = self.state();
        let c = st.names.as_ref()?;
        let mut uses: BTreeMap<(&str, u8), usize> = BTreeMap::new();
        for r in c.icons.values() {
            *uses.entry((&r.path, r.tier)).or_default() += 1;
        }
        let missing: Vec<String> = c
            .icons
            .values()
            .map(|r| r.path.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter(|p| !self.icon_file(p).exists())
            .collect();
        if missing.is_empty() {
            let out = c
                .icons
                .iter()
                .filter_map(|(&id, r)| {
                    Some(AugIcon {
                        id,
                        name: c.names.get(&id)?.clone(),
                        tier: r.tier,
                        png: std::fs::read(self.icon_file(&r.path)).ok()?,
                        shared: uses[&(r.path.as_str(), r.tier)] > 1,
                    })
                })
                .collect();
            return Some(out);
        }
        if !st.icons_busy && st.may_retry("icons") {
            st.icons_busy = true;
            drop(st);
            let p = self.clone();
            spawn_logged(self.logf.clone(), "augment icons", move || {
                p.fetch_icons(missing)
            });
        }
        None
    }

    fn fetch_icons(&self, paths: Vec<String>) {
        let _ = std::fs::create_dir_all(self.dir.join("augment_icons"));
        let mut failed = 0;
        let mut last_err = String::new();
        for p in &paths {
            let url = format!("{}{p}", self.icons_url);
            match crate::net::get(&self.http, &url, &self.agent, 1 << 20) {
                Ok(b) => write_atomic(&self.icon_file(p), &b),
                Err(e) => {
                    failed += 1;
                    last_err = e;
                }
            }
        }
        let mut st = self.state();
        st.icons_busy = false;
        if failed > 0 {
            st.retry_at
                .insert("icons".into(), Instant::now() + RETRY_AFTER);
            drop(st);
            self.log(&format!(
                "augment icons: {failed} of {} failed: {last_err}",
                paths.len()
            ));
        } else {
            drop(st);
            self.log(&format!("augment icons: {} downloaded", paths.len()));
            self.ready();
        }
    }

    fn augment_page(&self, champ_id: &str) -> Result<Vec<Augment>, String> {
        let url = self
            .augment_page_url
            .replace("{}", &champ_id.to_lowercase());
        let b = crate::net::get(&self.http, &url, &self.agent, LIMIT)?;
        let augs = parse_augment_page(&b);
        if augs.len() < 30 {
            return Err(format!("no augment list on {url} (found {})", augs.len()));
        }
        Ok(augs)
    }

    fn aug_path(&self, version: &str, champ_key: i32) -> PathBuf {
        self.dir
            .join("opgg")
            .join(version)
            .join(format!("augment_tiers_{champ_key}.json"))
    }

    /// The cached augment stats for a champion (by its numeric Data Dragon
    /// key and its id), or None until they have loaded. Like lookup it never
    /// blocks: a missing or day-old cache is refreshed in the background.
    pub fn augments(
        self: &Arc<Self>,
        champ_key: i32,
        champ_id: &str,
        version: &str,
    ) -> Option<Vec<Augment>> {
        if champ_key <= 0 || champ_id.is_empty() || version.is_empty() {
            return None;
        }
        let k = format!("{version}/augments/{champ_key}");
        let mut st = self.state();
        if !st.aug_mem.contains_key(&k) {
            if let Ok(b) = std::fs::read(self.aug_path(version, champ_key)) {
                if let Ok(d) = serde_json::from_slice::<AugCache>(&b) {
                    st.aug_mem.insert(k.clone(), d);
                }
            }
        }
        let c = st.aug_mem.get(&k).cloned();
        let is_fresh = c.as_ref().is_some_and(|c| fresh(c.fetched));
        let start = !is_fresh && !st.aug_busy && st.may_retry(&k);
        if start {
            st.aug_busy = true;
        }
        drop(st);
        if start {
            let (p, id, v) = (self.clone(), champ_id.to_string(), version.to_string());
            spawn_logged(self.logf.clone(), "OP.GG augments", move || {
                p.fetch_augments(champ_key, &id, &v, &k)
            });
        }
        c.map(|c| c.augs)
    }

    fn fetch_augments(&self, champ_key: i32, champ_id: &str, version: &str, k: &str) {
        let mut source = "augment page";
        let res = self.augment_page(champ_id).or_else(|e| {
            // The page has every tier in OP.GG's order; the data feed is the
            // fallback, without the S, A and B augments.
            self.log(&format!(
                "OP.GG augments: {champ_id}: {e}; using the data feed"
            ));
            source = "data feed";
            match self.query_augments(champ_key) {
                Ok(a) if a.is_empty() => Err(
                    "no augments in the response (saved to meta/opgg_augments_last_response.txt)"
                        .into(),
                ),
                r => r,
            }
        });
        let mut st = self.state();
        st.aug_busy = false;
        match res {
            Err(e) => {
                st.retry_at.insert(k.into(), Instant::now() + RETRY_AFTER);
                drop(st);
                self.log(&format!("OP.GG augments: champion {champ_key} failed: {e}"));
            }
            Ok(augs) => {
                let n = augs.len();
                let c = AugCache {
                    augs,
                    fetched: SystemTime::now(),
                };
                save_json(&self.aug_path(version, champ_key), &c);
                st.aug_mem.insert(k.into(), c);
                drop(st);
                self.log(&format!(
                    "OP.GG augments: {champ_id}: {n} augments from the {source}"
                ));
                self.ready();
            }
        }
    }

    fn query_augments(&self, champ_key: i32) -> Result<Vec<Augment>, String> {
        let (mut c, opened) = self.open();
        let res = opened.and_then(|_| {
            let args = json!({"champion_id": champ_key, "lang": "en_US",
                "desired_output_fields": ["data.augments[].{id,name,tier,performance,popular}"]});
            let raw = c.call(
                "tools/call",
                Some(json!({"name": AUG_TOOL, "arguments": args})),
            )?;
            self.save_raw("opgg_augments_last_response.txt", AUG_TOOL, &args, &raw);
            parse_augment_result(&raw)
        });
        c.close();
        res
    }
}

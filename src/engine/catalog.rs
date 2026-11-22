//! Data Dragon item and champion data for one patch.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use regex_lite::Regex;
use serde::Deserialize;

use super::features::{detect_features, Feature};
use super::nd;
use super::stats::*;
use super::traits::{trait_for, Trait};

// Data Dragon item.json / champion.json shapes (only the fields we use).

#[derive(Deserialize, Default)]
struct DdItemFile {
    #[serde(default, deserialize_with = "nd")]
    version: String,
    #[serde(default, deserialize_with = "nd")]
    data: HashMap<String, DdItem>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct DdItem {
    #[serde(default, deserialize_with = "nd")]
    name: String,
    #[serde(default, deserialize_with = "nd")]
    description: String,
    #[serde(default, deserialize_with = "nd")]
    from: Vec<String>,
    #[serde(default, deserialize_with = "nd")]
    into: Vec<String>,
    #[serde(default, deserialize_with = "nd")]
    gold: DdGold,
    #[serde(default, deserialize_with = "nd")]
    tags: Vec<String>,
    #[serde(default, deserialize_with = "nd")]
    maps: HashMap<String, bool>,
    #[serde(default)]
    in_store: Option<bool>,
    #[serde(default, deserialize_with = "nd")]
    hide_from_all: bool,
    #[serde(default, deserialize_with = "nd")]
    consumed: bool,
    #[serde(default, deserialize_with = "nd")]
    required_champion: String,
    #[serde(default, deserialize_with = "nd")]
    required_ally: String,
}

#[derive(Deserialize, Default)]
struct DdGold {
    #[serde(default, deserialize_with = "nd")]
    base: i32,
    #[serde(default, deserialize_with = "nd")]
    total: i32,
    #[serde(default, deserialize_with = "nd")]
    purchasable: bool,
}

#[derive(Deserialize, Default)]
struct DdChampFile {
    #[serde(default, deserialize_with = "nd")]
    data: HashMap<String, DdChamp>,
}

#[derive(Deserialize, Default)]
pub(crate) struct DdChamp {
    #[serde(default, deserialize_with = "nd")]
    pub id: String,
    #[serde(default, deserialize_with = "nd")]
    pub key: String,
    #[serde(default, deserialize_with = "nd")]
    pub name: String,
    #[serde(default, deserialize_with = "nd")]
    pub tags: Vec<String>,
    #[serde(default, deserialize_with = "nd")]
    pub partype: String,
    #[serde(default, deserialize_with = "nd")]
    pub info: DdInfo,
    #[serde(default, deserialize_with = "nd")]
    pub stats: HashMap<String, f64>,
}

#[derive(Deserialize, Default)]
pub(crate) struct DdInfo {
    #[serde(default, deserialize_with = "nd")]
    pub attack: f64,
    #[serde(default, deserialize_with = "nd")]
    pub magic: f64,
}

/// A parsed, engine-friendly item.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: i32,
    pub name: String,
    /// Total cost.
    pub cost: i32,
    /// gold.base, the recipe cost.
    pub combine: i32,
    pub from: Vec<i32>,
    pub into: Vec<i32>,
    pub tags: HashSet<String>,
    pub maps: HashMap<i32, bool>,
    pub stats: Stats,
    /// Lowercased passive and active names.
    pub passives: Vec<String>,
    /// Lowercased description without markup.
    pub text: String,
    pub feat: Feature,

    pub purchasable: bool,
    pub boots: bool,
    pub consumable: bool,
    /// Champion or ally specific, or hidden.
    pub restricted: bool,

    pub ex: Extras,
}

impl Item {
    /// Whether the item is in the shop on map id.
    pub fn on_map(&self, id: i32) -> bool {
        self.maps.get(&id).copied().unwrap_or(false)
    }
}

/// Passive effects with a number we can value directly.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extras {
    /// Rabadon's: % total AP.
    pub ap_amp: f64,
    /// Generic % damage increase.
    pub dmg_amp: f64,
    /// How much of dmg_amp applies in practice.
    pub dmg_amp_k: f64,
    /// Bonus damage vs high bonus health (Giant Slayer).
    pub tank_amp: f64,
    /// Crit chance granted by a passive (Yun Tal).
    pub crit_bonus: f64,
    pub ult_ah: f64,
    pub basic_ah: f64,
    /// Stacked % armor reduction.
    pub armor_shred: f64,
    /// Stacked % MR reduction.
    pub mr_shred: f64,
    /// Enemies take % more magic damage.
    pub magic_amp: f64,
    /// Sterak's: bonus AD as a share of base AD.
    pub base_ad_amp: f64,
    /// Hexoptics: the damage bonus grows with distance, so melee champions
    /// don't get it.
    pub ranged_amp: bool,
}

struct Res {
    ap_amp: Regex,
    amp_up_to: Regex,
    amp_range: Regex,
    giant: Regex,
    low_hp_amp: Regex,
    stack_amp: Regex,
    armor_stk: Regex,
    mr_stk: Regex,
    magic_amp: Regex,
    crit_perm: Regex,
    ult_ah: Regex,
    basic_ah: Regex,
    stats_block: Regex,
    stat_line: Regex,
    passive: Regex,
}

static RES: LazyLock<Res> = LazyLock::new(|| {
    let r = |s: &str| Regex::new(s).unwrap();
    Res {
        ap_amp: r(r"increases your total ability power by (\d+)%"),
        amp_up_to: r(r"deal \d+% bonus damage, up to (\d+)%"),
        amp_range: r(r"deal up to (\d+)% increased damage"),
        giant: r(r"deal up to (\d+)% bonus damage against champions based on their bonus health"),
        low_hp_amp: r(r"dealing (\d+)% increased damage"),
        stack_amp: r(r"damage by (\d+)% for \d+ seconds\. \(stacks (\d+) times\)"),
        armor_stk: r(
            r"reduces the target's armor by ([\d.]+)% for \d+ seconds\. \(stacks (\d+) times\)",
        ),
        mr_stk: r(
            r"reduces their magic resist by ([\d.]+)% for \d+ seconds\. \(stacks (\d+) times\)",
        ),
        magic_amp: r(r"take (\d+)% more magic damage"),
        crit_perm: r(r"critical strike chance permanently up to (\d+)%"),
        ult_ah: r(r"gain (\d+) ultimate ability haste"),
        basic_ah: r(r"gain (\d+) basic ability haste"),
        stats_block: r(r"(?s)<stats>(.*?)</stats>"),
        stat_line: r(r"<attention>\s*([0-9.]+)(%?)\s*</attention>\s*([^<]+)"),
        passive: r(r"<(?:passive|active)>([^<]+)</(?:passive|active)>"),
    }
});

fn pf(s: &str) -> f64 {
    s.parse().unwrap_or(0.0)
}

/// The number in group of re's match in s. needle is text every match
/// contains: checking for it first skips most regex searches, which made
/// loading a patch several times slower.
fn num(re: &Regex, needle: &str, s: &str, group: usize) -> f64 {
    if !s.contains(needle) {
        return 0.0;
    }
    re.captures(s)
        .and_then(|m| m.get(group))
        .map_or(0.0, |m| pf(m.as_str()))
}

fn pair(re: &Regex, needle: &str, s: &str) -> Option<(f64, f64)> {
    if !s.contains(needle) {
        return None;
    }
    re.captures(s).map(|m| (pf(&m[1]), pf(&m[2])))
}

fn parse_extras(t: &str) -> Extras {
    let r = &*RES;
    let mut e = Extras {
        ap_amp: num(&r.ap_amp, "increases your total ability power by", t, 1) / 100.0,
        ..Default::default()
    };
    let up_to = num(&r.amp_up_to, "% bonus damage, up to ", t, 1);
    let range = num(&r.amp_range, "deal up to ", t, 1);
    let low_hp = num(&r.low_hp_amp, "% increased damage", t, 1);
    if up_to > 0.0 {
        (e.dmg_amp, e.dmg_amp_k) = (up_to / 100.0, 0.7);
    } else if range > 0.0 {
        (e.dmg_amp, e.dmg_amp_k) = (range / 100.0, 0.6);
        e.ranged_amp = t.contains("how far away");
    } else if let Some((a, n)) = pair(&r.stack_amp, "(stacks ", t) {
        (e.dmg_amp, e.dmg_amp_k) = (a * n / 100.0, 0.55);
    } else if low_hp > 0.0 {
        (e.dmg_amp, e.dmg_amp_k) = (low_hp / 100.0, 0.3);
    }
    e.tank_amp = num(&r.giant, "based on their bonus health", t, 1) / 100.0;
    if let Some((a, n)) = pair(&r.armor_stk, "reduces the target's armor by ", t) {
        e.armor_shred = a * n / 100.0;
    }
    if let Some((a, n)) = pair(&r.mr_stk, "reduces their magic resist by ", t) {
        e.mr_shred = a * n / 100.0;
    }
    e.magic_amp = num(&r.magic_amp, "% more magic damage", t, 1) / 100.0;
    e.crit_bonus = num(
        &r.crit_perm,
        "critical strike chance permanently up to ",
        t,
        1,
    );
    // Data Dragon leaves the number out of Sterak's passive; it is 45%.
    if t.contains("gain bonus attack damage.") {
        e.base_ad_amp = 0.45;
    }
    e.ult_ah = num(&r.ult_ah, " ultimate ability haste", t, 1);
    e.basic_ah = num(&r.basic_ah, " basic ability haste", t, 1);
    e
}

/// A parsed champion with base stats and traits.
#[derive(Clone, Debug, Default)]
pub struct Champion {
    /// Data Dragon id, e.g. "MonkeyKing".
    pub id: String,
    pub key: i32,
    pub name: String,
    pub tags: Vec<String>,
    pub partype: String,
    pub melee: bool,
    pub base: HashMap<String, f64>,
    pub trait_: Trait,
}

impl Champion {
    /// A base stat from champion.json, 0 if missing.
    pub fn stat(&self, name: &str) -> f64 {
        self.base.get(name).copied().unwrap_or(0.0)
    }
}

/// The static data for one patch.
#[derive(Debug, Default)]
pub struct Catalog {
    pub version: String,
    pub items: BTreeMap<i32, Item>,
    /// By Data Dragon id.
    pub champions: HashMap<String, Champion>,
    /// Lowercased id and name to Data Dragon id.
    by_lower: HashMap<String, String>,
    /// Items that can't be bought but grow out of one (Muramana, Seraph's
    /// Embrace, Diadem of Songs) mapped to the item you buy.
    pub transforms: HashMap<i32, i32>,
}

impl Catalog {
    /// Parses Data Dragon item.json and champion.json bytes.
    pub fn load(item_json: &[u8], champ_json: &[u8]) -> std::result::Result<Catalog, String> {
        let itf: DdItemFile =
            serde_json::from_slice(item_json).map_err(|e| format!("item.json: {e}"))?;
        let chf: DdChampFile =
            serde_json::from_slice(champ_json).map_err(|e| format!("champion.json: {e}"))?;
        let mut c = Catalog {
            version: itf.version,
            ..Default::default()
        };
        for (k, d) in itf.data {
            if let Ok(id) = k.parse::<i32>() {
                c.items.insert(id, parse_item(id, d));
            }
        }
        for it in c.items.values_mut() {
            it.feat = detect_features(it);
        }
        c.transforms = find_transforms(&c.items);
        for (_, d) in chf.data {
            let ch = Champion {
                id: d.id.clone(),
                key: d.key.parse().unwrap_or(0),
                name: d.name.clone(),
                tags: d.tags.clone(),
                partype: d.partype.clone(),
                melee: d.stats.get("attackrange").copied().unwrap_or(0.0) <= 325.0,
                base: d.stats.clone(),
                trait_: trait_for(&d),
            };
            c.by_lower.insert(d.id.to_lowercase(), d.id.clone());
            c.by_lower.insert(d.name.to_lowercase(), d.id.clone());
            c.champions.insert(d.id.clone(), ch);
        }
        if c.items.is_empty() || c.champions.is_empty() {
            return Err("empty catalog".into());
        }
        Ok(c)
    }

    /// Looks up a champion by Data Dragon id or English name (case-insensitive).
    pub fn champion(&self, id_or_name: &str) -> Option<&Champion> {
        if let Some(ch) = self.champions.get(id_or_name) {
            return Some(ch);
        }
        self.by_lower
            .get(&id_or_name.to_lowercase())
            .and_then(|id| self.champions.get(id))
    }

    /// The item or None.
    pub fn item(&self, id: i32) -> Option<&Item> {
        self.items.get(&id)
    }

    /// The shop item that gives id: id itself if it can be bought, the item
    /// it grows out of if it is a transformation, else 0.
    pub fn buyable(&self, id: i32) -> i32 {
        if self.item(id).is_some_and(|it| it.purchasable) {
            return id;
        }
        self.transforms.get(&id).copied().unwrap_or(0)
    }

    /// Whether id is somewhere in it's recipe.
    pub(crate) fn builds_from(&self, it: &Item, id: i32) -> bool {
        it.from
            .iter()
            .any(|&f| f == id || self.item(f).is_some_and(|sub| self.builds_from(sub, id)))
    }

    /// The gold still needed to build item id given an inventory multiset
    /// (which is consumed as components are used).
    pub(crate) fn remaining_cost_inv(&self, id: i32, inv: &mut HashMap<i32, i32>) -> i32 {
        let Some(it) = self.item(id) else { return 0 };
        if let Some(n) = inv.get_mut(&id) {
            if *n > 0 {
                *n -= 1;
                return 0;
            }
        }
        let mut cost = it.combine;
        for &f in &it.from {
            cost += self.remaining_cost_inv(f, inv);
        }
        cost
    }

    /// The gold needed to complete id with the given owned items.
    pub fn remaining_cost(&self, id: i32, owned: &[i32]) -> i32 {
        let mut inv = HashMap::new();
        for &o in owned {
            *inv.entry(o).or_insert(0) += 1;
        }
        self.remaining_cost_inv(id, &mut inv)
    }

    /// Every component id (recursively) of id, deduplicated and sorted.
    pub(crate) fn component_tree(&self, id: i32) -> Vec<i32> {
        fn walk(c: &Catalog, x: i32, seen: &mut BTreeSet<i32>) {
            let Some(it) = c.item(x) else { return };
            for &f in &it.from {
                if seen.insert(f) {
                    walk(c, f, seen);
                }
            }
        }
        let mut seen = BTreeSet::new();
        walk(self, id, &mut seen);
        seen.into_iter().collect()
    }
}

/// s with every markup tag (what `<[^>]+>` matches) replaced by a space.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        let after = &rest[i + 1..];
        match after.find('>') {
            Some(j) if j > 0 => {
                out.push_str(&rest[..i]);
                out.push(' ');
                rest = &after[j + 1..];
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// s with each run of whitespace (tab, newline, form feed,
/// carriage return, space) replaced by one space.
fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ') {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

fn parse_item(id: i32, d: DdItem) -> Item {
    let r = &*RES;
    let mut it = Item {
        id,
        name: d.name,
        cost: d.gold.total,
        combine: d.gold.base,
        purchasable: d.gold.purchasable && d.in_store.unwrap_or(true) && !d.hide_from_all,
        restricted: !d.required_champion.is_empty() || !d.required_ally.is_empty(),
        consumable: d.consumed,
        from: d.from.iter().filter_map(|f| f.parse().ok()).collect(),
        into: d.into.iter().filter_map(|f| f.parse().ok()).collect(),
        tags: d.tags.into_iter().collect(),
        maps: d
            .maps
            .iter()
            .filter_map(|(m, &ok)| m.parse().ok().map(|n| (n, ok)))
            .collect(),
        ..Default::default()
    };
    it.boots = it.tags.contains("Boots");
    if it.tags.contains("Consumable") || it.tags.contains("Trinket") {
        it.consumable = true;
    }
    let desc = d.description.as_str();
    if let Some(m) = r.stats_block.captures(desc) {
        for sm in r.stat_line.captures_iter(&m[1]) {
            let Ok(v) = sm[1].parse::<f64>() else {
                continue;
            };
            let pct = &sm[2] == "%";
            let name = sm[3].trim().to_lowercase();
            if let Some(st) = stat_from_name(&name, pct) {
                it.stats[st] += v;
            }
        }
    }
    for pm in r.passive.captures_iter(desc) {
        let p = pm[1].trim();
        let p = p.strip_suffix(':').unwrap_or(p).trim().to_lowercase();
        if !p.is_empty() {
            it.passives.push(p);
        }
    }
    let text = collapse_spaces(&strip_tags(&desc.replace("<br>", " "))).to_lowercase();
    // Collapse " ." left behind by removed markup so phrase patterns match.
    it.text = text.replace(" .", ".");
    it.ex = parse_extras(&it.text);
    it
}

/// Reads "transforms into X" from shop item descriptions.
fn find_transforms(items: &BTreeMap<i32, Item>) -> HashMap<i32, i32> {
    let mut out: HashMap<i32, i32> = HashMap::new();
    for a in items.values() {
        if !a.purchasable || !a.text.contains("transform") {
            continue;
        }
        for b in items.values() {
            if b.purchasable || b.id == a.id || b.name.len() < 4 {
                continue;
            }
            // Data Dragon repeats items for other modes under long ids
            // (323003 is Arena's Archangel's Staff); prefer the standard one.
            if a.text.contains(&format!("into {}", b.name.to_lowercase()))
                && out.get(&b.id).is_none_or(|&prev| a.id < prev)
            {
                out.insert(b.id, a.id);
            }
        }
    }
    out
}

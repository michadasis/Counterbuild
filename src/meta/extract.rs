//! Turns OP.GG answers into item popularity, win rates and build slots.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::Value;

use super::repr::parse_repr;
use crate::engine::Catalog;

/// Item popularity pulled out of a stats response.
#[derive(Debug, Default)]
pub(crate) struct Extracted {
    pub pop: HashMap<i32, f64>,
    pub wr: HashMap<i32, f64>,
    /// Typical build slot (1 = first completed item).
    pub slot: HashMap<i32, f64>,
    /// The starting items, most picked first.
    pub starter: Vec<i32>,
    pub entries: usize,
    pub how: String,
}

struct Entry {
    ids: Vec<i32>,
    /// Pick rate 0..1, or -1.
    pick: f64,
    /// Games, or -1.
    play: f64,
    /// Win rate 0..1, or -1.
    wr: f64,
    group: String,
    order: usize,
}

impl Entry {
    fn new(ids: Vec<i32>, group: &str, order: usize) -> Entry {
        Entry {
            ids,
            pick: -1.0,
            play: -1.0,
            wr: -1.0,
            group: group.to_string(),
            order,
        }
    }
}

/// Rune groups reuse numbers that collide with item ids (Conqueror is 8010,
/// so is Bloodletter's Curse).
fn skipped(group: &str) -> bool {
    let g = group.to_lowercase();
    ["rune", "perk", "keystone", "shard", "stat_mod", "statmod"]
        .iter()
        .any(|s| g.contains(s))
}

pub(crate) fn to_float(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let s = s.trim();
            s.strip_suffix('%').unwrap_or(s).parse().ok()
        }
        _ => None,
    }
}

fn rate(v: f64) -> f64 {
    if v > 1.0 {
        v / 100.0
    } else {
        v
    }
}

struct Walker<'a> {
    cat: &'a Catalog,
    entries: Vec<Entry>,
    orders: HashMap<String, usize>,
}

fn id_key(k: &str) -> bool {
    let k = k.to_lowercase();
    k.contains("id") || k.contains("item") || k == "build" || k == "core" || k == "path"
}

impl Walker<'_> {
    fn item_ids(&self, arr: &[Value]) -> Vec<i32> {
        let mut ids = Vec::new();
        for x in arr {
            let Some(f) = to_float(x).filter(|f| *f == f.trunc()) else {
                return Vec::new();
            };
            let id = f as i32;
            if id < 1000 || self.cat.item(id).is_none() {
                return Vec::new();
            }
            ids.push(id);
        }
        ids
    }

    fn walk(&mut self, v: &Value, group: &str) {
        match v {
            Value::Object(x) => {
                if !skipped(group) {
                    let mut ids = Vec::new();
                    for (k, val) in x {
                        match val {
                            Value::Array(t) => {
                                if id_key(k) {
                                    ids.extend(self.item_ids(t));
                                }
                            }
                            t => {
                                let kl = k.to_lowercase();
                                if kl == "id" || kl == "item_id" || kl == "itemid" {
                                    if let Some(f) = to_float(t) {
                                        if self.cat.item(f as i32).is_some() && f >= 1000.0 {
                                            ids.push(f as i32);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !ids.is_empty() {
                        let order = self.orders.entry(group.to_string()).or_insert(0);
                        let mut e = Entry::new(ids, group, *order);
                        *order += 1;
                        let mut wins = -1.0;
                        for (k, val) in x {
                            let Some(f) = to_float(val) else { continue };
                            let kl = k.to_lowercase();
                            if kl.contains("pick")
                                && (kl.contains("rate") || kl == "pick" || kl == "pickrate")
                                || kl == "pr"
                            {
                                e.pick = rate(f);
                            } else if matches!(
                                kl.as_str(),
                                "play"
                                    | "plays"
                                    | "games"
                                    | "count"
                                    | "total"
                                    | "matches"
                                    | "play_count"
                                    | "num_games"
                            ) {
                                e.play = f;
                            } else if kl.contains("win") && kl.contains("rate") || kl == "wr" {
                                e.wr = rate(f);
                            } else if matches!(kl.as_str(), "win" | "wins" | "win_count") {
                                wins = f;
                            }
                        }
                        if e.wr < 0.0 && wins >= 0.0 && e.play > 0.0 {
                            e.wr = wins / e.play;
                        }
                        self.entries.push(e);
                    }
                }
                let mut keys: Vec<&String> = x.keys().collect();
                keys.sort();
                for k in keys {
                    let g = format!("{group}.{k}");
                    self.walk(&x[k], g.strip_prefix('.').unwrap_or(&g));
                }
            }
            Value::Array(x) => {
                for val in x {
                    self.walk(val, group);
                }
            }
            _ => {}
        }
    }
}

/// Maps an item OP.GG lists to the one you buy for it (Diadem of Songs to
/// Whispering Circlet), or leaves it as it is.
fn buyable(cat: &Catalog, id: i32) -> i32 {
    match cat.buyable(id) {
        0 => id,
        b => b,
    }
}

/// Relevant items are the ones the engine scores: completed items and
/// upgraded boots.
fn relevant(cat: &Catalog, id: i32) -> bool {
    match cat.item(id) {
        Some(it) if it.purchasable => {
            if it.boots {
                id != 1001
            } else {
                it.cost >= 2000
            }
        }
        _ => false,
    }
}

/// How "core" a section of the response is, from its name.
fn group_weight(group: &str) -> f64 {
    let g = group.to_lowercase();
    if g.contains("start") {
        0.3
    } else if [
        "last",
        "late",
        "situational",
        "fourth",
        "fifth",
        "sixth",
        "option",
    ]
    .iter()
    .any(|s| g.contains(s))
    {
        0.65
    } else {
        1.0
    }
}

/// Turns build entries into per-item popularity. Each section of the
/// response is normalized on its own (its most common item = 1), then
/// weighted by how core that section is; an item keeps its best section
/// score.
fn finish(cat: &Catalog, entries: &[Entry], how: &str) -> Extracted {
    let mut pop: HashMap<i32, f64> = HashMap::new();
    let (mut wr_sum, mut wr_w): (HashMap<i32, f64>, HashMap<i32, f64>) =
        (HashMap::new(), HashMap::new());
    let mut by_group: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for e in entries {
        by_group.entry(&e.group).or_default().push(e);
    }
    for (group, es) in by_group {
        let has_pick = es.iter().any(|e| e.pick >= 0.0);
        let max_play = es.iter().fold(0.0_f64, |m, e| m.max(e.play));
        let mut sum: HashMap<i32, f64> = HashMap::new();
        for e in &es {
            let w = if has_pick {
                e.pick.max(0.0)
            } else if max_play > 0.0 {
                e.play.max(0.0) / max_play
            } else {
                1.0 / (1.0 + 0.5 * e.order as f64)
            };
            for &id in &e.ids {
                let id = buyable(cat, id);
                if !relevant(cat, id) {
                    continue;
                }
                *sum.entry(id).or_insert(0.0) += w;
                if e.wr >= 0.0 && w > 0.0 {
                    *wr_sum.entry(id).or_insert(0.0) += e.wr * w;
                    *wr_w.entry(id).or_insert(0.0) += w;
                }
            }
        }
        let top = sum.values().fold(0.0_f64, |m, &v| m.max(v));
        if top <= 0.0 {
            continue;
        }
        let gw = group_weight(group);
        for (id, v) in sum {
            let p = v / top * gw;
            if p > pop.get(&id).copied().unwrap_or(0.0) {
                pop.insert(id, p);
            }
        }
    }
    let mut out = Extracted {
        entries: entries.len(),
        how: how.into(),
        ..Default::default()
    };
    for (id, p) in pop {
        if p < 0.05 {
            continue;
        }
        out.pop.insert(id, p);
        if let Some(&w) = wr_w.get(&id).filter(|w| **w > 0.0) {
            out.wr.insert(id, wr_sum[&id] / w);
        }
    }
    out
}

static RE_ID_ARRAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\s*(\d{4,6}(?:\s*,\s*\d{4,6})*)\s*\]").unwrap());

/// Handles responses that are not plain JSON.
fn extract_text(cat: &Catalog, text: &str) -> Extracted {
    // JSON embedded in prose or a code block.
    if let (Some(i), Some(j)) = (text.find('{'), text.rfind('}')) {
        if j > i {
            if let Some(mut ex) =
                extract_json(cat, &text.as_bytes()[i..=j]).filter(|ex| !ex.pop.is_empty())
            {
                ex.how = "embedded json".into();
                return ex;
            }
        }
    }
    // Bracketed id lists such as [3031, 3046, 3036].
    let mut entries = Vec::new();
    for (n, m) in RE_ID_ARRAY.captures_iter(text).enumerate() {
        let whole = m.get(0).unwrap();
        let mut a = whole.start().saturating_sub(60);
        while !text.is_char_boundary(a) {
            a -= 1;
        }
        if skipped(&text[a..whole.start()].to_lowercase()) {
            continue;
        }
        let mut ids = Vec::new();
        for p in m[1].split(',') {
            match p.trim().parse::<i32>() {
                Ok(id) if cat.item(id).is_some() => ids.push(id),
                _ => {
                    ids.clear();
                    break;
                }
            }
        }
        if !ids.is_empty() {
            entries.push(Entry::new(ids, "text", n));
        }
    }
    let ex = finish(cat, &entries, "text ids");
    if !ex.pop.is_empty() {
        return ex;
    }
    // Item names, earlier mention = more prominent.
    let lower = text.to_lowercase();
    let mut hits: Vec<(i32, usize)> = Vec::new();
    for (&id, it) in &cat.items {
        if id >= 10000 || !relevant(cat, id) || it.name.len() < 4 {
            continue;
        }
        if let Some(p) = lower.find(&it.name.to_lowercase()) {
            hits.push((id, p));
        }
    }
    hits.sort_by_key(|h| h.1);
    let entries: Vec<Entry> = hits
        .iter()
        .enumerate()
        .map(|(n, h)| Entry::new(vec![h.0], "names", n))
        .collect();
    finish(cat, &entries, "item names")
}

fn extract_json(cat: &Catalog, b: &[u8]) -> Option<Extracted> {
    let v: Value = serde_json::from_slice(b).ok()?;
    Some(extract_tree(cat, &v, "json"))
}

/// Reads item popularity and build slots from a decoded answer.
fn extract_tree(cat: &Catalog, v: &Value, how: &str) -> Extracted {
    let mut w = Walker {
        cat,
        entries: Vec::new(),
        orders: HashMap::new(),
    };
    w.walk(v, "");
    let mut ex = finish(cat, &w.entries, how);
    ex.slot = slots_from(cat, v);
    ex.starter = starters_from(v);
    ex
}

/// The starting items, from the most picked starting set down.
fn starters_from(v: &Value) -> Vec<i32> {
    let mut sets = as_list(v.get("data").and_then(|d| d.get("starter_items")));
    sets.sort_by(|a, b| entry_pick(b).total_cmp(&entry_pick(a)));
    let mut out = Vec::new();
    for id in sets.into_iter().flat_map(entry_ids) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// v as a list of build entries (one entry or a list of them).
fn as_list(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(o @ Value::Object(_)) => vec![o],
        _ => Vec::new(),
    }
}

fn entry_ids(e: &Value) -> Vec<i32> {
    for k in ["ids", "item_ids", "items"] {
        let ids: Vec<i32> = e
            .get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(to_float)
            .map(|f| f as i32)
            .collect();
        if !ids.is_empty() {
            return ids;
        }
    }
    Vec::new()
}

fn entry_pick(e: &Value) -> f64 {
    for k in ["pick_rate", "pickrate", "pick"] {
        if let Some(f) = e.get(k).and_then(to_float) {
            return rate(f);
        }
    }
    -1.0
}

/// Works out where each item is usually built, from the core build order
/// (item 1, 2, 3) and the 4th/5th/6th item lists, weighted by how often each
/// option is picked. Only completed items count; boots don't take a slot.
fn slots_from(cat: &Catalog, v: &Value) -> HashMap<i32, f64> {
    let Some(data) = v.get("data").filter(|d| d.is_object()) else {
        return HashMap::new();
    };
    let mut sum: HashMap<i32, f64> = HashMap::new();
    let mut wt: HashMap<i32, f64> = HashMap::new();
    let mut add = |id: i32, slot: f64, w: f64| {
        *sum.entry(id).or_insert(0.0) += slot * w;
        *wt.entry(id).or_insert(0.0) += w;
    };
    // Items that can't be bought can't be suggested, so they don't hold a
    // slot either; transformations count as the item they grow out of.
    let completed = |id: i32| {
        cat.item(id)
            .is_some_and(|it| it.purchasable && !it.boots && it.cost >= 2000)
    };
    for e in as_list(data.get("core_items")) {
        // The core build order is the strongest signal, so it outweighs the
        // later lists an item also shows up in.
        let w = 2.0 * entry_pick(e).max(0.3);
        let mut pos = 0.0;
        let mut seen = HashSet::new();
        for id in entry_ids(e) {
            let id = buyable(cat, id);
            if completed(id) && seen.insert(id) {
                pos += 1.0;
                add(id, pos, w);
            }
        }
    }
    for (slot, key) in [
        (4.0, "fourth_items"),
        (5.0, "fifth_items"),
        (6.0, "sixth_items"),
    ] {
        for e in as_list(data.get(key)) {
            let mut w = entry_pick(e);
            if w <= 0.0 {
                w = 0.05;
            }
            for id in entry_ids(e) {
                let id = buyable(cat, id);
                if completed(id) {
                    add(id, slot, w);
                }
            }
        }
    }
    sum.iter().map(|(&id, &s)| (id, s / wt[&id])).collect()
}

/// The text of an MCP tools/call result, and whether it is an error.
pub(crate) fn result_text(raw: &Value) -> (String, bool) {
    let texts: Vec<&str> = raw
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.get("text").and_then(Value::as_str))
        .filter(|t| !t.is_empty())
        .collect();
    (
        texts.join("\n"),
        raw.get("isError").and_then(Value::as_bool).unwrap_or(false),
    )
}

/// Pulls item popularity out of a tools/call result, with the result text
/// (for error messages and debugging) and whether it is an error.
pub(crate) fn extract_result(cat: &Catalog, raw: &Value) -> (Option<Extracted>, String, bool) {
    if !raw.is_object() {
        return (None, raw.to_string(), false);
    }
    let (text, is_err) = result_text(raw);
    if is_err {
        return (None, text, true);
    }
    if let Some(sc) = raw.get("structuredContent").filter(|v| !v.is_null()) {
        let ex = extract_tree(cat, sc, "json");
        if !ex.pop.is_empty() {
            return (Some(ex), text, false);
        }
    }
    if let Some(ex) = extract_json(cat, text.trim().as_bytes()).filter(|ex| !ex.pop.is_empty()) {
        return (Some(ex), text, false);
    }
    if let Some(tree) = parse_repr(&text) {
        let ex = extract_tree(cat, &tree, "opgg text");
        if !ex.pop.is_empty() {
            return (Some(ex), text, false);
        }
    }
    let ex = extract_text(cat, &text);
    (Some(ex), text, false)
}

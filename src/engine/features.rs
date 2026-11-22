//! Item effects that matter for counter-building.

use std::sync::LazyLock;

use regex_lite::Regex;

use super::catalog::Item;
use super::stats::*;

/// A bitmask of item effects.
pub type Feature = u32;

pub const F_ANTI_HEAL: Feature = 1 << 0;
pub const F_ANTI_SHIELD: Feature = 1 << 1;
pub const F_ANTI_CRIT: Feature = 1 << 2;
pub const F_ANTI_ATTACK_SPEED: Feature = 1 << 3;
pub const F_ANTI_AUTO: Feature = 1 << 4;
pub const F_STASIS: Feature = 1 << 5;
pub const F_REVIVE: Feature = 1 << 6;
pub const F_SPELL_SHIELD: Feature = 1 << 7;
pub const F_LIFELINE: Feature = 1 << 8;
pub const F_CLEANSE: Feature = 1 << 9;
pub const F_TANK_BUST: Feature = 1 << 10;
pub const F_ARMOR_SHRED: Feature = 1 << 11;
pub const F_MR_SHRED: Feature = 1 << 12;
pub const F_MAGIC_DR: Feature = 1 << 13;
pub const F_TEAM_UTILITY: Feature = 1 << 14;
pub const F_ALLY_CLEANSE: Feature = 1 << 15;
pub const F_ON_HIT: Feature = 1 << 16;
pub const F_SLOW: Feature = 1 << 17;

fn re(s: &str) -> Regex {
    Regex::new(s).unwrap()
}

static RE_TANK_BUST: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"max health (magic|physical|true) damage|enemy's current health|current health as bonus|based on their bonus health|giant slayer",
    )
});
static RE_ARMOR_RED: LazyLock<Regex> =
    LazyLock::new(|| re(r"reduc\w* (the target's |their )?armor"));
static RE_MR_RED: LazyLock<Regex> = LazyLock::new(|| {
    re(r"reduc\w* (the target's |their )?magic resist|take \d+% more magic damage")
});
static RE_ALLY: LazyLock<Regex> = LazyLock::new(|| re(r"\b(ally|allies|allied)\b"));
static RE_ANTI_CRIT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(less|reduced) damage (taken )?from critical strikes"));

impl Item {
    pub(crate) fn has_passive(&self, name: &str) -> bool {
        self.passives.iter().any(|p| p == name)
    }
}

pub(crate) fn detect_features(it: &Item) -> Feature {
    let mut f = 0;
    let t = it.text.as_str();
    if t.contains("wounds") {
        f |= F_ANTI_HEAL;
    }
    if it.has_passive("shield reaver")
        || t.contains("reduces shields")
        || t.contains("reduce shields")
    {
        f |= F_ANTI_SHIELD;
    }
    if t.contains("from critical strikes") && RE_ANTI_CRIT.is_match(t) {
        f |= F_ANTI_CRIT;
    }
    if t.contains("attack speed of nearby") || t.contains("reduce the attack speed") {
        f |= F_ANTI_ATTACK_SPEED;
    }
    if t.contains("struck by an attack")
        || t.contains("damage from attacks")
        || f & (F_ANTI_ATTACK_SPEED | F_ANTI_CRIT) != 0
    {
        f |= F_ANTI_AUTO;
    }
    if it.has_passive("time stop") {
        f |= F_STASIS;
    }
    if it.has_passive("rebirth") {
        f |= F_REVIVE;
    }
    if it.has_passive("annul") || t.contains("spell shield") {
        f |= F_SPELL_SHIELD;
    }
    if it.has_passive("lifeline") {
        f |= F_LIFELINE;
    }
    if it.has_passive("quicksilver") {
        f |= F_CLEANSE;
    }
    if it.has_passive("purify") {
        f |= F_ALLY_CLEANSE;
    }
    if [
        "max health",
        "current health",
        "bonus health",
        "giant slayer",
    ]
    .iter()
    .any(|n| t.contains(n))
        && RE_TANK_BUST.is_match(t)
    {
        f |= F_TANK_BUST;
    }
    if t.contains("reduc") && RE_ARMOR_RED.is_match(t) {
        f |= F_ARMOR_SHRED;
    }
    if (t.contains("reduc") || t.contains("more magic damage")) && RE_MR_RED.is_match(t) {
        f |= F_MR_SHRED;
    }
    if it.has_passive("magebane")
        || it.has_passive("steadfast")
        || (it.has_passive("lifeline") && t.contains("magic damage shield"))
    {
        f |= F_MAGIC_DR;
    }
    if t.contains("all") && RE_ALLY.is_match(t) {
        f |= F_TEAM_UTILITY;
    }
    if t.contains("on-hit") || it.tags.contains("OnHit") {
        f |= F_ON_HIT;
    }
    if it.tags.contains("Slow") || t.contains("slow enemies") {
        f |= F_SLOW;
    }
    f
}

/// The "limited to one" groups an item belongs to.
pub(crate) fn unique_groups(it: &Item) -> Vec<&'static str> {
    let mut g = Vec::new();
    for p in &it.passives {
        match p.as_str() {
            "lifeline" => g.push("lifeline"),
            "spellblade" => g.push("spellblade"),
            "cleave" => g.push("cleave"),
            "immolate" => g.push("immolate"),
            "annul" => g.push("annul"),
            "quicksilver" => g.push("quicksilver"),
            "time stop" => g.push("time stop"),
            "rebirth" => g.push("rebirth"),
            "manaflow" | "awe" => g.push("manaflow"),
            _ => {}
        }
    }
    if it.stats[ST_ARMOR_PEN] > 0.0 {
        g.push("last whisper");
    }
    if it.stats[ST_MAGIC_PEN_PCT] > 0.0 && !it.boots {
        g.push("blight");
    }
    if it.boots {
        g.push("boots");
    }
    g
}

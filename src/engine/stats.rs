//! Item stats parsed from Data Dragon descriptions.

/// Index of an item stat in a [`Stats`] vector.
pub type Stat = usize;

pub const ST_AD: Stat = 0;
pub const ST_AP: Stat = 1;
pub const ST_HP: Stat = 2;
pub const ST_ARMOR: Stat = 3;
pub const ST_MR: Stat = 4;
pub const ST_AS: Stat = 5; // attack speed, percent points
pub const ST_CRIT: Stat = 6; // crit chance, percent points
pub const ST_CRIT_DMG: Stat = 7; // crit damage, percent points
pub const ST_AH: Stat = 8;
pub const ST_LETHALITY: Stat = 9;
pub const ST_ARMOR_PEN: Stat = 10; // percent armor penetration
pub const ST_MAGIC_PEN: Stat = 11; // flat magic penetration
pub const ST_MAGIC_PEN_PCT: Stat = 12;
pub const ST_LIFE_STEAL: Stat = 13;
pub const ST_OMNIVAMP: Stat = 14;
pub const ST_MS: Stat = 15; // flat move speed
pub const ST_MS_PCT: Stat = 16; // percent move speed
pub const ST_MANA: Stat = 17;
pub const ST_MANA_REGEN: Stat = 18; // percent base mana regen
pub const ST_HEALTH_REGEN: Stat = 19; // percent base health regen
pub const ST_HEAL_SHIELD: Stat = 20;
pub const ST_TENACITY: Stat = 21;
pub const ST_SLOW_RESIST: Stat = 22;
pub const NUM_STATS: usize = 23;

/// A dense stat vector.
pub type Stats = [f64; NUM_STATS];

pub fn add(s: &mut Stats, o: &Stats) {
    for (a, b) in s.iter_mut().zip(o) {
        *a += b;
    }
}

/// Builds a stat vector from (stat, value) pairs.
pub(crate) const fn weights(pairs: &[(Stat, f64)]) -> Stats {
    let mut s = [0.0; NUM_STATS];
    let mut i = 0;
    while i < pairs.len() {
        s[pairs[i].0] = pairs[i].1;
        i += 1;
    }
    s
}

/// The approximate shop value of one unit of each stat, derived from basic
/// components (Long Sword, Amplifying Tome, Ruby Crystal, ...).
pub(crate) const STAT_GOLD: Stats = weights(&[
    (ST_AD, 35.0),
    (ST_AP, 20.0),
    (ST_HP, 2.67),
    (ST_ARMOR, 20.0),
    (ST_MR, 20.0),
    (ST_AS, 25.0),
    (ST_CRIT, 40.0),
    (ST_CRIT_DMG, 20.0),
    (ST_AH, 40.0),
    (ST_LETHALITY, 30.0),
    (ST_ARMOR_PEN, 42.0),
    (ST_MAGIC_PEN, 40.0),
    (ST_MAGIC_PEN_PCT, 46.0),
    (ST_LIFE_STEAL, 54.0),
    (ST_OMNIVAMP, 55.0),
    (ST_MS, 12.0),
    (ST_MS_PCT, 65.0),
    (ST_MANA, 1.0),
    (ST_MANA_REGEN, 4.0),
    (ST_HEALTH_REGEN, 3.0),
    (ST_HEAL_SHIELD, 50.0),
    (ST_TENACITY, 15.0),
    (ST_SLOW_RESIST, 10.0),
]);

pub(crate) fn stat_from_name(name: &str, pct: bool) -> Option<Stat> {
    let st = match name {
        "attack damage" => ST_AD,
        "ability power" => ST_AP,
        "health" => ST_HP,
        "armor" => ST_ARMOR,
        "magic resist" => ST_MR,
        "attack speed" => ST_AS,
        "critical strike chance" => ST_CRIT,
        "critical strike damage" => ST_CRIT_DMG,
        "ability haste" => ST_AH,
        "lethality" => ST_LETHALITY,
        "armor penetration" => ST_ARMOR_PEN,
        "magic penetration" if pct => ST_MAGIC_PEN_PCT,
        "magic penetration" => ST_MAGIC_PEN,
        "life steal" => ST_LIFE_STEAL,
        "omnivamp" => ST_OMNIVAMP,
        "move speed" if pct => ST_MS_PCT,
        "move speed" => ST_MS,
        "mana" => ST_MANA,
        "base mana regen" => ST_MANA_REGEN,
        "base health regen" => ST_HEALTH_REGEN,
        "heal and shield power" => ST_HEAL_SHIELD,
        "tenacity" => ST_TENACITY,
        "slow resist" => ST_SLOW_RESIST,
        _ => return None,
    };
    Some(st)
}

/// Whether a stat is valued with resistance math rather than a flat weight.
pub(crate) fn is_pen(s: Stat) -> bool {
    matches!(
        s,
        ST_LETHALITY | ST_ARMOR_PEN | ST_MAGIC_PEN | ST_MAGIC_PEN_PCT
    )
}

/// League's per-level stat growth formula.
pub(crate) fn growth(base: f64, per_level: f64, level: i32) -> f64 {
    let n = (level - 1).max(0) as f64;
    base + per_level * n * (0.7025 + 0.0175 * n)
}

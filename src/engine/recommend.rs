//! Scores items against the enemy team and picks what to build.

use std::collections::{HashMap, HashSet};

use super::archetype::{kayn_form, pick_archetype, Archetype, Archetype::*};
use super::augments::{synergy, Synergy, Threat, UPGRADE_BOOST};
use super::catalog::{Catalog, Item};
use super::features::*;
use super::game::{LiveGame, LiveItem, LivePlayer};
use super::profile::{clamp, Context};
use super::stats::*;

/// Options tune a recommendation.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub max_items: usize,
    /// Item id to 0..1: how often the player builds it on this champion.
    pub affinity: HashMap<i32, f64>,
    /// Item ids the player always wants on this champion (from config).
    pub core: Vec<i32>,
    /// Community build data for this champion and role.
    pub meta: Option<Meta>,
    /// The augments the player took (ARAM Mayhem), by name.
    pub augments: Vec<String>,
    /// Enemy augments by player (riot id, or summoner name without one),
    /// each as the names its icon on the scoreboard can be.
    pub enemy_augments: HashMap<String, Vec<Vec<String>>>,
}

/// What players most often build on a champion, from a stats site.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// Item id to 0..1 popularity (1 = most built).
    pub pop: HashMap<i32, f64>,
    /// Item id to win rate 0..1, when known.
    pub wr: HashMap<i32, f64>,
    /// Item id to typical build slot (1 = first completed item), when known.
    pub slot: HashMap<i32, f64>,
    /// The most picked starting items, most picked first.
    pub starter: Vec<i32>,
    /// For example "OP.GG".
    pub source: String,
}

/// One recommended item.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    pub id: i32,
    pub name: String,
    pub cost: i32,
    pub remaining: i32,
    pub value: f64,
    pub score: f64,
    pub reasons: Vec<String>,
}

/// What to purchase right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuyAdvice {
    pub id: i32,
    pub name: String,
    pub cost: i32,
    pub complete: bool,
    pub target: String,
    pub short: i32,
    pub label: String,
    pub note: String,
}

/// A compact enemy summary for display.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnemyView {
    pub champ_id: String,
    pub name: String,
    pub threat: f64,
    pub phys: f64,
    pub fed: bool,
    pub k: i32,
    pub d: i32,
    pub a: i32,
    pub level: i32,
}

/// Everything the overlay shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Result {
    pub supported: bool,
    pub note: String,
    pub champ_id: String,
    pub champion: String,
    pub archetype: String,
    pub level: i32,
    pub gold: i32,
    pub game_time: f64,
    pub enemy_phys: f64,
    pub enemies: Vec<EnemyView>,
    pub picks: Vec<Pick>,
    pub boots: Option<Pick>,
    pub buy_now: Option<BuyAdvice>,
    pub counter: Option<BuyAdvice>,
    /// Completed items the player owns.
    pub completed: Vec<i32>,
    /// Set when community build data was used.
    pub meta_source: String,
    /// Augment cards on screen, left to right (ARAM Mayhem).
    pub augments: Vec<AugmentCard>,
}

/// One augment offered on screen, rated against the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AugmentCard {
    pub name: String,
    /// Stats-site tier: 0 = S, 1 = A, 2 = B, 3 and up lower.
    pub tier: i32,
    /// Place in the stats site's list for the champion, 1 = best; 0 if unknown.
    pub rank: i32,
    /// Tier unknown but somewhere in S to B (the data feed leaves those out).
    pub top: bool,
    /// The stats site has no data for it on this champion.
    pub no_data: bool,
    /// "Take", "Reroll", "Even", or "?" when there are no stats.
    pub verdict: String,
}

struct Reason {
    label: String,
    gold: f64,
}

fn reason(label: impl Into<String>, gold: f64) -> Reason {
    Reason {
        label: label.into(),
        gold,
    }
}

struct Scorer<'a> {
    c: &'a Catalog,
    ctx: &'a Context,
    arch: Archetype,
    u: Stats,
    cm: Stats,
    phys_mine: f64,
    phys_off: f64,
    mag_off: f64,
    my_crit: f64,
    my_ap: f64,
    base_ad: f64,
    melee: bool,
    my_leth: f64,
    my_ar_pct: f64,
    my_m_pen: f64,
    my_m_pct: f64,
    ints: HashMap<Feature, f64>,
    affinity: &'a HashMap<i32, f64>,
    core: HashSet<i32>,
    meta: Option<&'a Meta>,
    /// Which completed item the player is buying next (1 = first).
    next_slot: usize,
    early: bool,
    /// Stat weights before augments, and the augment that raised each one.
    u0: Stats,
    aug_stat: [&'static str; NUM_STATS],
    /// Augments that make items with a feature worth more.
    syn: Vec<&'static Synergy>,
    /// Items an augment upgrades: the augment and how much more they're worth.
    upgrades: HashMap<i32, (String, f64)>,
    /// Items only the other Kayn form builds.
    other_form: &'static [i32],
}

/// Boosts for items whose passive fits how an archetype plays.
fn style_synergy(a: Archetype) -> &'static [(&'static str, f64)] {
    match a {
        AdCaster => &[
            ("spellblade", 1.35),
            ("manaflow", 1.3),
            ("transcendence", 1.15),
            ("dragonforce", 1.15),
        ],
        AdBruiser => &[("spellblade", 1.08), ("dragonforce", 1.05)],
        AdOnHit => &[("spellblade", 1.05)],
        _ => &[],
    }
}

const FLAT_COUNTER: [(Feature, f64); 17] = [
    (F_ANTI_HEAL, 700.0),
    (F_ANTI_SHIELD, 500.0),
    (F_ANTI_CRIT, 600.0),
    (F_ANTI_ATTACK_SPEED, 350.0),
    (F_ANTI_AUTO, 350.0),
    (F_STASIS, 600.0),
    (F_REVIVE, 350.0),
    (F_SPELL_SHIELD, 450.0),
    (F_LIFELINE, 400.0),
    (F_CLEANSE, 700.0),
    (F_TANK_BUST, 450.0),
    (F_ARMOR_SHRED, 300.0),
    (F_MR_SHRED, 300.0),
    (F_MAGIC_DR, 400.0),
    (F_TEAM_UTILITY, 500.0),
    (F_ALLY_CLEANSE, 250.0),
    (F_ON_HIT, 450.0),
];

/// The part of an enemy augment that a counter feature answers.
fn augment_kind(f: Feature) -> Option<fn(&Threat) -> f64> {
    Some(match f {
        F_ANTI_HEAL => |t| t.heal,
        F_ANTI_SHIELD => |t| t.shield,
        F_TANK_BUST | F_ARMOR_SHRED | F_MR_SHRED => |t| t.tank,
        F_ANTI_AUTO | F_ANTI_ATTACK_SPEED => |t| t.auto,
        F_ANTI_CRIT => |t| t.crit,
        F_STASIS | F_SPELL_SHIELD | F_LIFELINE => |t| t.burst,
        _ => return None,
    })
}

const SCORCHCLAW: i32 = 1101;
const GUSTWALKER: i32 = 1102;
const MOSSTOMPER: i32 = 1103;
const WORLD_ATLAS: i32 = 3865;
/// The jungle pets, each under two ids.
const JUNGLE_PETS: [i32; 6] = [SCORCHCLAW, GUSTWALKER, MOSSTOMPER, 1105, 1106, 1107];

fn pen_mult(r: f64, pct: f64, flat: f64) -> f64 {
    let eff = (r * (1.0 - pct) - flat).max(0.0);
    100.0 / (100.0 + eff)
}

fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else {
        0.0
    }
}

fn round(v: f64) -> i64 {
    v.round() as i64
}

impl Scorer<'_> {
    fn int(&self, f: Feature) -> f64 {
        self.ints.get(&f).copied().unwrap_or(0.0)
    }

    fn pen_gain(&self, phys: bool, add_pct: f64, add_flat: f64) -> f64 {
        let (mut before, mut after, mut wsum) = (0.0, 0.0, 0.0);
        for e in &self.ctx.enemies {
            let mut w = e.threat;
            if self.arch == AdAssassin || self.arch == ApAssassin {
                w *= 1.25 - e.tank.min(1.0);
            }
            if w <= 0.0 {
                continue;
            }
            wsum += w;
            if phys {
                before += w * pen_mult(e.armor, self.my_ar_pct, self.my_leth);
                after += w * pen_mult(
                    e.armor,
                    1.0 - (1.0 - self.my_ar_pct) * (1.0 - add_pct),
                    self.my_leth + add_flat,
                );
            } else {
                before += w * pen_mult(e.mr, self.my_m_pct, self.my_m_pen);
                after += w * pen_mult(
                    e.mr,
                    1.0 - (1.0 - self.my_m_pct) * (1.0 - add_pct),
                    self.my_m_pen + add_flat,
                );
            }
        }
        if before <= 0.0 || wsum <= 0.0 {
            return 0.0;
        }
        after / before - 1.0
    }

    fn avg_resist(&self, phys: bool) -> f64 {
        let (mut sum, mut w) = (0.0, 0.0);
        for e in &self.ctx.enemies {
            sum += e.threat * if phys { e.armor } else { e.mr };
            w += e.threat;
        }
        if w == 0.0 {
            0.0
        } else {
            sum / w
        }
    }

    fn feature_label(&self, f: Feature) -> String {
        let ctx = self.ctx;
        let named = |prefix: &str, l: Vec<String>, fallback: &str| {
            if l.is_empty() {
                fallback.to_string()
            } else {
                format!("{prefix}{}", l.join(", "))
            }
        };
        match f {
            F_ANTI_HEAL => named("anti-heal: ", ctx.top_by(2, 0.35, |e| e.heal), "anti-heal"),
            F_ANTI_SHIELD => named(
                "anti-shield: ",
                ctx.top_by(2, 0.3, |e| e.shield),
                "anti-shield",
            ),
            F_ANTI_CRIT => named(
                "vs crit: ",
                ctx.top_by(2, 0.15, |e| e.crit * e.auto),
                "vs crit",
            ),
            F_ANTI_AUTO | F_ANTI_ATTACK_SPEED => named(
                "vs auto-attacks: ",
                ctx.top_by(2, 0.45, |e| e.auto * e.phys * (0.5 + e.threat * 2.5)),
                "vs auto-attacks",
            ),
            F_STASIS => named(
                "stasis vs ",
                ctx.top_by(2, 0.3, |e| e.burst * (0.5 + e.threat * 2.5)),
                "stasis vs burst",
            ),
            F_SPELL_SHIELD => named(
                "spell shield vs ",
                ctx.top_by(2, 0.3, |e| {
                    (e.burst * (1.0 - e.phys)).max(e.cc * 0.8) * (0.5 + e.threat * 2.5)
                }),
                "spell shield",
            ),
            F_LIFELINE => "lifeline vs burst".into(),
            F_CLEANSE => named(
                "cleanse vs ",
                ctx.top_by(2, 0.5, |e| if e.suppress { 1.0 } else { 0.0 }),
                "cleanse vs CC",
            ),
            F_TANK_BUST | F_ARMOR_SHRED | F_MR_SHRED => {
                named("shreds ", ctx.top_by(2, 0.6, |e| e.tank), "vs tanks")
            }
            F_MAGIC_DR => format!("vs {}% magic dmg", round((1.0 - ctx.phys) * 100.0)),
            F_REVIVE => "late-game insurance".into(),
            F_TEAM_UTILITY | F_ALLY_CLEANSE => "team utility".into(),
            F_ON_HIT => "on-hit synergy".into(),
            _ => String::new(),
        }
    }

    fn offense(&self) -> f64 {
        if self.arch.physical() {
            self.phys_off
        } else if self.arch.magical() {
            self.mag_off
        } else {
            0.4 * (self.phys_off * self.phys_mine + self.mag_off * (1.0 - self.phys_mine))
        }
    }

    /// Whether a counter is strong enough now to be named as a reason.
    fn label_ok(&self, f: Feature) -> bool {
        let i = self.int(f);
        match f {
            F_TANK_BUST | F_ARMOR_SHRED | F_MR_SHRED => i >= 0.6,
            F_REVIVE => self.ctx.game_minutes >= 25.0,
            F_TEAM_UTILITY | F_ALLY_CLEANSE => self.arch.support(),
            F_ON_HIT => self.arch == AdOnHit || self.arch == ApOnHit,
            _ => i >= 0.4,
        }
    }

    fn score(&self, it: &Item) -> (f64, Vec<Reason>) {
        let mut value = 0.0;
        let mut reasons = Vec::new();
        let (u, cm) = (&self.u, &self.cm);
        let ex = it.ex;
        let mut st = it.stats;
        st[ST_CRIT] += ex.crit_bonus;
        st[ST_AD] += ex.base_ad_amp * self.base_ad;

        // Stat value (penetration is handled with resistance math below).
        let (mut nominal, mut fit_num) = (0.0, 0.0);
        let (mut armor_extra, mut mr_extra) = (0.0, 0.0);
        for k in 0..NUM_STATS {
            let amt = st[k];
            if amt <= 0.0 {
                continue;
            }
            let g = amt * STAT_GOLD[k];
            nominal += g;
            fit_num += g * u[k];
            if is_pen(k) {
                continue;
            }
            match k {
                ST_CRIT => {
                    let eff = amt.min((100.0 - self.my_crit).max(0.0));
                    value += eff * STAT_GOLD[k] * u[k] * cm[k];
                }
                ST_CRIT_DMG => {
                    let cr = (self.my_crit + st[ST_CRIT]).min(100.0) / 100.0;
                    value += amt * STAT_GOLD[k] * u[k] * cm[k] * cr * 2.5;
                }
                _ => {
                    let v = g * u[k] * cm[k];
                    value += v;
                    if k == ST_ARMOR {
                        armor_extra = v - g * u[k];
                    } else if k == ST_MR {
                        mr_extra = v - g * u[k];
                    }
                }
            }
        }
        if ex.ult_ah > 0.0 || ex.basic_ah > 0.0 {
            let g = (ex.ult_ah * 0.35 + ex.basic_ah * 0.8) * STAT_GOLD[ST_AH];
            nominal += g;
            fit_num += g * u[ST_AH];
            value += g * u[ST_AH];
        }
        let fit = if nominal > 0.0 {
            fit_num / nominal
        } else {
            0.3
        };
        let phys = self.ctx.phys;
        if armor_extra > 120.0 && phys >= 0.55 {
            reasons.push(reason(
                format!("vs {}% physical dmg", round(phys * 100.0)),
                armor_extra,
            ));
        }
        if mr_extra > 120.0 && phys <= 0.45 {
            reasons.push(reason(
                format!("vs {}% magic dmg", round((1.0 - phys) * 100.0)),
                mr_extra,
            ));
        }
        if st[ST_TENACITY] > 0.0 && self.ctx.cc >= 0.5 {
            reasons.push(reason(
                "tenacity vs heavy CC",
                st[ST_TENACITY] * 15.0 * cm[ST_TENACITY],
            ));
        }

        // Stats an augment you took makes worth more.
        let mut gains: Vec<(&str, f64)> = Vec::new();
        for k in 0..NUM_STATS {
            let name = self.aug_stat[k];
            if name.is_empty() || st[k] <= 0.0 || is_pen(k) {
                continue;
            }
            let g = st[k] * STAT_GOLD[k] * (u[k] - self.u0[k]) * cm[k];
            match gains.iter_mut().find(|(n, _)| *n == name) {
                Some(e) => e.1 += g,
                None => gains.push((name, g)),
            }
        }
        for (name, g) in gains {
            if g > 150.0 {
                reasons.push(reason(format!("with {name}"), g));
            }
        }

        // Penetration, valued by how much more damage it adds against these enemies.
        if st[ST_LETHALITY] > 0.0 || st[ST_ARMOR_PEN] > 0.0 {
            let w = (u[ST_LETHALITY] * sign(st[ST_LETHALITY]))
                .max(u[ST_ARMOR_PEN] * sign(st[ST_ARMOR_PEN]));
            if w > 0.0 {
                let gain = self.pen_gain(true, st[ST_ARMOR_PEN] / 100.0, st[ST_LETHALITY]);
                let pv = gain * self.phys_off * self.phys_mine * w;
                value += pv;
                if pv > 200.0 {
                    reasons.push(reason(
                        format!("pen: avg {} armor", round(self.avg_resist(true))),
                        pv,
                    ));
                }
            }
        }
        if st[ST_MAGIC_PEN] > 0.0 || st[ST_MAGIC_PEN_PCT] > 0.0 {
            let w = (u[ST_MAGIC_PEN] * sign(st[ST_MAGIC_PEN]))
                .max(u[ST_MAGIC_PEN_PCT] * sign(st[ST_MAGIC_PEN_PCT]));
            if w > 0.0 {
                let gain = self.pen_gain(false, st[ST_MAGIC_PEN_PCT] / 100.0, st[ST_MAGIC_PEN]);
                let pv = gain * self.mag_off * (1.0 - self.phys_mine) * w;
                value += pv;
                if pv > 200.0 {
                    reasons.push(reason(
                        format!("pen: avg {} MR", round(self.avg_resist(false))),
                        pv,
                    ));
                }
            }
        }

        // Passive effects that carry a number.
        if ex.ap_amp > 0.0 {
            let v = (self.my_ap + st[ST_AP]) * ex.ap_amp * STAT_GOLD[ST_AP] * u[ST_AP];
            value += v;
            if v > 400.0 {
                reasons.push(reason(
                    format!("+{}% total AP", (ex.ap_amp * 100.0) as i64),
                    v,
                ));
            }
        }
        if ex.dmg_amp > 0.0 && !(ex.ranged_amp && self.melee) {
            value += ex.dmg_amp * ex.dmg_amp_k * self.offense() * fit;
        }
        if ex.tank_amp > 0.0 {
            value += ex.tank_amp * 0.6 * self.offense() * fit * self.int(F_TANK_BUST);
        }
        if ex.armor_shred > 0.0 && self.arch.physical() {
            value += self.pen_gain(true, ex.armor_shred * 0.6, 0.0)
                * self.phys_off
                * self.phys_mine
                * fit;
        }
        if ex.mr_shred > 0.0 && self.arch.magical() {
            value += self.pen_gain(false, ex.mr_shred * 0.6, 0.0)
                * self.mag_off
                * (1.0 - self.phys_mine)
                * fit;
        }
        if ex.magic_amp > 0.0 {
            let mut v = ex.magic_amp * self.mag_off * (1.0 - self.phys_mine) * 0.8;
            if self.arch == Tank || self.arch == TankSupport {
                v += ex.magic_amp * 1500.0;
            }
            value += v * fit;
        }

        // Passive: the part of the price not explained by stats, scaled by how
        // well the item's stats suit this player and by how relevant its
        // effect is now.
        let mut passive = (it.cost as f64 * 0.15).max(it.cost as f64 - nominal);
        if ex.ap_amp > 0.0
            || ex.dmg_amp > 0.0
            || ex.tank_amp > 0.0
            || ex.armor_shred > 0.0
            || ex.mr_shred > 0.0
        {
            passive *= 0.5;
        }
        let mut pmul = 1.0;
        let mut best = -1.0_f64;
        for &(f, flat) in &FLAT_COUNTER {
            if it.feat & f == 0 {
                continue;
            }
            let i = self.int(f);
            best = best.max(i);
            let cv = flat * i * fit;
            value += cv;
            if self.label_ok(f) {
                let l = self.feature_label(f);
                if !l.is_empty() {
                    reasons.push(reason(l, cv + passive * fit * 1.6 * i * 0.5));
                }
                let by = augment_kind(f).map(|k| self.ctx.augment_sources(k));
                if let Some(by) = by.filter(|b| !b.is_empty()) {
                    reasons.push(reason(format!("vs augments: {}", by.join(", ")), cv));
                }
            }
        }
        if best >= 0.0 {
            pmul = 0.4 + 1.6 * best.min(1.2);
        }
        value += passive * fit * pmul;

        // Situational defensive items only earn their slot when the threat is real.
        const SITUATIONAL: Feature = F_LIFELINE
            | F_SPELL_SHIELD
            | F_STASIS
            | F_REVIVE
            | F_MAGIC_DR
            | F_CLEANSE
            | F_ANTI_CRIT
            | F_ANTI_AUTO
            | F_ANTI_ATTACK_SPEED;
        if it.feat & SITUATIONAL != 0 {
            let mut i = 0.0_f64;
            for &(f, _) in &FLAT_COUNTER {
                if it.feat & f != 0 && f & SITUATIONAL != 0 {
                    i = i.max(self.int(f));
                }
            }
            value *= 0.85 + 0.15 * (i / 0.7).min(1.0);
        }

        let syn = style_synergy(self.arch);
        if !syn.is_empty() {
            let mut m = 1.0;
            for p in &it.passives {
                if let Some(&(_, v)) = syn.iter().find(|(n, _)| n == p) {
                    if v > m {
                        if p == "manaflow" && self.u[ST_MANA] == 0.0 {
                            continue;
                        }
                        m = v;
                    }
                }
            }
            value *= m;
        }
        for sy in &self.syn {
            let m = sy
                .feats
                .iter()
                .filter(|(f, _)| it.feat & f != 0)
                .fold(1.0_f64, |m, &(_, k)| m.max(k));
            if m > 1.0 {
                value *= m;
                reasons.push(reason(format!("with {}", sy.name), value * (1.0 - 1.0 / m)));
            }
        }
        if let Some((name, m)) = self.upgrades.get(&it.id) {
            value *= m;
            reasons.push(reason(format!("with {name}"), value * (1.0 - 1.0 / m)));
        }
        if self.early && (ex.ap_amp > 0.0 || st[ST_CRIT_DMG] > 0.0) {
            value *= 0.85;
        }
        if self.core.contains(&it.id) {
            value *= 1.6;
            reasons.push(reason("your core build", value));
        }
        if let Some(m) = self.meta {
            let (boost, mut label) = self.meta_boost(it.id);
            value *= 1.0 + boost;
            if !label.is_empty() && boost > 0.0 {
                if let Some(&wr) = m.wr.get(&it.id).filter(|&&wr| wr > 0.0) {
                    label += &format!(" ({}% WR)", round(wr * 100.0));
                }
                reasons.push(reason(label, boost * value * 0.9));
            }
        }
        let a = self.affinity.get(&it.id).copied().unwrap_or(0.0);
        if a > 0.0 {
            value *= 1.0 + 0.25 * a;
            reasons.push(reason("your usual build", 0.25 * a * value));
        }
        (value, reasons)
    }

    /// How much community build data lifts (or lowers) an item now.
    ///
    /// With build slots, it follows the build order: the options players
    /// build as their next item get the full boost, the item after that half
    /// of it, and items usually built two or more slots later are held back a
    /// little, so a 5th item isn't suggested second. Strong counters can
    /// still win, since they score on what the enemy team does. Without
    /// slots, popular items get a smaller, flat boost.
    fn meta_boost(&self, id: i32) -> (f64, String) {
        let Some(m) = self.meta else {
            return (0.0, String::new());
        };
        let p = m.pop.get(&id).copied().unwrap_or(0.0);
        let Some(&slot) = m.slot.get(&id) else {
            if p <= 0.0 {
                return (0.0, String::new());
            }
            // Popular, but not part of the build order (boots, starters).
            let w = if m.slot.is_empty() { 0.4 } else { 0.2 };
            let label = if p >= 0.6 {
                format!("{} core", m.source)
            } else {
                format!("popular on {}", m.source)
            };
            return (w * p, label);
        };
        let mut boost = 0.8 * self.slot_fit(id);
        let d = slot - self.next_slot as f64;
        if d > 1.5 {
            boost = -0.25 * ((d - 1.5) / 1.5).min(1.0);
        }
        let label = if slot < 3.5 {
            format!("{} core", m.source)
        } else {
            format!("{} item {}", m.source, round(slot))
        };
        (boost, label)
    }

    /// 1 for items players build as their next item (or are overdue on), 0..1
    /// for the item after that, and 0 for later or unknown items.
    fn slot_fit(&self, id: i32) -> f64 {
        let Some(&slot) = self.meta.and_then(|m| m.slot.get(&id)) else {
            return 0.0;
        };
        let d = slot - self.next_slot as f64;
        if d <= 0.5 {
            1.0
        } else if d <= 1.5 {
            1.5 - d
        } else {
            0.0
        }
    }

    /// Lifts the items players build next to near the top of the list. The
    /// engine's own scoring rates items by stats and the enemy team, which can
    /// badly undervalue a champion-specific choice (Warmog's on Soraka), so a
    /// multiplier alone isn't enough. The floor is 80-110% of the best score,
    /// by popularity and fit, so a strong counter can still come first.
    fn meta_floor(&self, all: &mut [Scored]) {
        let Some(m) = self.meta.filter(|m| !m.slot.is_empty()) else {
            return;
        };
        let top = all.iter().fold(0.0_f64, |t, sc| t.max(sc.score));
        for sc in all.iter_mut() {
            let f = self.slot_fit(sc.it.id);
            if f <= 0.0 {
                continue;
            }
            let mut p = m.pop.get(&sc.it.id).copied().unwrap_or(0.0);
            if p <= 0.0 {
                p = 0.5;
            }
            let floor = top * (0.8 + 0.3 * f * p);
            if sc.score < floor {
                sc.score = floor;
            }
        }
    }

    /// Puts the items the player pinned in "core" above everything else until
    /// they own them, as the settings promise. Among themselves they keep
    /// their order.
    fn pin_core(&self, all: &mut [Scored]) {
        let top = all
            .iter()
            .filter(|sc| !self.core.contains(&sc.it.id))
            .fold(0.0_f64, |t, sc| t.max(sc.score));
        for sc in all.iter_mut() {
            if self.core.contains(&sc.it.id) {
                sc.score += top;
            }
        }
    }

    /// Whether a pick is outside the community builds for this champion, so
    /// the overlay can say so.
    fn off_meta(&self, id: i32) -> bool {
        if self.core.contains(&id) || self.upgrades.contains_key(&id) {
            return false; // items pinned in "core" or upgraded by an augment are the player's own choice
        }
        if self.other_form.contains(&id) {
            return true; // OP.GG's Kayn builds mix both forms
        }
        let Some(m) = self.meta else { return false };
        if m.slot.is_empty() {
            return false;
        }
        !m.slot.contains_key(&id) && m.pop.get(&id).copied().unwrap_or(0.0) == 0.0
    }

    /// Suggests a cheap component that counters something now.
    fn urgent_counter(
        &self,
        res: &Result,
        owned: &[i32],
        free_slots: i32,
        map_id: i32,
    ) -> Option<BuyAdvice> {
        if self.arch.support() {
            return None;
        }
        let c = self.c;
        // Skip only when the top pick already is the counter; otherwise "buy
        // now" would point at a different item while the counter is urgent.
        let pick_has = |f: Feature| {
            res.picks
                .first()
                .and_then(|p| c.item(p.id))
                .is_some_and(|it| it.feat & f != 0)
        };
        let wants = [
            (F_ANTI_HEAL, 0.55, "Anti-heal"),
            (F_CLEANSE, 0.75, "Cleanse"),
        ];
        for (f, min, label) in wants {
            if self.int(f) < min || pick_has(f) || c.owns_feature(&live_items(owned), f) {
                continue;
            }
            if f == F_CLEANSE && !matches!(self.arch, Marksman | AdAssassin | ApAssassin | ApMage) {
                continue;
            }
            // Best completed item with this effect for this player, then its
            // cheapest counter component.
            let mut best: Option<&Item> = None;
            let mut best_fit = 0.0;
            for it in c.items.values() {
                if it.feat & f == 0
                    || !it.purchasable
                    || it.restricted
                    || it.id >= 10000
                    || it.cost < 2000
                    || !it.on_map(map_id)
                {
                    continue;
                }
                let (mut nom, mut fnum) = (0.0, 0.0);
                for (st, &gold) in STAT_GOLD.iter().enumerate() {
                    let g = it.stats[st] * gold;
                    nom += g;
                    fnum += g * self.u[st];
                }
                if nom == 0.0 {
                    continue;
                }
                let fit = fnum / nom;
                if fit > best_fit {
                    best = Some(it);
                    best_fit = fit;
                }
            }
            let Some(best) = best.filter(|_| best_fit >= 0.45) else {
                continue;
            };
            let mut comp: Option<&Item> = None;
            for id in c.component_tree(best.id) {
                if let Some(it) = c.item(id) {
                    if it.feat & f != 0 && it.purchasable && comp.is_none_or(|cp| it.cost < cp.cost)
                    {
                        comp = Some(it);
                    }
                }
            }
            let comp = comp.unwrap_or(best);
            let cost = c.remaining_cost(comp.id, owned);
            let mut adv = BuyAdvice {
                id: comp.id,
                name: comp.name.clone(),
                cost,
                target: best.name.clone(),
                label: label.into(),
                ..Default::default()
            };
            if cost > res.gold {
                adv.short = cost - res.gold;
            }
            if free_slots <= 0 {
                adv.note = "inventory full".into();
            }
            return Some(adv);
        }
        None
    }
}

/// A candidate item with its value, its score (value per gold) and why it
/// scored that way.
struct Scored<'a> {
    it: &'a Item,
    value: f64,
    score: f64,
    reasons: Vec<Reason>,
}

fn live_items(ids: &[i32]) -> Vec<LiveItem> {
    ids.iter()
        .map(|&id| LiveItem {
            item_id: id,
            count: 1,
            ..Default::default()
        })
        .collect()
}

fn top_reasons(mut rs: Vec<Reason>, arch: Archetype) -> Vec<String> {
    rs.sort_by(|a, b| {
        b.gold
            .partial_cmp(&a.gold)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out: Vec<String> = Vec::new();
    for r in rs {
        if r.gold < 60.0 || out.contains(&r.label) {
            continue;
        }
        out.push(r.label);
        if out.len() == 2 {
            break;
        }
    }
    if out.is_empty() {
        out.push(format!("core {} stats", arch.name()));
    }
    out
}

struct Part {
    id: i32,
    cost: i32,
    consumed: i32,
}

impl Catalog {
    fn completed_for(&self, map_id: i32, strict_ids: bool) -> Vec<&Item> {
        self.items
            .values()
            .filter(|it| {
                it.purchasable
                    && !it.restricted
                    && !it.consumable
                    && !it.boots
                    && it.cost >= 2000
                    && it.on_map(map_id)
                    && !(strict_ids && it.id >= 10000)
                    && !self.is_support_item(it.id)
                    && !it.into.iter().any(|&n| {
                        self.item(n)
                            .is_some_and(|nx| nx.purchasable && nx.on_map(map_id))
                    })
            })
            .collect()
    }

    fn boots_for(&self, map_id: i32) -> Vec<&Item> {
        self.items
            .values()
            .filter(|it| {
                it.boots
                    && it.purchasable
                    && !it.restricted
                    && it.id < 10000
                    && it.on_map(map_id)
                    && it.id != 1001
                    && it.from.contains(&1001)
            })
            .collect()
    }

    /// Every node of target's recipe tree that is not owned yet, with the
    /// gold each would cost right now (owned sub-components are used).
    fn missing_parts(&self, target: i32, owned: &[i32]) -> Vec<Part> {
        fn walk(c: &Catalog, id: i32, inv: &mut HashMap<i32, i32>, parts: &mut Vec<Part>) {
            if let Some(n) = inv.get_mut(&id) {
                if *n > 0 {
                    *n -= 1;
                    return;
                }
            }
            let mut cp = inv.clone();
            let before: i32 = cp.values().sum();
            let cost = c.remaining_cost_inv(id, &mut cp);
            parts.push(Part {
                id,
                cost,
                consumed: before - cp.values().sum::<i32>(),
            });
            if let Some(it) = c.item(id) {
                for &f in &it.from {
                    walk(c, f, inv, parts);
                }
            }
        }
        let mut inv = HashMap::new();
        for &o in owned {
            *inv.entry(o).or_insert(0) += 1;
        }
        let mut parts = Vec::new();
        walk(self, target, &mut inv, &mut parts);
        parts
    }

    /// The best purchase toward target with the gold available now.
    pub(crate) fn plan_buy(
        &self,
        target: &Item,
        owned: &[i32],
        gold: i32,
        free_slots: i32,
    ) -> Option<BuyAdvice> {
        let parts = self.missing_parts(target.id, owned);
        let whole = parts.first()?;
        let adv = |id: i32, cost: i32, label: &str| BuyAdvice {
            id,
            name: self.item(id).map(|i| i.name.clone()).unwrap_or_default(),
            cost,
            target: target.name.clone(),
            label: label.into(),
            ..Default::default()
        };
        if whole.cost <= gold && free_slots - 1 + whole.consumed >= 0 {
            return Some(BuyAdvice {
                complete: true,
                ..adv(target.id, whole.cost, "Buy now")
            });
        }
        let mut best: Option<&Part> = None;
        let mut cheapest: Option<&Part> = None;
        let mut slot_blocked = false;
        for p in &parts[1..] {
            if !self.item(p.id).is_some_and(|it| it.purchasable) || p.cost <= 0 {
                continue;
            }
            if free_slots - 1 + p.consumed < 0 {
                slot_blocked = true;
                continue;
            }
            if cheapest.is_none_or(|c| p.cost < c.cost) {
                cheapest = Some(p);
            }
            if p.cost <= gold && best.is_none_or(|b| p.cost > b.cost) {
                best = Some(p);
            }
        }
        if let Some(b) = best {
            return Some(adv(b.id, b.cost, "Buy now"));
        }
        if let Some(c) = cheapest {
            return Some(BuyAdvice {
                short: c.cost - gold,
                ..adv(c.id, c.cost, "Next")
            });
        }
        if slot_blocked || free_slots <= 0 {
            return Some(BuyAdvice {
                note: "inventory full".into(),
                ..adv(target.id, whole.cost, "Next")
            });
        }
        Some(BuyAdvice {
            short: whole.cost - gold,
            ..adv(target.id, whole.cost, "Next")
        })
    }

    /// What a jungler or support starts with on Summoner's Rift while they
    /// don't have it: a pet (OP.GG's for the champion, else one that suits
    /// the build) or World Atlas.
    fn role_starter(
        &self,
        me: &LivePlayer,
        owned: &[i32],
        support: bool,
        arch: Archetype,
        meta: Option<&Meta>,
    ) -> Option<&Item> {
        let id = if me.has_smite() {
            if owned.iter().any(|id| JUNGLE_PETS.contains(id)) {
                return None;
            }
            let usual = match arch {
                Tank | TankSupport => MOSSTOMPER,
                ApMage | ApAssassin | ApBruiser | ApOnHit => GUSTWALKER,
                _ => SCORCHCLAW,
            };
            meta.and_then(|m| m.starter.iter().find(|id| JUNGLE_PETS.contains(id)))
                .copied()
                .unwrap_or(usual)
        } else if support {
            if owned.iter().any(|&id| self.is_support_item(id)) {
                return None;
            }
            WORLD_ATLAS
        } else {
            return None;
        };
        self.item(id)
    }

    /// Computes the overlay content for the current game state.
    pub fn recommend(&self, g: &LiveGame, opt: &Options) -> Result {
        let mut res = Result {
            game_time: g.game_data.game_time,
            ..Default::default()
        };
        let max_items = if opt.max_items == 0 { 3 } else { opt.max_items };
        if matches!(
            g.game_data.game_mode.to_uppercase().as_str(),
            "CHERRY" | "TFT" | "STRAWBERRY"
        ) {
            res.note = "This game mode isn't supported".into();
            return res;
        }
        // Spectating or watching a replay: there is no build of ours to advise on.
        let Some(me) = g.self_index() else { return res };
        let me_p = &g.all_players[me];
        let map_id = if g.game_data.map_number == 0 {
            11
        } else {
            g.game_data.map_number
        };
        res.supported = true;
        res.champ_id = me_p.champ_id().to_string();
        let ch = self.champion(&res.champ_id);
        res.champion = ch.map_or_else(|| me_p.champion_name.clone(), |c| c.name.clone());
        let ap = &g.active_player;
        res.level = ap.level;
        if res.level < 1 {
            res.level = me_p.level;
        }
        if res.level < 1 {
            res.level = 1;
        }
        res.gold = ap.current_gold as i32;
        let base_ad = ch.map_or(0.0, |c| {
            growth(
                c.stat("attackdamage"),
                c.stat("attackdamageperlevel"),
                res.level,
            )
        });

        // What the player owns.
        let mut owned = Vec::new();
        let mut my_stats: Stats = [0.0; NUM_STATS];
        let mut owned_groups: HashMap<&str, Vec<i32>> = HashMap::new(); // unique group -> owned items that have it
        let mut owned_set = HashSet::new();
        let mut support = me_p.position.eq_ignore_ascii_case("UTILITY");
        let pos = me_p.position.trim().to_uppercase();
        if (pos.is_empty() || pos == "NONE")
            && ch.is_some_and(|c| c.tags.first().is_some_and(|t| t == "Support"))
        {
            support = true; // support champions without a lane assignment (blind pick, customs)
        }
        let mut used = 0;
        let mut has_boots = false;
        let (mut my_ar_keep, mut my_m_keep) = (1.0, 1.0);
        let (mut my_leth, mut my_m_pen) = (0.0, 0.0);
        for li in &me_p.items {
            if (0..=5).contains(&li.slot) {
                used += 1;
            }
            let Some(it) = self.item(li.item_id) else {
                continue;
            };
            if it.consumable {
                continue;
            }
            for _ in 0..li.count.max(1) {
                owned.push(it.id);
                add(&mut my_stats, &it.stats);
                my_stats[ST_AD] += it.ex.base_ad_amp * base_ad;
                my_leth += it.stats[ST_LETHALITY];
                my_m_pen += it.stats[ST_MAGIC_PEN];
                my_ar_keep *= 1.0 - it.stats[ST_ARMOR_PEN] / 100.0;
                my_m_keep *= 1.0 - it.stats[ST_MAGIC_PEN_PCT] / 100.0;
            }
            owned_set.insert(it.id);
            if let Some(&base) = self.transforms.get(&it.id) {
                owned_set.insert(base); // owning Diadem of Songs means Whispering Circlet is done
            }
            for gname in super::features::unique_groups(it) {
                owned_groups.entry(gname).or_default().push(it.id);
            }
            if it.boots && it.id != 1001 {
                has_boots = true;
            }
            if self.is_support_item(it.id) {
                support = true;
            }
            if it.cost >= 2000 && !it.boots {
                res.completed.push(it.id);
            }
        }
        let free_slots = 6 - used;

        let (mut arch, phys_mine) = pick_archetype(ch, &my_stats, Some(ap), res.level, support);
        res.archetype = arch.name().into();
        let form = kayn_form(self, g, me_p, &owned);
        if let Some(f) = form {
            arch = f.archetype(arch);
            res.archetype = f.name().into();
        }
        let ctx = self.build_context(g, me, &opt.enemy_augments);
        res.enemy_phys = ctx.phys;
        for e in &ctx.enemies {
            res.enemies.push(EnemyView {
                champ_id: e.champ_id.clone(),
                name: e.name.clone(),
                threat: e.threat,
                phys: e.phys,
                fed: e.fed,
                k: e.k,
                d: e.d,
                a: e.a,
                level: e.level,
            });
        }

        let mut s = Scorer {
            c: self,
            ctx: &ctx,
            arch,
            u: arch.weights(),
            cm: [1.0; NUM_STATS],
            phys_mine,
            phys_off: 0.0,
            mag_off: 0.0,
            my_crit: 0.0,
            my_ap: 0.0,
            base_ad,
            melee: ch.is_some_and(|c| c.melee),
            my_leth,
            my_ar_pct: 1.0 - my_ar_keep,
            my_m_pen,
            my_m_pct: 1.0 - my_m_keep,
            ints: HashMap::new(),
            affinity: &opt.affinity,
            core: opt.core.iter().copied().collect(),
            meta: None,
            next_slot: res.completed.len() + 1,
            early: res.completed.is_empty(),
            u0: [0.0; NUM_STATS],
            aug_stat: [""; NUM_STATS],
            syn: Vec::new(),
            upgrades: HashMap::new(),
            other_form: form.map_or(&[], |f| f.other_items()),
        };
        if let Some(m) = opt.meta.as_ref().filter(|m| !m.pop.is_empty()) {
            s.meta = Some(m);
            res.meta_source = m.source.clone();
        }
        let manaless = ch.is_none_or(|c| c.partype != "Mana");
        if manaless {
            s.u[ST_MANA] = 0.0;
            s.u[ST_MANA_REGEN] = 0.0;
        }
        // Augments you took change what stats and items are worth.
        s.u0 = s.u;
        for a in &opt.augments {
            if let Some(sy) = synergy(a) {
                for &(k, w) in sy.floor {
                    if s.u[k] < w && !(manaless && k == ST_MANA) {
                        s.u[k] = w;
                        s.aug_stat[k] = sy.name;
                    }
                }
                for &(k, m) in sy.mult {
                    s.u[k] *= m;
                    if m > 1.0 && s.u[k] > 0.0 {
                        s.aug_stat[k] = sy.name;
                    }
                }
                if !sy.feats.is_empty() {
                    s.syn.push(sy);
                }
                for &(p, m) in sy.passives {
                    for it in self.items.values().filter(|it| it.has_passive(p)) {
                        s.upgrades.insert(it.id, (sy.name.to_string(), m));
                    }
                }
            }
            for it in self.upgraded_items(a) {
                s.upgrades.insert(it.id, (a.clone(), UPGRADE_BOOST));
            }
        }
        // Context multipliers.
        let cm = &mut s.cm;
        cm[ST_ARMOR] = 0.35 + 1.3 * ctx.phys;
        cm[ST_MR] = 0.35 + 1.3 * (1.0 - ctx.phys);
        cm[ST_TENACITY] = 0.4 + 1.2 * ctx.cc;
        cm[ST_SLOW_RESIST] = 0.6 + 0.6 * ctx.cc;
        for st in [ST_LIFE_STEAL, ST_OMNIVAMP, ST_HEALTH_REGEN, ST_HEAL_SHIELD] {
            cm[st] = 1.0 - 0.35 * ctx.enemy_anti_heal;
        }
        cm[ST_CRIT] = 1.0 - 0.2 * ctx.enemy_anti_crit;
        cm[ST_CRIT_DMG] = cm[ST_CRIT];
        cm[ST_AS] = 1.0 - 0.12 * ctx.enemy_anti_as;
        let cs = &ap.champion_stats;
        if arch.defensive() && cs.max_health > 0.0 {
            let m_a = clamp(
                (0.1335 * cs.max_health / (100.0 + cs.armor)).sqrt(),
                0.7,
                1.5,
            );
            let m_m = clamp(
                (0.1335 * cs.max_health / (100.0 + cs.magic_resist)).sqrt(),
                0.7,
                1.5,
            );
            cm[ST_ARMOR] *= m_a;
            cm[ST_MR] *= m_m;
            cm[ST_HP] *= clamp(1.0 / (m_a * m_m).sqrt(), 0.75, 1.35);
        }
        if arch.squishy() {
            let k = 0.85 + 0.5 * ctx.burst;
            cm[ST_HP] *= k;
            cm[ST_ARMOR] *= k;
            cm[ST_MR] *= k;
        }
        // Damage and toughness multiply: once a build has more defense than
        // usual for its kind, more of it is worth less than damage. Keeps a
        // bruiser from going full tank against an AD team.
        let mut def_k = 1.0;
        if let Some(target) = arch.defense_share() {
            let gold = |ks: &[Stat]| ks.iter().map(|&k| my_stats[k] * STAT_GOLD[k]).sum::<f64>();
            let off = gold(&[
                ST_AD,
                ST_AP,
                ST_AS,
                ST_CRIT,
                ST_LETHALITY,
                ST_ARMOR_PEN,
                ST_MAGIC_PEN,
                ST_MAGIC_PEN_PCT,
            ]);
            let def = gold(&[ST_HP, ST_ARMOR, ST_MR]);
            if off + def >= 2500.0 {
                def_k = clamp(1.0 - 2.0 * (def / (off + def) - target), 0.45, 1.0);
            }
            cm[ST_HP] *= def_k;
            cm[ST_ARMOR] *= def_k;
            cm[ST_MR] *= def_k;
        }
        // Offensive budget used to value penetration.
        let lvl = res.level as f64;
        let mut crit = cs.crit_chance;
        if crit <= 1.0 {
            crit *= 100.0;
        }
        s.my_crit = crit.max(my_stats[ST_CRIT]);
        s.phys_off = cs.attack_damage.max(50.0) * 35.0;
        if arch == Marksman {
            s.phys_off +=
                s.my_crit * 40.0 * 0.8 + (cs.attack_speed - 0.65).max(0.0) * 100.0 * 25.0 * 0.6;
        } else {
            s.phys_off += 250.0 + 45.0 * lvl;
        }
        // Base ability damage counts as AP here: mage spells do most of
        // their damage from base values, so penetration matters from the start.
        s.mag_off = (cs.ability_power + 60.0 + 20.0 * lvl) * 20.0;
        s.my_ap = cs.ability_power;

        // Situational intensities.
        let own_ah = self.owns_feature(&me_p.items, F_ANTI_HEAL);
        let mut i_heal = ctx.heal;
        if own_ah {
            i_heal = 0.0;
        } else if ctx.ally_anti_heal {
            i_heal *= 0.5;
        }
        s.ints = HashMap::from([
            (F_ANTI_HEAL, clamp(i_heal, 0.0, 1.2)),
            (F_ANTI_SHIELD, clamp(ctx.shield, 0.0, 1.2)),
            (F_ANTI_CRIT, clamp(ctx.crit_t * 2.2, 0.0, 1.2)),
            (F_ANTI_ATTACK_SPEED, clamp(ctx.auto_phys * 1.4, 0.0, 1.2)),
            (F_ANTI_AUTO, clamp(ctx.auto_phys * 1.6, 0.0, 1.2)),
            (F_STASIS, clamp(ctx.burst * 1.5, 0.0, 1.2)),
            (
                F_SPELL_SHIELD,
                clamp((ctx.burst_magic * 1.8).max(ctx.cc * 0.8), 0.0, 1.2),
            ),
            (F_LIFELINE, clamp(ctx.burst * 1.3, 0.0, 1.2)),
            (
                F_CLEANSE,
                clamp(ctx.suppress.max((ctx.cc - 0.35) * 1.2), 0.0, 1.2),
            ),
            (F_TANK_BUST, clamp(ctx.tank * 1.3, 0.0, 1.2)),
            (F_ARMOR_SHRED, clamp(ctx.tank * 1.3, 0.0, 1.2)),
            (F_MR_SHRED, clamp(ctx.tank * 1.3, 0.0, 1.2)),
            (F_MAGIC_DR, clamp((1.0 - ctx.phys) * 1.2, 0.0, 1.2)),
            (F_REVIVE, clamp(0.2 + ctx.game_minutes / 35.0, 0.2, 1.0)),
            (F_TEAM_UTILITY, 0.15),
            (F_ALLY_CLEANSE, 0.1),
            (F_ON_HIT, 0.0),
        ]);
        match arch {
            AdOnHit | ApOnHit => {
                s.ints.insert(F_ON_HIT, 1.0);
            }
            Marksman => {
                s.ints.insert(F_ON_HIT, 0.25);
            }
            _ => {}
        }
        // Counters that only make you tankier lose value with the rest of defense.
        for f in [F_ANTI_CRIT, F_ANTI_ATTACK_SPEED, F_ANTI_AUTO, F_MAGIC_DR] {
            if let Some(i) = s.ints.get_mut(&f) {
                *i *= def_k;
            }
        }
        // Tanks are built to take burst with health and resistances; a low
        // health shield is a carry's answer to it.
        if matches!(arch, Tank | TankSupport) {
            if let Some(i) = s.ints.get_mut(&F_LIFELINE) {
                *i *= 0.5;
            }
        }
        if arch.support() {
            s.ints.insert(F_TEAM_UTILITY, 1.0);
            s.ints.insert(F_ALLY_CLEANSE, clamp(ctx.cc, 0.3, 1.0));
        }
        let s = s;

        // Score completed items.
        let mut cands = self.completed_for(map_id, true);
        if cands.len() < 30 {
            cands = self.completed_for(map_id, false);
        }
        let mut all: Vec<Scored> = Vec::new();
        for it in cands {
            if owned_set.contains(&it.id) {
                continue;
            }
            // A component the item is built from gets used up, so owning Tear
            // doesn't block Manamune or Whispering Circlet.
            let clash = super::features::unique_groups(it).iter().any(|g| {
                owned_groups
                    .get(g)
                    .is_some_and(|os| os.iter().any(|&o| !self.builds_from(it, o)))
            });
            if clash {
                continue;
            }
            let (v, rs) = s.score(it);
            all.push(Scored {
                it,
                value: v,
                score: v / it.cost as f64,
                reasons: rs,
            });
        }
        s.meta_floor(&mut all);
        s.pin_core(&mut all);
        // OP.GG's builds come first: the items you pinned, then OP.GG's items
        // for the champion, ranked by build order and against this enemy
        // team; items outside OP.GG's builds only after them.
        let group = |id: i32| {
            if s.core.contains(&id) {
                0
            } else if s.off_meta(id) {
                2
            } else {
                1
            }
        };
        all.sort_by(|a, b| {
            group(a.it.id).cmp(&group(b.it.id)).then_with(|| {
                if a.score == b.score {
                    a.it.id.cmp(&b.it.id)
                } else {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                }
            })
        });
        // With OP.GG's build order, the last line is kept for the best item
        // outside it: shown, as an afterthought (often a counter for this
        // enemy team).
        let meta_lines = if s.meta.is_some_and(|m| !m.slot.is_empty()) && max_items >= 2 {
            max_items - 1
        } else {
            max_items
        };
        let mut picked_groups: HashSet<&str> = HashSet::new();
        let mut take = |sc: &mut Scored, res: &mut Result| {
            let groups = super::features::unique_groups(sc.it);
            if groups.iter().any(|g| picked_groups.contains(g)) {
                return false;
            }
            picked_groups.extend(groups);
            let mut reasons = top_reasons(std::mem::take(&mut sc.reasons), arch);
            if s.off_meta(sc.it.id) && !reasons.is_empty() {
                reasons[0] = format!("off-meta: {}", reasons[0]);
            }
            res.picks.push(Pick {
                id: sc.it.id,
                name: sc.it.name.clone(),
                cost: sc.it.cost,
                remaining: self.remaining_cost(sc.it.id, &owned),
                value: sc.value,
                score: sc.score,
                reasons,
            });
            true
        };
        let mut in_builds = 0;
        for sc in all.iter_mut() {
            if res.picks.len() >= max_items {
                break;
            }
            let off = group(sc.it.id) == 2;
            if !off && in_builds >= meta_lines {
                continue;
            }
            if take(sc, &mut res) && !off {
                in_builds += 1;
            }
        }
        // No item outside OP.GG's builds fit: the line goes to the next OP.GG item.
        for sc in all.iter_mut() {
            if res.picks.len() >= max_items {
                break;
            }
            if !res.picks.iter().any(|p| p.id == sc.it.id) {
                take(sc, &mut res);
            }
        }

        // Boots.
        if !has_boots
            && res.champ_id != "Cassiopeia"
            && (ctx.game_minutes >= 5.0 || res.level >= 5 || !res.completed.is_empty())
        {
            let mut best: Option<(&Item, f64, Vec<Reason>)> = None;
            for it in self.boots_for(map_id) {
                let (v, rs) = s.score(it);
                let sc = v / it.cost as f64;
                if best.as_ref().is_none_or(|b| sc > b.1) {
                    best = Some((it, sc, rs));
                }
            }
            if let Some((it, sc, rs)) = best {
                res.boots = Some(Pick {
                    id: it.id,
                    name: it.name.clone(),
                    cost: it.cost,
                    remaining: self.remaining_cost(it.id, &owned),
                    score: sc,
                    reasons: top_reasons(rs, arch),
                    ..Default::default()
                });
            }
        }

        if let Some(target) = res.picks.first().and_then(|p| self.item(p.id)) {
            res.buy_now = self.plan_buy(target, &owned, res.gold, free_slots);
        }
        if map_id == 11 {
            if let Some(it) = self.role_starter(me_p, &owned, support, arch, opt.meta.as_ref()) {
                res.buy_now = Some(BuyAdvice {
                    id: it.id,
                    name: it.name.clone(),
                    cost: it.cost,
                    short: (it.cost - res.gold).max(0),
                    label: "Buy now".into(),
                    ..Default::default()
                });
            }
        }
        res.counter = s.urgent_counter(&res, &owned, free_slots, map_id);
        res
    }
}

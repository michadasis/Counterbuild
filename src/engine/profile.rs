//! What we know about the enemy team.

use std::collections::HashMap;

use super::augments::{read_threat, Threat};
use super::catalog::{Catalog, Item};
use super::features::*;
use super::game::{LiveGame, LiveItem, LivePlayer};
use super::stats::*;
use super::traits::tag_defaults;

// Rune keystone ids used as play-style hints.
const KS_CONQUEROR: i32 = 8010;
const KS_LETHAL_TEMPO: i32 = 8008;
const KS_PRESS_ATTACK: i32 = 8005;
const KS_FLEET: i32 = 8021;
const KS_ELECTROCUTE: i32 = 8112;
const KS_DARK_HARVEST: i32 = 8128;
const KS_HAIL_BLADES: i32 = 9923;
const KS_FIRST_STRIKE: i32 = 8369;
const KS_COMET: i32 = 8229;
const KS_GRASP: i32 = 8437;

/// What we know about one enemy right now.
#[derive(Clone, Debug, Default)]
pub struct EnemyProfile {
    pub champ_id: String,
    pub name: String,
    pub level: i32,
    pub k: i32,
    pub d: i32,
    pub a: i32,
    pub item_gold: i32,
    pub items: Stats,
    pub armor: f64,
    pub mr: f64,
    pub hp: f64,
    pub phys: f64,
    pub heal: f64,
    pub shield: f64,
    pub cc: f64,
    pub burst: f64,
    pub auto: f64,
    pub tank: f64,
    pub crit: f64,
    pub suppress: bool,
    pub support: bool,

    pub has_anti_heal: bool,
    pub has_anti_crit: bool,
    pub has_anti_as: bool,

    /// Normalized, sums to 1 across enemies.
    pub threat: f64,
    pub fed: bool,
    /// Their augments (ARAM Mayhem) that change how they fight, named.
    pub(crate) augments: Vec<(String, Threat)>,
}

/// The threat-weighted summary of the enemy team.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub enemies: Vec<EnemyProfile>,
    /// Share of enemy damage that is physical.
    pub phys: f64,
    pub heal: f64,
    pub shield: f64,
    pub crit_t: f64,
    pub auto_phys: f64,
    pub burst: f64,
    pub burst_magic: f64,
    pub cc: f64,
    pub suppress: f64,
    pub tank: f64,

    pub enemy_anti_heal: f64,
    pub enemy_anti_crit: f64,
    pub enemy_anti_as: f64,
    pub ally_anti_heal: bool,

    pub game_minutes: f64,
}

pub(crate) fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn item_heal_bonus(it: &Item) -> f64 {
    let keys = [
        "heal for",
        "restores health",
        "restore health",
        "heals you",
        "and heal",
        "restore 50% base health",
    ];
    if keys.iter().any(|k| it.text.contains(k)) {
        0.07
    } else {
        0.0
    }
}

fn item_shield_bonus(it: &Item) -> f64 {
    let t = &it.text;
    if it.feat & F_LIFELINE != 0
        || t.contains("grant nearby allies a")
        || t.contains("shield that")
        || t.contains("gain a shield")
        || t.contains("convert excess healing")
    {
        0.08
    } else {
        0.0
    }
}

impl Catalog {
    /// Whether id is the support quest item (World Atlas) or grows out of it.
    pub(crate) fn is_support_item(&self, id: i32) -> bool {
        const ATLAS: i32 = 3865;
        if id == ATLAS {
            return true;
        }
        self.item(id).is_some_and(|it| {
            it.from
                .iter()
                .any(|&f| f == ATLAS || self.is_support_item(f))
        })
    }

    pub(crate) fn owns_feature(&self, items: &[LiveItem], f: Feature) -> bool {
        items
            .iter()
            .any(|li| self.item(li.item_id).is_some_and(|it| it.feat & f != 0))
    }

    fn profile_enemy(&self, p: &LivePlayer, augments: &[Vec<String>]) -> EnemyProfile {
        let ch = self.champion(p.champ_id());
        let mut e = EnemyProfile {
            champ_id: p.champ_id().to_string(),
            name: p.champion_name.clone(),
            level: p.level.max(1),
            k: p.scores.kills,
            d: p.scores.deaths,
            a: p.scores.assists,
            ..Default::default()
        };
        let tr = match ch {
            Some(ch) => {
                e.name = ch.name.clone();
                ch.trait_
            }
            None => {
                let mut t = tag_defaults(&[]);
                t.phys = 0.6;
                t
            }
        };
        let (mut heal, mut shield) = (tr.heal, tr.shield);
        let (mut extra_heal, mut extra_shield) = (0.0, 0.0);
        for li in &p.items {
            let Some(it) = self.item(li.item_id) else {
                continue;
            };
            if it.consumable {
                continue;
            }
            let n = li.count.max(1);
            for _ in 0..n {
                add(&mut e.items, &it.stats);
            }
            e.item_gold += it.cost * n;
            e.has_anti_heal |= it.feat & F_ANTI_HEAL != 0;
            e.has_anti_crit |= it.feat & F_ANTI_CRIT != 0;
            e.has_anti_as |= it.feat & F_ANTI_ATTACK_SPEED != 0;
            if self.is_support_item(li.item_id) {
                e.support = true;
            }
            extra_heal += item_heal_bonus(it);
            extra_shield += item_shield_bonus(it);
        }
        let pos = p.position.to_uppercase();
        if pos == "UTILITY" || pos == "SUPPORT" {
            e.support = true;
        }

        if let Some(ch) = ch {
            e.armor = growth(ch.stat("armor"), ch.stat("armorperlevel"), e.level);
            e.mr = growth(
                ch.stat("spellblock"),
                ch.stat("spellblockperlevel"),
                e.level,
            );
            e.hp = growth(ch.stat("hp"), ch.stat("hpperlevel"), e.level);
        } else {
            let l = (e.level - 1) as f64;
            (e.armor, e.mr, e.hp) = (30.0 + 4.5 * l, 30.0 + 1.6 * l, 600.0 + 100.0 * l);
        }
        e.armor += e.items[ST_ARMOR];
        e.mr += e.items[ST_MR];
        e.hp += e.items[ST_HP];

        let it = &e.items;
        let ad_g = it[ST_AD] * 35.0
            + it[ST_LETHALITY] * 30.0
            + it[ST_ARMOR_PEN] * 42.0
            + it[ST_CRIT] * 40.0;
        let ap_g = it[ST_AP] * 20.0 + it[ST_MAGIC_PEN] * 40.0 + it[ST_MAGIC_PEN_PCT] * 46.0;
        let def_g = it[ST_HP] * 2.67 + it[ST_ARMOR] * 20.0 + it[ST_MR] * 20.0;
        e.phys = tr.phys;
        let off = ad_g + ap_g;
        if off > 0.0 {
            let w = (off / 4000.0).min(0.75);
            e.phys = (1.0 - w) * tr.phys + w * (ad_g / off);
        }

        let ks = p.runes.keystone.id;
        match ks {
            KS_CONQUEROR => heal += 0.15,
            KS_GRASP => heal += 0.1,
            KS_FLEET => heal += 0.08,
            _ => {}
        }
        heal += ((it[ST_LIFE_STEAL] + it[ST_OMNIVAMP]) / 40.0).min(0.3) + extra_heal.min(0.25);
        shield += extra_shield.min(0.3) + it[ST_HEAL_SHIELD] / 100.0;
        e.augments = augments.iter().filter_map(|a| read_threat(a)).collect();
        let aug = |f: fn(&Threat) -> f64| e.augments.iter().map(|t| f(&t.1)).sum::<f64>();
        let (a_heal, a_shield, a_tank, a_auto, a_burst, a_crit) = (
            aug(|t| t.heal),
            aug(|t| t.shield),
            aug(|t| t.tank),
            aug(|t| t.auto),
            aug(|t| t.burst),
            aug(|t| t.crit),
        );
        heal += a_heal;
        shield += a_shield;
        e.heal = clamp(heal, 0.0, 1.2);
        e.shield = clamp(shield, 0.0, 1.2);
        e.cc = tr.cc;

        let all = ad_g + ap_g + def_g;
        let off_share = if all > 0.0 { (ad_g + ap_g) / all } else { 0.5 };
        e.burst = tr.burst * (0.75 + 0.5 * off_share) + a_burst;
        if matches!(
            ks,
            KS_ELECTROCUTE | KS_DARK_HARVEST | KS_HAIL_BLADES | KS_FIRST_STRIKE | KS_COMET
        ) {
            e.burst += 0.1;
        }
        e.burst = clamp(e.burst, 0.0, 1.2);
        e.auto = tr.auto + it[ST_AS] / 200.0 + it[ST_CRIT] / 200.0 + a_auto;
        if ks == KS_LETHAL_TEMPO || ks == KS_PRESS_ATTACK {
            e.auto += 0.15;
        }
        e.auto = clamp(e.auto, 0.0, 1.2);
        e.crit = clamp(it[ST_CRIT] / 100.0 + a_crit, 0.0, 1.0);
        let def_share = if all > 0.0 { def_g / all } else { 0.0 };
        e.tank = clamp(
            0.55 * tr.tank + 0.6 * def_share + it[ST_HP] / 4000.0 + a_tank,
            0.0,
            1.2,
        );
        e.suppress = tr.suppress;
        e
    }

    /// Profiles every enemy and summarizes the team. me is the index of the
    /// player in g.all_players; augments are the enemies' augments by
    /// player (riot id, or summoner name without one), each as the names it
    /// can be.
    pub fn build_context(
        &self,
        g: &LiveGame,
        me: usize,
        augments: &HashMap<String, Vec<Vec<String>>>,
    ) -> Context {
        let mut ctx = Context {
            game_minutes: g.game_data.game_time / 60.0,
            ..Default::default()
        };
        let my_team = &g.all_players[me].team;
        let mut lvl_sum = 0.0;
        for (i, p) in g.all_players.iter().enumerate() {
            if i == me {
                continue;
            }
            if &p.team == my_team && !my_team.is_empty() {
                if self.owns_feature(&p.items, F_ANTI_HEAL) {
                    ctx.ally_anti_heal = true;
                }
                continue;
            }
            let key = if p.riot_id.is_empty() {
                &p.summoner_name
            } else {
                &p.riot_id
            };
            let augs = augments.get(key).map_or(&[][..], |a| a.as_slice());
            let e = self.profile_enemy(p, augs);
            lvl_sum += e.level as f64;
            ctx.enemies.push(e);
        }
        let n = ctx.enemies.len();
        if n == 0 {
            ctx.phys = 0.5;
            return ctx;
        }
        let nf = n as f64;
        let avg_lvl = lvl_sum / nf;
        let avg_gold = ctx.enemies.iter().map(|e| e.item_gold as f64).sum::<f64>() / nf;

        let mut raw = Vec::with_capacity(n);
        let mut raw_sum = 0.0;
        for e in &mut ctx.enemies {
            let kda = 1.0 + 0.07 * clamp((e.k - e.d) as f64, -5.0, 10.0) + 0.015 * e.a as f64;
            let kda = clamp(kda, 0.6, 2.0);
            let lvl = 1.0 + 0.05 * (e.level as f64 - avg_lvl);
            let mut r = (400.0 + e.item_gold as f64) * kda * clamp(lvl, 0.7, 1.4);
            if e.support {
                r *= 0.55;
            }
            raw.push(r);
            raw_sum += r;
            e.fed = (e.k >= 4 && e.k >= e.d + 3)
                || (e.item_gold >= 2500 && e.item_gold as f64 >= 1.4 * avg_gold);
        }
        let (mut dmg_w, mut phys_w) = (0.0, 0.0);
        for (i, e) in ctx.enemies.iter_mut().enumerate() {
            e.threat = raw[i] / raw_sum;
            let t = e.threat;
            let dw = t * (1.15 - 0.5 * e.tank.min(1.0));
            dmg_w += dw;
            phys_w += dw * e.phys;
            let w = 0.18 + 0.6 * t;
            ctx.heal += e.heal * w;
            ctx.shield += e.shield * w;
            ctx.crit_t += t * e.crit * e.auto;
            ctx.auto_phys += t * e.auto * e.phys;
            ctx.burst += t * e.burst;
            ctx.burst_magic += t * e.burst * (1.0 - e.phys);
            ctx.cc += e.cc / nf;
            ctx.tank += e.tank * (0.12 + 0.4 * t);
            if e.suppress {
                ctx.suppress = ctx.suppress.max(clamp(0.5 + 2.0 * t, 0.0, 1.0));
            }
            if e.has_anti_heal {
                ctx.enemy_anti_heal += t;
            }
            if e.has_anti_crit {
                ctx.enemy_anti_crit += t;
            }
            if e.has_anti_as {
                ctx.enemy_anti_as += t;
            }
        }
        if dmg_w > 0.0 {
            ctx.phys = phys_w / dmg_w;
        }
        ctx.enemies.sort_by(|a, b| {
            b.threat
                .partial_cmp(&a.threat)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        ctx
    }
}

impl Context {
    /// The enemies whose augments raise f's kind of threat, as "Vladimir
    /// (Goliath)", the biggest threats first.
    pub(crate) fn augment_sources(&self, f: fn(&Threat) -> f64) -> Vec<String> {
        self.enemies
            .iter()
            .filter_map(|e| {
                let names: Vec<&str> = e
                    .augments
                    .iter()
                    .filter(|t| f(&t.1) > 0.0)
                    .map(|t| t.0.as_str())
                    .collect();
                (!names.is_empty()).then(|| format!("{} ({})", e.name, names.join(", ")))
            })
            .take(2)
            .collect()
    }

    /// Up to n enemy names with the highest value of f (at least min).
    pub(crate) fn top_by(
        &self,
        n: usize,
        min: f64,
        f: impl Fn(&EnemyProfile) -> f64,
    ) -> Vec<String> {
        let mut all: Vec<(String, f64)> = self
            .enemies
            .iter()
            .filter_map(|e| Some((e.name.clone(), f(e))).filter(|(_, v)| *v >= min))
            .collect();
        all.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        all.into_iter().take(n).map(|(n, _)| n).collect()
    }
}

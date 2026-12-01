//! ARAM Mayhem augments that change what is worth building.
//!
//! Augments that only give stats need no entry: the game counts them in your
//! champion's stats, which the engine already reads (crit chance from It's
//! Critical caps crit items, for example). The ones here change how stats or
//! items pay off. Any augment not listed changes nothing.

use super::catalog::{Catalog, Item};
use super::features::*;
use super::stats::*;

/// How one augment changes the value of stats and items.
pub(crate) struct Synergy {
    pub name: &'static str,
    /// Stats the build now uses: their weight is raised to at least this.
    pub floor: &'static [(Stat, f64)],
    /// Stat weights multiplied by this.
    pub mult: &'static [(Stat, f64)],
    /// Items with a feature are worth this many times more.
    pub feats: &'static [(Feature, f64)],
    /// Items with a passive ("spellblade") are worth this many times more.
    pub passives: &'static [(&'static str, f64)],
}

const NONE: Synergy = Synergy {
    name: "",
    floor: &[],
    mult: &[],
    feats: &[],
    passives: &[],
};

const ON_HIT: &[(Feature, f64)] = &[(F_ON_HIT, 1.3)];

static SYNERGIES: &[Synergy] = &[
    // Abilities can crit: crit and crit damage count for any build.
    Synergy {
        name: "Jeweled Gauntlet",
        floor: &[(ST_CRIT, 0.7), (ST_CRIT_DMG, 0.7)],
        ..NONE
    },
    // Item and damage over time effects can crit.
    Synergy {
        name: "Vulnerability",
        floor: &[(ST_CRIT, 0.5), (ST_CRIT_DMG, 0.5)],
        ..NONE
    },
    // Heals and shields can crit.
    Synergy {
        name: "Critical Healing",
        floor: &[(ST_CRIT, 0.5), (ST_CRIT_DMG, 0.4)],
        ..NONE
    },
    // Ability power also gives ability haste.
    Synergy {
        name: "Eureka",
        mult: &[(ST_AP, 1.25), (ST_AH, 0.7)],
        ..NONE
    },
    Synergy {
        name: "Deft",
        mult: &[(ST_AS, 0.8)],
        ..NONE
    },
    Synergy {
        name: "Recursion",
        mult: &[(ST_AH, 0.8)],
        ..NONE
    },
    // Attacks deal bonus damage from ability power.
    Synergy {
        name: "Marksmage",
        floor: &[(ST_AP, 0.7), (ST_AS, 0.5)],
        ..NONE
    },
    // Attacks deal bonus damage from max health.
    Synergy {
        name: "Heavy Hitter",
        mult: &[(ST_HP, 1.3)],
        floor: &[(ST_AS, 0.4)],
        ..NONE
    },
    // Health and adaptive force grow by a share.
    Synergy {
        name: "Goliath",
        mult: &[(ST_HP, 1.25), (ST_AD, 1.1), (ST_AP, 1.1)],
        ..NONE
    },
    Synergy {
        name: "Tank Engine",
        mult: &[(ST_HP, 1.2)],
        ..NONE
    },
    Synergy {
        name: "Blunt Force",
        mult: &[(ST_AD, 1.1)],
        ..NONE
    },
    // Health from half your mana.
    Synergy {
        name: "Mind to Matter",
        floor: &[(ST_MANA, 0.5)],
        ..NONE
    },
    // Heals, shields and damage grow with max mana.
    Synergy {
        name: "Overflow",
        floor: &[(ST_MANA, 0.6)],
        ..NONE
    },
    // Healing turns into damage.
    Synergy {
        name: "Circle of Death",
        mult: &[
            (ST_HEAL_SHIELD, 1.25),
            (ST_HEALTH_REGEN, 1.3),
            (ST_LIFE_STEAL, 1.2),
            (ST_OMNIVAMP, 1.2),
        ],
        ..NONE
    },
    Synergy {
        name: "Holy Fire",
        mult: &[(ST_HEAL_SHIELD, 1.25)],
        ..NONE
    },
    Synergy {
        name: "Perseverance",
        mult: &[(ST_HEALTH_REGEN, 1.3)],
        ..NONE
    },
    // Abilities apply on-hit effects.
    Synergy {
        name: "Ethereal Weapon",
        feats: &[(F_ON_HIT, 1.35)],
        ..NONE
    },
    // Attacks apply on-hit effects more often.
    Synergy {
        name: "Typhoon",
        feats: ON_HIT,
        ..NONE
    },
    Synergy {
        name: "Twice Thrice",
        feats: ON_HIT,
        ..NONE
    },
    Synergy {
        name: "Dual Wield",
        feats: ON_HIT,
        ..NONE
    },
    Synergy {
        name: "Fan The Hammer",
        feats: ON_HIT,
        ..NONE
    },
    Synergy {
        name: "Ice Cold",
        feats: &[(F_SLOW, 1.2)],
        ..NONE
    },
    Synergy {
        name: "Upgrade Sheen",
        passives: &[("spellblade", 1.5)],
        ..NONE
    },
    Synergy {
        name: "Upgrade Immolate",
        passives: &[("immolate", 1.5)],
        ..NONE
    },
];

/// What an enemy's augment adds to how they fight, on the scales of
/// EnemyProfile (0..1.2): so the items that counter it count more.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Threat {
    pub name: &'static str,
    pub heal: f64,
    pub shield: f64,
    pub tank: f64,
    pub auto: f64,
    pub burst: f64,
    pub crit: f64,
}

const T: Threat = Threat {
    name: "",
    heal: 0.0,
    shield: 0.0,
    tank: 0.0,
    auto: 0.0,
    burst: 0.0,
    crit: 0.0,
};

static THREATS: &[Threat] = &[
    // Healing and sustain: anti-heal.
    Threat {
        name: "Goredrink",
        heal: 0.15,
        ..T
    },
    Threat {
        name: "Soul Siphon",
        heal: 0.12,
        crit: 0.25,
        ..T
    },
    Threat {
        name: "Perseverance",
        heal: 0.2,
        ..T
    },
    Threat {
        name: "Restless Restoration",
        heal: 0.15,
        ..T
    },
    Threat {
        name: "Dawnbringer's Resolve",
        heal: 0.2,
        ..T
    },
    Threat {
        name: "Circle of Death",
        heal: 0.15,
        ..T
    },
    Threat {
        name: "Guilty Pleasure",
        heal: 0.12,
        ..T
    },
    Threat {
        name: "Vampirism",
        heal: 0.2,
        ..T
    },
    Threat {
        name: "Ocean Soul",
        heal: 0.12,
        ..T
    },
    Threat {
        name: "Rejuvenation",
        heal: 0.15,
        ..T
    },
    Threat {
        name: "Nature is Healing",
        heal: 0.15,
        ..T
    },
    Threat {
        name: "Soul Eater",
        heal: 0.15,
        ..T
    },
    Threat {
        name: "Siphon",
        heal: 0.12,
        ..T
    },
    Threat {
        name: "Demon's Dance",
        heal: 0.1,
        auto: 0.05,
        ..T
    },
    Threat {
        name: "Draw Your Sword",
        heal: 0.1,
        auto: 0.1,
        ..T
    },
    Threat {
        name: "First-Aid Kit",
        heal: 0.1,
        shield: 0.1,
        ..T
    },
    Threat {
        name: "All For You",
        heal: 0.1,
        shield: 0.1,
        ..T
    },
    Threat {
        name: "Critical Healing",
        heal: 0.1,
        shield: 0.1,
        ..T
    },
    // Shields: anti-shield.
    Threat {
        name: "Big Brain",
        shield: 0.2,
        ..T
    },
    Threat {
        name: "Mountain Soul",
        shield: 0.15,
        ..T
    },
    Threat {
        name: "Courage of the Colossus",
        shield: 0.25,
        tank: 0.1,
        ..T
    },
    Threat {
        name: "Blue Barrier",
        shield: 0.15,
        ..T
    },
    // Health and resistances: penetration and max health damage.
    Threat {
        name: "Goliath",
        tank: 0.25,
        ..T
    },
    Threat {
        name: "Tank Engine",
        tank: 0.25,
        ..T
    },
    Threat {
        name: "Celestial Body",
        tank: 0.2,
        ..T
    },
    Threat {
        name: "Titan's Resolve",
        tank: 0.15,
        ..T
    },
    Threat {
        name: "Steel Your Heart",
        tank: 0.2,
        ..T
    },
    Threat {
        name: "Time Warp: Heartsteel",
        tank: 0.15,
        ..T
    },
    Threat {
        name: "Mind to Matter",
        tank: 0.1,
        ..T
    },
    Threat {
        name: "Outlaw's Grit",
        tank: 0.1,
        ..T
    },
    Threat {
        name: "Impassable",
        tank: 0.1,
        ..T
    },
    Threat {
        name: "Heavy Hitter",
        tank: 0.1,
        auto: 0.1,
        ..T
    },
    // Attack speed and on-hit: Frozen Heart, Randuin's, Thornmail.
    Threat {
        name: "Deft",
        auto: 0.15,
        ..T
    },
    Threat {
        name: "Lightning Strikes",
        auto: 0.15,
        ..T
    },
    Threat {
        name: "Typhoon",
        auto: 0.15,
        ..T
    },
    Threat {
        name: "Twice Thrice",
        auto: 0.15,
        ..T
    },
    Threat {
        name: "Dual Wield",
        auto: 0.15,
        ..T
    },
    Threat {
        name: "Fan The Hammer",
        auto: 0.2,
        ..T
    },
    Threat {
        name: "Firebrand",
        auto: 0.1,
        ..T
    },
    Threat {
        name: "Light 'Em Up!",
        auto: 0.1,
        ..T
    },
    Threat {
        name: "Tap Dancer",
        auto: 0.15,
        ..T
    },
    Threat {
        name: "Symphony of War",
        auto: 0.15,
        heal: 0.1,
        ..T
    },
    Threat {
        name: "Marksmage",
        auto: 0.1,
        ..T
    },
    Threat {
        name: "It's Critical",
        auto: 0.05,
        crit: 0.25,
        ..T
    },
    // Burst: stasis, spell shields, lifelines.
    Threat {
        name: "Cerberus",
        burst: 0.1,
        auto: 0.1,
        ..T
    },
    Threat {
        name: "Glass Cannon",
        burst: 0.15,
        ..T
    },
    Threat {
        name: "Executioner",
        burst: 0.1,
        ..T
    },
    Threat {
        name: "From Beginning To End",
        burst: 0.1,
        ..T
    },
    Threat {
        name: "Keystone Conjurer",
        burst: 0.1,
        ..T
    },
    Threat {
        name: "Magic Missile",
        burst: 0.1,
        ..T
    },
    Threat {
        name: "Jeweled Gauntlet",
        burst: 0.15,
        ..T
    },
    Threat {
        name: "Vulnerability",
        burst: 0.1,
        ..T
    },
    Threat {
        name: "It's Killing Time",
        burst: 0.15,
        ..T
    },
    Threat {
        name: "Thread the Needle",
        burst: 0.1,
        ..T
    },
    Threat {
        name: "The Brutalizer",
        burst: 0.1,
        ..T
    },
];

fn threat(name: &str) -> Option<&'static Threat> {
    THREATS.iter().find(|t| t.name.eq_ignore_ascii_case(name))
}

/// What an augment read on the scoreboard adds, given the names its icon
/// can be: their average, since it is only one of them. None when none of
/// them changes anything. The label names them ("Goredrink or Ocean Soul").
pub(crate) fn read_threat(names: &[String]) -> Option<(String, Threat)> {
    let known: Vec<&Threat> = names.iter().filter_map(|n| threat(n)).collect();
    if known.is_empty() {
        return None;
    }
    let n = names.len() as f64;
    let avg = |f: fn(&Threat) -> f64| known.iter().map(|t| f(t)).sum::<f64>() / n;
    let t = Threat {
        heal: avg(|t| t.heal),
        shield: avg(|t| t.shield),
        tank: avg(|t| t.tank),
        auto: avg(|t| t.auto),
        burst: avg(|t| t.burst),
        crit: avg(|t| t.crit),
        ..T
    };
    let label = match names {
        [a] => a.clone(),
        [a, b] => format!("{a} or {b}"),
        [a, ..] => format!("{a} or similar"),
        [] => unreachable!(),
    };
    Some((label, t))
}

/// How much more an "Upgrade <item>" augment makes its item worth.
pub(crate) const UPGRADE_BOOST: f64 = 1.5;

pub(crate) fn synergy(name: &str) -> Option<&'static Synergy> {
    SYNERGIES.iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

impl Catalog {
    /// The items an "Upgrade Zhonya's" style augment upgrades, found by name
    /// so new ones work without an entry. Upgrade Sheen and Upgrade Immolate
    /// are passives, in the table.
    pub(crate) fn upgraded_items(&self, augment: &str) -> Vec<&Item> {
        let Some(part) = augment
            .strip_prefix("Upgrade")
            .map(|p| p.trim_start_matches(':').trim().to_lowercase())
            .filter(|p| !p.is_empty())
        else {
            return Vec::new();
        };
        let named = |exact: bool| -> Vec<&Item> {
            self.items
                .values()
                .filter(|it| {
                    let n = it.name.to_lowercase();
                    if exact {
                        n == part
                    } else {
                        n.starts_with(&format!("{part} ")) || n.ends_with(&format!(" {part}"))
                    }
                })
                .collect()
        };
        let exact = named(true);
        if exact.is_empty() {
            named(false)
        } else {
            exact
        }
    }
}

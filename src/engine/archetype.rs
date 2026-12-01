//! The build family the engine scores items for.

use super::catalog::{Catalog, Champion};
use super::game::{LiveGame, LivePlayer, LivePlayerSelf};
use super::stats::*;
use super::traits::Trait;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Archetype {
    Marksman,
    AdAssassin,
    AdBruiser,
    Tank,
    ApMage,
    ApAssassin,
    ApBruiser,
    ApOnHit,
    Enchanter,
    TankSupport,
    AdOnHit,
    AdCaster,
}

use Archetype::*;

impl Archetype {
    pub fn name(self) -> &'static str {
        match self {
            Marksman => "Marksman",
            AdAssassin => "AD Assassin",
            AdBruiser => "AD Bruiser",
            Tank => "Tank",
            ApMage => "Mage",
            ApAssassin => "AP Assassin",
            ApBruiser => "AP Bruiser",
            ApOnHit => "AP On-hit",
            Enchanter => "Enchanter",
            TankSupport => "Tank Support",
            AdOnHit => "On-hit",
            AdCaster => "AD Caster",
        }
    }

    pub(crate) fn squishy(self) -> bool {
        matches!(
            self,
            Marksman | AdAssassin | ApMage | ApAssassin | ApOnHit | Enchanter | AdOnHit | AdCaster
        )
    }

    pub(crate) fn defensive(self) -> bool {
        matches!(self, Tank | TankSupport | AdBruiser | ApBruiser)
    }

    pub(crate) fn physical(self) -> bool {
        matches!(self, Marksman | AdAssassin | AdBruiser | AdOnHit | AdCaster)
    }

    pub(crate) fn magical(self) -> bool {
        matches!(self, ApMage | ApAssassin | ApBruiser | ApOnHit)
    }

    pub(crate) fn support(self) -> bool {
        matches!(self, Enchanter | TankSupport)
    }

    /// The share of item gold this kind of build usually puts into health and
    /// resistances, or None for builds that are mostly defense anyway.
    pub(crate) fn defense_share(self) -> Option<f64> {
        match self {
            Tank | TankSupport | Enchanter => None,
            AdBruiser => Some(0.5),
            ApBruiser => Some(0.45),
            AdOnHit | ApOnHit => Some(0.3),
            _ => Some(0.2),
        }
    }

    /// How useful each stat is for this archetype (0..1).
    pub(crate) fn weights(self) -> Stats {
        match self {
            Marksman => weights(&[
                (ST_AD, 1.0),
                (ST_HP, 0.25),
                (ST_ARMOR, 0.3),
                (ST_MR, 0.3),
                (ST_AS, 0.95),
                (ST_CRIT, 1.0),
                (ST_CRIT_DMG, 1.0),
                (ST_AH, 0.35),
                (ST_LETHALITY, 0.5),
                (ST_ARMOR_PEN, 1.0),
                (ST_LIFE_STEAL, 0.7),
                (ST_OMNIVAMP, 0.6),
                (ST_MS, 0.5),
                (ST_MS_PCT, 0.6),
                (ST_MANA, 0.15),
                (ST_MANA_REGEN, 0.1),
                (ST_HEALTH_REGEN, 0.1),
                (ST_TENACITY, 0.7),
                (ST_SLOW_RESIST, 0.3),
            ]),
            AdAssassin => weights(&[
                (ST_AD, 1.0),
                (ST_HP, 0.3),
                (ST_ARMOR, 0.3),
                (ST_MR, 0.3),
                (ST_AS, 0.2),
                (ST_CRIT, 0.2),
                (ST_CRIT_DMG, 0.2),
                (ST_AH, 0.75),
                (ST_LETHALITY, 1.0),
                (ST_ARMOR_PEN, 0.6),
                (ST_LIFE_STEAL, 0.3),
                (ST_OMNIVAMP, 0.45),
                (ST_MS, 0.45),
                (ST_MS_PCT, 0.6),
                (ST_MANA, 0.1),
                (ST_TENACITY, 0.6),
                (ST_SLOW_RESIST, 0.3),
            ]),
            AdBruiser => weights(&[
                (ST_AD, 0.85),
                (ST_HP, 0.85),
                (ST_ARMOR, 0.6),
                (ST_MR, 0.6),
                (ST_AS, 0.45),
                (ST_CRIT, 0.1),
                (ST_AH, 0.85),
                (ST_LETHALITY, 0.5),
                (ST_ARMOR_PEN, 0.8),
                (ST_LIFE_STEAL, 0.45),
                (ST_OMNIVAMP, 0.65),
                (ST_MS, 0.4),
                (ST_MS_PCT, 0.5),
                (ST_MANA, 0.1),
                (ST_HEALTH_REGEN, 0.35),
                (ST_TENACITY, 0.8),
                (ST_SLOW_RESIST, 0.4),
            ]),
            Tank => weights(&[
                (ST_AD, 0.1),
                (ST_AP, 0.15),
                (ST_HP, 1.0),
                (ST_ARMOR, 0.9),
                (ST_MR, 0.9),
                (ST_AS, 0.1),
                (ST_AH, 0.85),
                (ST_LIFE_STEAL, 0.1),
                (ST_OMNIVAMP, 0.2),
                (ST_MS, 0.4),
                (ST_MS_PCT, 0.6),
                (ST_MANA, 0.15),
                (ST_HEALTH_REGEN, 0.5),
                (ST_HEAL_SHIELD, 0.15),
                (ST_TENACITY, 0.8),
                (ST_SLOW_RESIST, 0.5),
            ]),
            ApMage => weights(&[
                (ST_AP, 1.0),
                (ST_HP, 0.3),
                (ST_ARMOR, 0.3),
                (ST_MR, 0.3),
                (ST_AS, 0.05),
                (ST_AH, 0.8),
                (ST_MAGIC_PEN, 1.0),
                (ST_MAGIC_PEN_PCT, 1.0),
                (ST_OMNIVAMP, 0.3),
                (ST_MS, 0.35),
                (ST_MS_PCT, 0.5),
                (ST_MANA, 0.45),
                (ST_MANA_REGEN, 0.25),
                (ST_HEAL_SHIELD, 0.1),
                (ST_TENACITY, 0.5),
                (ST_SLOW_RESIST, 0.3),
            ]),
            ApAssassin => weights(&[
                (ST_AP, 1.0),
                (ST_HP, 0.3),
                (ST_ARMOR, 0.25),
                (ST_MR, 0.25),
                (ST_AH, 0.55),
                (ST_MAGIC_PEN, 1.0),
                (ST_MAGIC_PEN_PCT, 0.9),
                (ST_OMNIVAMP, 0.35),
                (ST_MS, 0.5),
                (ST_MS_PCT, 0.65),
                (ST_MANA, 0.25),
                (ST_TENACITY, 0.5),
                (ST_SLOW_RESIST, 0.3),
            ]),
            ApBruiser => weights(&[
                (ST_AP, 0.95),
                (ST_HP, 0.8),
                (ST_ARMOR, 0.55),
                (ST_MR, 0.55),
                (ST_AS, 0.35),
                (ST_AH, 0.7),
                (ST_MAGIC_PEN, 0.8),
                (ST_MAGIC_PEN_PCT, 0.8),
                (ST_OMNIVAMP, 0.6),
                (ST_LIFE_STEAL, 0.1),
                (ST_MS, 0.4),
                (ST_MS_PCT, 0.5),
                (ST_MANA, 0.15),
                (ST_HEALTH_REGEN, 0.3),
                (ST_TENACITY, 0.75),
                (ST_SLOW_RESIST, 0.4),
            ]),
            ApOnHit => weights(&[
                (ST_AD, 0.2),
                (ST_AP, 0.9),
                (ST_HP, 0.35),
                (ST_ARMOR, 0.35),
                (ST_MR, 0.35),
                (ST_AS, 0.95),
                (ST_CRIT, 0.15),
                (ST_AH, 0.35),
                (ST_MAGIC_PEN, 0.8),
                (ST_MAGIC_PEN_PCT, 0.8),
                (ST_OMNIVAMP, 0.4),
                (ST_LIFE_STEAL, 0.2),
                (ST_MS, 0.4),
                (ST_MS_PCT, 0.5),
                (ST_TENACITY, 0.6),
            ]),
            Enchanter => weights(&[
                (ST_AP, 0.45),
                (ST_HP, 0.35),
                (ST_ARMOR, 0.35),
                (ST_MR, 0.35),
                (ST_AH, 0.95),
                (ST_MS, 0.5),
                (ST_MS_PCT, 0.7),
                (ST_MANA, 0.35),
                (ST_MANA_REGEN, 0.8),
                (ST_HEALTH_REGEN, 0.2),
                (ST_HEAL_SHIELD, 1.0),
                (ST_TENACITY, 0.5),
                (ST_SLOW_RESIST, 0.3),
            ]),
            TankSupport => weights(&[
                (ST_AP, 0.1),
                (ST_HP, 0.95),
                (ST_ARMOR, 0.85),
                (ST_MR, 0.85),
                (ST_AH, 0.95),
                (ST_MS, 0.5),
                (ST_MS_PCT, 0.7),
                (ST_MANA, 0.15),
                (ST_MANA_REGEN, 0.45),
                (ST_HEALTH_REGEN, 0.4),
                (ST_HEAL_SHIELD, 0.35),
                (ST_TENACITY, 0.7),
                (ST_SLOW_RESIST, 0.4),
            ]),
            AdOnHit => weights(&[
                (ST_AD, 0.85),
                (ST_AP, 0.2),
                (ST_HP, 0.4),
                (ST_ARMOR, 0.35),
                (ST_MR, 0.35),
                (ST_AS, 1.0),
                (ST_CRIT, 0.4),
                (ST_CRIT_DMG, 0.4),
                (ST_AH, 0.3),
                (ST_LETHALITY, 0.3),
                (ST_ARMOR_PEN, 0.8),
                (ST_LIFE_STEAL, 0.7),
                (ST_OMNIVAMP, 0.5),
                (ST_MS, 0.45),
                (ST_MS_PCT, 0.55),
                (ST_MANA, 0.1),
                (ST_TENACITY, 0.7),
                (ST_SLOW_RESIST, 0.3),
            ]),
            AdCaster => weights(&[
                (ST_AD, 1.0),
                (ST_AP, 0.15),
                (ST_HP, 0.35),
                (ST_ARMOR, 0.3),
                (ST_MR, 0.3),
                (ST_AS, 0.5),
                (ST_CRIT, 0.2),
                (ST_CRIT_DMG, 0.2),
                (ST_AH, 1.0),
                (ST_LETHALITY, 0.5),
                (ST_ARMOR_PEN, 0.9),
                (ST_LIFE_STEAL, 0.35),
                (ST_OMNIVAMP, 0.45),
                (ST_MS, 0.4),
                (ST_MS_PCT, 0.5),
                (ST_MANA, 0.6),
                (ST_TENACITY, 0.6),
                (ST_SLOW_RESIST, 0.3),
            ]),
        }
    }
}

fn has_tag(tags: &[String], t: &str) -> bool {
    tags.iter().any(|x| x == t)
}

/// Decides how to score items for the player, using the champion's class,
/// its usual damage type, and what the player has actually bought so far.
pub(crate) fn pick_archetype(
    ch: Option<&Champion>,
    my_items: &Stats,
    live: Option<&LivePlayerSelf>,
    level: i32,
    support: bool,
) -> (Archetype, f64) {
    let fighter = vec!["Fighter".to_string()];
    let (tags, tr) = match ch {
        Some(c) => (&c.tags, c.trait_),
        None => (&fighter, Trait::default()),
    };
    let mut phys = if ch.is_some() { tr.phys } else { 0.6 };
    let it = my_items;
    let ad_g =
        it[ST_AD] * 35.0 + it[ST_LETHALITY] * 30.0 + it[ST_ARMOR_PEN] * 42.0 + it[ST_CRIT] * 40.0;
    let ap_g = it[ST_AP] * 20.0 + it[ST_MAGIC_PEN] * 40.0 + it[ST_MAGIC_PEN_PCT] * 46.0;
    let def_g = it[ST_HP] * 2.67 + it[ST_ARMOR] * 20.0 + it[ST_MR] * 20.0;
    let off = ad_g + ap_g;
    if off > 0.0 {
        let w = (off / 3000.0).min(0.8);
        phys = (1.0 - w) * phys + w * (ad_g / off);
    }
    let mut ap_lean = ad_g + ap_g > 1500.0 && ap_g > ad_g;
    if let (Some(live), Some(ch)) = (live, ch) {
        let base_ad = growth(
            ch.stat("attackdamage"),
            ch.stat("attackdamageperlevel"),
            level,
        );
        let bonus_ad = live.champion_stats.attack_damage - base_ad;
        let ap = live.champion_stats.ability_power;
        if ap > 60.0 && ap * 20.0 > 1.6 * bonus_ad * 35.0 {
            phys = phys.min(0.35);
            ap_lean = true;
        } else if bonus_ad > 30.0 && bonus_ad * 35.0 > 1.6 * ap * 20.0 {
            phys = phys.max(0.65);
        }
    }
    // Clearly building tank: a bruiser with one armor item and a hybrid item
    // (Black Cleaver, Stridebreaker) is still a bruiser.
    let tankish = def_g > 3500.0 && def_g > 2.2 * (ad_g + ap_g);
    let primary = tags.first().map(String::as_str).unwrap_or("");
    let melee = ch.is_none_or(|c| c.melee);
    let mut a = if support {
        if tr.enchanter {
            Enchanter
        } else if has_tag(tags, "Tank") || tankish {
            TankSupport
        } else if phys >= 0.5 && has_tag(tags, "Marksman") {
            Marksman
        } else if phys >= 0.5 {
            AdAssassin
        } else {
            ApMage
        }
    } else {
        match primary {
            "Marksman" if phys >= 0.5 => Marksman,
            "Marksman" => ApOnHit,
            "Assassin" if phys >= 0.5 => AdAssassin,
            "Assassin" => ApAssassin,
            "Mage" if phys >= 0.5 => AdBruiser,
            "Mage" if melee => ApBruiser,
            "Mage" if has_tag(tags, "Assassin") => ApAssassin,
            "Mage" => ApMage,
            "Tank" => Tank,
            "Support" if phys >= 0.5 => AdAssassin,
            "Support" if tr.enchanter => Enchanter,
            "Support" => ApMage,
            _ if phys >= 0.5 => AdBruiser,
            _ => ApBruiser,
        }
    };
    // Champions whose usual build differs from their class (unless they are
    // clearly building AP this game).
    if !support && !tankish && !ap_lean {
        match tr.style {
            b'K' => a = Marksman,
            b'O' => a = AdOnHit,
            b'X' => a = AdCaster,
            b'L' => a = AdAssassin,
            _ => {}
        }
    }
    if tankish && (a == AdBruiser || a == ApBruiser) {
        a = Tank;
    }
    (a, phys)
}

/// Kayn's forms build differently: Rhaast as a bruiser, the Shadow Assassin
/// on lethality.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KaynForm {
    Rhaast,
    ShadowAssassin,
}

impl KaynForm {
    pub fn name(self) -> &'static str {
        match self {
            KaynForm::Rhaast => "Rhaast",
            KaynForm::ShadowAssassin => "Shadow Assassin",
        }
    }

    /// The items only the other form builds.
    pub fn other_items(self) -> &'static [i32] {
        match self {
            KaynForm::Rhaast => &ASSASSIN_ITEMS,
            KaynForm::ShadowAssassin => &RHAAST_ITEMS,
        }
    }

    /// The archetype a form builds as, from the one its stats gave.
    pub fn archetype(self, a: Archetype) -> Archetype {
        match (self, a) {
            (KaynForm::ShadowAssassin, AdBruiser) => AdAssassin,
            (KaynForm::Rhaast, AdAssassin) => AdBruiser,
            _ => a,
        }
    }
}

/// Items only one form builds. Voltaic Cyclosword, Eclipse, Serylda's Grudge
/// and Guardian Angel go in both, and Voltaic usually comes before the form.
const RHAAST_ITEMS: [i32; 5] = [
    3071, // Black Cleaver
    6333, // Death's Dance
    3065, // Spirit Visage
    3053, // Sterak's Gage
    6610, // Sundered Sky
];
const ASSASSIN_ITEMS: [i32; 7] = [
    6697, // Hubris
    3036, // Lord Dominik's Regards
    6696, // Axiom Arc
    3814, // Edge of Night
    3142, // Youmuu's Ghostblade
    6695, // Serpent's Fang
    6701, // Opportunity
];

/// Which form Kayn has or is heading for. The Shadow Assassin's W shows it
/// once he has it. Before that, the items only one form builds; before
/// those, the enemy team: damaging melee champions fills Rhaast's orbs and
/// ranged ones the Shadow Assassin's, so 3 or more melee enemies make Rhaast.
pub(crate) fn kayn_form(
    c: &Catalog,
    g: &LiveGame,
    me: &LivePlayer,
    owned: &[i32],
) -> Option<KaynForm> {
    if me.champ_id() != "Kayn" {
        return None;
    }
    if g.active_player
        .abilities
        .w
        .id
        .eq_ignore_ascii_case("KaynAssW")
    {
        return Some(KaynForm::ShadowAssassin);
    }
    let count = |set: &[i32]| owned.iter().filter(|id| set.contains(id)).count();
    let (r, a) = (count(&RHAAST_ITEMS), count(&ASSASSIN_ITEMS));
    if r != a {
        return Some(if r > a {
            KaynForm::Rhaast
        } else {
            KaynForm::ShadowAssassin
        });
    }
    let enemies: Vec<&LivePlayer> = g
        .all_players
        .iter()
        .filter(|p| !p.team.eq_ignore_ascii_case(&me.team))
        .collect();
    if enemies.is_empty() {
        return None;
    }
    let melee = enemies
        .iter()
        .filter(|p| c.champion(p.champ_id()).is_some_and(|ch| ch.melee))
        .count();
    Some(if 2 * melee >= enemies.len() {
        KaynForm::Rhaast
    } else {
        KaynForm::ShadowAssassin
    })
}

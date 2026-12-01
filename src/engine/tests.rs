use std::sync::LazyLock;

use super::*;

pub(crate) fn testdata(name: &str) -> Vec<u8> {
    let p = format!("{}/testdata/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

pub(crate) static CAT: LazyLock<Catalog> =
    LazyLock::new(|| Catalog::load(&testdata("item.json"), &testdata("champion.json")).unwrap());

use super::features::{
    F_ALLY_CLEANSE, F_ANTI_ATTACK_SPEED, F_ANTI_AUTO, F_ANTI_CRIT, F_ANTI_HEAL, F_ANTI_SHIELD,
    F_ARMOR_SHRED, F_CLEANSE, F_LIFELINE, F_MAGIC_DR, F_MR_SHRED, F_REVIVE, F_SPELL_SHIELD,
    F_STASIS, F_TANK_BUST, F_TEAM_UTILITY,
};
use super::stats::*;

#[derive(Clone, Default)]
struct Pl {
    champ: &'static str,
    team: &'static str,
    level: i32,
    k: i32,
    d: i32,
    a: i32,
    pos: &'static str,
    keystone: i32,
    items: Vec<i32>,
    smite: bool,
}

fn pl(champ: &'static str, team: &'static str, level: i32) -> Pl {
    Pl {
        champ,
        team,
        level,
        ..Default::default()
    }
}

impl Pl {
    fn items(mut self, items: &[i32]) -> Pl {
        self.items = items.to_vec();
        self
    }
    fn pos(mut self, pos: &'static str) -> Pl {
        self.pos = pos;
        self
    }
    fn kd(mut self, k: i32, d: i32) -> Pl {
        (self.k, self.d) = (k, d);
        self
    }
    fn ks(mut self, keystone: i32) -> Pl {
        self.keystone = keystone;
        self
    }
    fn smite(mut self) -> Pl {
        self.smite = true;
        self
    }
}

const KS_CONQUEROR: i32 = 8010;
const KS_ELECTROCUTE: i32 = 8112;
const KS_LETHAL_TEMPO: i32 = 8008;

fn mk_game(me: Pl, gold: f64, minutes: f64, others: &[Pl]) -> LiveGame {
    let mut g = LiveGame::default();
    g.game_data.game_mode = "CLASSIC".into();
    g.game_data.map_number = 11;
    g.game_data.game_time = minutes * 60.0;
    let mut add = |p: &Pl, name: String| {
        let mut lp = LivePlayer {
            champion_name: p.champ.into(),
            raw_champion_name: format!("game_character_displayname_{}", p.champ),
            level: p.level,
            position: p.pos.into(),
            team: p.team.into(),
            riot_id: name.clone(),
            summoner_name: name,
            ..Default::default()
        };
        (lp.scores.kills, lp.scores.deaths, lp.scores.assists) = (p.k, p.d, p.a);
        lp.runes.keystone.id = p.keystone;
        for (i, &id) in p.items.iter().enumerate() {
            lp.items.push(LiveItem {
                item_id: id,
                count: 1,
                slot: i as i32,
                ..Default::default()
            });
        }
        if p.smite {
            lp.summoner_spells.one.raw_display_name =
                "GeneratedTip_SummonerSpell_SummonerSmite_DisplayName".into();
        }
        g.all_players.push(lp);
    };
    add(&me, "Me#EUNE".into());
    for (i, o) in others.iter().enumerate() {
        add(o, format!("P{i}#EUW"));
    }
    g.active_player.riot_id = "Me#EUNE".into();
    g.active_player.level = me.level;
    g.active_player.current_gold = gold;
    g
}

/// Fills the active player's stats from base stats and items, like the game would.
fn with_stats(c: &Catalog, mut g: LiveGame) -> LiveGame {
    let me = g.me().unwrap().clone();
    let ch = c.champion(me.champ_id()).unwrap();
    let mut st = [0.0; NUM_STATS];
    for li in &me.items {
        if let Some(it) = c.item(li.item_id) {
            add(&mut st, &it.stats);
        }
    }
    let lv = me.level;
    let cs = &mut g.active_player.champion_stats;
    cs.attack_damage =
        growth(ch.stat("attackdamage"), ch.stat("attackdamageperlevel"), lv) + st[ST_AD];
    cs.ability_power = st[ST_AP];
    cs.armor = growth(ch.stat("armor"), ch.stat("armorperlevel"), lv) + st[ST_ARMOR];
    cs.magic_resist = growth(ch.stat("spellblock"), ch.stat("spellblockperlevel"), lv) + st[ST_MR];
    cs.max_health = growth(ch.stat("hp"), ch.stat("hpperlevel"), lv) + st[ST_HP];
    cs.crit_chance = st[ST_CRIT] / 100.0;
    cs.attack_speed = ch.stat("attackspeed") * (1.0 + st[ST_AS] / 100.0);
    g
}

fn names(r: &Result) -> Vec<&str> {
    r.picks.iter().map(|p| p.name.as_str()).collect()
}

fn has_pick(r: &Result, name: &str) -> bool {
    r.picks.iter().any(|p| p.name == name)
}

fn score_of(r: &Result, name: &str) -> f64 {
    r.picks
        .iter()
        .find(|p| p.name == name)
        .map_or(0.0, |p| p.score)
}

fn rec(g: &LiveGame) -> Result {
    CAT.recommend(g, &Options::default())
}

fn rec_meta(g: &LiveGame, m: Meta) -> Result {
    CAT.recommend(
        g,
        &Options {
            meta: Some(m),
            ..Default::default()
        },
    )
}

fn meta(pop: &[(i32, f64)], wr: &[(i32, f64)], slot: &[(i32, f64)]) -> Meta {
    Meta {
        pop: pop.iter().copied().collect(),
        wr: wr.iter().copied().collect(),
        slot: slot.iter().copied().collect(),
        source: "OP.GG".into(),
        ..Default::default()
    }
}

fn counter_name(r: &Result) -> &str {
    r.counter.as_ref().map_or("", |c| c.name.as_str())
}

#[test]
fn item_parsing() {
    let c = &*CAT;
    let ie = c.item(3031).unwrap();
    assert!(
        ie.stats[ST_AD] == 75.0 && ie.stats[ST_CRIT] == 25.0 && ie.stats[ST_CRIT_DMG] == 30.0,
        "IE stats wrong: {:?}",
        ie.stats
    );
    let v = c.item(3135).unwrap();
    assert!(
        v.stats[ST_MAGIC_PEN_PCT] == 40.0 && v.stats[ST_AP] == 95.0,
        "Void Staff stats wrong"
    );
    assert_eq!(
        c.item(3020).unwrap().stats[ST_MAGIC_PEN],
        12.0,
        "Sorc flat pen wrong"
    );
    let checks = [
        (3033, F_ANTI_HEAL),
        (3075, F_ANTI_HEAL | F_ANTI_AUTO),
        (3165, F_ANTI_HEAL),
        (6609, F_ANTI_HEAL),
        (3123, F_ANTI_HEAL),
        (3916, F_ANTI_HEAL),
        (3076, F_ANTI_HEAL),
        (6695, F_ANTI_SHIELD),
        (3143, F_ANTI_CRIT),
        (3110, F_ANTI_ATTACK_SPEED),
        (3157, F_STASIS),
        (3102, F_SPELL_SHIELD),
        (3814, F_SPELL_SHIELD),
        (3053, F_LIFELINE),
        (3156, F_LIFELINE | F_MAGIC_DR),
        (6673, F_LIFELINE),
        (3139, F_CLEANSE),
        (3140, F_CLEANSE),
        (3026, F_REVIVE),
        (6653, F_TANK_BUST),
        (3153, F_TANK_BUST),
        (3036, F_TANK_BUST),
        (3071, F_ARMOR_SHRED),
        (8010, F_MR_SHRED),
        (8020, F_MR_SHRED),
        (4401, F_MAGIC_DR),
        (2504, F_MAGIC_DR),
        (3190, F_TEAM_UTILITY),
        (3107, F_TEAM_UTILITY),
        (3222, F_ALLY_CLEANSE),
        (3047, F_ANTI_AUTO),
    ];
    for (id, f) in checks {
        let it = c.item(id).unwrap();
        assert_eq!(
            it.feat & f,
            f,
            "{} ({id}) missing features {f:b}, has {:b} (passives {:?})",
            it.name,
            it.feat,
            it.passives
        );
    }
    // No false anti-heal on common items.
    for id in [3031, 3089, 3157, 3084, 6672] {
        assert_eq!(
            c.item(id).unwrap().feat & F_ANTI_HEAL,
            0,
            "{} wrongly anti-heal",
            c.item(id).unwrap().name
        );
    }
    assert_eq!(
        c.item(3084).unwrap().feat & F_TANK_BUST,
        0,
        "Heartsteel should not count as tank-busting"
    );
    assert_eq!(
        c.item(3053).unwrap().ex.base_ad_amp,
        0.45,
        "Sterak's bonus AD"
    );
    assert!(
        c.item(2523).unwrap().ex.ranged_amp,
        "Hexoptics distance bonus"
    );
}

#[test]
fn remaining_cost() {
    let c = &*CAT;
    // Mortal Reminder with Executioner's Calling owned.
    let full = c.remaining_cost(3033, &[]);
    let part = c.remaining_cost(3033, &[3123]);
    assert!(
        full == c.item(3033).unwrap().cost && part == full - c.item(3123).unwrap().cost,
        "full {full} part {part}"
    );
}

fn healers() -> LiveGame {
    with_stats(
        &CAT,
        mk_game(
            pl("Jinx", "ORDER", 11)
                .pos("BOTTOM")
                .items(&[3032, 3006, 1018]),
            900.0,
            18.0,
            &[
                pl("Soraka", "CHAOS", 10)
                    .pos("UTILITY")
                    .items(&[3869, 6617, 3158]),
                pl("Aatrox", "CHAOS", 12)
                    .kd(5, 2)
                    .ks(KS_CONQUEROR)
                    .items(&[6692, 3047, 6333]),
                pl("Vladimir", "CHAOS", 11).kd(3, 3).items(&[4633, 3020]),
                pl("Briar", "CHAOS", 11).kd(2, 4).items(&[3071, 3111]),
                pl("Ezreal", "CHAOS", 10).kd(1, 3).items(&[3078, 3158]),
            ],
        ),
    )
}

#[test]
fn healing_team_gets_anti_heal() {
    let r = rec(&healers());
    assert!(
        has_pick(&r, "Mortal Reminder") || counter_name(&r) == "Executioner's Calling",
        "{:?} {:?}",
        names(&r),
        r.counter
    );
}

#[test]
fn burst_mage_wants_zhonya() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Ahri", "ORDER", 11).pos("MIDDLE").items(&[2503, 3020]),
            1400.0,
            17.0,
            &[
                pl("Zed", "CHAOS", 13)
                    .kd(8, 1)
                    .pos("MIDDLE")
                    .ks(KS_ELECTROCUTE)
                    .items(&[3142, 6696, 3047]),
                pl("Talon", "CHAOS", 11)
                    .kd(4, 2)
                    .pos("JUNGLE")
                    .items(&[6698, 3158]),
                pl("Malphite", "CHAOS", 10).pos("TOP").items(&[3068, 3047]),
                pl("Leona", "CHAOS", 9).pos("UTILITY").items(&[3871, 3190]),
                pl("Jinx", "CHAOS", 10).pos("BOTTOM").items(&[3032, 3006]),
            ],
        ),
    );
    let r = rec(&g);
    assert!(has_pick(&r, "Zhonya's Hourglass"), "{:?}", names(&r));
}

#[test]
fn tank_vs_crit_auto_attackers() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Malphite", "ORDER", 12).pos("TOP").items(&[3068]),
            1200.0,
            20.0,
            &[
                pl("Yasuo", "CHAOS", 13).kd(6, 2).items(&[3046, 3031, 3006]),
                pl("Jinx", "CHAOS", 12)
                    .kd(5, 1)
                    .ks(KS_LETHAL_TEMPO)
                    .items(&[3032, 3031, 3006]),
                pl("Tryndamere", "CHAOS", 12).kd(3, 3).items(&[3153, 3031]),
                pl("MasterYi", "CHAOS", 12)
                    .kd(4, 3)
                    .items(&[3153, 3124, 3006])
                    .smite(),
                pl("Nami", "CHAOS", 10).pos("UTILITY").items(&[3870, 6620]),
            ],
        ),
    );
    let r = rec(&g);
    let n = names(&r).join(",");
    assert!(
        n.contains("Randuin") || n.contains("Frozen Heart") || n.contains("Thornmail"),
        "{n}"
    );
    assert_eq!(
        r.boots.as_ref().map(|b| b.name.as_str()),
        Some("Plated Steelcaps")
    );
}

#[test]
fn mage_pen_tanky_vs_squishy() {
    let me = || {
        pl("Syndra", "ORDER", 14)
            .pos("MIDDLE")
            .items(&[6655, 3020, 4645])
    };
    let tanky = with_stats(
        &CAT,
        mk_game(
            me(),
            1000.0,
            26.0,
            &[
                pl("Galio", "CHAOS", 14).items(&[4401, 3111, 3065]),
                pl("Ornn", "CHAOS", 15).items(&[6665, 3068, 3111]),
                pl("Sejuani", "CHAOS", 13)
                    .items(&[6664, 2504, 3047])
                    .smite(),
                pl("Braum", "CHAOS", 12)
                    .pos("UTILITY")
                    .items(&[3190, 3109, 3111]),
                pl("Jinx", "CHAOS", 14).items(&[3032, 3031, 3006]),
            ],
        ),
    );
    let r = rec(&tanky);
    assert!(
        has_pick(&r, "Void Staff") || has_pick(&r, "Cryptbloom"),
        "{:?}",
        names(&r)
    );
    let squishy = with_stats(
        &CAT,
        mk_game(
            me(),
            1000.0,
            26.0,
            &[
                pl("Lux", "CHAOS", 14).items(&[6655, 3020]),
                pl("Zed", "CHAOS", 15).items(&[3142, 6696, 3047]),
                pl("Ahri", "CHAOS", 13).items(&[6655, 3089]),
                pl("Yuumi", "CHAOS", 12).pos("UTILITY").items(&[6617, 3876]),
                pl("Jinx", "CHAOS", 14).items(&[3032, 3031, 3006]),
            ],
        ),
    );
    let r2 = rec(&squishy);
    let (v_tank, v_sq) = (score_of(&r, "Void Staff"), score_of(&r2, "Void Staff"));
    assert!(
        !(v_tank > 0.0 && v_sq > 0.0 && v_tank <= v_sq),
        "Void Staff vs tanks {v_tank} vs squishies {v_sq}"
    );
}

#[test]
fn assassin_vs_shields() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Zed", "ORDER", 10).pos("MIDDLE").items(&[3142, 3158]),
            1200.0,
            16.0,
            &[
                pl("Lulu", "CHAOS", 9).pos("UTILITY").items(&[3869, 6620]),
                pl("Janna", "CHAOS", 9).items(&[6617]),
                pl("Karma", "CHAOS", 10).items(&[6655]),
                pl("Jinx", "CHAOS", 10).items(&[3032, 3006]),
                pl("Sett", "CHAOS", 11).items(&[3071, 3047]),
            ],
        ),
    );
    let r = rec(&g);
    assert!(has_pick(&r, "Serpent's Fang"), "{:?}", names(&r));
}

#[test]
fn enchanter_support() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Lulu", "ORDER", 9).pos("UTILITY").items(&[3869, 3158]),
            900.0,
            15.0,
            &[
                pl("Zed", "CHAOS", 10).items(&[3142]),
                pl("Leona", "CHAOS", 9).pos("UTILITY").items(&[3871]),
                pl("Jinx", "CHAOS", 10).items(&[3032]),
                pl("Malphite", "CHAOS", 10).items(&[3068]),
                pl("Lillia", "CHAOS", 10).items(&[6653]),
            ],
        ),
    );
    let r = rec(&g);
    assert_eq!(r.archetype, "Enchanter");
    for p in &r.picks {
        let it = CAT.item(p.id).unwrap();
        assert!(
            it.stats[ST_HEAL_SHIELD] != 0.0
                || it.stats[ST_MANA_REGEN] != 0.0
                || it.feat & F_TEAM_UTILITY != 0,
            "non-support item {} for enchanter",
            p.name
        );
    }
}

#[test]
fn adc_vs_suppression() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Jinx", "ORDER", 13)
                .pos("BOTTOM")
                .items(&[3032, 3031, 3006]),
            1500.0,
            24.0,
            &[
                pl("Malzahar", "CHAOS", 14)
                    .kd(6, 2)
                    .items(&[6655, 3020, 3157]),
                pl("Skarner", "CHAOS", 13)
                    .kd(3, 2)
                    .items(&[3068, 3111])
                    .smite(),
                pl("Warwick", "CHAOS", 13).kd(4, 3).items(&[3153, 3047]),
                pl("Leona", "CHAOS", 11).pos("UTILITY").items(&[3871, 3190]),
                pl("Caitlyn", "CHAOS", 13).items(&[3031, 3094, 3006]),
            ],
        ),
    );
    let r = rec(&g);
    assert!(
        has_pick(&r, "Mercurial Scimitar")
            || r.counter.as_ref().is_some_and(|c| c.label == "Cleanse"),
        "{:?} {:?}",
        names(&r),
        r.counter
    );
}

#[test]
fn bruiser_vs_ap() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Darius", "ORDER", 13).pos("TOP").items(&[3071, 3047]),
            1100.0,
            22.0,
            &[
                pl("Syndra", "CHAOS", 13)
                    .kd(5, 2)
                    .items(&[6655, 3020, 4645]),
                pl("Lux", "CHAOS", 12).items(&[6655, 3020]),
                pl("Brand", "CHAOS", 12).items(&[6653, 3020]),
                pl("Elise", "CHAOS", 12).items(&[6655]).smite(),
                pl("Teemo", "CHAOS", 13).items(&[3115, 6653]),
            ],
        ),
    );
    let r = rec(&g);
    assert!(
        r.enemy_phys <= 0.4,
        "enemy phys share too high: {:.2}",
        r.enemy_phys
    );
    assert!(
        r.picks
            .iter()
            .any(|p| CAT.item(p.id).unwrap().stats[ST_MR] > 0.0),
        "expected MR items, got {:?}",
        names(&r)
    );
}

fn ad_team(level: i32) -> Vec<Pl> {
    vec![
        pl("Zed", "CHAOS", level).kd(4, 2).items(&[3142, 6698]),
        pl("Darius", "CHAOS", level).items(&[3071, 3053]),
        pl("LeeSin", "CHAOS", level).items(&[6692]).smite(),
        pl("Jinx", "CHAOS", level).items(&[3032, 3031]),
        pl("Pyke", "CHAOS", level).pos("UTILITY").items(&[3142]),
    ]
}

#[test]
fn bruiser_keeps_damage_vs_ad_team() {
    // Steelcaps, Frozen Heart and Black Cleaver: tanky already, so the next
    // item should bring damage, not a third armor item.
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Darius", "ORDER", 13)
                .pos("TOP")
                .items(&[3047, 3110, 3071]),
            1500.0,
            24.0,
            &ad_team(13),
        ),
    );
    let r = rec(&g);
    assert_eq!(r.archetype, "AD Bruiser");
    let top = CAT.item(r.picks[0].id).unwrap();
    assert!(
        top.stats[ST_AD] > 0.0 || top.ex.base_ad_amp > 0.0,
        "{:?}",
        names(&r)
    );
}

#[test]
fn tank_skips_steraks() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Malphite", "ORDER", 11).pos("TOP").items(&[3111]),
            1500.0,
            18.0,
            &[
                pl("Syndra", "CHAOS", 11).kd(4, 1).items(&[6655, 3020]),
                pl("Mordekaiser", "CHAOS", 11).items(&[6653]),
                pl("Elise", "CHAOS", 11).items(&[4633]).smite(),
                pl("Kaisa", "CHAOS", 11).items(&[3115]),
                pl("Brand", "CHAOS", 10).pos("UTILITY").items(&[6653]),
            ],
        ),
    );
    let r = CAT.recommend(
        &g,
        &Options {
            max_items: 5,
            ..Default::default()
        },
    );
    assert!(!has_pick(&r, "Sterak's Gage"), "{:?}", names(&r));
}

#[test]
fn melee_skips_hexoptics() {
    let r = CAT.recommend(
        &with_stats(
            &CAT,
            mk_game(
                pl("Yasuo", "ORDER", 13)
                    .pos("MIDDLE")
                    .items(&[3006, 3032, 3031]),
                1500.0,
                24.0,
                &level1_enemies(),
            ),
        ),
        &Options {
            max_items: 6,
            ..Default::default()
        },
    );
    assert_eq!(r.archetype, "Marksman");
    assert!(!has_pick(&r, "Hexoptics C44"), "{:?}", names(&r));
}

fn level1_enemies() -> Vec<Pl> {
    vec![
        pl("Garen", "CHAOS", 1),
        pl("LeeSin", "CHAOS", 1),
        pl("Orianna", "CHAOS", 1),
        pl("Caitlyn", "CHAOS", 1),
        pl("Thresh", "CHAOS", 1).pos("UTILITY"),
    ]
}

#[test]
fn first_items_are_sane() {
    for ch in [
        "Jinx",
        "Zed",
        "Ahri",
        "Darius",
        "Malphite",
        "Lulu",
        "Kayle",
        "Leona",
        "Ezreal",
        "Mordekaiser",
        "Kaisa",
        "Yunara",
        "Locke",
    ] {
        let pos = if ch == "Lulu" || ch == "Leona" {
            "UTILITY"
        } else {
            ""
        };
        let g = with_stats(
            &CAT,
            mk_game(pl(ch, "ORDER", 1).pos(pos), 500.0, 0.5, &level1_enemies()),
        );
        assert_eq!(rec(&g).picks.len(), 3, "{ch}");
    }
}

#[test]
fn sweep_all_champions() {
    let enemies = [
        pl("Garen", "CHAOS", 9).items(&[3071]),
        pl("LeeSin", "CHAOS", 9).items(&[6692]),
        pl("Orianna", "CHAOS", 9).items(&[6655]),
        pl("Caitlyn", "CHAOS", 9).items(&[3031]),
        pl("Thresh", "CHAOS", 8).pos("UTILITY").items(&[3190]),
    ];
    let mut ids: Vec<&String> = CAT.champions.keys().collect();
    ids.sort();
    for id in ids {
        let id: &'static str = Box::leak(id.clone().into_boxed_str());
        let g = with_stats(&CAT, mk_game(pl(id, "ORDER", 9), 1300.0, 14.0, &enemies));
        assert_eq!(rec(&g).picks.len(), 3, "{id}");
    }
}

#[test]
fn plan_buy_duplicate_component() {
    let c = &*CAT;
    let rab = c.item(3089).unwrap();
    // Own one Needlessly Large Rod; with 1300 gold the second rod is the right buy.
    let adv = c.plan_buy(rab, &[1058], 1300, 4).unwrap();
    assert!(
        adv.id == 1058 && adv.cost == 1200 && !adv.complete,
        "{adv:?}"
    );
    // Enough gold to finish.
    let adv = c.plan_buy(rab, &[1058], 2400, 4).unwrap();
    assert!(
        adv.complete && adv.cost == c.remaining_cost(3089, &[1058]),
        "{adv:?}"
    );
    // Not enough for anything.
    let adv = c.plan_buy(rab, &[], 100, 4).unwrap();
    assert!(adv.short > 0, "{adv:?}");
    // Full inventory, nothing to combine.
    let adv = c
        .plan_buy(rab, &[1001, 1036, 1036, 1036, 1036, 1036], 5000, 0)
        .unwrap();
    assert!(!adv.note.is_empty(), "{adv:?}");
}

#[test]
fn meta_build_guides_core() {
    let enemies = [
        pl("Garen", "CHAOS", 6),
        pl("LeeSin", "CHAOS", 6),
        pl("Orianna", "CHAOS", 6),
        pl("Caitlyn", "CHAOS", 6),
        pl("Thresh", "CHAOS", 5).pos("UTILITY"),
    ];
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Ezreal", "ORDER", 6).pos("BOTTOM"),
            1100.0,
            8.0,
            &enemies,
        ),
    );
    let r = rec_meta(
        &g,
        meta(
            &[(3078, 1.0), (3004, 0.95), (3158, 0.9)],
            &[(3078, 0.52)],
            &[],
        ),
    );
    assert!(
        has_pick(&r, "Trinity Force") && has_pick(&r, "Manamune"),
        "{:?}",
        names(&r)
    );
    assert_eq!(r.meta_source, "OP.GG");
    assert!(
        r.picks
            .iter()
            .any(|p| p.reasons.iter().any(|w| w.contains("OP.GG core"))),
        "expected an OP.GG reason"
    );
}

#[test]
fn counters_still_beat_meta() {
    let r = rec_meta(
        &healers(),
        meta(
            &[(3031, 1.0), (3046, 0.8), (3036, 0.7), (3072, 0.5)],
            &[],
            &[],
        ),
    );
    assert!(
        has_pick(&r, "Mortal Reminder") || counter_name(&r) == "Executioner's Calling",
        "{:?} {:?}",
        names(&r),
        r.counter
    );
}

/// What OP.GG's real ARAM answer for Soraka turns into: Moonstone, then
/// Whispering Circlet (listed as Diadem of Songs, which it turns into), then
/// Warmog's; Spirit Visage and Redemption as 4th/5th items.
fn soraka_aram() -> Meta {
    meta(
        &[
            (2526, 1.0),
            (3065, 0.65),
            (3083, 1.0),
            (3107, 0.65),
            (3158, 1.0),
            (3504, 0.38),
            (6617, 1.0),
        ],
        &[
            (2526, 0.525),
            (3065, 0.485),
            (3083, 0.504),
            (3107, 0.479),
            (3158, 0.51),
            (3504, 0.488),
            (6617, 0.517),
        ],
        &[
            (2526, 2.0),
            (3065, 4.35),
            (3083, 3.19),
            (3107, 4.66),
            (3504, 5.0),
            (6617, 1.0),
        ],
    )
}

fn soraka_game(items: &[i32]) -> LiveGame {
    let mut g = with_stats(
        &CAT,
        mk_game(
            pl("Soraka", "ORDER", 9).items(items),
            2400.0,
            9.0,
            &[
                pl("KSante", "CHAOS", 9).kd(2, 2).items(&[3068]),
                pl("Volibear", "CHAOS", 9).kd(3, 2).items(&[3078]),
                pl("Ahri", "CHAOS", 9).kd(2, 3).items(&[6655]),
                pl("Jinx", "CHAOS", 9).kd(4, 2).items(&[3031]),
                pl("Lux", "CHAOS", 9).kd(1, 3).items(&[6655]),
            ],
        ),
    );
    g.game_data.game_mode = "KIWI".into();
    g.game_data.map_number = 12;
    g
}

#[test]
fn meta_follows_build_order() {
    // Moonstone done: the next OP.GG item is Whispering Circlet, then
    // Warmog's; Redemption is a 4th/5th item.
    let r = rec_meta(&soraka_game(&[6617, 3158]), soraka_aram());
    assert_eq!(r.picks[0].name, "Whispering Circlet", "{:?}", names(&r));
    assert_eq!(r.picks[0].reasons[0], "OP.GG core (53% WR)");
    // Circlet done (as Diadem of Songs): Warmog's next, then one of OP.GG's
    // 4th item options, and only then an item outside OP.GG's builds.
    let r = rec_meta(&soraka_game(&[6617, 2530, 3158]), soraka_aram());
    assert_eq!(r.picks[0].name, "Warmog's Armor", "{:?}", names(&r));
    assert!(
        ["Redemption", "Spirit Visage"].contains(&r.picks[1].name.as_str()),
        "{:?}",
        names(&r)
    );
    // The core build done: now the 4th/5th item options come up.
    let r = rec_meta(&soraka_game(&[6617, 2530, 3083, 3158]), soraka_aram());
    assert!(
        has_pick(&r, "Redemption") && has_pick(&r, "Spirit Visage"),
        "{:?}",
        names(&r)
    );
}

#[test]
fn off_meta_pick_is_labelled() {
    let r = rec_meta(
        &soraka_game(&[6617, 3158]),
        meta(&[(3089, 1.0)], &[], &[(3089, 4.0)]),
    );
    let mut found = false;
    for p in &r.picks {
        if p.name != "Rabadon's Deathcap" && p.reasons[0].starts_with("off-meta: ") {
            found = true;
        }
        assert!(
            !(p.name == "Rabadon's Deathcap" && p.reasons[0].starts_with("off-meta")),
            "an OP.GG item is not off-meta"
        );
    }
    assert!(
        found,
        "expected picks outside the OP.GG build to say off-meta"
    );
}

#[test]
fn counters_still_beat_build_order() {
    // The usual 2nd and 3rd items have no anti-heal.
    let m = meta(
        &[(3032, 1.0), (3031, 1.0), (3046, 0.8), (3036, 0.6)],
        &[],
        &[(3032, 1.0), (3031, 2.0), (3046, 3.0), (3036, 4.0)],
    );
    let r = rec_meta(&healers(), m);
    assert_eq!(r.picks[0].name, "Infinity Edge", "{:?}", names(&r));
    assert!(
        has_pick(&r, "Mortal Reminder") || counter_name(&r) == "Executioner's Calling",
        "{:?} {:?}",
        names(&r),
        r.counter
    );
}

#[test]
fn transforms() {
    let c = &*CAT;
    for (transformed, base) in [(2530, 2526), (3040, 3003), (3042, 3004), (3121, 3119)] {
        assert_eq!(
            c.buyable(transformed),
            base,
            "{}",
            c.item(transformed).unwrap().name
        );
    }
    assert!(
        c.buyable(3089) == 3089 && c.buyable(3070) == 3070,
        "shop items buy as themselves"
    );
    // Owning Diadem of Songs means Whispering Circlet is done.
    let r = c.recommend(
        &soraka_game(&[6617, 2530, 3158]),
        &Options {
            meta: Some(soraka_aram()),
            max_items: 40,
            ..Default::default()
        },
    );
    assert!(!has_pick(&r, "Whispering Circlet"));
}

#[test]
fn pinned_core_beats_build_order() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Ezreal", "ORDER", 9).pos("BOTTOM").items(&[3078]),
            1100.0,
            12.0,
            &[
                pl("Garen", "CHAOS", 9),
                pl("LeeSin", "CHAOS", 9),
                pl("Orianna", "CHAOS", 9),
                pl("Caitlyn", "CHAOS", 9),
                pl("Thresh", "CHAOS", 8),
            ],
        ),
    );
    // OP.GG says Manamune next, but the player pinned Infinity Edge.
    let m = meta(
        &[(3078, 1.0), (3004, 1.0)],
        &[],
        &[(3078, 1.0), (3004, 2.0)],
    );
    let r = CAT.recommend(
        &g,
        &Options {
            meta: Some(m),
            core: vec![3031],
            ..Default::default()
        },
    );
    assert!(
        r.picks[0].name == "Infinity Edge" && !r.picks[0].reasons[0].starts_with("off-meta"),
        "{:?} {:?}",
        names(&r),
        r.picks[0].reasons
    );
    assert!(has_pick(&r, "Manamune"), "{:?}", names(&r));
}

#[test]
fn component_does_not_block_its_item() {
    // Tear of the Goddess has the unique Manaflow passive, like the items built from it.
    let r = rec_meta(&soraka_game(&[6617, 3158, 3070]), soraka_aram());
    assert_eq!(r.picks[0].name, "Whispering Circlet", "{:?}", names(&r));
    // But a finished Manaflow item still blocks another one.
    let r = CAT.recommend(
        &soraka_game(&[6617, 3158, 3004]),
        &Options {
            meta: Some(soraka_aram()),
            max_items: 40,
            ..Default::default()
        },
    );
    assert!(!has_pick(&r, "Whispering Circlet"), "{:?}", names(&r));
}

#[test]
fn meta_items_come_first() {
    let r = rec_meta(&soraka_game(&[6617, 3158, 3070]), soraka_aram());
    assert_eq!(r.picks.len(), 3, "{:?}", names(&r));
    // Mikael's Blessing scores higher than Warmog's on its own, but isn't in
    // OP.GG's builds for Soraka: it may only take the last line.
    for (i, p) in r.picks.iter().enumerate() {
        let off = p.reasons[0].starts_with("off-meta");
        assert!(
            !(i < 2 && off || i == 2 && !off),
            "{:?} {:?}",
            names(&r),
            p.reasons
        );
    }
    assert!(
        r.picks[0].name == "Whispering Circlet" && r.picks[1].name == "Warmog's Armor",
        "{:?}",
        names(&r)
    );
    // Without OP.GG data there are no meta items, so nothing is held back.
    let plain = rec(&soraka_game(&[6617, 3158, 3070]));
    assert!(plain
        .picks
        .iter()
        .all(|p| !p.reasons[0].starts_with("off-meta")));
}

#[test]
fn spectating_shows_nothing() {
    let mut g = mk_game(pl("Jinx", "ORDER", 5), 0.0, 5.0, &[pl("Zed", "CHAOS", 5)]);
    // The API has no active player while spectating.
    g.active_player.riot_id.clear();
    g.active_player.summoner_name.clear();
    let r = rec(&g);
    assert!(!r.supported && r.note.is_empty(), "{r:?}");
}

#[test]
fn trait_specs_parse() {
    // ".95" style numbers in the table must parse.
    let ch = CAT.champion("Aatrox").unwrap();
    assert_eq!(ch.trait_.phys, 0.95);
    assert!(CAT.champion("zed").unwrap().trait_.suppress);
    assert_eq!(CAT.champion("Wukong").unwrap().id, "MonkeyKing");
}

#[test]
fn load_speed() {
    if std::env::var("BENCH").is_err() {
        return;
    }
    let (i, c) = (testdata("item.json"), testdata("champion.json"));
    let t = std::time::Instant::now();
    for _ in 0..5 {
        Catalog::load(&i, &c).unwrap();
    }
    eprintln!("catalog load: {:?}", t.elapsed() / 5);
    let g = healers();
    let t = std::time::Instant::now();
    for _ in 0..50 {
        rec(&g);
    }
    eprintln!("recommend: {:?}", t.elapsed() / 50);
}

fn lux_aram() -> LiveGame {
    let mut g = with_stats(
        &CAT,
        mk_game(
            pl("Lux", "ORDER", 11).items(&[6655, 3020]),
            1400.0,
            12.0,
            &[
                pl("Garen", "CHAOS", 11).kd(3, 2).items(&[3078]),
                pl("Ahri", "CHAOS", 11).kd(2, 3).items(&[6655]),
                pl("Jinx", "CHAOS", 11).kd(4, 2).items(&[3031]),
                pl("Leona", "CHAOS", 10).kd(1, 3).items(&[3190]),
                pl("Zed", "CHAOS", 11).kd(3, 3).items(&[3142]),
            ],
        ),
    );
    g.game_data.game_mode = "KIWI".into();
    g.game_data.map_number = 12;
    g
}

/// Every item's score, from a list long enough to hold them all.
fn rec_all(g: &LiveGame, augments: &[&str], m: Option<Meta>) -> Result {
    CAT.recommend(
        g,
        &Options {
            max_items: 200,
            meta: m,
            augments: augments.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        },
    )
}

fn rank(r: &Result, name: &str) -> usize {
    r.picks
        .iter()
        .position(|p| p.name == name)
        .unwrap_or_else(|| panic!("{name} not in {:?}", names(r)))
}

fn reasons_of<'a>(r: &'a Result, name: &str) -> &'a [String] {
    &r.picks[rank(r, name)].reasons
}

#[test]
fn augment_synergies() {
    let g = lux_aram();
    let base = rec_all(&g, &[], None);

    // Abilities can crit: crit items move up for a mage.
    let r = rec_all(&g, &["Jeweled Gauntlet"], None);
    assert!(
        rank(&r, "Infinity Edge") + 10 < rank(&base, "Infinity Edge"),
        "{} vs {}",
        rank(&r, "Infinity Edge"),
        rank(&base, "Infinity Edge")
    );
    assert!(
        reasons_of(&r, "Infinity Edge").contains(&"with Jeweled Gauntlet".to_string()),
        "{:?}",
        reasons_of(&r, "Infinity Edge")
    );

    // AP also gives ability haste: AP is worth more, ability haste less.
    let r = rec_all(&g, &["eureka"], None);
    let ratio = |n: &str| score_of(&r, n) / score_of(&base, n);
    assert!(
        ratio("Rabadon's Deathcap") > 1.1,
        "{}",
        ratio("Rabadon's Deathcap")
    );
    assert!(
        ratio("Rabadon's Deathcap") > ratio("Cosmic Drive"),
        "{} {}",
        ratio("Rabadon's Deathcap"),
        ratio("Cosmic Drive")
    );

    // Abilities apply on-hit effects.
    let r = rec_all(&g, &["Ethereal Weapon"], None);
    assert!(rank(&r, "Nashor's Tooth") < rank(&base, "Nashor's Tooth"));

    // An augment that only gives stats, or one the table doesn't know, changes nothing.
    assert_eq!(
        rec_all(&g, &["Witchful Thinking", "Tooth Fairy"], None),
        base
    );
}

#[test]
fn upgrade_augments() {
    for (aug, want) in [
        ("Upgrade Zhonya's", &["Zhonya's Hourglass"][..]),
        ("Upgrade: Deathfire Grasp", &["Deathfire Grasp"]),
        ("Upgrade Collector", &["The Collector"]),
        (
            "Upgrade Cutlass",
            &["Bilgewater Cutlass", "Spectral Cutlass"],
        ),
        ("Upgrade Mikael's Blessing", &["Mikael's Blessing"]),
        ("Escape Plan", &[]),
    ] {
        let mut got: Vec<&str> = CAT
            .upgraded_items(aug)
            .iter()
            .map(|it| it.name.as_str())
            .collect();
        got.sort();
        got.dedup();
        assert_eq!(got, want, "{aug}");
    }

    // The upgraded item comes first, even outside OP.GG's builds.
    let g = lux_aram();
    let m = meta(
        &[(6655, 1.0), (3089, 1.0), (3135, 0.8)],
        &[],
        &[(6655, 1.0), (3089, 2.0), (3135, 3.0)],
    );
    let r = rec_all(&g, &["Upgrade Zhonya's"], Some(m.clone()));
    let base = rec_all(&g, &[], Some(m));
    assert!(
        rank(&r, "Zhonya's Hourglass") < rank(&base, "Zhonya's Hourglass")
            && rank(&r, "Zhonya's Hourglass") <= 2,
        "{:?}",
        names(&r)
    );
    assert_eq!(
        reasons_of(&r, "Zhonya's Hourglass")[0],
        "with Upgrade Zhonya's"
    );
    // Spellblade items for Upgrade Sheen.
    let r = rec_all(&g, &["Upgrade Sheen"], None);
    assert!(reasons_of(&r, "Lich Bane").contains(&"with Upgrade Sheen".to_string()));
}

/// Enemy augments by player; "A | B" is an icon that can be either.
fn rec_vs(g: &LiveGame, enemy: &[(&str, &[&str])]) -> Result {
    CAT.recommend(
        g,
        &Options {
            max_items: 200,
            enemy_augments: enemy
                .iter()
                .map(|(k, a)| {
                    let slots = a
                        .iter()
                        .map(|s| s.split(" | ").map(String::from).collect())
                        .collect();
                    (k.to_string(), slots)
                })
                .collect(),
            ..Default::default()
        },
    )
}

#[test]
fn enemy_augment_counters() {
    // In lux_aram the enemies are P0 Garen, P1 Ahri, P2 Jinx, P3 Leona, P4 Zed.
    let g = lux_aram();
    let base = rec_vs(&g, &[]);
    let moved_up = |r: &Result, item: &str| rank(r, item) < rank(&base, item);

    // One healer moves anti-heal up; two make it worth naming.
    let r = rec_vs(&g, &[("P2#EUW", &["Vampirism", "Goredrink"])]);
    assert!(moved_up(&r, "Morellonomicon"), "{:?}", names(&r));
    let r = rec_vs(
        &g,
        &[
            ("P2#EUW", &["Vampirism", "Goredrink"]),
            ("P0#EUW", &["Perseverance", "Soul Eater"]),
        ],
    );
    let why = reasons_of(&r, "Morellonomicon");
    assert!(
        why.iter()
            .any(|s| s.starts_with("vs augments: ") && s.contains("Jinx (Vampirism, Goredrink)")),
        "{why:?}"
    );

    let r = rec_vs(
        &g,
        &[
            ("P0#EUW", &["Goliath", "Tank Engine"]),
            ("P3#EUW", &["Celestial Body"]),
        ],
    );
    assert!(moved_up(&r, "Liandry's Torment"), "{:?}", names(&r));

    let r = rec_vs(&g, &[("P4#EUW", &["Glass Cannon", "It's Killing Time"])]);
    assert!(
        score_of(&r, "Zhonya's Hourglass") > score_of(&base, "Zhonya's Hourglass"),
        "{} {}",
        score_of(&r, "Zhonya's Hourglass"),
        score_of(&base, "Zhonya's Hourglass")
    );

    // An icon that can be either of two healing augments counts as one,
    // named as both; a look-alike that does nothing counts half.
    let both = rec_vs(
        &g,
        &[
            ("P2#EUW", &["Goredrink | Ocean Soul", "Vampirism"]),
            ("P0#EUW", &["Perseverance", "Soul Eater"]),
        ],
    );
    let why = reasons_of(&both, "Morellonomicon");
    assert!(
        why.iter()
            .any(|s| s.contains("Jinx (Goredrink or Ocean Soul, Vampirism)")),
        "{why:?}"
    );
    let half = rec_vs(&g, &[("P2#EUW", &["Vampirism | Tooth Fairy"])]);
    let full = rec_vs(&g, &[("P2#EUW", &["Vampirism"])]);
    let (b, h, f) = (
        score_of(&base, "Morellonomicon"),
        score_of(&half, "Morellonomicon"),
        score_of(&full, "Morellonomicon"),
    );
    assert!(b < h && h < f, "{b} {h} {f}");

    // Unknown augments and augments of my own team change nothing.
    assert_eq!(
        rec_vs(
            &g,
            &[("P2#EUW", &["Tooth Fairy"]), ("Me#EUNE", &["Goliath"])]
        ),
        base
    );
}

#[test]
fn tank_vs_attack_speed_augments() {
    let g = with_stats(
        &CAT,
        mk_game(
            pl("Malphite", "ORDER", 11).items(&[3068]),
            1400.0,
            14.0,
            &[
                pl("Ahri", "CHAOS", 11).items(&[6655]),
                pl("Jinx", "CHAOS", 11).kd(4, 2).items(&[3031]),
                pl("Lux", "CHAOS", 11).items(&[6655]),
                pl("Leona", "CHAOS", 10).items(&[3190]),
                pl("Annie", "CHAOS", 11).items(&[6655]),
            ],
        ),
    );
    let base = rec_vs(&g, &[]);
    let r = rec_vs(&g, &[("P1#EUW", &["Deft", "Typhoon", "Fan The Hammer"])]);
    let item = "Frozen Heart";
    assert!(
        score_of(&r, item) > score_of(&base, item) && rank(&r, item) <= rank(&base, item),
        "{} -> {}",
        rank(&base, item),
        rank(&r, item)
    );
    assert!(
        reasons_of(&r, item)
            .iter()
            .any(|s| s.starts_with("vs augments: Jinx (")),
        "{:?}",
        reasons_of(&r, item)
    );
}

/// OP.GG's Kayn jungle build on 16.23, which mixes both forms.
fn kayn_meta() -> Meta {
    Meta {
        starter: vec![1102, 2003],
        ..meta(
            &[
                (6699, 1.0),
                (3071, 1.0),
                (6333, 1.0),
                (3142, 0.65),
                (6697, 0.4),
                (3026, 0.65),
                (3036, 0.38),
                (3814, 0.65),
                (6695, 0.2),
            ],
            &[],
            &[
                (6699, 1.0),
                (3071, 2.0),
                (6333, 3.38),
                (3036, 4.0),
                (3814, 4.41),
                (6695, 5.0),
                (3026, 5.48),
                (3142, 6.0),
            ],
        )
    }
}

fn kayn_vs(items: &[i32], enemies: &[&'static str]) -> LiveGame {
    let others: Vec<Pl> = enemies.iter().map(|&c| pl(c, "CHAOS", 9)).collect();
    with_stats(
        &CAT,
        mk_game(
            pl("Kayn", "ORDER", 9).pos("JUNGLE").smite().items(items),
            1300.0,
            14.0,
            &others,
        ),
    )
}

const MELEE: [&str; 5] = ["Darius", "Garen", "Jax", "LeeSin", "Leona"];
const RANGED: [&str; 5] = ["Jinx", "Lux", "Ezreal", "Xerath", "Leona"];

/// Kayn builds for the form he is heading for: Rhaast against melee teams,
/// the Shadow Assassin against ranged ones, Voltaic Cyclosword first either
/// way. The other form's items fall behind OP.GG's rest.
#[test]
fn kayn_forms() {
    let r = rec_all(&kayn_vs(&[], &MELEE), &[], Some(kayn_meta()));
    assert_eq!(r.archetype, "Rhaast");
    assert_eq!(
        names(&r)[..3],
        ["Voltaic Cyclosword", "Black Cleaver", "Death's Dance"]
    );
    assert!(rank(&r, "Hubris") > 5, "{:?}", names(&r));
    let r = rec_all(&kayn_vs(&[6699], &RANGED), &[], Some(kayn_meta()));
    assert_eq!(r.archetype, "Shadow Assassin");
    assert_eq!(names(&r)[0], "Hubris");
    assert!(rank(&r, "Black Cleaver") > 5, "{:?}", names(&r));
    // His items show the form he took, whoever he fought.
    let r = rec_all(&kayn_vs(&[6699, 6697], &MELEE), &[], Some(kayn_meta()));
    assert_eq!(r.archetype, "Shadow Assassin");
    let r = rec_all(&kayn_vs(&[6699, 3071], &RANGED), &[], Some(kayn_meta()));
    assert_eq!(r.archetype, "Rhaast");
    // The Shadow Assassin's own W settles it.
    let mut g = kayn_vs(&[6699, 3071], &MELEE);
    g.active_player.abilities.w.id = "KaynAssW".into();
    assert_eq!(rec(&g).archetype, "Shadow Assassin");
    // And in ARAM, with no jungle pet.
    g.game_data.map_number = 12;
    g.all_players[0].summoner_spells = Default::default();
    let r = rec(&g);
    assert_eq!(r.archetype, "Shadow Assassin");
    assert!(r.buy_now.is_none_or(|b| b.id != 1102 && b.id != 1101));
    assert_ne!(
        rec(&with_stats(
            &CAT,
            mk_game(
                pl("Talon", "ORDER", 9),
                0.0,
                14.0,
                &[pl("Jinx", "CHAOS", 9)]
            )
        ))
        .archetype,
        "Shadow Assassin"
    );
}

/// A jungler starts with a pet, OP.GG's for the champion when it lists one,
/// and a support with World Atlas, until they have one.
#[test]
fn role_starters() {
    let start = |me: Pl, m: Option<Meta>| {
        let g = with_stats(&CAT, mk_game(me, 500.0, 0.2, &level1_enemies()));
        let r = CAT.recommend(
            &g,
            &Options {
                meta: m,
                ..Default::default()
            },
        );
        r.buy_now.map(|b| b.name).unwrap_or_default()
    };
    let kayn = || pl("Kayn", "ORDER", 1).pos("JUNGLE").smite();
    assert_eq!(start(kayn(), Some(kayn_meta())), "Gustwalker Hatchling");
    assert_eq!(start(kayn(), None), "Scorchclaw Pup");
    assert_eq!(
        start(pl("Sejuani", "ORDER", 1).pos("JUNGLE").smite(), None),
        "Mosstomper Seedling"
    );
    let has_pet = start(kayn().items(&[1107]), Some(kayn_meta()));
    assert!(
        !has_pet.is_empty() && !has_pet.contains("Pup") && !has_pet.contains("Hatchling"),
        "{has_pet}"
    );
    assert_eq!(
        start(pl("Leona", "ORDER", 1).pos("UTILITY"), None),
        "World Atlas"
    );
    assert_ne!(
        start(pl("Leona", "ORDER", 1).pos("UTILITY").items(&[3865]), None),
        "World Atlas"
    );
    let mid = start(pl("Ahri", "ORDER", 1).pos("MIDDLE"), None);
    assert!(mid != "World Atlas" && !mid.contains("Hatchling"), "{mid}");
}

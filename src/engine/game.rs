//! Live Client Data API (/liveclientdata/allgamedata) shapes.

use serde::{Deserialize, Serialize};

use super::nd;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveGame {
    #[serde(default, deserialize_with = "nd")]
    pub active_player: LivePlayerSelf,
    #[serde(default, deserialize_with = "nd")]
    pub all_players: Vec<LivePlayer>,
    #[serde(default, deserialize_with = "nd")]
    pub game_data: GameData,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameData {
    #[serde(default, deserialize_with = "nd")]
    pub game_mode: String,
    #[serde(default, deserialize_with = "nd")]
    pub game_time: f64,
    #[serde(default, deserialize_with = "nd")]
    pub map_number: i32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChampionStats {
    #[serde(default, deserialize_with = "nd")]
    pub ability_haste: f64,
    #[serde(default, deserialize_with = "nd")]
    pub ability_power: f64,
    #[serde(default, deserialize_with = "nd")]
    pub armor: f64,
    #[serde(default, deserialize_with = "nd")]
    pub attack_damage: f64,
    #[serde(default, deserialize_with = "nd")]
    pub attack_speed: f64,
    #[serde(default, deserialize_with = "nd")]
    pub crit_chance: f64,
    #[serde(default, deserialize_with = "nd")]
    pub magic_resist: f64,
    #[serde(default, deserialize_with = "nd")]
    pub max_health: f64,
    #[serde(default, deserialize_with = "nd")]
    pub resource_type: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePlayerSelf {
    #[serde(default, deserialize_with = "nd")]
    pub champion_stats: ChampionStats,
    #[serde(default, deserialize_with = "nd")]
    pub current_gold: f64,
    #[serde(default, deserialize_with = "nd")]
    pub level: i32,
    #[serde(default, deserialize_with = "nd", rename = "riotId")]
    pub riot_id: String,
    #[serde(default, deserialize_with = "nd", rename = "riotIdGameName")]
    pub riot_id_game_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub summoner_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub abilities: Abilities,
}

/// The active player's abilities. Only W is read: Kayn's Shadow Assassin
/// casts its own (KaynAssW).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Abilities {
    #[serde(default, deserialize_with = "nd", rename = "W")]
    pub w: Ability,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Ability {
    #[serde(default, deserialize_with = "nd")]
    pub id: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct LiveItem {
    #[serde(default, deserialize_with = "nd", rename = "itemID")]
    pub item_id: i32,
    #[serde(default, deserialize_with = "nd")]
    pub count: i32,
    #[serde(default, deserialize_with = "nd")]
    pub slot: i32,
    #[serde(default, deserialize_with = "nd")]
    pub price: i32,
    #[serde(default, deserialize_with = "nd")]
    pub consumable: bool,
    #[serde(default, deserialize_with = "nd", rename = "displayName")]
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSpell {
    #[serde(default, deserialize_with = "nd")]
    pub display_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub raw_display_name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Keystone {
    #[serde(default, deserialize_with = "nd")]
    pub id: i32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Runes {
    #[serde(default, deserialize_with = "nd")]
    pub keystone: Keystone,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scores {
    #[serde(default, deserialize_with = "nd")]
    pub kills: i32,
    #[serde(default, deserialize_with = "nd")]
    pub deaths: i32,
    #[serde(default, deserialize_with = "nd")]
    pub assists: i32,
    #[serde(default, deserialize_with = "nd")]
    pub creep_score: i32,
    #[serde(default, deserialize_with = "nd")]
    pub ward_score: f64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SummonerSpells {
    #[serde(default, deserialize_with = "nd", rename = "summonerSpellOne")]
    pub one: LiveSpell,
    #[serde(default, deserialize_with = "nd", rename = "summonerSpellTwo")]
    pub two: LiveSpell,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePlayer {
    #[serde(default, deserialize_with = "nd")]
    pub champion_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub raw_champion_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub is_bot: bool,
    #[serde(default, deserialize_with = "nd")]
    pub is_dead: bool,
    #[serde(default, deserialize_with = "nd")]
    pub items: Vec<LiveItem>,
    #[serde(default, deserialize_with = "nd")]
    pub level: i32,
    #[serde(default, deserialize_with = "nd")]
    pub position: String,
    #[serde(default, deserialize_with = "nd", rename = "riotId")]
    pub riot_id: String,
    #[serde(default, deserialize_with = "nd", rename = "riotIdGameName")]
    pub riot_id_game_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub summoner_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub team: String,
    #[serde(default, deserialize_with = "nd")]
    pub runes: Runes,
    #[serde(default, deserialize_with = "nd")]
    pub scores: Scores,
    #[serde(default, deserialize_with = "nd")]
    pub summoner_spells: SummonerSpells,
}

impl LivePlayer {
    /// The Data Dragon id, independent of client language.
    pub fn champ_id(&self) -> &str {
        self.raw_champion_name
            .strip_prefix("game_character_displayname_")
            .unwrap_or(&self.champion_name)
    }

    pub fn has_smite(&self) -> bool {
        [&self.summoner_spells.one, &self.summoner_spells.two]
            .iter()
            .any(|s| {
                s.raw_display_name.to_lowercase().contains("smite")
                    || s.display_name.to_lowercase().contains("smite")
            })
    }
}

/// Decodes allgamedata JSON.
pub fn parse_live_game(b: &[u8]) -> std::result::Result<LiveGame, String> {
    let g: LiveGame = serde_json::from_slice(b).map_err(|e| e.to_string())?;
    if g.all_players.is_empty() {
        return Err("no players yet".into());
    }
    Ok(g)
}

fn base(s: &str) -> &str {
    s.split('#').next().unwrap_or("")
}

impl LiveGame {
    /// The index of the active player's entry in all_players.
    pub fn self_index(&self) -> Option<usize> {
        let ap = &self.active_player;
        let keys = [&ap.riot_id, &ap.riot_id_game_name, &ap.summoner_name];
        for k in keys.iter().filter(|k| !k.is_empty()) {
            if let Some(i) = self.all_players.iter().position(|p| {
                &p.riot_id == *k
                    || &p.summoner_name == *k
                    || (!p.riot_id_game_name.is_empty() && &p.riot_id_game_name == *k)
            }) {
                return Some(i);
            }
        }
        // Fall back to a name prefix match ("Name#TAG" vs "Name").
        for k in keys.iter().filter(|k| !k.is_empty()) {
            let b = base(k);
            if let Some(i) = self
                .all_players
                .iter()
                .position(|p| base(&p.riot_id) == b || base(&p.summoner_name) == b)
            {
                return Some(i);
            }
        }
        if self.all_players.len() == 1 {
            return Some(0);
        }
        None
    }

    /// The active player's entry in all_players.
    pub fn me(&self) -> Option<&LivePlayer> {
        self.self_index().map(|i| &self.all_players[i])
    }
}

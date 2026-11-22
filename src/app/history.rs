//! Which completed items you build on each champion, so the overlay can lean
//! toward your usual build over time.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct LastGame {
    #[serde(default)]
    champ: String,
    /// Unix seconds.
    #[serde(default)]
    start: i64,
    #[serde(default)]
    seen: Vec<i32>,
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    #[serde(default)]
    champs: BTreeMap<String, BTreeMap<i32, i32>>,
    #[serde(default, rename = "lastGame")]
    last_game: LastGame,
}

pub struct History {
    path: PathBuf,
    st: Mutex<(Data, bool)>,
}

/// How far the computed start of one game may move between polls. The start
/// is the wall clock minus the game clock, so it shifts a little with request
/// latency and lag; two games on the same champion can't start this close
/// together.
const SAME_GAME_SLACK: i64 = 120;

impl History {
    pub fn load(path: &Path) -> History {
        let d = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Data>(&b).ok())
            .unwrap_or_default();
        History {
            path: path.into(),
            st: Mutex::new((d, false)),
        }
    }

    /// Records newly completed items for a game on champ that started at
    /// start (unix seconds). Items already seen in that game are not counted
    /// again, also after a restart of the app mid-game.
    pub fn observe(&self, champ: &str, start: i64, completed: &[i32]) {
        let mut g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        let (h, dirty) = &mut *g;
        let lg = &mut h.last_game;
        if lg.champ != champ || (start - lg.start).abs() > SAME_GAME_SLACK {
            lg.champ = champ.into();
            lg.seen.clear();
            *dirty = true;
        }
        // Follow small drift so a long game doesn't slowly slide out of the slack.
        if lg.start != start {
            lg.start = start;
            *dirty = true;
        }
        for &id in completed {
            if h.last_game.seen.contains(&id) {
                continue;
            }
            h.last_game.seen.push(id);
            *h.champs
                .entry(champ.into())
                .or_default()
                .entry(id)
                .or_insert(0) += 1;
            *dirty = true;
        }
    }

    /// 0..0.8 per item: higher for items you build often on champ.
    pub fn affinity(&self, champ: &str) -> HashMap<i32, f64> {
        let g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        g.0.champs
            .get(champ)
            .into_iter()
            .flatten()
            .map(|(&id, &n)| (id, (n as f64 / (n as f64 + 3.0)).min(0.8)))
            .collect()
    }

    /// How many times id was counted on champ.
    pub fn count(&self, champ: &str, id: i32) -> i32 {
        let g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        g.0.champs
            .get(champ)
            .and_then(|m| m.get(&id))
            .copied()
            .unwrap_or(0)
    }

    /// Writes the file if anything changed.
    pub fn save(&self) {
        let mut g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        if !g.1 || self.path.as_os_str().is_empty() {
            return;
        }
        let Ok(b) = serde_json::to_vec(&g.0) else {
            return;
        };
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, b).is_ok() && std::fs::rename(&tmp, &self.path).is_ok() {
            g.1 = false;
        }
    }
}

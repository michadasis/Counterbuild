//! config.json, stored next to the cache and editable by hand.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub hotkey: String,
    pub position: String,
    pub offset_x: i32,
    pub offset_y: i32,
    /// Where the panel's top left corner was dragged to, as a share of the
    /// game window (position "custom").
    pub custom_x: f64,
    pub custom_y: f64,
    pub scale: f64,
    pub opacity: f64,
    pub max_items: i32,
    pub poll_ms: i32,
    pub hide_when_unfocused: bool,
    pub core: BTreeMap<String, Vec<String>>,
    #[serde(rename = "liveUrl")]
    pub live_url: String,
    #[serde(rename = "dataUrl")]
    pub data_url: String,
    pub meta_source: String,
    #[serde(rename = "metaUrl")]
    pub meta_url: String,
    pub augments: String,
    pub welcomed: bool,

    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    raw: Vec<u8>,
}

/// The positions the tray menu offers.
pub const POSITIONS: [&str; 5] = ["right", "top-right", "left", "top-left", "bottom-left"];
/// The position of a panel dragged into place, at customX and customY.
pub const CUSTOM: &str = "custom";

impl Default for Config {
    fn default() -> Config {
        Config {
            hotkey: "Ctrl+Shift+B".into(),
            position: "right".into(),
            offset_x: 0,
            offset_y: 0,
            custom_x: 0.0,
            custom_y: 0.0,
            scale: 1.0,
            opacity: 0.94,
            max_items: 3,
            poll_ms: 1000,
            hide_when_unfocused: true,
            core: BTreeMap::new(),
            live_url: "https://127.0.0.1:2999/liveclientdata/allgamedata".into(),
            data_url: "https://ddragon.leagueoflegends.com".into(),
            meta_source: "opgg".into(),
            meta_url: "https://mcp-api.op.gg/mcp".into(),
            augments: "auto".into(),
            welcomed: false,
            path: PathBuf::new(),
            raw: Vec::new(),
        }
    }
}

/// Reads the settings in b over the defaults. As in earlier versions, names
/// match without regard to case, unknown names and null values are ignored,
/// and a value of the wrong type is an error.
fn parse(b: &[u8]) -> Result<Config, String> {
    let user: Value = serde_json::from_slice(b).map_err(|e| e.to_string())?;
    let Value::Object(user) = user else {
        return Err("config.json is not a JSON object".into());
    };
    let mut merged = serde_json::to_value(Config::default()).map_err(|e| e.to_string())?;
    let obj = merged.as_object_mut().unwrap();
    let names: Vec<String> = obj.keys().cloned().collect();
    for (k, v) in user {
        if v.is_null() {
            continue;
        }
        if let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case(&k)) {
            obj.insert(name.clone(), v);
        }
    }
    serde_json::from_value(merged).map_err(|e| e.to_string())
}

impl Config {
    /// Reads path, filling defaults for anything missing, and writes the file
    /// back so new options appear for the user to edit. If the file is not
    /// valid JSON it is left untouched and defaults are returned with the error.
    pub fn load(path: &Path) -> (Config, Option<String>) {
        let mut c = Config::default();
        if let Ok(b) = std::fs::read(path) {
            match parse(&b) {
                Ok(parsed) => c = parsed,
                Err(e) => {
                    c.path = path.into();
                    c.raw = b;
                    return (c, Some(e));
                }
            }
            c.raw = b;
        }
        c.path = path.into();
        c.normalize();
        let _ = c.save();
        (c, None)
    }

    /// Whether config.json was edited outside the app.
    pub fn file_changed(&self) -> bool {
        if self.path.as_os_str().is_empty() {
            return false;
        }
        std::fs::read(&self.path).is_ok_and(|b| b != self.raw)
    }

    fn normalize(&mut self) {
        let d = Config::default();
        if self.hotkey.is_empty() {
            self.hotkey = d.hotkey.clone();
        }
        self.position = POSITIONS
            .iter()
            .chain(&[CUSTOM])
            .find(|p| p.eq_ignore_ascii_case(&self.position))
            .map_or(d.position.clone(), |p| p.to_string());
        self.custom_x = self.custom_x.clamp(0.0, 1.0);
        self.custom_y = self.custom_y.clamp(0.0, 1.0);
        if !(0.5..=3.0).contains(&self.scale) {
            self.scale = d.scale;
        }
        if !(0.3..=1.0).contains(&self.opacity) {
            self.opacity = d.opacity;
        }
        if !(1..=5).contains(&self.max_items) {
            self.max_items = d.max_items;
        }
        if !(250..=10000).contains(&self.poll_ms) {
            self.poll_ms = d.poll_ms;
        }
        if self.live_url.is_empty() {
            self.live_url = d.live_url.clone();
        }
        if self.data_url.is_empty() {
            self.data_url = d.data_url.clone();
        }
        self.meta_source = self.meta_source.trim().to_lowercase();
        if self.meta_source != "off" {
            self.meta_source = "opgg".into();
        }
        if self.meta_url.is_empty() {
            self.meta_url = d.meta_url.clone();
        }
        self.augments = self.augments.trim().to_lowercase();
        if self.augments != "off" && self.augments != "always" {
            self.augments = "auto".into();
        }
    }

    /// Writes the config atomically.
    pub fn save(&mut self) -> std::io::Result<()> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let mut b = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        b.push(b'\n');
        if b == self.raw {
            return Ok(());
        }
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, &b)?;
        std::fs::rename(&tmp, &self.path)?;
        self.raw = b;
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Replaces the settings with other's, keeping this file's bookkeeping.
    pub fn replace_settings(&mut self, other: &Config) {
        let (path, raw) = (
            std::mem::take(&mut self.path),
            std::mem::take(&mut self.raw),
        );
        *self = other.clone();
        (self.path, self.raw) = (path, raw);
    }
}

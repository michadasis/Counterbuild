//! "Most built" data from OP.GG's public MCP endpoint.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Once};
use std::time::{Duration, Instant, SystemTime};

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::augments::{
    AugCache, NamesCache, DEFAULT_AUGMENT_PAGE_URL, DEFAULT_ICONS_URL, DEFAULT_NAMES_URL,
};
use super::extract::{extract_result, Extracted};
use super::mcp::McpClient;
use crate::engine::{Catalog, Meta};
use crate::net::truncate;
use crate::timeutil::rfc3339;

/// Writes a log line.
pub type Logf = Arc<dyn Fn(&str) + Send + Sync>;

/// Identifies the build data to fetch.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// Data Dragon id, e.g. "MonkeyKing".
    pub champ_id: String,
    /// English name, e.g. "Wukong".
    pub champ_name: String,
    /// top, jungle, mid, adc, support, none.
    pub position: String,
    /// ranked, aram, urf.
    pub mode: String,
    /// Patch; part of the cache key.
    pub version: String,
}

impl Request {
    pub(crate) fn key(&self) -> String {
        format!("{}_{}_{}", self.champ_id, self.position, self.mode)
    }
}

/// What we keep per champion, role and mode.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Cached {
    #[serde(default)]
    pub pop: HashMap<i32, f64>,
    #[serde(default)]
    pub wr: HashMap<i32, f64>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub slot: HashMap<i32, f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starter: Vec<i32>,
    #[serde(default)]
    pub how: String,
    #[serde(default = "epoch", with = "rfc3339")]
    pub fetched: SystemTime,
}

pub(crate) fn epoch() -> SystemTime {
    SystemTime::UNIX_EPOCH
}

/// Whether a cache entry fetched at t is less than a day old. A time in the
/// future (the clock was turned back) counts as fresh.
pub(crate) fn fresh(t: SystemTime) -> bool {
    SystemTime::now()
        .duration_since(t)
        .map_or(true, |d| d < FRESH_FOR)
}

pub(crate) const FRESH_FOR: Duration = Duration::from_secs(24 * 3600);
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
const EMPTY_RETRY: Duration = Duration::from_secs(6 * 3600);

#[derive(Default)]
pub(crate) struct State {
    pub mem: HashMap<String, Cached>,
    pub inflight: bool,
    pub retry_at: HashMap<String, Instant>,
    pub tool: Option<Arc<ToolSpec>>,
    pub aug_mem: HashMap<String, AugCache>,
    pub aug_busy: bool,
    pub names: Option<NamesCache>,
    pub names_busy: bool,
    pub icons_busy: bool,
}

impl State {
    /// Whether a new attempt for k may start now.
    pub fn may_retry(&self, k: &str) -> bool {
        self.retry_at.get(k).is_none_or(|t| Instant::now() > *t)
    }
}

/// Fetches "most built" data from OP.GG's public MCP endpoint, caches it on
/// disk for a day, and never blocks the overlay: lookup returns what it has
/// and fetches in the background.
pub struct Provider {
    url: String,
    pub(crate) dir: PathBuf,
    pub(crate) http: ureq::Agent,
    pub(crate) logf: Logf,
    pub(crate) on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    pub(crate) agent: String,
    version: String,
    pub(crate) st: Mutex<State>,
    prune_once: Once,

    /// Where the full list of augment names comes from.
    pub names_url: String,
    /// Where the augment icons are, see DEFAULT_ICONS_URL.
    pub icons_url: String,
    /// Where each champion's augment tiers come from; {} is the champion's
    /// Data Dragon id in lowercase.
    pub augment_page_url: String,
}

/// What we learned about the champion analysis tool.
#[derive(Debug, Default)]
pub(crate) struct ToolSpec {
    pub name: String,
    pub props: BTreeMap<String, Vec<String>>,
    pub required: HashSet<String>,
    /// The field-selection parameter, if any.
    pub fields: String,
    /// Field paths mentioned in the schema that look build related.
    pub hints: Vec<String>,
}

static RE_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b[a-z_][a-z0-9_]*(?:\[\])?(?:\.(?:[a-z_][a-z0-9_]*(?:\[\])?|\{[a-z0-9_,\s]+\}))+",
    )
    .unwrap()
});

/// Field paths in free text that look like build data.
pub(crate) fn build_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in RE_PATH.find_iter(text) {
        let m = m.as_str();
        let l = m.to_lowercase();
        if !(l.contains("item") || l.contains("boot") || l.contains("build"))
            || l.contains("rune")
            || out.iter().any(|o| o == m)
        {
            continue;
        }
        out.push(m.to_string());
        if out.len() >= 12 {
            break;
        }
    }
    out
}

pub(crate) fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .collect()
}

/// The enum value matching one of the candidates, or "".
pub(crate) fn match_enum(en: &[String], cands: &[&str]) -> String {
    for c in cands {
        let nc = norm(c);
        if nc.is_empty() {
            continue;
        }
        if let Some(e) = en.iter().find(|e| norm(e) == nc) {
            return e.clone();
        }
    }
    for c in cands {
        let nc = norm(c);
        if nc.len() < 3 {
            continue;
        }
        for e in en {
            let ne = norm(e);
            if ne.starts_with(&nc) || nc.starts_with(&ne) && ne.len() >= 3 {
                return e.clone();
            }
        }
    }
    String::new()
}

pub(crate) fn position_aliases(p: &str) -> &'static [&'static str] {
    match p {
        "top" => &["top"],
        "jungle" => &["jungle", "jg", "jungler"],
        "mid" => &["mid", "middle"],
        "adc" => &["adc", "bottom", "bot", "adcarry", "carry"],
        "support" => &["support", "utility", "sup", "supp"],
        "none" => &["none", "all", "any", "aram"],
        _ => &[],
    }
}

pub(crate) fn mode_aliases(m: &str) -> &'static [&'static str] {
    match m {
        "ranked" => &[
            "ranked",
            "rank",
            "solo",
            "rankedsolo",
            "solorank",
            "classic",
            "normal",
        ],
        "aram" => &["aram"],
        "urf" => &["urf", "arurf"],
        _ => &[],
    }
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

impl ToolSpec {
    /// The tool's parameters for this request.
    fn args(&self, r: &Request) -> Map<String, Value> {
        let mut a = Map::new();
        for (name, en) in &self.props {
            if *name == self.fields {
                continue;
            }
            let ln = name.to_lowercase();
            let mut v = String::new();
            if ln.contains("champion") {
                v = match_enum(en, &[&r.champ_id, &r.champ_name]);
                if v.is_empty() && en.is_empty() {
                    v = norm(&r.champ_id).to_uppercase();
                }
            } else if ln.contains("position") || ln.contains("lane") || ln.contains("role") {
                v = match_enum(en, position_aliases(&r.position));
                if v.is_empty() && en.is_empty() {
                    v = r.position.to_uppercase();
                }
            } else if ln.contains("mode") || ln.contains("queue") {
                v = match_enum(en, mode_aliases(&r.mode));
                if v.is_empty() && en.is_empty() {
                    v = r.mode.to_uppercase();
                }
            } else if ln.contains("lang") || ln.contains("locale") {
                v = match_enum(en, &["en_US", "en"]);
                if v.is_empty() && en.is_empty() {
                    v = "en_US".into();
                }
            } else if ln.contains("tier") || ln.contains("rank") {
                v = match_enum(en, &["emerald_plus", "platinum_plus", "all"]);
            } else if ln.contains("region") {
                v = match_enum(en, &["global", "all", "world"]);
            }
            if v.is_empty() && self.required.contains(name) && !en.is_empty() {
                v = en[0].clone();
            }
            if !v.is_empty() {
                a.insert(name.clone(), Value::String(v));
            }
        }
        a
    }
}

pub(crate) fn write_atomic(path: &Path, b: &[u8]) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, b).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

pub(crate) fn save_json<T: Serialize>(path: &Path, v: &T) {
    if let Ok(b) = serde_json::to_vec(v) {
        write_atomic(path, &b);
    }
}

/// Removes cache folders of patches other than keep, so cached builds don't
/// pile up patch after patch.
pub(crate) fn prune_versions(dir: &Path, keep: &str) {
    let Ok(ents) = std::fs::read_dir(dir) else {
        return;
    };
    if keep.is_empty() {
        return;
    }
    for e in ents.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != keep {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Runs f on a new thread, logging a panic instead of losing it.
pub(crate) fn spawn_logged(logf: Logf, what: &'static str, f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            let msg = e
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| e.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            logf(&format!("{what}: fetch crashed: {msg}"));
        }
    });
}

impl Provider {
    /// Creates a provider. dir is the app data folder.
    pub fn new(
        url: &str,
        dir: &Path,
        app_version: &str,
        logf: Option<Logf>,
        on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Provider {
        Provider {
            url: url.into(),
            dir: dir.join("meta"),
            http: crate::net::agent(Duration::from_secs(15), false),
            logf: logf.unwrap_or_else(|| Arc::new(|_: &str| {})),
            on_ready,
            agent: format!("Counterbuild/{app_version} (personal League overlay)"),
            version: app_version.into(),
            st: Mutex::new(State::default()),
            prune_once: Once::new(),
            names_url: DEFAULT_NAMES_URL.into(),
            icons_url: DEFAULT_ICONS_URL.into(),
            augment_page_url: DEFAULT_AUGMENT_PAGE_URL.into(),
        }
    }

    pub(crate) fn log(&self, msg: &str) {
        (self.logf)(msg);
    }

    pub(crate) fn ready(&self) {
        if let Some(f) = self.on_ready.clone() {
            std::thread::spawn(move || f());
        }
    }

    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cache_path(&self, r: &Request) -> PathBuf {
        // "_v2": builds cached before OP.GG's text form was parsed lack slots.
        self.dir
            .join("opgg")
            .join(&r.version)
            .join(format!("{}_v2.json", r.key()))
    }

    fn load_disk(&self, r: &Request) -> Option<Cached> {
        serde_json::from_slice(&std::fs::read(self.cache_path(r)).ok()?).ok()
    }

    fn save_disk(&self, r: &Request, c: &Cached) {
        save_json(&self.cache_path(r), c);
        self.prune_once
            .call_once(|| prune_versions(&self.dir.join("opgg"), &r.version));
    }

    /// Cached build data for r (None if none yet). Starts a background
    /// refresh when the cache is missing or older than a day.
    pub fn lookup(self: &Arc<Self>, r: &Request, cat: &Arc<Catalog>) -> Option<Meta> {
        if r.champ_id.is_empty() || r.version.is_empty() {
            return None;
        }
        let k = format!("{}/{}", r.version, r.key());
        let mut st = self.state();
        if !st.mem.contains_key(&k) {
            if let Some(c) = self.load_disk(r) {
                st.mem.insert(k.clone(), c);
            }
        }
        let c = st.mem.get(&k).cloned();
        let is_fresh = c.as_ref().is_some_and(|c| fresh(c.fetched));
        let start = !is_fresh && !st.inflight && st.may_retry(&k);
        if start {
            st.inflight = true;
        }
        drop(st);
        if start {
            let (p, r, cat) = (self.clone(), r.clone(), cat.clone());
            spawn_logged(self.logf.clone(), "OP.GG", move || {
                p.fetch(&r, &cat, &k);
            });
        }
        let c = c.filter(|c| !c.pop.is_empty())?;
        Some(Meta {
            pop: c.pop,
            wr: c.wr,
            slot: c.slot,
            starter: c.starter,
            source: "OP.GG".into(),
        })
    }

    fn fetch(&self, r: &Request, cat: &Catalog, k: &str) {
        struct Done<'a>(&'a Provider);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.state().inflight = false;
            }
        }
        let _done = Done(self);
        let res = self.query(r, cat);
        let mut st = self.state();
        let ex = match res {
            Ok(ex) => ex,
            Err(e) => {
                st.retry_at.insert(k.into(), Instant::now() + RETRY_AFTER);
                drop(st);
                self.log(&format!(
                    "OP.GG: {} {} {} failed: {e}",
                    r.champ_id, r.position, r.mode
                ));
                return;
            }
        };
        let c = Cached {
            pop: ex.pop,
            wr: ex.wr,
            slot: ex.slot,
            starter: ex.starter,
            how: ex.how.clone(),
            fetched: SystemTime::now(),
        };
        if c.pop.is_empty() {
            st.retry_at.insert(k.into(), Instant::now() + EMPTY_RETRY);
            drop(st);
            self.log(&format!(
                "OP.GG: {} {} {}: response had no item data I could read (saved to meta/opgg_last_response.txt)",
                r.champ_id, r.position, r.mode
            ));
            return;
        }
        let n = c.pop.len();
        self.save_disk(r, &c);
        st.mem.insert(k.into(), c);
        drop(st);
        self.log(&format!(
            "OP.GG: {} {} {}: {n} items from {} entries ({})",
            r.champ_id, r.position, r.mode, ex.entries, ex.how
        ));
        self.ready();
    }

    fn find_tool(&self, c: &mut McpClient) -> Result<Arc<ToolSpec>, String> {
        if let Some(t) = self.state().tool.clone() {
            return Ok(t);
        }
        let mut all: Vec<Value> = Vec::new();
        let mut cursor = String::new();
        let mut raw_pages = Vec::new();
        for _ in 0..5 {
            let mut params = Map::new();
            if !cursor.is_empty() {
                params.insert("cursor".into(), Value::String(cursor.clone()));
            }
            let raw = c.call("tools/list", Some(Value::Object(params)))?;
            let tools = raw
                .get("tools")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            cursor = raw
                .get("nextCursor")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            raw_pages.push(raw);
            all.extend(tools);
            if cursor.is_empty() {
                break;
            }
        }
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(b) = serde_json::to_vec_pretty(&raw_pages) {
            let _ = std::fs::write(self.dir.join("opgg_tools.json"), b);
        }
        let name_of = |t: &Value| {
            t.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let mut pick: Option<&Value> = None;
        let mut best = 0;
        for t in &all {
            let n = name_of(t).to_lowercase();
            let mut s = 0;
            if n.contains("champion") && n.contains("analysis") {
                s = if n.contains("lol") { 3 } else { 2 };
            }
            if s > best {
                (best, pick) = (s, Some(t));
            }
        }
        let Some(pick) = pick else {
            let names: Vec<String> = all.iter().map(name_of).collect();
            return Err(format!(
                "no champion analysis tool among {} tools ({})",
                all.len(),
                truncate(&names.join(", "), 300)
            ));
        };
        let schema = pick.get("inputSchema").cloned().unwrap_or(Value::Null);
        let mut t = ToolSpec {
            name: name_of(pick),
            ..Default::default()
        };
        for r in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(r) = r.as_str() {
                t.required.insert(r.into());
            }
        }
        let mut hint_text = pick
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (name, ps) in props {
                let en: Vec<String> = ps
                    .get("enum")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(value_text)
                    .collect();
                t.props.insert(name.clone(), en);
                let ln = name.to_lowercase();
                if ln.contains("field") || ln.contains("output") {
                    t.fields = name.clone();
                    hint_text.push(' ');
                    hint_text.push_str(ps.get("description").and_then(Value::as_str).unwrap_or(""));
                    for e in ps
                        .pointer("/items/enum")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        hint_text.push(' ');
                        hint_text.push_str(&value_text(e));
                    }
                    for e in ps
                        .get("examples")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        hint_text.push_str(&e.to_string());
                    }
                }
            }
        }
        t.hints = build_paths(&hint_text);
        let names: Vec<&str> = t.props.keys().map(String::as_str).collect();
        self.log(&format!(
            "OP.GG: using tool {} (params: {}; field hints: {})",
            t.name,
            names.join(", "),
            t.hints.len()
        ));
        let t = Arc::new(t);
        self.state().tool = Some(t.clone());
        Ok(t)
    }

    /// Starts an MCP session. The client is returned even on failure, so it
    /// can always be closed.
    pub(crate) fn open(&self) -> (McpClient, Result<(), String>) {
        let mut c = McpClient {
            url: self.url.clone(),
            http: self.http.clone(),
            session: String::new(),
            proto: String::new(),
            next_id: 0,
            agent: self.agent.clone(),
            deadline: Instant::now() + Duration::from_secs(45),
        };
        let params = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "Counterbuild", "version": self.version},
        });
        match c.call("initialize", Some(params)) {
            Ok(raw) => {
                c.proto = raw
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                c.notify("notifications/initialized");
                (c, Ok(()))
            }
            Err(e) => (c, Err(e)),
        }
    }

    /// Runs one MCP session: initialize, find the tool, call it until we get
    /// item data or run out of field selections to try.
    fn query(&self, r: &Request, cat: &Catalog) -> Result<Extracted, String> {
        let (mut c, opened) = self.open();
        let res = opened.and_then(|_| self.query_with(&mut c, r, cat));
        c.close();
        res
    }

    fn query_with(
        &self,
        c: &mut McpClient,
        r: &Request,
        cat: &Catalog,
    ) -> Result<Extracted, String> {
        let t = self.find_tool(c)?;
        let base = t.args(r);
        let mut tries: Vec<Option<Vec<String>>> = Vec::new();
        if t.fields.is_empty() {
            tries.push(None);
        } else {
            if !t.hints.is_empty() {
                tries.push(Some(t.hints.clone()));
            }
            tries.push(Some(vec!["data".into()]));
        }
        let mut last_err: Option<String> = None;
        let mut tried = HashSet::new();
        let mut i = 0;
        while i < tries.len() && i < 4 {
            let f = tries[i].clone();
            i += 1;
            if !tried.insert(f.as_ref().map(|f| f.join("|")).unwrap_or_default()) {
                continue;
            }
            let mut args = base.clone();
            if let Some(f) = &f {
                args.insert(t.fields.clone(), json!(f));
            }
            let args = Value::Object(args);
            let text = match c.call(
                "tools/call",
                Some(json!({"name": t.name, "arguments": args})),
            ) {
                Err(e) => {
                    let text = e.clone();
                    last_err = Some(e);
                    text
                }
                Ok(raw) => {
                    self.save_raw("opgg_last_response.txt", &t.name, &args, &raw);
                    let (ex, txt, is_err) = extract_result(cat, &raw);
                    if let Some(ex) = ex.filter(|ex| !is_err && !ex.pop.is_empty()) {
                        return Ok(ex);
                    }
                    last_err = is_err.then(|| truncate(txt.trim(), 400));
                    txt
                }
            };
            // Error messages often list the valid fields; try those next.
            if !t.fields.is_empty() {
                let hints = build_paths(&text);
                if !hints.is_empty() {
                    tries.push(Some(hints));
                }
            }
        }
        match last_err {
            Some(e) => Err(e),
            None => Ok(Extracted::default()),
        }
    }

    pub(crate) fn save_raw(&self, file: &str, tool: &str, args: &Value, raw: &Value) {
        let _ = std::fs::create_dir_all(&self.dir);
        let body = format!("tool: {tool}\narguments: {args}\n\n{raw}\n");
        let _ = std::fs::write(self.dir.join(file), body);
    }
}

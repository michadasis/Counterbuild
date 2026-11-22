//! Downloads and caches Data Dragon files (item and champion data, icons).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::engine::Catalog;
use crate::render::{Icons, Rgba};

#[derive(Default)]
struct State {
    cat: Option<Arc<Catalog>>,
    version: String,
    last_check: Option<Instant>,
    loading: bool,
    last_err: Option<String>,
    icons: HashMap<String, Arc<Rgba>>,
    pending: HashSet<String>,
    failed: HashMap<String, Instant>,
}

pub struct Data {
    dir: PathBuf,
    base: String,
    http: ureq::Agent,
    on_icon: Option<Arc<dyn Fn() + Send + Sync>>,
    st: Mutex<State>,
}

fn version_less(a: &str, b: &str) -> bool {
    let (pa, pb): (Vec<&str>, Vec<&str>) = (a.split('.').collect(), b.split('.').collect());
    for (x, y) in pa.iter().zip(&pb) {
        let (x, y) = (x.parse::<i64>().unwrap_or(0), y.parse::<i64>().unwrap_or(0));
        if x != y {
            return x < y;
        }
    }
    pa.len() < pb.len()
}

fn write_atomic(p: &Path, b: &[u8]) {
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(".tmp");
    if std::fs::write(&tmp, b).is_ok() {
        let _ = std::fs::rename(&tmp, p);
    }
}

impl Data {
    pub fn new(dir: &Path, base: &str, on_icon: Option<Arc<dyn Fn() + Send + Sync>>) -> Data {
        Data {
            dir: dir.join("ddragon"),
            base: base.trim_end_matches('/').into(),
            http: crate::net::agent(Duration::from_secs(20), false),
            on_icon,
            st: Mutex::new(State::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn catalog(&self) -> Option<Arc<Catalog>> {
        self.state().cat.clone()
    }

    /// The patch of the loaded data ("" before the first load).
    pub fn version(&self) -> String {
        self.state().version.clone()
    }

    pub fn err(&self) -> Option<String> {
        self.state().last_err.clone()
    }

    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        crate::net::get(
            &self.http,
            url,
            &format!("Counterbuild/{}", crate::VERSION),
            32 << 20,
        )
    }

    fn cached_versions(&self) -> Vec<String> {
        let mut vs: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir()) && e.path().join("item.json").exists()
            })
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        vs.sort_by(|a, b| {
            if version_less(a, b) {
                std::cmp::Ordering::Less
            } else if version_less(b, a) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });
        vs
    }

    /// Makes sure the newest patch data is loaded. It is safe to call often:
    /// the network is only checked every few hours.
    pub fn refresh(&self) {
        {
            let mut st = self.state();
            let recent = st
                .last_check
                .is_some_and(|t| t.elapsed() < Duration::from_secs(3 * 3600));
            if st.loading || (st.cat.is_some() && recent) {
                return;
            }
            st.loading = true;
        }
        let err = self.do_refresh().err();
        let mut st = self.state();
        st.loading = false;
        st.last_check = Some(Instant::now());
        st.last_err = err;
    }

    /// Runs refresh on another thread.
    pub fn refresh_in_background(self: &Arc<Self>) {
        let d = self.clone();
        std::thread::spawn(move || d.refresh());
    }

    fn do_refresh(&self) -> Result<(), String> {
        let mut latest = String::new();
        if let Ok(b) = self.get(&format!("{}/api/versions.json", self.base)) {
            if let Ok(vs) = serde_json::from_slice::<Vec<String>>(&b) {
                latest = vs.into_iter().next().unwrap_or_default();
            }
        }
        let cached = self.cached_versions();
        if latest.is_empty() {
            match cached.last() {
                Some(v) => latest = v.clone(),
                None => return Err("can't reach Data Dragon and no cached data".into()),
            }
        }
        {
            let st = self.state();
            if st.cat.is_some() && st.version == latest {
                return Ok(());
            }
        }
        let vdir = self.dir.join(&latest);
        let read = |name: &str| -> Result<Vec<u8>, String> {
            let p = vdir.join(name);
            if let Ok(b) = std::fs::read(&p) {
                return Ok(b);
            }
            let b = self.get(&format!("{}/cdn/{latest}/data/en_US/{name}", self.base))?;
            write_atomic(&p, &b);
            Ok(b)
        };
        let items = match read("item.json") {
            Ok(b) => b,
            Err(e) => return self.fallback(&cached, e),
        };
        let champs = match read("champion.json") {
            Ok(b) => b,
            Err(e) => return self.fallback(&cached, e),
        };
        let cat = match Catalog::load(&items, &champs) {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&vdir);
                return self.fallback(&cached, e);
            }
        };
        {
            let mut st = self.state();
            st.cat = Some(Arc::new(cat));
            st.version = latest.clone();
            st.icons.clear();
        }
        self.prune(&latest);
        Ok(())
    }

    fn fallback(&self, cached: &[String], cause: String) -> Result<(), String> {
        if self.catalog().is_some() {
            return Ok(());
        }
        for v in cached.iter().rev() {
            let (Ok(items), Ok(champs)) = (
                std::fs::read(self.dir.join(v).join("item.json")),
                std::fs::read(self.dir.join(v).join("champion.json")),
            ) else {
                continue;
            };
            if let Ok(cat) = Catalog::load(&items, &champs) {
                let mut st = self.state();
                st.cat = Some(Arc::new(cat));
                st.version = v.clone();
                return Ok(());
            }
        }
        Err(cause)
    }

    /// Keeps the two newest patch folders.
    fn prune(&self, keep: &str) {
        let vs = self.cached_versions();
        for v in vs.iter().take(vs.len().saturating_sub(2)) {
            if v != keep {
                let _ = std::fs::remove_dir_all(self.dir.join(v));
            }
        }
    }

    fn icon(self: &Arc<Self>, kind: &'static str, name: String) -> Option<Arc<Rgba>> {
        let key = format!("{kind}/{name}");
        let ver = {
            let mut st = self.state();
            if let Some(img) = st.icons.get(&key) {
                return Some(img.clone());
            }
            let failed = st
                .failed
                .get(&key)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(120));
            if st.pending.contains(&key) || st.version.is_empty() || failed {
                return None;
            }
            st.pending.insert(key.clone());
            st.version.clone()
        };
        let d = self.clone();
        std::thread::spawn(move || d.load_icon(&ver, kind, &name, &key));
        None
    }

    fn load_icon(&self, ver: &str, kind: &str, name: &str, key: &str) {
        let p = self
            .dir
            .join(ver)
            .join("img")
            .join(kind)
            .join(format!("{name}.png"));
        let b = std::fs::read(&p).or_else(|_| {
            let b = self.get(&format!("{}/cdn/{ver}/img/{kind}/{name}.png", self.base))?;
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&p, &b);
            Ok::<_, String>(b)
        });
        let img = b.ok().and_then(|b| Rgba::from_png(&b));
        let ok = img.is_some();
        {
            let mut st = self.state();
            st.pending.remove(key);
            match img {
                None => {
                    st.failed.insert(key.into(), Instant::now());
                }
                Some(img) if st.version == ver => {
                    st.icons.insert(key.into(), Arc::new(img));
                }
                Some(_) => {}
            }
        }
        if ok {
            if let Some(f) = &self.on_icon {
                f();
            }
        }
    }
}

/// Icons for the renderer, loaded in the background on first use.
pub struct DataIcons<'a>(pub &'a Arc<Data>);

impl Icons for DataIcons<'_> {
    fn item(&self, id: i32) -> Option<Arc<Rgba>> {
        self.0.icon("item", id.to_string())
    }
    fn champion(&self, id: &str) -> Option<Arc<Rgba>> {
        self.0.icon("champion", id.to_string())
    }
}

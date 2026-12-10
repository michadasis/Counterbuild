//! Ties the live game feed, patch data, engine and renderer together. It has
//! no Windows dependencies, so it can be tested anywhere.

mod augments;
mod board;
mod config;
mod data;
mod history;
mod live;
mod log;
mod picks;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use self::augments::read_offer;
pub use self::augments::{augment_mode, rate_cards, OcrLine, OcrWord};
use self::board::{read_panel, IconSet};
pub use self::board::{PANEL_H, PANEL_W, PANEL_X, PANEL_Y};
pub use self::config::{Config, CUSTOM, POSITIONS};
pub use self::data::{Data, DataIcons};
pub use self::history::History;
pub use self::live::Live;
pub use self::log::{utc_clock, Clock, Logger};
use self::picks::PickTracker;
pub use self::picks::Picked;
use crate::engine::{self, AugmentCard, Catalog, Options};
use crate::meta::{self, Provider};
use crate::render::{Renderer, Rgba, Style};

/// One overlay image to show (or nothing).
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub img: Option<Rgba>,
    pub show: bool,
    pub in_game: bool,
}

/// Captures the part of the screen where augment cards appear and returns the
/// text on it. Ok(None) when there is nothing to read (for example the game
/// window is not in front).
pub type ScreenReader = Arc<dyn Fn() -> Result<Option<Vec<OcrLine>>, String> + Send + Sync>;

/// Captures both sides of the Tab scoreboard (blue team first) where
/// PANEL_* say, scaled to 1080p. Ok(None) when the game isn't in front.
pub type BoardReader = Arc<dyn Fn() -> Result<Option<[Rgba; 2]>, String> + Send + Sync>;

/// One player of a team, in the order the scoreboard lists them.
#[derive(Clone, Debug, Default)]
struct Seat {
    key: String,
    champion: String,
}

#[derive(Default)]
struct LoopState {
    last_err: String,
    last_save: Option<Instant>,
    game_start: Option<SystemTime>,
    /// The last panel shown in a game, and when.
    last_frame: Option<(Frame, Instant)>,
    /// Kayn's form and W spell as last logged.
    kayn: String,
}

#[derive(Default)]
struct AugState {
    reader: Option<ScreenReader>,
    busy: bool,
    scan_at: Option<Instant>,
    lines: Vec<OcrLine>,
    lines_new: bool,
    scan_err: String,
    offer: Option<Vec<AugmentCard>>,
    offer_at: Option<Instant>,
    /// The text last logged for an offer with an unread card.
    logged: String,
    picks: PickTracker,
    board: Option<BoardReader>,
    icons: Option<Arc<IconSet>>,
    /// Each team's players, blue first, and the key of yours.
    teams: [Vec<Seat>; 2],
    me: String,
    /// The augments read on the scoreboard this game, by player.
    /// Each is the names one icon can be (several when they look the same).
    seen: HashMap<String, Vec<Vec<String>>>,
}

pub struct App {
    pub cfg: Mutex<Config>,
    pub data: Arc<Data>,
    live: Live,
    pub hist: History,
    pub meta: Arc<Provider>,
    pub r: Mutex<Renderer>,
    log: Option<Arc<Logger>>,

    woken: Mutex<bool>,
    wake_cv: Condvar,
    stopping: AtomicBool,
    scale_bits: AtomicU64,
    lp: Mutex<LoopState>,
    aug: Mutex<AugState>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

const SCAN_IDLE: Duration = Duration::from_secs(1); // how often to look for augment cards in Mayhem
const SCAN_OFFER: Duration = Duration::from_secs(1); // while cards are showing, to follow rerolls
const OFFER_HOLD: Duration = Duration::from_millis(2500); // keep showing an offer this long after the last read
/// The game's API sometimes fails a request or answers without the game for
/// a moment (lag, a reconnect). The panel stays up this long through that
/// instead of blinking out.
const FRAME_HOLD: Duration = Duration::from_secs(4);

impl App {
    /// Builds the app. dir is the data folder; font_dirs are searched for Segoe UI.
    pub fn new(
        cfg: Config,
        dir: &Path,
        font_dirs: &[&Path],
        logger: Option<Arc<Logger>>,
    ) -> Arc<App> {
        Arc::new_cyclic(|me: &std::sync::Weak<App>| {
            let wake = {
                let me = me.clone();
                Arc::new(move || {
                    if let Some(a) = me.upgrade() {
                        a.wake();
                    }
                }) as Arc<dyn Fn() + Send + Sync>
            };
            let lg = logger.clone();
            let logf: meta::Logf = Arc::new(move |s: &str| {
                if let Some(l) = &lg {
                    l.print(s);
                }
            });
            App {
                data: Arc::new(Data::new(dir, &cfg.data_url, Some(wake.clone()))),
                live: Live::new(&cfg.live_url),
                hist: History::load(&dir.join("history.json")),
                meta: Arc::new(Provider::new(
                    &cfg.meta_url,
                    dir,
                    crate::VERSION,
                    Some(logf),
                    Some(wake),
                )),
                r: Mutex::new(Renderer::new(font_dirs)),
                cfg: Mutex::new(cfg),
                log: logger,
                woken: Mutex::new(false),
                wake_cv: Condvar::new(),
                stopping: AtomicBool::new(false),
                scale_bits: AtomicU64::new(1f64.to_bits()),
                lp: Mutex::new(LoopState::default()),
                aug: Mutex::new(AugState::default()),
            }
        })
    }

    /// Enables reading augment cards (Windows only).
    pub fn set_screen_reader(&self, r: ScreenReader) {
        lock(&self.aug).reader = Some(r);
    }

    /// Enables reading enemy augments on the scoreboard (Windows only).
    pub fn set_board_reader(&self, r: BoardReader) {
        lock(&self.aug).board = Some(r);
    }

    /// The cursor over the game, as fractions of the part of the screen read
    /// for augment card titles, to learn which card you take.
    pub fn pointer(&self, x: f64, y: f64, down: bool) {
        lock(&self.aug).picks.pointer(x, y, down);
    }

    /// Whether augment cards are on screen, so the cursor is followed closely.
    pub fn choosing(&self) -> bool {
        lock(&self.aug).picks.choosing()
    }

    /// The augments you took this game.
    pub fn my_augments(&self) -> Vec<Picked> {
        lock(&self.aug).picks.picks.clone()
    }

    /// Corrects augment i you took: name is one of the cards it was chosen
    /// from, or None to forget it.
    pub fn set_my_augment(&self, i: usize, name: Option<&str>) {
        lock(&self.aug).picks.set(i, name);
        self.wake();
    }

    /// Sets the pixel scale (the UI derives it from the game resolution).
    pub fn set_scale(&self, s: f64) {
        self.scale_bits.store(s.to_bits(), Ordering::Relaxed);
    }

    fn scale(&self) -> f64 {
        f64::from_bits(self.scale_bits.load(Ordering::Relaxed))
    }

    /// Asks the loop to redraw soon (icon loaded, settings changed).
    pub fn wake(&self) {
        *lock(&self.woken) = true;
        self.wake_cv.notify_all();
    }

    /// Makes run return.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.wake();
    }

    /// A copy of the settings.
    pub fn config(&self) -> Config {
        lock(&self.cfg).clone()
    }

    /// Runs f with the settings (UI thread edits), saves them and redraws.
    pub fn with_config(&self, f: impl FnOnce(&mut Config)) {
        {
            let mut c = lock(&self.cfg);
            f(&mut c);
            let _ = c.save();
        }
        self.wake();
    }

    /// Writes a log line.
    pub fn log(&self, msg: &str) {
        if let Some(l) = &self.log {
            l.print(msg);
        }
    }

    /// Writes a log line unless it repeats the previous one.
    fn logf(&self, msg: String) {
        let mut lp = lock(&self.lp);
        if msg == lp.last_err {
            return;
        }
        self.log(&msg);
        lp.last_err = msg;
    }

    /// Polls until stop is called, calling publish with every frame.
    pub fn run(self: &Arc<Self>, mut publish: impl FnMut(Frame)) {
        self.data.refresh_in_background();
        let poll_every = || Duration::from_millis(lock(&self.cfg).poll_ms.max(1) as u64);
        let mut poll = poll_every();
        let mut next = Instant::now() + poll;
        loop {
            publish(self.safe_step());
            let p = poll_every();
            if p != poll {
                poll = p;
                next = Instant::now() + poll;
            }
            let mut woken = lock(&self.woken);
            loop {
                if self.stopping.load(Ordering::SeqCst) {
                    drop(woken);
                    self.hist.save();
                    return;
                }
                if *woken {
                    *woken = false;
                    break;
                }
                let now = Instant::now();
                if now >= next {
                    next += poll;
                    if next <= now {
                        next = now + poll;
                    }
                    break;
                }
                woken = self
                    .wake_cv
                    .wait_timeout(woken, next - now)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        }
    }

    fn safe_step(self: &Arc<Self>) -> Frame {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.step())) {
            Ok(f) => f,
            Err(e) => {
                let msg = e
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| e.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                self.logf(format!("step failed: {msg}"));
                Frame::default()
            }
        }
    }

    /// A panel with only a message, in the current size and opacity.
    pub fn message(&self, msg: &str) -> Frame {
        let cfg = self.config();
        let style = Style {
            scale: self.scale(),
            opacity: cfg.opacity,
            hotkey: cfg.hotkey,
        };
        self.status(msg, &style)
    }

    fn status(&self, msg: &str, style: &Style) -> Frame {
        Frame {
            img: Some(lock(&self.r).status(msg, style)),
            show: true,
            in_game: true,
        }
    }

    /// Performs one poll and returns what to show.
    pub fn step(self: &Arc<Self>) -> Frame {
        let cfg = self.config();
        let style = Style {
            scale: self.scale(),
            opacity: cfg.opacity,
            hotkey: cfg.hotkey.clone(),
        };

        let b = match self.live.fetch() {
            Ok(b) => b,
            Err(_) => {
                if let Some(f) = self.held_frame() {
                    return f;
                }
                let mut lp = lock(&self.lp);
                lp.last_frame = None;
                if lp.game_start.take().is_some() {
                    drop(lp);
                    self.hist.save();
                }
                return Frame::default();
            }
        };
        let Ok(g) = engine::parse_live_game(&b) else {
            if let Some(f) = self.held_frame() {
                return f;
            }
            return Frame {
                in_game: true,
                ..Default::default()
            }; // loading screen
        };
        if lock(&self.lp).game_start.is_none() {
            self.data.refresh_in_background(); // cheap unless the patch check is due
        }
        let Some(cat) = self.data.catalog() else {
            self.data.refresh_in_background();
            let msg = match self.data.err() {
                Some(e) => {
                    self.logf(format!("data: {e}"));
                    "Can't load item data, retrying"
                }
                None => "Downloading item data...",
            };
            return self.status(msg, &style);
        };
        let start = SystemTime::now()
            .checked_sub(Duration::from_secs_f64(g.game_data.game_time.max(0.0)))
            .unwrap_or(SystemTime::now());
        lock(&self.lp).game_start = Some(start);
        {
            let mut st = lock(&self.aug);
            if st.picks.game(start) {
                st.seen.clear();
            }
        }

        let mut champ = String::new();
        let mode = mode_name(&g.game_data.game_mode, g.game_data.map_number);
        let mut mb = None;
        let mut ch = None;
        if let Some(me) = g.me() {
            champ = me.champ_id().to_string();
            ch = cat.champion(&champ).cloned();
            if cfg.meta_source != "off" && !mode.is_empty() {
                let req = meta::Request {
                    champ_id: champ.clone(),
                    champ_name: ch
                        .as_ref()
                        .map_or_else(|| champ.clone(), |c| c.name.clone()),
                    position: role_position(me, ch.as_ref(), mode).into(),
                    mode: mode.into(),
                    version: self.data.version(),
                };
                mb = self.meta.lookup(&req, &cat);
            }
        }
        let (augments, enemy_augments) = {
            let st = lock(&self.aug);
            (st.picks.names(), st.seen.clone())
        };
        let opts = Options {
            max_items: cfg.max_items.max(0) as usize,
            affinity: self.hist.affinity(&history_key(&champ, mode)),
            core: resolve_core(&cat, &cfg.core, &champ),
            meta: mb,
            augments,
            enemy_augments,
        };
        let mut res = cat.recommend(&g, &opts);
        if champ == "Kayn" {
            let form = format!(
                "{} build, W spell {}",
                res.archetype, g.active_player.abilities.w.id
            );
            let changed = std::mem::replace(&mut lock(&self.lp).kayn, form.clone()) != form;
            if changed {
                self.log(&format!("Kayn: {form}"));
            }
        }
        if !res.supported {
            if res.note.is_empty() {
                return Frame {
                    in_game: true,
                    ..Default::default()
                };
            }
            return self.status(&res.note, &style);
        }
        if let Some(ch) = &ch {
            if cfg.meta_source != "off"
                && augment_mode(
                    &cfg.augments,
                    &g.game_data.game_mode,
                    g.game_data.map_number,
                )
            {
                let stats = self
                    .meta
                    .augments(ch.key, &ch.id, &self.data.version())
                    .unwrap_or_default();
                let names = self.meta.augment_names().unwrap_or_default();
                self.prepare_board(&g);
                res.augments = self
                    .augment_offer(meta::merge_augments(&stats, &names))
                    .unwrap_or_default();
            }
        }
        self.hist.observe(
            &history_key(&res.champ_id, mode),
            crate::timeutil::unix(start),
            &res.completed,
        );
        {
            let mut lp = lock(&self.lp);
            if lp
                .last_save
                .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
            {
                self.hist.save();
                lp.last_save = Some(Instant::now());
            }
        }
        let img = lock(&self.r).render(&res, Some(&DataIcons(&self.data)), &style);
        let f = Frame {
            img: Some(img),
            show: true,
            in_game: true,
        };
        lock(&self.lp).last_frame = Some((f.clone(), Instant::now()));
        f
    }

    /// The last panel, while it is recent enough to bridge a failed poll.
    fn held_frame(&self) -> Option<Frame> {
        let lp = lock(&self.lp);
        let (f, at) = lp.last_frame.as_ref()?;
        (at.elapsed() < FRAME_HOLD).then(|| f.clone())
    }

    /// Starts a screen read when one is due and returns the augment cards
    /// currently on screen, rated with this champion's stats.
    fn augment_offer(self: &Arc<Self>, augs: Vec<meta::Augment>) -> Option<Vec<AugmentCard>> {
        let mut st = lock(&self.aug);
        if st.reader.is_none() || augs.is_empty() {
            return None;
        }
        if st.lines_new {
            st.lines_new = false;
            if let Some((cards, xs)) = read_offer(&st.lines, &augs) {
                st.picks
                    .seen(cards.iter().map(|c| c.name.clone()).zip(xs).collect());
                if cards.len() < 3 {
                    // A card whose name wasn't read: log what OCR saw, so the
                    // name can be matched next time.
                    let text: Vec<String> = st
                        .lines
                        .iter()
                        .map(|l| {
                            l.iter()
                                .map(|w| w.text.as_str())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .collect();
                    let text = text.join(" | ");
                    if text != st.logged {
                        self.log(&format!(
                            "augment cards: read {} of the names; text on screen: {text}",
                            cards.len()
                        ));
                        st.logged = text;
                    }
                }
                st.offer = Some(cards);
                st.offer_at = Some(Instant::now());
            } else if let Some(p) = st.picks.missed() {
                self.log(&format!(
                    "augment taken: {} (of {})",
                    if p.name.is_empty() { "?" } else { &p.name },
                    p.offer.join(", ")
                ));
            }
        }
        if !st.busy && st.scan_at.is_none_or(|t| t.elapsed() >= scan_interval(&st)) {
            st.busy = true;
            st.scan_at = Some(Instant::now());
            let a = self.clone();
            std::thread::spawn(move || a.scan());
        }
        if st.offer_at.is_some_and(|t| t.elapsed() < OFFER_HOLD) {
            return st.offer.clone();
        }
        None
    }

    /// Loads the augment icons once and notes who sits where on the scoreboard.
    fn prepare_board(&self, g: &engine::LiveGame) {
        let mut st = lock(&self.aug);
        if st.board.is_none() {
            return;
        }
        if st.icons.is_none() {
            if let Some(list) = self.meta.augment_icons() {
                let set = IconSet::new(&list);
                self.log(&format!(
                    "augment icons: {} of {} look like no other on the scoreboard",
                    set.unique(),
                    list.len()
                ));
                st.icons = Some(Arc::new(set));
            }
        }
        let key = |p: &engine::LivePlayer| {
            if p.riot_id.is_empty() {
                p.summoner_name.clone()
            } else {
                p.riot_id.clone()
            }
        };
        for (side, team) in ["ORDER", "CHAOS"].iter().enumerate() {
            st.teams[side] = g
                .all_players
                .iter()
                .filter(|p| p.team.eq_ignore_ascii_case(team))
                .map(|p| Seat {
                    key: key(p),
                    champion: p.champion_name.clone(),
                })
                .collect();
        }
        st.me = g.me().map(key).unwrap_or_default();
    }

    /// Reads the scoreboard, if it is up, and keeps what it shows.
    fn scan_board(&self) {
        let (reader, icons) = {
            let st = lock(&self.aug);
            (st.board.clone(), st.icons.clone())
        };
        let (Some(reader), Some(icons)) = (reader, icons) else {
            return;
        };
        let Ok(Ok(Some(panels))) =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader()))
        else {
            return;
        };
        let rows = panels.map(|p| read_panel(&p, &icons));
        let mut news = Vec::new();
        {
            let mut st = lock(&self.aug);
            for (side, rows) in rows.iter().enumerate() {
                for (seat, augs) in st.teams[side].clone().iter().zip(rows) {
                    if augs.is_empty() {
                        continue;
                    }
                    if seat.key == st.me {
                        st.picks.confirm(augs);
                        continue;
                    }
                    let known = st.seen.entry(seat.key.clone()).or_default();
                    let fresh: Vec<Vec<String>> = augs
                        .iter()
                        .filter(|a| !known.contains(a))
                        .cloned()
                        .collect();
                    if !fresh.is_empty() {
                        known.extend(fresh.iter().cloned());
                        let names: Vec<String> = fresh.iter().map(|a| a.join(" or ")).collect();
                        news.push(format!("{}: {}", seat.champion, names.join(", ")));
                    }
                }
            }
        }
        if !news.is_empty() {
            self.log(&format!("scoreboard augments: {}", news.join("; ")));
            self.wake();
        }
    }

    fn scan(&self) {
        let reader = lock(&self.aug).reader.clone();
        let res = match reader {
            Some(r) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r()))
                .unwrap_or_else(|_| Err("crashed".into())),
            None => Ok(None),
        };
        let mut log_err = String::new();
        let mut got = false;
        {
            let mut st = lock(&self.aug);
            st.busy = false;
            match res {
                Err(e) => {
                    if e != st.scan_err {
                        st.scan_err = e.clone();
                        log_err = e;
                    }
                }
                // Nothing read (the game isn't in front): not a sign the
                // cards are gone.
                Ok(None) => st.scan_err.clear(),
                Ok(Some(lines)) => {
                    got = !lines.is_empty();
                    st.lines = lines;
                    st.lines_new = true;
                    st.scan_err.clear();
                }
            }
        }
        if !log_err.is_empty() {
            self.log(&format!("augment cards: {log_err}"));
        }
        self.scan_board();
        if got {
            self.wake();
        }
    }
}

/// How long to wait between screen reads: every 3 seconds, and every second
/// while augment cards are showing (to follow rerolls).
fn scan_interval(st: &AugState) -> Duration {
    if st.offer_at.is_some_and(|t| t.elapsed() < OFFER_HOLD) {
        SCAN_OFFER
    } else {
        SCAN_IDLE
    }
}

/// Keeps what you build in each kind of game apart: Summoner's Rift builds
/// stay under the champion's name, ARAM (and Mayhem) and URF ones go under
/// "Soraka@aram" and "Soraka@urf", so Warmog's on ARAM Soraka doesn't become
/// "your usual build" on the Rift.
pub fn history_key(champ: &str, mode: &str) -> String {
    if mode.is_empty() || mode == "ranked" {
        champ.into()
    } else {
        format!("{champ}@{mode}")
    }
}

/// Maps the game's lane assignment to a stats-site role, guessing from the
/// champion when the game doesn't say (blind pick, customs).
fn role_position(
    me: &engine::LivePlayer,
    ch: Option<&engine::Champion>,
    mode: &str,
) -> &'static str {
    if mode == "aram" {
        return "none";
    }
    match me.position.trim().to_uppercase().as_str() {
        "TOP" => return "top",
        "JUNGLE" => return "jungle",
        "MIDDLE" | "MID" => return "mid",
        "BOTTOM" | "BOT" | "ADC" => return "adc",
        "UTILITY" | "SUPPORT" => return "support",
        _ => {}
    }
    if me.has_smite() {
        return "jungle";
    }
    match ch.and_then(|c| c.tags.first()).map(String::as_str) {
        Some("Marksman") => "adc",
        Some("Support") => "support",
        Some("Mage" | "Assassin") => "mid",
        _ => "top",
    }
}

/// Maps the game mode to a stats-site mode, or "" for modes the engine
/// doesn't support (Arena, Swarm, TFT), so no OP.GG lookup is made for them.
/// Everything on Howling Abyss (map 12), ARAM Mayhem included, uses ARAM data.
pub fn mode_name(game_mode: &str, map_number: i32) -> &'static str {
    match game_mode.to_uppercase().as_str() {
        "CHERRY" | "TFT" | "STRAWBERRY" => "",
        "ARAM" => "aram",
        "URF" | "ARURF" => "urf",
        _ if map_number == 12 => "aram",
        _ => "ranked",
    }
}

/// Maps configured core item names for this champion to item ids.
fn resolve_core(
    cat: &Catalog,
    core: &std::collections::BTreeMap<String, Vec<String>>,
    champ: &str,
) -> Vec<i32> {
    if core.is_empty() || champ.is_empty() {
        return Vec::new();
    }
    let ch = cat.champion(champ);
    let fold = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let Some(names) = core
        .iter()
        .find(|(k, _)| fold(k, champ) || ch.is_some_and(|c| fold(k, &c.name)))
        .map(|(_, v)| v)
    else {
        return Vec::new();
    };
    names
        .iter()
        .filter_map(|n| {
            cat.items
                .values()
                .filter(|it| fold(&it.name, n.trim()) && it.purchasable && it.on_map(11))
                .map(|it| it.id)
                .min()
        })
        .collect()
}

//! Counterbuild on Windows: a tiny click-through overlay that reads your live
//! League of Legends game and recommends what to build against the enemy team.

mod ocr;
mod sys;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use counterbuild::app::{App, Config, Frame, Logger, CUSTOM, POSITIONS};

use self::sys::*;

const RUN_NAME: &str = "Counterbuild";
const WM_APP_FRAME: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 2;

/// How long the game must be out of focus before the panel hides.
const UNFOCUSED_HIDE: Duration = Duration::from_millis(700);

const SIZES: [(&str, f64); 4] = [
    ("Small", 0.85),
    ("Normal", 1.0),
    ("Large", 1.15),
    ("Extra large", 1.3),
];

const CMD_TOGGLE: usize = 1;
const CMD_POS_BASE: usize = 100;
const CMD_SIZE_BASE: usize = 200;
const CMD_UNFOCUSED: usize = 300;
const CMD_STARTUP: usize = 301;
const CMD_META: usize = 302;
const CMD_AUGMENTS: usize = 303;
const CMD_SETTINGS: usize = 400;
const CMD_FOLDER: usize = 401;
const CMD_MOVE: usize = 402;
/// Correcting augment i you took: CMD_AUG_BASE + i * AUG_STRIDE + card, or
/// + AUG_FORGET to forget it.
const CMD_AUG_BASE: usize = 500;
const AUG_STRIDE: usize = 8;
const AUG_FORGET: usize = 7;
const CMD_EXIT: usize = 999;

struct Ui {
    a: Arc<App>,
    dir: PathBuf,
    ctl: HWND,
    overlay: HWND,
    icon: HICON,
    frame: Arc<Mutex<Option<Arc<Frame>>>>,
    cur: Option<Arc<Frame>>,
    surf: Option<Dib>,
    shown: bool,
    user_hidden: bool,
    last_x: i32,
    last_y: i32,
    last_scale: f64,
    taskbar_msg: u32,
    ticks: u64,
    /// Whether augment cards are on screen and the cursor is followed closely.
    choosing: bool,
    /// Whether the panel is being dragged into place, and where it is.
    moving: bool,
    drag: Option<(i32, i32)>,
    /// What to drag when no game is running.
    sample: Option<Arc<Frame>>,
    hotkey: String,
    cfg_tried: Option<SystemTime>,
    unfocused_since: Option<Instant>,
}

// The UI lives on the thread that runs the message loop. The value is
// already const; clippy reports it anyway with some standard libraries.
#[allow(clippy::missing_const_for_thread_local)]
mod ui_cell {
    use super::{RefCell, Ui};
    thread_local! {
        pub static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    }
}
use ui_cell::UI;

/// Runs f on the UI, unless it is busy (a message that arrived while the UI
/// was handling another one).
fn with_ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f)))
}

pub fn main() {
    yield_to_game();
    set_dpi_aware();
    let mutex = with_wide(r"Local\Counterbuild.Overlay", |n| unsafe {
        CreateMutexW(None, false, n)
    });
    if mutex.is_ok() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        message_box(
            "Counterbuild",
            "Counterbuild is already running. Look for its icon in the system tray.",
            MB_OK | MB_ICONINFORMATION,
        );
        return;
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Counterbuild");
    let _ = std::fs::create_dir_all(&dir);
    let logger = Arc::new(Logger::open(&dir.join("counterbuild.log"), local_clock));
    logger.print(&format!("Counterbuild {} starting", counterbuild::VERSION));

    let (cfg, cfg_err) = Config::load(&dir.join("config.json"));
    if let Some(e) = cfg_err {
        logger.print(&format!(
            "config.json is not valid JSON, using defaults: {e}"
        ));
    }
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let fonts = windir.join("Fonts");
    let a = App::new(cfg, &dir, &[fonts.as_path()], Some(logger.clone()));
    let lg = logger.clone();
    a.set_screen_reader(ocr::augment_reader(Arc::new(move |s: &str| lg.print(s))));
    a.set_board_reader(ocr::board_reader());

    let frame: Arc<Mutex<Option<Arc<Frame>>>> = Arc::new(Mutex::new(None));
    let ctl = match create(&a, &dir, frame.clone()) {
        Ok(ctl) => ctl,
        Err(e) => {
            logger.print(&format!("startup failed: {e}"));
            message_box(
                "Counterbuild",
                &format!("Could not start: {e}"),
                MB_OK | MB_ICONERROR,
            );
            return;
        }
    };
    let (la, lg, ctl_n) = (a.clone(), logger.clone(), SendHwnd::of(ctl));
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            la.run(|f| {
                *frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
                unsafe {
                    let _ = PostMessageW(Some(ctl_n.get()), WM_APP_FRAME, WPARAM(0), LPARAM(0));
                }
            })
        }));
        if r.is_err() {
            lg.print("poll loop crashed");
        }
    });
    message_loop();
    logger.print("Counterbuild stopped");
}

fn create(
    a: &Arc<App>,
    dir: &std::path::Path,
    frame: Arc<Mutex<Option<Arc<Frame>>>>,
) -> Result<HWND, String> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        let names = [wide("CounterbuildCtl"), wide("CounterbuildOverlay")];
        for n in &names {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst,
                lpszClassName: PCWSTR(n.as_ptr()),
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 {
                return Err(format!(
                    "RegisterClassEx: {}",
                    windows::core::Error::from_thread()
                ));
            }
        }
        let title = wide("Counterbuild");
        let ctl = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(names[0].as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        )
        .map_err(|e| format!("CreateWindowEx: {e}"))?;
        let otitle = wide("Counterbuild Overlay");
        let overlay = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(names[1].as_ptr()),
            PCWSTR(otitle.as_ptr()),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinst),
            None,
        )
        .map_err(|e| format!("CreateWindowEx: {e}"))?;
        ocr::OVERLAY.store(overlay.0 as isize, Ordering::Relaxed);
        let taskbar_msg = with_wide("TaskbarCreated", |n| RegisterWindowMessageW(n));
        let sz = GetSystemMetrics(SM_CXSMICON).max(16);
        let icon = make_icon(
            &a.r.lock()
                .unwrap_or_else(|e| e.into_inner())
                .app_icon(sz as u32 * 2),
        );
        let mut u = Ui {
            a: a.clone(),
            dir: dir.into(),
            ctl,
            overlay,
            icon,
            frame,
            cur: None,
            surf: None,
            shown: false,
            user_hidden: false,
            last_x: 0,
            last_y: 0,
            last_scale: 1.0,
            taskbar_msg,
            ticks: 0,
            choosing: false,
            moving: false,
            drag: None,
            sample: None,
            hotkey: String::new(),
            cfg_tried: None,
            unfocused_since: None,
        };
        u.add_tray();
        u.register_hotkey();
        SetTimer(Some(ctl), 1, 250, None);
        let cfg = a.config();
        if !cfg.welcomed {
            u.balloon(
                "Counterbuild is running",
                &format!(
                    "It appears during games (use Borderless window mode). {} shows or hides it. Right-click this icon for options.",
                    cfg.hotkey
                ),
            );
            a.with_config(|c| c.welcomed = true);
        }
        UI.with(|cell| *cell.borrow_mut() = Some(u));
        Ok(ctl)
    }
}

fn message_loop() {
    let mut m = MSG::default();
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let is_ctl = with_ui(|u| u.ctl == hwnd).unwrap_or(false);
    if is_ctl {
        match msg {
            WM_APP_FRAME => {
                with_ui(|u| u.refresh(true));
                return LRESULT(0);
            }
            WM_TIMER => {
                if wp.0 == 2 {
                    with_ui(|u| u.follow_pointer());
                } else {
                    with_ui(|u| u.tick());
                }
                return LRESULT(0);
            }
            WM_HOTKEY => {
                with_ui(|u| u.toggle());
                return LRESULT(0);
            }
            WM_APP_TRAY => {
                match (lp.0 & 0xFFFF) as u32 {
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(),
                    WM_LBUTTONUP => {
                        with_ui(|u| u.toggle());
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_ENDSESSION => {
                with_ui(|u| u.a.hist.save());
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            _ => {
                if with_ui(|u| u.taskbar_msg != 0 && msg == u.taskbar_msg).unwrap_or(false) {
                    with_ui(|u| u.add_tray());
                }
            }
        }
    } else if with_ui(|u| u.moving).unwrap_or(false) {
        // The panel being dragged into place: grabbing it anywhere moves it.
        match msg {
            WM_NCHITTEST => return LRESULT(HTCAPTION as isize),
            WM_MOVE => {
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
                    with_ui(|u| u.drag = Some((rc.left, rc.top)));
                }
            }
            WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize || wp.0 == VK_ESCAPE.0 as usize => {
                with_ui(|u| u.end_move(wp.0 == VK_RETURN.0 as usize));
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// img with a dashed gold edge, marking a panel that can be dragged.
fn outlined(img: &counterbuild::render::Rgba) -> counterbuild::render::Rgba {
    let mut out = img.clone();
    let (w, h) = (img.w as usize, img.h as usize);
    let mut dot = |x: usize, y: usize, along: usize| {
        if (along / 6).is_multiple_of(2) {
            let i = (y * w + x) * 4;
            out.pix[i..i + 4].copy_from_slice(&[200, 170, 110, 255]);
        }
    };
    for t in 0..2.min(w).min(h) {
        for x in 0..w {
            dot(x, t, x);
            dot(x, h - 1 - t, x);
        }
        for y in 0..h {
            dot(t, y, y);
            dot(w - 1 - t, y, y);
        }
    }
    out
}

/// Where the panel goes in area for the position settings.
fn anchor(cfg: &Config, area: RECT, w: i32, h: i32, s: f64) -> (i32, i32) {
    let (aw, ah) = (
        (area.right - area.left) as f64,
        (area.bottom - area.top) as f64,
    );
    let m = (16.0 * s) as i32;
    let (mut x, mut y) = match cfg.position.as_str() {
        CUSTOM => (
            area.left + (cfg.custom_x * aw).round() as i32,
            area.top + (cfg.custom_y * ah).round() as i32,
        ),
        "left" => (area.left + m, area.top + (ah * 0.24) as i32),
        "top-left" => (area.left + m, area.top + m),
        "top-right" => (area.right - w - m, area.top + (ah * 0.08) as i32),
        "bottom-left" => (area.left + m, area.bottom - h - (ah * 0.30) as i32),
        _ => (area.right - w - m, area.top + (ah * 0.24) as i32),
    };
    x += cfg.offset_x;
    y += cfg.offset_y;
    if x + w > area.right {
        x = area.right - w;
    }
    if y + h > area.bottom {
        y = area.bottom - h;
    }
    (x.max(area.left), y.max(area.top))
}

/// Reads a hotkey such as "Ctrl+Shift+B" or "F8" into modifiers and a
/// virtual key. Plain letters would steal game keys, so they need a modifier;
/// F-keys don't.
fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let up = s.replace(' ', "").to_uppercase();
    let parts: Vec<&str> = up.split('+').collect();
    let (key, mods_s) = parts.split_last()?;
    let mut mods = HOT_KEY_MODIFIERS(0);
    for p in mods_s {
        mods |= match *p {
            "CTRL" | "CONTROL" => MOD_CONTROL,
            "SHIFT" => MOD_SHIFT,
            "ALT" => MOD_ALT,
            "WIN" => MOD_WIN,
            _ => return None,
        };
    }
    let b = key.as_bytes();
    let vk = if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
        b[0] as u32
    } else if b.len() >= 2
        && b[0] == b'F'
        && key[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n))
    {
        0x70 + key[1..].parse::<u32>().unwrap() - 1
    } else {
        match *key {
            "INSERT" => 0x2D,
            "DELETE" => 0x2E,
            "HOME" => 0x24,
            "END" => 0x23,
            "PAGEUP" => 0x21,
            "PAGEDOWN" => 0x22,
            "SPACE" => 0x20,
            "TAB" => 0x09,
            "`" | "TILDE" => 0xC0,
            _ => 0,
        }
    };
    if vk == 0 || mods.0 == 0 && !(0x70..=0x87).contains(&vk) {
        return None;
    }
    Some((mods, vk))
}

fn position_label(p: &str) -> &str {
    match p {
        "right" => "Right side",
        "top-right" => "Top right",
        "left" => "Left side",
        "top-left" => "Top left",
        "bottom-left" => "Bottom left",
        _ => p,
    }
}

impl Ui {
    fn toggle(&mut self) {
        self.user_hidden = !self.user_hidden;
        self.refresh(true);
    }

    /// Lets the panel be dragged: it takes clicks and the keyboard until
    /// Enter saves where it is or Esc puts it back.
    fn start_move(&mut self) {
        self.moving = true;
        self.drag = None;
        self.set_click_through(false);
        self.refresh(true);
        unsafe {
            let _ = SetForegroundWindow(self.overlay);
        }
    }

    fn end_move(&mut self, save: bool) {
        if !self.moving {
            return;
        }
        self.moving = false;
        if let (true, Some((x, y))) = (save, self.drag) {
            let (_, area, ok) = game_area();
            let area = if ok { area } else { screen_area() };
            let (aw, ah) = (area.right - area.left, area.bottom - area.top);
            self.a.with_config(|c| {
                c.position = CUSTOM.into();
                c.custom_x = ((x - area.left) as f64 / aw as f64).clamp(0.0, 1.0);
                c.custom_y = ((y - area.top) as f64 / ah as f64).clamp(0.0, 1.0);
                c.offset_x = 0;
                c.offset_y = 0;
            });
        }
        self.drag = None;
        self.sample = None;
        self.set_click_through(true);
        self.refresh(true);
        if let (Some(game), _, true) = game_area() {
            unsafe {
                let _ = SetForegroundWindow(game);
            }
        }
    }

    fn set_click_through(&self, on: bool) {
        let bits = (WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) as isize;
        unsafe {
            let ex = GetWindowLongPtrW(self.overlay, GWL_EXSTYLE);
            let ex = if on { ex | bits } else { ex & !bits };
            SetWindowLongPtrW(self.overlay, GWL_EXSTYLE, ex);
            let _ = SetWindowPos(
                self.overlay,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    /// Follows the cursor over augment cards: every tick, and every 15 ms
    /// while cards are on screen so a click isn't missed.
    fn follow_pointer(&mut self) {
        if let Some((x, y, down)) = ocr::pointer() {
            self.a.pointer(x, y, down);
        }
        let choosing = self.a.choosing();
        if choosing != self.choosing {
            self.choosing = choosing;
            unsafe {
                if choosing {
                    SetTimer(Some(self.ctl), 2, 15, None);
                } else {
                    let _ = KillTimer(Some(self.ctl), 2);
                }
            }
        }
    }

    fn tick(&mut self) {
        self.ticks += 1;
        self.follow_pointer();
        let (changed, path) = {
            let c = self.a.cfg.lock().unwrap_or_else(|e| e.into_inner());
            (c.file_changed(), c.path().to_path_buf())
        };
        if self.ticks.is_multiple_of(8) && changed {
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if modified.is_some() && modified != self.cfg_tried {
                self.cfg_tried = modified;
                match Config::load(&path) {
                    (_, Some(e)) => self.a.log(&format!(
                        "settings not reloaded, config.json has an error: {e}"
                    )),
                    (fresh, None) => {
                        // Loading wrote the file back; take its bookkeeping too.
                        *self.a.cfg.lock().unwrap_or_else(|e| e.into_inner()) = fresh;
                        self.a.wake();
                        self.register_hotkey();
                        self.last_scale = 0.0;
                        self.a.log("settings reloaded");
                    }
                }
            }
        }
        self.refresh(false);
    }

    fn refresh(&mut self, force: bool) {
        let cfg = self.a.config();
        let mut f = self.frame.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if self.moving && !f.as_ref().is_some_and(|f| f.show && f.img.is_some()) {
            // No game: drag a stand-in that says how.
            let a = &self.a;
            let sample = self.sample.get_or_insert_with(|| {
                Arc::new(a.message("Drag to place. Enter saves, Esc cancels."))
            });
            f = Some(sample.clone());
        }
        let (game, area, ok) = game_area();
        let area = if ok { area } else { screen_area() };
        let want = ((area.bottom - area.top) as f64 / 1080.0 * cfg.scale).clamp(0.6, 3.0);
        if (want - self.last_scale).abs() > 0.01 {
            self.last_scale = want;
            self.a.set_scale(want);
            self.a.wake();
        }
        let mut visible = f.as_ref().is_some_and(|f| f.show && f.img.is_some())
            && (!self.user_hidden || self.moving);
        if visible && cfg.hide_when_unfocused && !self.moving {
            let fg = unsafe { GetForegroundWindow() };
            let focused =
                game.is_some() && (Some(fg) == game || fg == self.overlay || fg == self.ctl);
            if focused {
                self.unfocused_since = None;
            } else {
                // Another window can take the focus for a moment (a
                // notification, an app's overlay): only hide when it stays.
                let since = *self.unfocused_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= UNFOCUSED_HIDE {
                    visible = false;
                }
            }
        }
        let Some(f) = f.filter(|_| visible) else {
            if self.shown {
                unsafe {
                    let _ = ShowWindow(self.overlay, SW_HIDE);
                }
                self.shown = false;
            }
            return;
        };
        let mut img = f.img.as_ref().unwrap();
        let (x, y) = match self.drag.filter(|_| self.moving) {
            Some(p) => p,
            None => anchor(&cfg, area, img.w as i32, img.h as i32, self.last_scale),
        };
        let edged;
        if self.moving {
            self.drag = Some((x, y));
            edged = outlined(img);
            img = &edged;
        }
        let same = self.cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, &f));
        if force || self.moving || !same || x != self.last_x || y != self.last_y || !self.shown {
            if let Err(e) = self.push(img, x, y) {
                self.a.log(&format!("draw: {e}"));
                return;
            }
            (self.cur, self.last_x, self.last_y) = (Some(f.clone()), x, y);
        }
        if !self.shown {
            unsafe {
                let _ = ShowWindow(self.overlay, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    self.overlay,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            self.shown = true;
        }
    }

    fn push(&mut self, img: &counterbuild::render::Rgba, x: i32, y: i32) -> Result<(), String> {
        if self
            .surf
            .as_ref()
            .is_none_or(|s| s.w != img.w || s.h != img.h)
        {
            self.surf = None;
            self.surf = Some(Dib::new(img.w, img.h)?);
        }
        let surf = self.surf.as_mut().unwrap();
        surf.fill(img, true);
        let pt = POINT { x, y };
        let src = POINT::default();
        let sz = SIZE {
            cx: img.w as i32,
            cy: img.h as i32,
        };
        let bf = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let screen = GetDC(None);
            let r = UpdateLayeredWindow(
                self.overlay,
                Some(screen),
                Some(&pt),
                Some(&sz),
                Some(surf.dc),
                Some(&src),
                windows::Win32::Foundation::COLORREF(0),
                Some(&bf),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen);
            r.map_err(|e| format!("UpdateLayeredWindow: {e}"))
        }
    }

    fn tray_data(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.ctl,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        copy_wide(
            &mut nid.szTip,
            &format!("Counterbuild ({} to show/hide)", self.a.config().hotkey),
        );
        nid
    }

    fn add_tray(&self) {
        let nid = self.tray_data();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    fn remove_tray(&self) {
        let nid = self.tray_data();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn balloon(&self, title: &str, text: &str) {
        let mut nid = self.tray_data();
        nid.uFlags |= NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, text);
        nid.dwInfoFlags = NIIF_INFO;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn register_hotkey(&mut self) {
        let hk = self.a.config().hotkey;
        if hk == self.hotkey {
            return;
        }
        unsafe {
            let _ = UnregisterHotKey(Some(self.ctl), 1);
        }
        self.hotkey = hk.clone();
        let Some((mods, vk)) = parse_hotkey(&hk) else {
            self.a.log(&format!(
                "hotkey \"{hk}\" not understood; use something like Ctrl+Shift+B or F8"
            ));
            return;
        };
        if let Err(e) = unsafe { RegisterHotKey(Some(self.ctl), 1, mods | MOD_NOREPEAT, vk) } {
            self.a.log(&format!("hotkey \"{hk}\" unavailable: {e}"));
        }
    }

    fn command(&mut self, cmd: usize) {
        let a = self.a.clone();
        match cmd {
            CMD_TOGGLE => self.user_hidden = !self.user_hidden,
            c if (CMD_POS_BASE..CMD_POS_BASE + POSITIONS.len()).contains(&c) => {
                a.with_config(|cfg| cfg.position = POSITIONS[c - CMD_POS_BASE].into());
            }
            c if (CMD_SIZE_BASE..CMD_SIZE_BASE + SIZES.len()).contains(&c) => {
                a.with_config(|cfg| cfg.scale = SIZES[c - CMD_SIZE_BASE].1);
            }
            CMD_UNFOCUSED => a.with_config(|c| c.hide_when_unfocused = !c.hide_when_unfocused),
            CMD_META => a.with_config(|c| {
                c.meta_source = if c.meta_source == "off" {
                    "opgg"
                } else {
                    "off"
                }
                .into()
            }),
            CMD_AUGMENTS => a.with_config(|c| {
                c.augments = if c.augments == "off" { "auto" } else { "off" }.into()
            }),
            CMD_STARTUP => {
                let r = if !reg_get_run(RUN_NAME).is_empty() {
                    reg_set_run(RUN_NAME, "")
                } else {
                    match std::env::current_exe() {
                        Ok(exe) => reg_set_run(RUN_NAME, &format!("\"{}\"", exe.display())),
                        Err(e) => Err(e.to_string()),
                    }
                };
                if let Err(e) = r {
                    a.log(&format!("startup setting: {e}"));
                }
            }
            CMD_SETTINGS => {
                let path = format!("\"{}\"", a.config().path().display());
                shell_open("notepad.exe", Some(&path));
            }
            CMD_FOLDER => shell_open(&self.dir.display().to_string(), None),
            CMD_MOVE if self.moving => {
                self.end_move(true);
                return;
            }
            CMD_MOVE => {
                self.start_move();
                return;
            }
            c if (CMD_AUG_BASE..CMD_EXIT).contains(&c) => {
                let (i, j) = (
                    (c - CMD_AUG_BASE) / AUG_STRIDE,
                    (c - CMD_AUG_BASE) % AUG_STRIDE,
                );
                let card = a.my_augments().get(i).and_then(|p| p.offer.get(j).cloned());
                match card {
                    Some(n) => a.set_my_augment(i, Some(&n)),
                    None if j == AUG_FORGET => a.set_my_augment(i, None),
                    None => return,
                }
            }
            CMD_EXIT => {
                self.exit();
                return;
            }
            _ => return,
        }
        // Recompute scale from the new size setting right away.
        self.last_scale = 0.0;
        self.refresh(true);
    }

    fn exit(&mut self) {
        self.a.stop();
        self.remove_tray();
        unsafe {
            let _ = UnregisterHotKey(Some(self.ctl), 1);
            let _ = ShowWindow(self.overlay, SW_HIDE);
        }
        self.a.hist.save();
        // Give the poll loop a moment to finish its current request.
        std::thread::sleep(Duration::from_millis(50));
        unsafe { PostQuitMessage(0) };
    }
}

fn shell_open(file: &str, params: Option<&str>) {
    let (op, f) = (wide("open"), wide(file));
    let p = params.map(wide);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(f.as_ptr()),
            p.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Shows the tray menu and runs the chosen command. The menu runs its own
/// message loop, so the UI is not held while it is open.
fn show_menu() {
    let Some((ctl, cfg, hidden, picks, moving)) = with_ui(|u| {
        (
            u.ctl,
            u.a.config(),
            u.user_hidden,
            u.a.my_augments(),
            u.moving,
        )
    }) else {
        return;
    };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |m: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
            let t = wide(text);
            let _ = AppendMenuW(m, flags, id, PCWSTR(t.as_ptr()));
        };
        let check = |b: bool| if b { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
        add(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            &format!("Counterbuild {}", counterbuild::VERSION),
        );
        add(menu, MF_SEPARATOR, 0, "");
        let label = if hidden {
            "Show overlay"
        } else {
            "Hide overlay"
        };
        add(
            menu,
            MF_STRING,
            CMD_TOGGLE,
            &format!("{label}\t{}", cfg.hotkey),
        );
        if let Ok(pos) = CreatePopupMenu() {
            for (i, p) in POSITIONS.iter().enumerate() {
                add(
                    pos,
                    MF_STRING | check(*p == cfg.position),
                    CMD_POS_BASE + i,
                    position_label(p),
                );
            }
            if cfg.position == CUSTOM {
                add(
                    pos,
                    MF_STRING | MF_CHECKED | MF_GRAYED,
                    0,
                    "Where you dragged it",
                );
            }
            add(menu, MF_POPUP, pos.0 as usize, "Position");
        }
        let label = if moving {
            "Save position\tEnter"
        } else {
            "Move overlay..."
        };
        add(menu, MF_STRING, CMD_MOVE, label);
        if let Ok(sz) = CreatePopupMenu() {
            for (i, (label, v)) in SIZES.iter().enumerate() {
                add(
                    sz,
                    MF_STRING | check((v - cfg.scale).abs() < 0.01),
                    CMD_SIZE_BASE + i,
                    label,
                );
            }
            add(menu, MF_POPUP, sz.0 as usize, "Size");
        }
        add(
            menu,
            MF_STRING | check(cfg.hide_when_unfocused),
            CMD_UNFOCUSED,
            "Only show while the game is focused",
        );
        add(
            menu,
            MF_STRING | check(cfg.meta_source != "off"),
            CMD_META,
            "Use OP.GG builds",
        );
        add(
            menu,
            MF_STRING | check(cfg.augments != "off"),
            CMD_AUGMENTS,
            "Rate augment cards (ARAM Mayhem)",
        );
        if !picks.is_empty() {
            if let Ok(sub) = CreatePopupMenu() {
                // Which card you took is guessed from the cursor: fix it here.
                for (i, p) in picks.iter().enumerate() {
                    let Ok(m) = CreatePopupMenu() else { continue };
                    for (j, n) in p.offer.iter().enumerate().take(AUG_FORGET) {
                        add(
                            m,
                            MF_STRING | check(*n == p.name),
                            CMD_AUG_BASE + i * AUG_STRIDE + j,
                            n,
                        );
                    }
                    add(m, MF_SEPARATOR, 0, "");
                    add(
                        m,
                        MF_STRING,
                        CMD_AUG_BASE + i * AUG_STRIDE + AUG_FORGET,
                        "Forget",
                    );
                    let name = if p.name.is_empty() { "?" } else { &p.name };
                    add(sub, MF_POPUP, m.0 as usize, &format!("{}. {name}", i + 1));
                }
                add(menu, MF_POPUP, sub.0 as usize, "Augments taken this game");
            }
        }
        add(
            menu,
            MF_STRING | check(!reg_get_run(RUN_NAME).is_empty()),
            CMD_STARTUP,
            "Start with Windows",
        );
        add(menu, MF_SEPARATOR, 0, "");
        add(menu, MF_STRING, CMD_SETTINGS, "Edit settings...");
        add(menu, MF_STRING, CMD_FOLDER, "Open data folder");
        add(menu, MF_SEPARATOR, 0, "");
        add(menu, MF_STRING, CMD_EXIT, "Exit");

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(ctl);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            None,
            ctl,
            None,
        );
        let _ = PostMessageW(Some(ctl), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        with_ui(|u| u.command(cmd.0 as usize));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dragged panel goes to the same share of any game window, kept
    /// inside it; the presets are unchanged.
    #[test]
    fn anchor_custom() {
        let mut cfg = Config::default();
        (cfg.position, cfg.custom_x, cfg.custom_y) = (CUSTOM.into(), 0.5, 0.25);
        let area = |w, h| RECT {
            left: 100,
            top: 50,
            right: 100 + w,
            bottom: 50 + h,
        };
        assert_eq!(anchor(&cfg, area(1920, 1080), 300, 400, 1.0), (1060, 320));
        assert_eq!(anchor(&cfg, area(2560, 1440), 300, 400, 1.0), (1380, 410));
        let mut edge = cfg.clone();
        (edge.custom_x, edge.custom_y) = (0.95, 0.9);
        assert_eq!(anchor(&edge, area(1920, 1080), 300, 400, 1.0), (1720, 730));
        let right = Config::default();
        assert_eq!(anchor(&right, area(1920, 1080), 300, 400, 1.0), (1704, 309));
    }

    #[test]
    fn outline_is_dashed() {
        let img = counterbuild::render::Rgba::new(20, 10);
        let o = outlined(&img);
        let px = |x: usize, y: usize| o.pix[(y * 20 + x) * 4 + 3];
        assert_eq!((px(0, 0), px(7, 0), px(13, 1), px(5, 5)), (255, 0, 255, 0));
    }
}

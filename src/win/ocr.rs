//! Reading the augment cards: capture the middle of the game window with GDI
//! and read it with the OCR engine built into Windows 10/11
//! (Windows.Media.Ocr). Nothing is saved or sent anywhere.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowRect, IsWindowVisible,
    SM_SWAPBUTTON,
};
use windows_future::AsyncStatus;

use counterbuild::app::{
    BoardReader, OcrLine, OcrWord, ScreenReader, PANEL_H, PANEL_W, PANEL_X, PANEL_Y,
};
use counterbuild::render::Rgba;

use super::sys::{at_full_speed, game_area, Dib};

/// Our overlay window, so its own text is masked out of captures.
pub static OVERLAY: AtomicIsize = AtomicIsize::new(0);

struct RawWord {
    text: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Req {
    /// BGRA, top-down, w*4 bytes per row.
    pix: Vec<u8>,
    w: u32,
    h: u32,
    out: mpsc::Sender<Result<Vec<Vec<RawWord>>, String>>,
}

/// Runs all WinRT calls on one thread.
struct Engine {
    reqs: Mutex<Option<mpsc::Sender<Req>>>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// False when Windows has no English text recognition.
    english: bool,
}

impl Engine {
    fn start() -> Result<Engine, String> {
        let (tx, rx) = mpsc::channel::<Req>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            // Multithreaded; "already initialized" is fine too.
            let inited = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
            let run = || {
                let eng = match std::panic::catch_unwind(create) {
                    Ok(Ok((eng, english))) => {
                        let _ = ready_tx.send(Ok(english));
                        eng
                    }
                    Ok(Err(e)) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                    Err(_) => {
                        let _ = ready_tx.send(Err("OCR setup crashed".into()));
                        return;
                    }
                };
                for r in rx {
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        recognize(&eng, &r.pix, r.w, r.h)
                    }))
                    .unwrap_or_else(|_| Err("OCR crashed".into()));
                    let _ = r.out.send(res);
                }
            };
            run();
            // Every WinRT object is released by now.
            if inited {
                unsafe { RoUninitialize() };
            }
        });
        let english = match ready_rx.recv() {
            Ok(r) => r,
            Err(_) => Err("OCR setup failed".to_string()),
        };
        let english = match english {
            Ok(e) => e,
            Err(e) => {
                let _ = worker.join();
                return Err(e);
            }
        };
        Ok(Engine {
            reqs: Mutex::new(Some(tx)),
            worker: Some(worker),
            english,
        })
    }

    fn read(&self, pix: Vec<u8>, w: u32, h: u32) -> Result<Vec<Vec<RawWord>>, String> {
        let (tx, rx) = mpsc::channel();
        self.reqs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .ok_or("OCR stopped")?
            .send(Req { pix, w, h, out: tx })
            .map_err(|_| "OCR stopped")?;
        rx.recv().map_err(|_| "OCR stopped".to_string())?
    }
}

/// Stops the OCR thread and waits for it to release the engine. A thread
/// still tearing down WinRT objects while the process exits crashes it
/// (the test binary died with an access violation after the OCR tests).
impl Drop for Engine {
    fn drop(&mut self) {
        self.reqs.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// An English OCR engine when the English language pack is installed (augment
/// names are English), else one for the user's languages.
fn create() -> Result<(OcrEngine, bool), String> {
    for tag in ["en-US", "en-GB", "en"] {
        let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) else {
            continue;
        };
        if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
            if let Ok(eng) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok((eng, true));
            }
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages()
        .map(|e| (e, false))
        .map_err(|_| "no text recognition language is installed in Windows".to_string())
}

fn recognize(eng: &OcrEngine, pix: &[u8], w: u32, h: u32) -> Result<Vec<Vec<RawWord>>, String> {
    fn e(what: &'static str) -> impl Fn(windows::core::Error) -> String {
        move |err| format!("{what}: {err}")
    }
    let buf = CryptographicBuffer::CreateFromByteArray(pix).map_err(e("buffer"))?;
    let bmp =
        SoftwareBitmap::CreateCopyFromBuffer(&buf, BitmapPixelFormat::Bgra8, w as i32, h as i32)
            .map_err(e("SoftwareBitmap"))?;
    let op = eng.RecognizeAsync(&bmp).map_err(e("RecognizeAsync"))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match op.Status().map_err(e("OCR status"))? {
            AsyncStatus::Completed => break,
            AsyncStatus::Started => {}
            s => return Err(format!("OCR failed (status {})", s.0)),
        }
        if Instant::now() > deadline {
            let _ = op.Cancel();
            return Err("OCR timed out".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let res = op.GetResults().map_err(e("OCR results"))?;
    // Word positions are given as if the image had been turned so the text is
    // level; OCR sometimes sees a small tilt in level text, so turn them
    // back, or words on one line get different heights across the screen.
    let angle = res
        .TextAngle()
        .ok()
        .and_then(|r| r.Value().ok())
        .unwrap_or(0.0);
    let mut out = Vec::new();
    for line in res.Lines().map_err(e("lines"))? {
        let Ok(words) = line.Words() else { continue };
        let mut ws = Vec::new();
        for word in words {
            let r = word.BoundingRect().unwrap_or_default();
            let text = word.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
            let (x, y) = unrotate(
                (r.X + r.Width / 2.0) as f64,
                (r.Y + r.Height / 2.0) as f64,
                w as f64,
                h as f64,
                angle,
            );
            ws.push(RawWord {
                text,
                x: x as f32 - r.Width / 2.0,
                y: y as f32 - r.Height / 2.0,
                w: r.Width,
                h: r.Height,
            });
        }
        out.push(ws);
    }
    Ok(out)
}

/// Turns a point given for the image turned by angle degrees (OCR's
/// TextAngle) back to the image as captured, around the image center.
fn unrotate(x: f64, y: f64, w: f64, h: f64, angle: f64) -> (f64, f64) {
    if angle == 0.0 {
        return (x, y);
    }
    let (s, c) = (angle * std::f64::consts::PI / 180.0).sin_cos();
    let (dx, dy) = (x - w / 2.0, y - h / 2.0);
    (w / 2.0 + dx * c - dy * s, h / 2.0 + dx * s + dy * c)
}

/// Copies a screen rectangle as BGRA. It can include the overlay itself, see
/// mask_overlay.
fn capture_screen(x: i32, y: i32, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut d = Dib::new(w, h)?;
    unsafe {
        let screen = GetDC(None);
        let r = BitBlt(d.dc, 0, 0, w as i32, h as i32, Some(screen), x, y, SRCCOPY);
        ReleaseDC(None, screen);
        r.map_err(|e| format!("BitBlt: {e}"))?;
    }
    let mut pix = d.pixels().to_vec();
    for p in pix.chunks_exact_mut(4) {
        p[3] = 255;
    }
    Ok(pix)
}

/// Blacks out our own panel in a capture of the screen rectangle starting at
/// (x, y), so its augment names are never read back as cards.
fn mask_overlay(pix: &mut [u8], x: i32, y: i32, w: u32, h: u32) {
    let ov = OVERLAY.load(Ordering::Relaxed);
    if ov == 0 {
        return;
    }
    let ov = HWND(ov as *mut _);
    let mut r = RECT::default();
    unsafe {
        if !IsWindowVisible(ov).as_bool() || GetWindowRect(ov, &mut r).is_err() {
            return;
        }
    }
    let (x0, y0) = ((r.left - x).max(0) as usize, (r.top - y).max(0) as usize);
    let (x1, y1) = (
        (r.right - x).min(w as i32).max(0) as usize,
        (r.bottom - y).min(h as i32).max(0) as usize,
    );
    for yy in y0..y1 {
        let row = &mut pix[yy * w as usize * 4..(yy + 1) * w as usize * 4];
        for xx in x0..x1 {
            row[xx * 4..xx * 4 + 3].fill(0);
        }
    }
}

/// The part of the game window the card titles are in: the middle 76% of the
/// width, from 28% to 54% of the height (the titles sit at about 41%).
/// Reading only this strip roughly halves the OCR work.
fn title_strip(left: i32, top: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    (
        left + w * 12 / 100,
        top + h * 28 / 100,
        w * 76 / 100,
        h * 26 / 100,
    )
}

/// The cursor as fractions of the strip read for the card titles, and whether
/// the (primary) button is down, while the game is in front, so the app can
/// tell which card you take.
pub fn pointer() -> Option<(f64, f64, bool)> {
    let (game, area, ok) = game_area();
    if !ok || game != Some(unsafe { GetForegroundWindow() }) {
        return None;
    }
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok()?;
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    let (x, y, w, h) = title_strip(area.left, area.top, aw, ah);
    let vk = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON
    } else {
        VK_LBUTTON
    };
    let down = unsafe { GetAsyncKeyState(vk.0 as i32) } < 0;
    Some((
        (pt.x - x) as f64 / w as f64,
        (pt.y - y) as f64 / h as f64,
        down,
    ))
}

/// Scales a BGRA capture by f with a bilinear filter, so screens taller than
/// 1080p cost no more to read than 1080p. The text stays as big as on a 1080p
/// screen, which OCR reads reliably (smaller than that, short names get misread).
fn downscale(pix: Vec<u8>, w: u32, h: u32, f: f64) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w as f64 * f) as u32, (h as f64 * f) as u32);
    if nw < 1 || nh < 1 {
        return (pix, w, h);
    }
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    let (sx, sy) = (w as f64 / nw as f64, h as f64 / nh as f64);
    for y in 0..nh as usize {
        let fy = ((y as f64 + 0.5) * sy - 0.5).max(0.0);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h as usize - 1);
        for x in 0..nw as usize {
            let fx = ((x as f64 + 0.5) * sx - 0.5).max(0.0);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w as usize - 1);
            let px = |xx: usize, yy: usize, c: usize| pix[(yy * w as usize + xx) * 4 + c] as f64;
            for c in 0..4 {
                let top = px(x0, y0, c) * (1.0 - tx) + px(x1, y0, c) * tx;
                let bot = px(x0, y1, c) * (1.0 - tx) + px(x1, y1, c) * tx;
                out[(y * nw as usize + x) * 4 + c] = (top * (1.0 - ty) + bot * ty).round() as u8;
            }
        }
    }
    (out, nw, nh)
}

/// Captures both sides of the Tab scoreboard, where the augment icons are,
/// while the game is the foreground window, scaled to 1080p. A couple of
/// small strips, so it costs next to nothing when the scoreboard is closed.
pub fn board_reader() -> BoardReader {
    Arc::new(|| {
        let (game, area, ok) = game_area();
        if !ok || game != Some(unsafe { GetForegroundWindow() }) {
            return Ok(None);
        }
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let s = ah as f64 / 1080.0;
        let side = |px: f64| -> Result<Rgba, String> {
            let x = area.left + aw / 2 + (px * s).round() as i32;
            let y = area.top + (PANEL_Y * s).round() as i32;
            let (w, h) = ((PANEL_W * s).round() as u32, (PANEL_H * s).round() as u32);
            let mut pix = capture_screen(x, y, w, h)?;
            mask_overlay(&mut pix, x, y, w, h);
            let (pix, w, h) = if (s - 1.0).abs() > 0.01 {
                downscale(pix, w, h, 1.0 / s)
            } else {
                (pix, w, h)
            };
            // BGRA to RGBA.
            let pix = pix
                .chunks_exact(4)
                .flat_map(|p| [p[2], p[1], p[0], 255])
                .collect();
            Ok(Rgba { w, h, pix })
        };
        Ok(Some([side(PANEL_X[0])?, side(PANEL_X[1])?]))
    })
}

/// Converts OCR output to resolution-independent lines.
fn to_lines(raw: Vec<Vec<RawWord>>, w: u32, h: u32) -> Vec<OcrLine> {
    let (w, h) = (w as f64, h as f64);
    raw.into_iter()
        .map(|l| {
            l.into_iter()
                .map(|wd| OcrWord {
                    text: wd.text,
                    x: wd.x as f64 / w,
                    w: wd.w as f64 / w,
                    y: (wd.y + wd.h / 2.0) as f64 / h,
                    h: wd.h as f64 / h,
                })
                .collect()
        })
        .collect()
}

/// Reads the middle of the game window, where the augment cards are, while the
/// game is the foreground window. The OCR engine starts on the first read, so
/// it costs nothing unless you play ARAM Mayhem.
pub fn augment_reader(log: Arc<dyn Fn(&str) + Send + Sync>) -> ScreenReader {
    let engine: Arc<OnceLock<Result<Engine, String>>> = Arc::new(OnceLock::new());
    Arc::new(move || {
        let (game, area, ok) = game_area();
        if !ok {
            return Ok(None);
        }
        if game != Some(unsafe { GetForegroundWindow() }) {
            return Ok(None);
        }
        let eng = engine.get_or_init(|| {
            let e = at_full_speed(Engine::start);
            if e.as_ref().is_ok_and(|e| !e.english) {
                log("augment cards: Windows has no English text recognition, so card names may not be read. \
                     Add English in Settings, Time & language, Language & region.");
            }
            e
        });
        let eng = eng.as_ref().map_err(|e| e.clone())?;
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let (x, y, w, h) = title_strip(area.left, area.top, aw, ah);
        let (w, h) = (w as u32, h as u32);
        let mut pix = capture_screen(x, y, w, h)?;
        mask_overlay(&mut pix, x, y, w, h);
        let (pix, w, h) = if ah > 1100 {
            downscale(pix, w, h, 1080.0 / ah as f64)
        } else {
            (pix, w, h)
        };
        let raw = at_full_speed(|| eng.read(pix, w, h))?;
        Ok(Some(to_lines(raw, w, h)))
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
    use counterbuild::app::rate_cards;
    use counterbuild::meta::{merge_augments, Augment};
    use counterbuild::render::Rgba;

    use super::*;

    /// An RGBA canvas filled with one color, as BGRA for the OCR engine.
    fn bgra(img: &Rgba) -> Vec<u8> {
        img.pix
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect()
    }

    fn canvas(w: u32, h: u32, c: [u8; 3]) -> Rgba {
        let mut img = Rgba::new(w, h);
        for p in img.pix.chunks_exact_mut(4) {
            p.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        img
    }

    /// Draws three augment titles the way the cards show them (light text on
    /// a dark background, spread across the screen) and reads them back with
    /// the Windows OCR engine.
    #[test]
    fn windows_ocr() {
        let eng = match Engine::start() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("SKIP: Windows OCR not available: {e}");
                return;
            }
        };
        let font = FontRef::try_from_slice(include_bytes!("../render/fonts/Go-Bold.ttf")).unwrap();
        let scale = PxScale::from(22.0 * font.height_unscaled() / font.units_per_em().unwrap());
        let (w, h) = (1400u32, 300u32);
        let mut img = canvas(w, h, [18, 20, 30]);
        for (i, s) in ["Hand of Baron", "King Me", "Stats on Stats on Stats!"]
            .iter()
            .enumerate()
        {
            let mut x = 80.0 + i as f32 * 450.0;
            for ch in s.chars() {
                let id = font.glyph_id(ch);
                if let Some(g) =
                    font.outline_glyph(id.with_scale_and_position(scale, point(x, 140.0)))
                {
                    let b = g.px_bounds();
                    g.draw(|gx, gy, c| {
                        let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                        let o = ((py as u32 * w + px as u32) * 4) as usize;
                        for (k, v) in [240u8, 225, 190].iter().enumerate() {
                            let d = img.pix[o + k] as f32;
                            img.pix[o + k] = (d + (*v as f32 - d) * c) as u8;
                        }
                    });
                }
                x += font.as_scaled(scale).h_advance(id).round();
            }
        }
        let pix = bgra(&img);
        let lines = eng.read(pix.clone(), w, h).unwrap();
        let got: Vec<&str> = lines.iter().flatten().map(|wd| wd.text.as_str()).collect();
        for wd in lines.iter().flatten() {
            assert!(
                wd.x >= 0.0 && wd.x <= w as f32,
                "word {:?} has bad x {}",
                wd.text,
                wd.x
            );
        }
        eprintln!("OCR words: {got:?}");
        for want in ["Hand", "Baron", "King", "Stats"] {
            assert!(
                got.iter().any(|s| *s == want || *s == format!("{want}!")),
                "OCR did not read {want:?} in {got:?}"
            );
        }
        // A second call reuses the engine.
        eng.read(pix, w, h).expect("second read");
    }

    /// Reads the titles of a real ARAM Mayhem augment choice (cropped from a
    /// 1920x1080 game screenshot) and rates them. OP.GG's list for that
    /// champion had only Upgrade Zhonya's (tier 4); the other two are in its
    /// top tiers, which the list leaves out.
    #[test]
    fn real_mayhem_cards() {
        let eng = match Engine::start() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("SKIP: Windows OCR not available: {e}");
                return;
            }
        };
        let src = Rgba::from_png(include_bytes!("../../testdata/mayhem_cards.png")).unwrap();
        // Put the strip back at its place in a 1920-wide capture of the middle of the screen.
        let (w, h) = (1460u32, 200u32);
        let mut img = canvas(w, h, [10, 20, 25]);
        let (ox, oy) = (430 - 230, 70);
        for y in 0..src.h.min(h - oy) {
            for x in 0..src.w.min(w - ox) {
                let s = ((y * src.w + x) * 4) as usize;
                let d = (((y + oy) * w + x + ox) * 4) as usize;
                img.pix[d..d + 4].copy_from_slice(&src.pix[s..s + 4]);
            }
        }
        let raw = eng.read(bgra(&img), w, h).unwrap();
        let names: BTreeMap<i32, String> = [
            (1318, "Upgrade Zhonya's"),
            (1037, "First-Aid Kit"),
            (1205, "ADAPt"),
            (2138, "Adaptive Ward"),
            (1404, "Stats!"),
        ]
        .map(|(k, v)| (k, v.to_string()))
        .into();
        let stats = [
            Augment {
                id: 1318,
                name: "Upgrade Zhonya's".into(),
                known: true,
                tier: 4,
                score: 82.46,
                pop: 0.15,
                ..Default::default()
            },
            Augment {
                id: 1404,
                name: "Stats!".into(),
                known: true,
                tier: 4,
                score: 76.0,
                pop: 0.1,
                ..Default::default()
            },
        ];
        let cards =
            rate_cards(&to_lines(raw, w, h), &merge_augments(&stats, &names)).unwrap_or_default();
        eprintln!("{cards:?}");
        let names: Vec<&str> = cards.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["Upgrade Zhonya's", "First-Aid Kit", "ADAPt"],
            "expected the three cards left to right"
        );
        // With only the data feed (tiers 3 to 5): Upgrade Zhonya's is tier 4,
        // so reroll it; First-Aid Kit and ADAPt aren't in the feed, so they
        // are S to B.
        let v: Vec<&str> = cards.iter().map(|c| c.verdict.as_str()).collect();
        assert!(
            v == ["Reroll", "Even", "Even"] && cards[1].top,
            "expected Reroll, then two S to B cards, got {cards:?}"
        );
    }

    /// The choice from the Lux game where the panel kept showing the build:
    /// three prismatic cards, the middle one hovered and glowing. The strip
    /// read for titles, from a 1456x819 screenshot scaled back to 1080p.
    #[test]
    fn real_lux_cards() {
        let eng = match Engine::start() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("SKIP: Windows OCR not available: {e}");
                return;
            }
        };
        let img = Rgba::from_png(include_bytes!("../../testdata/mayhem_cards_lux.png")).unwrap();
        let raw = eng.read(bgra(&img), img.w, img.h).unwrap();
        let lines = to_lines(raw, img.w, img.h);
        let text: Vec<String> = lines
            .iter()
            .map(|l| {
                l.iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        eprintln!("OCR: {text:?}");
        let names: BTreeMap<i32, String> = [
            (1018, "Courage of the Colossus"),
            (1030, "Eureka"),
            (1095, "Windspeaker's Blessing"),
            (1001, "Titan's Resolve"),
            (1205, "ADAPt"),
        ]
        .map(|(k, v)| (k, v.to_string()))
        .into();
        let cards = rate_cards(&lines, &merge_augments(&[], &names)).unwrap_or_default();
        let got: Vec<&str> = cards.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            got,
            [
                "Courage of the Colossus",
                "Eureka",
                "Windspeaker's Blessing"
            ]
        );
    }

    /// The strip read for card titles covers where they are (41% of the
    /// height at 1080p), and shrinking a 1440p capture to 1080p keeps the
    /// right size.
    #[test]
    fn title_strip_and_downscale() {
        let (x, y, w, h) = title_strip(0, 0, 1920, 1080);
        assert!(
            !(y > 444 - 40 || y + h < 444 + 40 || x > 432 || x + w < 1488),
            "strip {x},{y} {w}x{h} misses the card titles"
        );
        let (_, nw, nh) = downscale(vec![0; 1946 * 374 * 4], 1946, 374, 1080.0 / 1440.0);
        assert_eq!((nw, nh), (1459, 280));
        let (x, y) = unrotate(150.0, 50.0, 200.0, 100.0, 90.0);
        assert!((x - 100.0).abs() < 1e-9 && (y - 100.0).abs() < 1e-9);
    }
}

//! Small Win32 helpers: strings, bitmaps, icons, the registry and windows.

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, FindWindowW, GetClientRect, GetSystemMetrics, IsIconic, MessageBoxW,
    SetProcessDPIAware, HICON, ICONINFO, MESSAGEBOX_STYLE, SM_CXSCREEN, SM_CYSCREEN,
};

use counterbuild::render::Rgba;

/// A NUL-terminated UTF-16 copy of s.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copies s into a fixed-size UTF-16 field, cut to fit and NUL-terminated.
pub fn copy_wide(dst: &mut [u16], s: &str) {
    let src: Vec<u16> = s.encode_utf16().collect();
    let n = src.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&src[..n]);
    dst[n] = 0;
}

/// Calls f with s as a PCWSTR.
pub fn with_wide<T>(s: &str, f: impl FnOnce(PCWSTR) -> T) -> T {
    let w = wide(s);
    f(PCWSTR(w.as_ptr()))
}

pub fn message_box(title: &str, text: &str, style: MESSAGEBOX_STYLE) {
    let (t, x) = (wide(title), wide(text));
    unsafe {
        MessageBoxW(None, PCWSTR(x.as_ptr()), PCWSTR(t.as_ptr()), style);
    }
}

/// The local time for log lines, "2026/11/22 18:05:09".
pub fn local_clock() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// Runs Counterbuild below normal priority, so whenever the game needs the
/// CPU it gets it first, and asks Windows to run it in efficiency mode
/// (EcoQoS): lower clock speeds or efficient cores, which on a laptop leaves
/// more of the shared power and heat budget to the game.
pub fn yield_to_game() {
    set_background(true);
}

/// Runs f at normal priority and full speed, then yields to the game again.
/// Windows' text recognition starves below normal priority while the game
/// keeps every core busy: a read that takes 15 ms took 5 to 15 seconds and
/// timed out.
pub fn at_full_speed<T>(f: impl FnOnce() -> T) -> T {
    set_background(false);
    let r = f();
    set_background(true);
    r
}

fn set_background(on: bool) {
    unsafe {
        let me = GetCurrentProcess();
        let class = if on {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        let _ = SetPriorityClass(me, class);
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if on {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };
        // Ignored before Windows 10 1709.
        let _ = SetProcessInformation(
            me,
            ProcessPowerThrottling,
            &state as *const _ as *const c_void,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

pub fn set_dpi_aware() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDPIAware();
        }
    }
}

/// A 32-bit top-down DIB section selected into a memory DC.
pub struct Dib {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: u32,
    pub h: u32,
    selected: bool,
}

impl Dib {
    pub fn new(w: u32, h: u32) -> Result<Dib, String> {
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            if dc.is_invalid() {
                return Err("CreateCompatibleDC failed".into());
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => b,
                _ => {
                    let _ = DeleteDC(dc);
                    return Err("CreateDIBSection failed".into());
                }
            };
            let old = SelectObject(dc, bmp.into());
            Ok(Dib {
                dc,
                bmp,
                old,
                bits: bits as *mut u8,
                w,
                h,
                selected: true,
            })
        }
    }

    pub fn pixels(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w as usize * self.h as usize * 4) }
    }

    /// Copies a premultiplied RGBA image into the DIB as BGRA, straightening
    /// the alpha unless premultiplied is wanted.
    pub fn fill(&mut self, img: &Rgba, premultiplied: bool) {
        let n = self.w as usize * self.h as usize * 4;
        let dst = self.pixels();
        for (d, s) in dst.chunks_exact_mut(4).zip(img.pix[..n].chunks_exact(4)) {
            let (mut r, mut g, mut b, a) = (s[0], s[1], s[2], s[3]);
            if !premultiplied && a != 0 && a != 255 {
                let un = |c: u8| (c as u16 * 255 / a as u16).min(255) as u8;
                (r, g, b) = (un(r), un(g), un(b));
            }
            d.copy_from_slice(&[b, g, r, a]);
        }
    }

    /// Hands the bitmap over (for an icon) and frees the DC.
    fn into_bitmap(mut self) -> HBITMAP {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
        }
        self.selected = false;
        let b = self.bmp;
        std::mem::forget(self);
        b
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if self.selected {
                SelectObject(self.dc, self.old);
            }
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// An HICON from an RGBA image.
pub fn make_icon(img: &Rgba) -> HICON {
    let Ok(mut d) = Dib::new(img.w, img.h) else {
        return HICON::default();
    };
    d.fill(img, false);
    let color = d.into_bitmap();
    unsafe {
        let mask = CreateBitmap(img.w as i32, img.h as i32, 1, 1, None);
        let ii = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn open_run(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Option<HKEY> {
    let mut k = HKEY::default();
    let r = with_wide(RUN_KEY, |p| unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, p, None, access, &mut k)
    });
    r.is_ok().then_some(k)
}

/// Sets (or with an empty value, removes) a program that starts with Windows.
pub fn reg_set_run(name: &str, value: &str) -> Result<(), String> {
    let k = open_run(KEY_SET_VALUE).ok_or("can't open the Run key")?;
    let n = wide(name);
    let r = unsafe {
        if value.is_empty() {
            let r = RegDeleteValueW(k, PCWSTR(n.as_ptr()));
            if r.0 == 2 {
                windows::Win32::Foundation::ERROR_SUCCESS
            } else {
                r
            }
        } else {
            let data: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
            RegSetValueExW(k, PCWSTR(n.as_ptr()), None, REG_SZ, Some(&data))
        }
    };
    unsafe {
        let _ = RegCloseKey(k);
    }
    r.ok().map_err(|e| e.to_string())
}

/// The command a program starts with Windows with, or "".
pub fn reg_get_run(name: &str) -> String {
    let Some(k) = open_run(KEY_QUERY_VALUE) else {
        return String::new();
    };
    let n = wide(name);
    let mut typ = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let mut out = String::new();
    unsafe {
        if RegQueryValueExW(
            k,
            PCWSTR(n.as_ptr()),
            None,
            Some(&mut typ),
            None,
            Some(&mut size),
        )
        .is_ok()
            && size > 0
        {
            let mut buf = vec![0u16; size as usize / 2 + 1];
            if RegQueryValueExW(
                k,
                PCWSTR(n.as_ptr()),
                None,
                Some(&mut typ),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut size),
            )
            .is_ok()
            {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                out = String::from_utf16_lossy(&buf[..end]);
            }
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// The League game window and its client rect in screen coordinates. ok is
/// false when there is no usable game window (missing, minimized, tiny).
pub fn game_area() -> (Option<HWND>, RECT, bool) {
    let game = with_wide("RiotWindowClass", |c| unsafe {
        FindWindowW(c, PCWSTR::null())
    });
    let Ok(game) = game else {
        return (None, RECT::default(), false);
    };
    if game.is_invalid() {
        return (None, RECT::default(), false);
    }
    unsafe {
        if IsIconic(game).as_bool() {
            return (Some(game), RECT::default(), false);
        }
        let mut rc = RECT::default();
        if GetClientRect(game, &mut rc).is_err() {
            return (Some(game), RECT::default(), false);
        }
        let mut pt = POINT::default();
        let _ = ClientToScreen(game, &mut pt);
        rc.left += pt.x;
        rc.right += pt.x;
        rc.top += pt.y;
        rc.bottom += pt.y;
        if rc.right - rc.left < 200 || rc.bottom - rc.top < 200 {
            return (Some(game), RECT::default(), false);
        }
        (Some(game), rc, true)
    }
}

pub fn screen_area() -> RECT {
    unsafe {
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        }
    }
}

/// An HWND that can cross threads (as a plain number).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SendHwnd(pub isize);

impl SendHwnd {
    pub fn of(h: HWND) -> SendHwnd {
        SendHwnd(h.0 as isize)
    }
    pub fn get(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }
}

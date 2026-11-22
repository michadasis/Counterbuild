//! The log file: one line per event, with the time.

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

/// Formats the current time for a log line.
pub type Clock = fn() -> String;

/// The current time in UTC, "2026/11/22 18:05:09".
pub fn utc_clock() -> String {
    let (y, mo, d, h, mi, s) =
        crate::timeutil::civil(crate::timeutil::unix(std::time::SystemTime::now()));
    format!("{y:04}/{mo:02}/{d:02} {h:02}:{mi:02}:{s:02}")
}

pub struct Logger {
    out: Mutex<Box<dyn Write + Send>>,
    clock: Clock,
}

impl Logger {
    /// Appends to path, starting over when it grew past 512 KB.
    pub fn open(path: &Path, clock: Clock) -> Logger {
        if std::fs::metadata(path).is_ok_and(|m| m.len() > 512 << 10) {
            let _ = std::fs::remove_file(path);
        }
        let out: Box<dyn Write + Send> = match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            Ok(f) => Box::new(f),
            Err(_) => Box::new(std::io::sink()),
        };
        Logger {
            out: Mutex::new(out),
            clock,
        }
    }

    /// A logger that writes to w (tests, the preview tool).
    pub fn to(w: Box<dyn Write + Send>) -> Logger {
        Logger {
            out: Mutex::new(w),
            clock: utc_clock,
        }
    }

    pub fn print(&self, msg: &str) {
        let mut o = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(o, "{} {}", (self.clock)(), msg);
        let _ = o.flush();
    }
}

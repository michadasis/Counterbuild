//! Counterbuild. On Windows it is the overlay. On Linux and macOS it runs as a
//! preview tool: it polls the Live Client API and writes the overlay to a PNG
//! (League itself only runs on Windows).

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    win::main();
}

#[cfg(not(windows))]
fn main() {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use counterbuild::app::{App, Config, Frame, Logger};

    let mut out = PathBuf::from("overlay.png");
    let mut wait = Duration::from_secs(4);
    let mut dir: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    let usage = || -> ! {
        eprintln!("usage: counterbuild [--out overlay.png] [--wait 4s] [--data DIR]");
        std::process::exit(2)
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" | "-out" => out = args.next().unwrap_or_else(|| usage()).into(),
            "--wait" | "-wait" => {
                let v = args.next().unwrap_or_else(|| usage());
                let secs: f64 = v.trim_end_matches('s').parse().unwrap_or_else(|_| usage());
                wait = Duration::from_secs_f64(secs);
            }
            "--data" | "-data" => dir = Some(args.next().unwrap_or_else(|| usage()).into()),
            _ => usage(),
        }
    }
    let dir = dir.unwrap_or_else(|| {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| {
                    let h = PathBuf::from(h);
                    if cfg!(target_os = "macos") {
                        h.join("Library/Caches")
                    } else {
                        h.join(".cache")
                    }
                })
            });
        cache.unwrap_or_else(|| ".".into()).join("Counterbuild")
    });
    let logger = Arc::new(Logger::to(Box::new(std::io::stderr())));
    let (cfg, err) = Config::load(&dir.join("config.json"));
    if let Some(e) = err {
        logger.print(&format!("config.json: {e} (using defaults)"));
    }
    let fonts = [
        Path::new("/usr/share/fonts/truetype/dejavu"),
        Path::new("/usr/share/fonts/TTF"),
    ];
    let a = App::new(cfg, &dir, &fonts, Some(logger));
    a.data.refresh();
    let deadline = Instant::now() + wait;
    let mut f: Frame;
    loop {
        f = a.step();
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let Some(img) = f.img.filter(|_| f.show) else {
        eprintln!("no game detected (is a match or `cargo run --example mockgame` running?)");
        std::process::exit(1);
    };
    if let Err(e) = std::fs::write(&out, img.to_png()) {
        eprintln!("{}: {e}", out.display());
        std::process::exit(1);
    }
    println!("wrote {}", out.display());
}

//! The debug app (scripts/apk.sh --debug-app, "BandwidthGoblin Debug"): everything the app logs
//! also goes to a file on the phone, with private details taken out first (bg_ui::redact), so a
//! failing link can be followed afterwards: what was shared, the networks there were, which one
//! each connection was tied to, each download's steps and the error it ended with.
//! The file: Android/data/<debug app id>/files/logs/bg-log.txt (2 MB, then one older file).
//! Settings › Android › "Share logs" sends the newest part. The signed app writes no file.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// Built as the debug app.
pub const ON: bool = option_env!("BG_DEBUG_APP").is_some();
const MAX: u64 = 2 * 1024 * 1024;

struct Out {
    path: PathBuf,
    file: std::fs::File,
    size: u64,
}

static FILE: Mutex<Option<Out>> = Mutex::new(None);

struct Both {
    android: android_logger::AndroidLogger,
    level: log::LevelFilter,
}

impl log::Log for Both {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.level
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        // The signed app: the engine's warnings name the post or page ("post <url>: nothing over
        // …"), so only its errors reach logcat. The debug app keeps everything.
        if !ON && r.target().starts_with("bandwidthgoblin_core") && r.level() > log::Level::Error {
            return;
        }
        self.android.log(r);
        // Other crates' chatter (wgpu, winit...) stays in logcat; the file is for the app's own steps.
        let ours = ["bg_", "bandwidthgoblin"].iter().any(|p| r.target().starts_with(p));
        if ON && (ours || r.level() <= log::Level::Warn) {
            write(&format!("{} {:<5} {}: {}", stamp(), r.level(), r.target(), bg_ui::redact::redact(&r.args().to_string())));
        }
    }
    fn flush(&self) {}
}

/// Sets up logging: logcat always, and the file in the debug app.
pub fn init(level: log::LevelFilter, dir: Option<PathBuf>) {
    let config = android_logger::Config::default().with_max_level(level).with_tag("BandwidthGoblin");
    if ON {
        if let Some(dir) = dir.map(|d| d.join("logs")) {
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("bg-log.txt");
            if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                let size = file.metadata().map(|m| m.len()).unwrap_or(0);
                *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Out { path, file, size });
            }
        }
    }
    if log::set_boxed_logger(Box::new(Both { android: android_logger::AndroidLogger::new(config), level })).is_ok() {
        log::set_max_level(level);
    }
}

fn write(line: &str) {
    let mut guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(out) = guard.as_mut() else { return };
    if out.size > MAX {
        // One older file is kept: bg-log.1.txt.
        let old = out.path.with_file_name("bg-log.1.txt");
        let _ = std::fs::rename(&out.path, &old);
        if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&out.path) {
            out.file = file;
            out.size = 0;
        }
    }
    if writeln!(out.file, "{line}").is_ok() {
        out.size += line.len() as u64 + 1;
    }
}

/// The newest `max` bytes of the logs (older file first), for sharing.
pub fn tail(max: usize) -> String {
    let path = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|o| o.path.clone());
    let Some(path) = path else { return String::new() };
    let mut all = std::fs::read(path.with_file_name("bg-log.1.txt")).unwrap_or_default();
    all.extend(std::fs::read(&path).unwrap_or_default());
    let start = all.len().saturating_sub(max);
    // From the start of a line.
    let start = if start == 0 { 0 } else { all[start..].iter().position(|b| *b == b'\n').map_or(start, |n| start + n + 1) };
    String::from_utf8_lossy(&all[start..]).into_owned()
}

/// UTC time of day, to the millisecond.
fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let s = now.as_secs();
    let days = s / 86_400;
    // Days since 1970 → year-month-day (civil from days).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.{:03}Z", s / 3600 % 24, s / 60 % 60, s % 60, now.subsec_millis())
}

/// Debug app: a thread that writes down each download's changes (status, error, networks used,
/// waiting/unanswered) and changes to the engine's networks, every second.
pub fn watch() {
    if !ON {
        return;
    }
    let _ = std::thread::Builder::new().name("bg-log-watch".into()).spawn(|| {
        let mut seen: std::collections::HashMap<u64, String> = Default::default();
        let mut nets_seen = String::new();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let Some(engine) = super::service::engine() else { continue };
            let nets: Vec<String> = engine
                .networks()
                .iter()
                .map(|n| format!("{}[{}{}{}{}]", n.network.label, n.network.id, if n.selected { " used" } else { "" }, if n.stuck { " stuck" } else { "" }, if n.over_limit { " over-limit" } else { "" }))
                .collect();
            let nets = nets.join(", ");
            if nets != nets_seen {
                log::info!(target: "bg_watch", "engine networks: {}", if nets.is_empty() { "none" } else { &nets });
                nets_seen = nets;
            }
            for d in engine.downloads() {
                let by: Vec<String> = d.by_network.iter().filter(|(_, b)| *b > 0).map(|(n, b)| format!("{n}={}", fmt_bytes(*b))).collect();
                let state = format!(
                    "{:?}{}{} · {}/{} · via {}",
                    d.status,
                    if d.waiting { " waiting-for-network" } else { "" },
                    if d.unanswered { " unanswered" } else { "" },
                    fmt_bytes(d.downloaded_bytes),
                    d.total_bytes.map_or("?".to_owned(), fmt_bytes),
                    if by.is_empty() { "-".to_owned() } else { by.join(" ") },
                );
                // Bytes change all the time: written when the rest changes, or every 10 %.
                let key = format!("{:?}{}{}{}", d.status, d.waiting, d.unanswered, d.total_bytes.map_or(0, |t| d.downloaded_bytes * 10 / t.max(1)));
                let id = d.id;
                if seen.get(&id) != Some(&key) {
                    if !seen.contains_key(&id) {
                        log::info!(target: "bg_watch", "download {id}: {} · {}", d.url, d.file_name);
                    }
                    log::info!(target: "bg_watch", "download {id}: {state}");
                    seen.insert(id, key);
                }
            }
        }
    });
}

fn fmt_bytes(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.2} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}

//! Everything the user sets, kept in a plain `key=value` file in the app's data folder.
//!
//! The file is read line by line: a line that doesn't make sense is skipped and the rest kept,
//! and the file is then put aside as `settings.bad` so it can be looked at (one bad value never
//! wipes every setting).

use crate::draw::Icon;
use crate::model::{NetPrefs, NET_ICONS};
use crate::Theme;
use std::path::Path;

/// What happens to a link handed over from another app.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shared {
    #[default]
    Ask,
    JustAdd,
    AddAndTell,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Prefs {
    pub theme: Theme,
    /// Where downloads go; empty means the engine's own choice.
    pub folder: String,
    /// Downloads at once, 1 to 5.
    pub at_once: u32,
    pub shared: Shared,
    /// Hold to cancel without asking first.
    pub cancel_without_asking: bool,
    /// Detailed cards (sizes and time left on every card) or simple ones.
    pub detailed: bool,
    /// Fewer and shorter animations, for older phones.
    pub performance: bool,
    /// 0 Best, 1 1080p, 2 720p, 3 480p.
    pub quality: usize,
    pub av1: bool,
    pub subtitles: bool,
    pub sound_only: bool,
    /// 0 M4A, 1 MP3 320, 2 WAV.
    pub sound: usize,
    /// Share finished torrents back.
    pub seeding: bool,
    /// Torrent files: false asks, true opens them here.
    pub open_torrents: bool,
    pub mobile_data: bool,
    pub notifications: bool,
    pub background: bool,
    /// Downloads pause while the phone's Battery Saver is on, and carry on when it is off.
    pub saver_pause: bool,
    /// How many times Settings has been opened (the Firefox card leads it for the first ten).
    pub settings_opens: u32,
    /// A link has come in from the Firefox extension: it is set up, and no longer offered.
    pub extension_linked: bool,
    pub nets: NetPrefs,
    /// Lines this version doesn't know (from a newer one): kept and written back as they were.
    pub extra: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::Device,
            folder: String::new(),
            at_once: 3,
            shared: Shared::Ask,
            cancel_without_asking: false,
            detailed: true,
            performance: false,
            quality: 0,
            av1: false,
            subtitles: true,
            sound_only: false,
            sound: 0,
            seeding: false,
            open_torrents: true,
            mobile_data: true,
            notifications: true,
            background: true,
            saver_pause: true,
            settings_opens: 0,
            extension_linked: false,
            nets: NetPrefs::default(),
            extra: Vec::new(),
        }
    }
}

pub const QUALITIES: [(&str, Option<u32>); 4] = [
    ("Best", None),
    ("1080p", Some(1080)),
    ("720p", Some(720)),
    ("480p", Some(480)),
];

fn icon_key(icon: Icon) -> Option<usize> {
    NET_ICONS.iter().position(|(i, _)| *i == icon)
}

/// Keys and values may hold anything but line breaks and `=` in keys; network ids are escaped.
fn esc(s: &str) -> String {
    s.replace('%', "%25")
        .replace('=', "%3D")
        .replace('\n', "%0A")
        .replace('.', "%2E")
}

fn unesc(s: &str) -> String {
    s.replace("%2E", ".")
        .replace("%0A", "\n")
        .replace("%3D", "=")
        .replace("%25", "%")
}

/// Whether this version knows a key (others are kept for the version that wrote them).
fn known(key: &str) -> bool {
    const KEYS: [&str; 20] = [
        "theme", "folder", "at_once", "shared", "cancel_without_asking", "detailed", "performance", "quality", "av1", "subtitles", "sound_only", "sound", "seeding", "open_torrents", "mobile_data", "notifications", "background", "settings_opens", "extension_linked", "saver_pause",
    ];
    KEYS.contains(&key) || key.strip_prefix("net.").and_then(|r| r.rsplit_once('.')).is_some_and(|(_, f)| matches!(f, "name" | "icon" | "speed" | "cap" | "capmb" | "off"))
}

impl Prefs {
    /// Back to the defaults, keeping what the user set per network (names, icons, data limits):
    /// a data limit stands for real money, and is never dropped by accident.
    pub fn reset(&mut self) {
        let nets = std::mem::take(&mut self.nets);
        let extra = std::mem::take(&mut self.extra);
        // Not settings: what the app has learned (the extension is set up, Settings was seen).
        let (opens, linked) = (self.settings_opens, self.extension_linked);
        *self = Prefs { nets, extra, settings_opens: opens, extension_linked: linked, ..Prefs::default() };
    }

    pub fn max_height(&self) -> Option<u32> {
        QUALITIES[self.quality.min(3)].1
    }

    pub fn to_text(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let mut out = vec![
            format!(
                "theme={}",
                match self.theme {
                    Theme::Light => "light",
                    Theme::Dark => "dark",
                    Theme::Device => "device",
                }
            ),
            format!("folder={}", esc(&self.folder)),
            format!("at_once={}", self.at_once),
            format!(
                "shared={}",
                match self.shared {
                    Shared::Ask => "ask",
                    Shared::JustAdd => "add",
                    Shared::AddAndTell => "tell",
                }
            ),
            format!("cancel_without_asking={}", b(self.cancel_without_asking)),
            format!("detailed={}", b(self.detailed)),
            format!("performance={}", b(self.performance)),
            format!("quality={}", self.quality),
            format!("av1={}", b(self.av1)),
            format!("subtitles={}", b(self.subtitles)),
            format!("sound_only={}", b(self.sound_only)),
            format!("sound={}", self.sound),
            format!("seeding={}", b(self.seeding)),
            format!("open_torrents={}", b(self.open_torrents)),
            format!("mobile_data={}", b(self.mobile_data)),
            format!("notifications={}", b(self.notifications)),
            format!("background={}", b(self.background)),
            format!("saver_pause={}", b(self.saver_pause)),
            format!("settings_opens={}", self.settings_opens),
            format!("extension_linked={}", b(self.extension_linked)),
        ];
        let mut nets: Vec<String> = Vec::new();
        // A name left blank is no name: not saved.
        for (id, name) in self.nets.names.iter().filter(|(_, n)| !n.trim().is_empty()) {
            nets.push(format!("net.{}.name={}", esc(id), esc(name)));
        }
        for (id, icon) in &self.nets.icons {
            if let Some(k) = icon_key(*icon) {
                nets.push(format!("net.{}.icon={k}", esc(id)));
            }
        }
        for (id, v) in &self.nets.speed_limits {
            nets.push(format!("net.{}.speed={v}", esc(id)));
        }
        for (id, v) in &self.nets.data_caps {
            nets.push(format!("net.{}.capmb={v}", esc(id)));
        }
        for id in &self.nets.off {
            nets.push(format!("net.{}.off=yes", esc(id)));
        }
        nets.sort();
        out.extend(nets);
        out.extend(self.extra.iter().cloned());
        out.join("\n") + "\n"
    }

    /// Reads what it can; the second value counts the lines it had to skip.
    pub fn from_text(text: &str) -> (Prefs, usize) {
        let mut p = Prefs::default();
        let mut bad = 0;
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let Some((key, value)) = line.split_once('=') else {
                bad += 1;
                continue;
            };
            if !known(key.trim()) {
                p.extra.push(line.to_owned());
            } else if !p.set(key.trim(), value.trim()) {
                // A value this version can't take (maybe a newer one's) is kept too, written
                // after this version's own, so a newer version still finds it.
                bad += 1;
                p.extra.push(line.to_owned());
            }
        }
        (p, bad)
    }

    fn set(&mut self, key: &str, v: &str) -> bool {
        let flag = |v: &str| match v {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        };
        macro_rules! put {
            ($field:expr, $val:expr) => {
                match $val {
                    Some(x) => {
                        $field = x;
                        true
                    }
                    None => false,
                }
            };
        }
        match key {
            "theme" => put!(
                self.theme,
                match v {
                    "light" => Some(Theme::Light),
                    "dark" => Some(Theme::Dark),
                    "device" => Some(Theme::Device),
                    _ => None,
                }
            ),
            "folder" => {
                self.folder = unesc(v);
                true
            }
            "at_once" => put!(self.at_once, v.parse().ok().filter(|n| (1..=5).contains(n))),
            "shared" => put!(
                self.shared,
                match v {
                    "ask" => Some(Shared::Ask),
                    "add" => Some(Shared::JustAdd),
                    "tell" => Some(Shared::AddAndTell),
                    _ => None,
                }
            ),
            "cancel_without_asking" => put!(self.cancel_without_asking, flag(v)),
            "detailed" => put!(self.detailed, flag(v)),
            "performance" => put!(self.performance, flag(v)),
            "quality" => put!(self.quality, v.parse().ok().filter(|n| *n < 4)),
            "av1" => put!(self.av1, flag(v)),
            "subtitles" => put!(self.subtitles, flag(v)),
            "sound_only" => put!(self.sound_only, flag(v)),
            "sound" => put!(self.sound, v.parse().ok().filter(|n| *n < 3)),
            "seeding" => put!(self.seeding, flag(v)),
            "open_torrents" => put!(self.open_torrents, flag(v)),
            "mobile_data" => put!(self.mobile_data, flag(v)),
            "notifications" => put!(self.notifications, flag(v)),
            "background" => put!(self.background, flag(v)),
            "saver_pause" => put!(self.saver_pause, flag(v)),
            "settings_opens" => put!(self.settings_opens, v.parse().ok().filter(|n| *n < 1_000_000)),
            "extension_linked" => put!(self.extension_linked, flag(v)),
            _ => {
                let Some(rest) = key.strip_prefix("net.") else {
                    return false;
                };
                let Some((id, what)) = rest.rsplit_once('.') else {
                    return false;
                };
                let id = unesc(id);
                match what {
                    "name" => {
                        self.nets
                            .names
                            .insert(id, unesc(v).chars().take(24).collect());
                        true
                    }
                    "icon" => match v.parse::<usize>().ok().and_then(|k| NET_ICONS.get(k)) {
                        Some((icon, _)) => {
                            self.nets.icons.insert(id, *icon);
                            true
                        }
                        None => false,
                    },
                    "speed" => match v.parse::<u32>().ok().filter(|n| (1..=1000).contains(n)) {
                        Some(n) => {
                            self.nets.speed_limits.insert(id, n);
                            true
                        }
                        None => false,
                    },
                    // Older files kept the limit in GB.
                    "cap" => match v.parse::<u64>().ok().filter(|n| (1..=500).contains(n)) {
                        Some(n) => {
                            self.nets.data_caps.insert(id, n * 1024);
                            true
                        }
                        None => false,
                    },
                    "capmb" => match v.parse::<u64>().ok().filter(|n| (50..=512_000).contains(n)) {
                        Some(n) => {
                            self.nets.data_caps.insert(id, n);
                            true
                        }
                        None => false,
                    },
                    "off" => match v {
                        "yes" => {
                            self.nets.off.insert(id);
                            true
                        }
                        "no" => true,
                        _ => false,
                    },
                    _ => false,
                }
            }
        }
    }

    /// Reads `settings.txt` in `dir`. A file with bad lines is kept aside as `settings.bad`.
    pub fn load(dir: &Path) -> Prefs {
        let path = dir.join("settings.txt");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                // There but unreadable (bad bytes, a read error): kept aside before the next
                // save writes over it.
                if e.kind() != std::io::ErrorKind::NotFound {
                    let _ = std::fs::copy(&path, dir.join("settings.bad"));
                }
                return Prefs::default();
            }
        };
        let (prefs, bad) = Prefs::from_text(&text);
        if bad > 0 {
            let _ = std::fs::copy(&path, dir.join("settings.bad"));
        }
        prefs
    }

    /// Writes to a side file first and then moves it over, so a crash never leaves half a file.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("settings.txt.new");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(self.to_text().as_bytes())?;
            // On the disk before the move, so a power cut can't leave an empty file.
            f.sync_all()?;
        }
        std::fs::rename(tmp, dir.join("settings.txt"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_reads_back() {
        let mut p = Prefs {
            theme: Theme::Dark,
            folder: "/x=y/Down.loads".into(),
            at_once: 5,
            quality: 2,
            sound_only: true,
            ..Prefs::default()
        };
        p.nets.names.insert("wlan0".into(), "Home".into());
        p.nets.icons.insert("wlan0".into(), Icon::Router);
        p.nets.data_caps.insert("rmnet.0".into(), 10_240);
        p.nets.speed_limits.insert("wlan0".into(), 4);
        let (back, bad) = Prefs::from_text(&p.to_text());
        assert_eq!(bad, 0);
        assert_eq!(back, p);
    }

    #[test]
    fn keeps_what_a_newer_version_wrote_and_drops_blank_names() {
        let (mut p, bad) = Prefs::from_text("theme=dark\nnew_feature=7\n");
        assert_eq!(bad, 0);
        p.nets.names.insert("wlan0".into(), "  ".into());
        let text = p.to_text();
        assert!(text.contains("new_feature=7"));
        assert!(!text.contains("wlan0"));
    }

    #[test]
    fn one_bad_line_keeps_the_rest() {
        let (p, bad) =
            Prefs::from_text("theme=dark\nat_once=99\nnonsense\nquality=1\nnet.wlan0.cap=12\n");
        assert_eq!(bad, 2);
        assert_eq!(p.theme, Theme::Dark);
        assert_eq!(p.at_once, 3);
        assert_eq!(p.quality, 1);
        assert_eq!(p.nets.data_caps.get("wlan0"), Some(&(12 * 1024)));
    }

    #[test]
    fn keeps_networks_switched_off() {
        let mut p = Prefs::default();
        p.nets.off.insert("wlan.0".into());
        let back = Prefs::from_text(&p.to_text()).0;
        assert!(back.nets.off.contains("wlan.0"));
    }

    #[test]
    fn reset_keeps_data_limits() {
        let mut p = Prefs {
            theme: Theme::Dark,
            ..Prefs::default()
        };
        p.nets.data_caps.insert("rmnet0".into(), 5);
        p.reset();
        assert_eq!(p.theme, Theme::Device);
        assert_eq!(p.nets.data_caps.get("rmnet0"), Some(&5));
    }
}

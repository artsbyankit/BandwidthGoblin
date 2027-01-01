//! The real download engine (`bandwidthgoblin-core`, from `~/Desktop/Rust-BandwidthGoblin`)
//! behind the screens' `Backend` trait. The engine runs on its own threads; this only reads
//! its views and passes the taps on.


use bandwidthgoblin_core::{EngineConfig, NetworkKind};
/// For the phone's own threads that hold the shared engine (see `CoreBackend::engine`).
pub use bandwidthgoblin_core::{torrent_file_link, Engine, Status};
/// Ties each of the engine's sockets to its network (Android: android_setsocknetwork).
#[cfg(unix)]
pub use bandwidthgoblin_core::net::set_socket_hook;
use bg_ui::model::{Backend, Found, Id, Item, Kind, NetInfo, NetKind, PlatformNet, Preview, St};
use bg_ui::prefs::Prefs;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub struct CoreBackend {
    /// Shared, so a background thread (Android's Battery Saver watch) can pause and resume too.
    engine: Arc<Engine>,
    /// Network ids the user turned off.
    off: Vec<String>,
    caps: std::collections::HashMap<String, u64>,
    /// Mobile data is left alone (the "Use mobile data too" setting is off).
    no_mobile: bool,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The engine's own download folder, for when the setting goes back to the default.
    default_dir: PathBuf,
    /// Per-network speed limits in MB/s, and what was last sent to the engine (bytes a second).
    speed_limits: HashMap<String, u32>,
    sent_limits: Option<HashMap<String, u64>>,
    /// The settings last applied (video choices for one download start from them).
    prefs: Prefs,
    /// The networks the phone's system says reach the internet, where it can say (Android):
    /// only these are used and shown, one chip each.
    platform: Option<Vec<PlatformNet>>,
    /// The networks last sent as off, and when the networks were last looked at.
    sent_off: Option<Vec<String>>,
    /// The networks the engine may use by itself (Some while mobile data is off).
    sent_known: Option<Option<Vec<String>>>,
    /// The data caps by interface last sent.
    sent_caps: Option<HashMap<String, u64>>,
    checked: f64,
    /// The downloads folder last passed to set_sorted_dir (None: an exact folder is in use).
    sent_sorted: Option<PathBuf>,
}

impl CoreBackend {
    /// `data_dir` keeps the engine's list and saved progress; downloads go to `download_dir`.
    pub fn new(data_dir: PathBuf, download_dir: PathBuf) -> std::io::Result<Self> {
        let engine = Engine::new(EngineConfig {
            data_dir,
            download_dir: download_dir.clone(),
            networks: None,
        })?;
        // One data count per network, across Android's renames of its interfaces (rmnet1 one day,
        // rmnet2 the next; v4- the same network): what was used this month keeps counting.
        engine.set_same_network(|id| bg_ui::prefs::stable_net_key(id));
        Ok(Self {
            engine: Arc::new(engine),
            off: Vec::new(),
            caps: Default::default(),
            no_mobile: false,
            wake: None,
            default_dir: download_dir,
            sent_sorted: None,
            speed_limits: Default::default(),
            sent_limits: None,
            prefs: Prefs::default(),
            platform: None,
            sent_off: None,
            sent_known: None,
            sent_caps: None,
            checked: 0.0,
        })
    }

    /// The engine itself, for a thread of the phone's own (it is shared, not copied).
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.clone()
    }
}

/// What kind of link it is, as the engine reads it.
pub fn kind_of(url: &str) -> Option<Kind> {
    let url = url.trim();
    if bandwidthgoblin_core::torrent_link(url) {
        return Some(Kind::Torrent);
    }
    let yt = bandwidthgoblin_core::youtube::video_id(url).is_some() || bandwidthgoblin_core::youtube::playlist_id(url).is_some();
    // Other YouTube pages (channels, the home page) are ones the engine turns down.
    if !yt && url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").trim_start_matches("m.").to_owned())).is_some_and(|h| h == "youtube.com" || h == "youtu.be" || h == "music.youtube.com") {
        return None;
    }
    if bandwidthgoblin_core::youtube::video_id(url).is_some()
        || bandwidthgoblin_core::youtube::playlist_id(url).is_some()
    {
        return Some(Kind::YouTube);
    }
    if let Some(site) = bandwidthgoblin_core::social::site(url) {
        return Some(Kind::Social(site.name()));
    }
    // Video sites the engine reads through their players: quality and sound choices apply.
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").trim_start_matches("m.").to_owned()));
    match host.as_deref() {
        Some("vimeo.com" | "player.vimeo.com") => return Some(Kind::Social("Vimeo")),
        Some("dailymotion.com" | "geo.dailymotion.com" | "dai.ly") => return Some(Kind::Social("Dailymotion")),
        Some("twitch.tv" | "clips.twitch.tv") => return Some(Kind::Social("Twitch")),
        _ => {}
    }
    // Anything else on the web is tried as a direct link (or a page with a video in it).
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    (rest.contains('.') && !rest.contains(' ')).then_some(Kind::Direct)
}

fn status(s: &Status) -> St {
    match s {
        Status::Queued => St::Queued,
        Status::Starting => St::Starting,
        Status::Downloading => St::Downloading,
        Status::Paused => St::Paused,
        Status::Completed => St::Done,
        Status::Failed(why) => St::Failed(why.clone()),
    }
}

impl Backend for CoreBackend {
    fn items(&self) -> Vec<Item> {
        let mut list: Vec<Item> = self
            .engine
            .downloads()
            .into_iter()
            .map(|d| Item {
                id: d.id,
                kind: kind_of(&d.url).unwrap_or(Kind::Direct),
                // Before the server has answered, the engine's name is the host: the name the
                // link itself gives is closer to what will be saved.
                name: if d.file_name.is_empty() || d.file_name == bg_ui::brand::host(&d.url) {
                    Some(bg_ui::link::guess_name(&d.url)).filter(|n| !n.is_empty() && !n.starts_with("A link from")).unwrap_or(d.file_name)
                } else {
                    d.file_name
                },
                status: status(&d.status),
                total: d.total_bytes,
                done: d.downloaded_bytes,
                speed: d.speed,
                eta: d.eta_secs,
                // Bytes by chip: a network's interfaces (rmnet1 and v4-rmnet1) add up under one.
                by_network: self.by_chip(d.by_network),
                folder: d
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                waiting: d.waiting,
                unanswered: d.unanswered,
                // The engine keeps interfaces; the screens name networks by their stable ids.
                networks: d.networks.as_ref().map(|ifs| self.chips_of(ifs)),
                url: d.url,
            })
            .collect();
        // Newest first, as the list shows them.
        list.sort_by(|a, b| b.id.cmp(&a.id));
        list
    }

    fn networks(&self) -> Vec<NetInfo> {
        // Only networks that are there: one that is not connected is not shown at all.
        let views: Vec<_> = self.engine.networks().into_iter().filter(|n| n.connected).collect();
        let Some(platform) = &self.platform else {
            return views
                .into_iter()
                .map(|n| {
                    let kind = if is_mobile(&n) {
                        NetKind::Mobile
                    } else if n.network.kind == NetworkKind::Wifi {
                        NetKind::Wifi
                    } else {
                        // Wired, USB, or a VPN carrying everything.
                        NetKind::UsbEthernet
                    };
                    NetInfo { id: n.network.id, name: n.network.label, kind, speed: n.speed, selected: n.selected, used: n.used_bytes, over_limit: n.over_limit, icon: None }
                })
                .collect();
        };
        // One chip per system network, named as the phone names it; its interfaces add up.
        platform
            .iter()
            .filter_map(|p| {
                let mine: Vec<_> = views.iter().filter(|n| p.interfaces.contains(&n.network.id)).collect();
                let first = mine.iter().find(|n| n.network.address.is_ipv4()).or(mine.first())?;
                let _ = first;
                Some(NetInfo {
                    id: stable_id(p, platform),
                    name: p.label.clone(),
                    kind: p.kind,
                    speed: mine.iter().map(|n| n.speed).sum(),
                    selected: mine.iter().any(|n| n.selected),
                    // Each interface reports the whole network's count (set_same_network).
                    used: mine.iter().map(|n| n.used_bytes).max().unwrap_or(0),
                    over_limit: mine.iter().any(|n| n.over_limit),
                    icon: None,
                })
            })
            .collect()
    }

    fn total_speed(&self) -> f64 {
        self.engine.total_speed()
    }

    fn check(&self, url: &str) -> Option<Kind> {
        kind_of(url)
    }

    fn add(&mut self, url: &str, start_now: bool) -> Result<Id, String> {
        self.add_with(url, start_now, &bg_ui::model::Choices::default())
    }

    fn add_with(&mut self, url: &str, start_now: bool, choices: &bg_ui::model::Choices) -> Result<Id, String> {
        let video = choices.video.map(|(quality, sound_only)| {
            let mut p = self.prefs.clone();
            p.quality = quality.min(3);
            p.sound_only = sound_only;
            video_prefs(&p)
        });
        // A chip stands for all of its network's interfaces (rmnet1 and v4-rmnet1 on mobile data).
        let networks = choices.networks.as_ref().map(|ids| {
            let mut all: Vec<String> = ids.iter().flat_map(|id| self.group(id)).collect();
            all.sort();
            all.dedup();
            all
        });
        // "Add to queue" joins the line and starts by itself when there is room under
        // Downloads at once; "Download now" the same, as soon as it can.
        let _ = start_now;
        let id = self.engine.add_with(url.trim(), bandwidthgoblin_core::Choices { networks, video })?;
        Ok(id)
    }

    fn may_start(&mut self, url: &str, choices: &bg_ui::model::Choices) -> bg_ui::model::StartCheck {
        use bandwidthgoblin_core::{Start, Why};
        use bg_ui::model::StartCheck;
        let video = choices.video.map(|(quality, sound_only)| {
            let mut p = self.prefs.clone();
            p.quality = quality.min(3);
            p.sound_only = sound_only;
            video_prefs(&p)
        });
        let networks = choices.networks.as_ref().map(|ids| ids.iter().flat_map(|id| self.group(id)).collect::<Vec<String>>());
        let free = free_bytes(&self.engine.download_dir());
        match self.engine.may_start(url.trim(), &bandwidthgoblin_core::Choices { networks, video }, free) {
            Start::Looking => StartCheck::Looking,
            Start::Yes => StartCheck::Yes,
            Start::Ask(why) => {
                // A data limit is named as the screens name the network.
                let name = match &why {
                    Why::DataLimit(id) => self.engine.networks().iter().find(|n| &n.network.id == id).map(|n| n.network.label.clone()).unwrap_or_else(|| id.clone()),
                    _ => String::new(),
                };
                StartCheck::Ask(why.line(&name))
            }
        }
    }

    fn pause(&mut self, id: Id) {
        self.engine.pause(id);
    }

    fn resume(&mut self, id: Id) {
        self.engine.resume(id);
    }

    fn pause_all(&mut self) {
        self.engine.pause_all();
    }

    fn resume_all(&mut self) {
        self.engine.resume_all();
    }

    fn remove(&mut self, id: Id, delete_files: bool) {
        self.engine.remove(id, delete_files);
    }

    fn remove_all(&mut self, ids: &[Id], delete_files: bool) {
        self.engine.remove_all(ids, delete_files);
    }

    fn set_network(&mut self, id: &str, on: bool) {
        // (Kept by the chip's id; send_off switches all of its interfaces.)
        self.off.retain(|i| i != id);
        if !on {
            self.off.push(id.to_owned());
            // In the same order as the saved list, so the two compare equal.
            self.off.sort();
        }
        self.send_off();
        self.send_limit();
    }

    fn locked_networks(&self) -> Vec<String> {
        if !self.no_mobile {
            return Vec::new();
        }
        let ifs: Vec<String> = self.engine.networks().into_iter().filter(|n| self.mobile(n)).map(|n| n.network.id).collect();
        self.chips_of(&ifs)
    }

    fn set_platform_networks(&mut self, nets: Option<Vec<PlatformNet>>) {
        // A failed read of the phone's networks keeps the last good list: without it the
        // settings keyed by network ("mobile", "wifi") would match nothing for that moment.
        if nets.is_none() && self.platform.is_some() {
            return;
        }
        if nets != self.platform {
            self.platform = nets;
            self.send_off();
            self.send_limit();
            self.send_caps();
        }
    }

    fn set_data_cap(&mut self, id: &str, mb: Option<u64>) {
        match mb {
            Some(mb) => self.caps.insert(id.to_owned(), mb.saturating_mul(MB)),
            None => self.caps.remove(id),
        };
        self.send_caps();
        self.resume_held_by_limit();
    }

    fn reset_data_used(&mut self, id: &str) {
        // The whole network's count: each of its interfaces.
        for i in self.group(id) {
            self.engine.reset_data_used(Some(&i));
        }
        self.send_caps();
        self.resume_held_by_limit();
    }

    fn set_waker(&mut self, wake: Box<dyn Fn() + Send + Sync>) {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::from(wake);
        let w = wake.clone();
        self.engine.set_waker(move || w());
        self.wake = Some(wake);
    }

    fn apply_prefs(&mut self, p: &Prefs) {
        self.prefs = p.clone();
        self.engine.set_max_active(p.at_once.clamp(1, 5) as usize);
        self.engine.set_video_prefs(video_prefs(p));
        self.engine.set_seeding(p.seeding);
        // An empty folder setting is the default one (Reset to defaults puts it back).
        // A folder picked with the phone's picker is a content:// tree, not a path: the engine
        // downloads into the default folder and the phone moves the file there when done.
        // The default (also the plain "Downloads" choice, and while a picked folder fills up)
        // sorts new files into Download/BandwidthGoblin/<site or kind>; a folder the user chose
        // by path is used exactly as it is.
        let default = p.folder.is_empty() || p.folder.contains("://") || p.folder == bg_ui::model::PICK_FOLDER || PathBuf::from(&p.folder) == self.default_dir;
        let sorted = if default { Some(self.default_dir.parent().map(PathBuf::from).unwrap_or_else(|| self.default_dir.clone())) } else { None };
        if sorted != self.sent_sorted || (sorted.is_none() && PathBuf::from(&p.folder) != self.engine.download_dir()) {
            match &sorted {
                Some(downloads) => self.engine.set_sorted_dir(downloads.clone()),
                None => self.engine.set_download_dir(PathBuf::from(&p.folder)),
            }
            self.sent_sorted = sorted;
        }
        // Networks switched off last time stay off.
        let off: Vec<String> = p.nets.off.iter().cloned().collect();
        if off != self.off {
            // (Sent with the mobile-data setting at the end.)
            self.off = off;
        }
        if p.nets.speed_limits != self.speed_limits {
            self.speed_limits = p.nets.speed_limits.clone();
            self.send_limit();
        }
        // Data limits are saved with the settings, so they hold from one launch to the next.
        let caps: std::collections::HashMap<String, u64> = p
            .nets
            .data_caps
            .iter()
            .map(|(id, mb)| (id.clone(), mb.saturating_mul(MB)))
            .collect();
        if caps != self.caps {
            self.caps = caps;
            self.send_caps();
        }
        self.no_mobile = !p.mobile_data;
        self.send_off();
    }

    fn step(&mut self, now: f64, _dt: f64) {
        // Networks come and go by themselves (mobile data connecting when Wi-Fi drops): once
        // a second the off list and the speed limit are brought up to date.
        if now - self.checked >= 1.0 {
            self.checked = now;
            self.send_off();
            self.send_limit();
            // What each interface may still use moves as data comes in.
            self.send_caps();
        }
    }

    fn set_speed_limit(&mut self, id: &str, mbps: Option<u32>) {
        match mbps {
            Some(v) => self.speed_limits.insert(id.to_owned(), v),
            None => self.speed_limits.remove(id),
        };
        self.send_limit();
    }

    fn preview(&mut self, url: &str) -> Preview {
        // The engine looks through a network that is allowed and counts it to the data limit.
        match self.engine.preview(url.trim()) {
            bandwidthgoblin_core::Preview::Looking => Preview::Looking,
            bandwidthgoblin_core::Preview::Nothing => Preview::Nothing,
            bandwidthgoblin_core::Preview::Found(f) => Preview::Found(Found {
                title: f.title.clone(),
                channel: f.from.clone(),
                size: f.size,
                picture: f.picture.as_ref().map(|p| Arc::new((p.rgba.clone(), p.width, p.height))),
                page: f.page,
            }),
        }
    }

    fn use_every_network(&mut self, id: Id) {
        self.engine.use_every_network(id);
    }

    fn folder(&self) -> String {
        self.engine.download_dir().display().to_string()
    }
}

impl CoreBackend {
    /// Each network's own speed limit (MB/s on the screens, 1 MB = 1024 × 1024 bytes).
    /// A network with two interfaces (rmnet1 and v4-rmnet1) shares its limit between them, so
    /// together they never go faster than the user set.
    fn send_limit(&mut self) {
        let limits: HashMap<String, u64> = self
            .speed_limits
            .iter()
            .flat_map(|(id, mbps)| {
                let group = self.group(id);
                let each = ((*mbps as u64) << 20) / group.len().max(1) as u64;
                group.into_iter().map(move |i| (i, each.max(1)))
            })
            .collect();
        if self.sent_limits.as_ref() != Some(&limits) {
            self.sent_limits = Some(limits.clone());
            self.engine.set_network_limits(limits);
        }
    }

    /// The networks downloads stay off: the ones turned off, and mobile data when it is not wanted.
    fn send_off(&mut self) {
        let views = self.engine.networks();
        let mut off: Vec<String> = self.off.iter().flat_map(|id| self.group(id)).collect();
        if self.no_mobile {
            off.extend(views.iter().filter(|n| self.mobile(n)).map(|n| n.network.id.clone()));
        }
        off.sort();
        off.dedup();
        // Only when it changed: the engine re-plans downloads on every call.
        if self.sent_off.as_ref() != Some(&off) {
            self.sent_off = Some(off.clone());
            self.engine.set_networks_off(off);
        }
        // With frames stopped (app hidden) nothing above runs again, so the engine itself is
        // told which networks it may use: mobile data that connects later isn't on the list
        // and stays unused until the setting allows it. On Android only what the system says
        // reaches the internet: never the carrier's calling (IMS) or MMS channels.
        let known = match &self.platform {
            Some(platform) => Some(platform.iter().filter(|p| !(self.no_mobile && p.kind == NetKind::Mobile)).flat_map(|p| p.interfaces.iter().cloned()).collect::<Vec<_>>()),
            None => self.no_mobile.then(|| views.iter().filter(|n| !is_mobile(n)).map(|n| n.network.id.clone()).collect()),
        };
        if self.sent_known.as_ref() != Some(&known) {
            self.sent_known = Some(known.clone());
            self.engine.set_networks_known(known);
        }
    }

    /// Data limits by interface. A chip's limit holds for all of its network's interfaces
    /// together: each may use what it has used plus what is left of the limit for the whole
    /// network, so when the network as a whole reaches it, every interface stops.
    fn send_caps(&mut self) {
        let used: HashMap<String, u64> = self.engine.networks().into_iter().map(|n| (n.network.id, n.used_bytes)).collect();
        let caps = split_caps(&self.caps, |id| self.group(id), &used);
        if self.sent_caps.as_ref() != Some(&caps) {
            self.sent_caps = Some(caps.clone());
            self.engine.set_data_caps(caps);
        }
    }

    /// Downloads the engine stopped because every network had reached its data limit: once a
    /// limit is raised, switched off or started again, they carry on by themselves.
    fn resume_held_by_limit(&mut self) {
        for d in self.engine.downloads() {
            if matches!(&d.status, Status::Failed(why) if why.contains("reached its data limit")) {
                self.engine.resume(d.id);
            }
        }
    }

    /// Bytes per engine interface, added up per chip (the id `networks()` shows for its network).
    fn by_chip(&self, by: Vec<(String, u64)>) -> Vec<(String, u64)> {
        let Some(platform) = &self.platform else {
            return by;
        };
        let views = self.engine.networks();
        let mut out: Vec<(String, u64)> = Vec::new();
        for (id, bytes) in by {
            let _ = &views;
            let chip = chip_of(platform, &id);
            match out.iter_mut().find(|(c, _)| *c == chip) {
                Some((_, b)) => *b += bytes,
                None => out.push((chip, bytes)),
            }
        }
        out
    }

    /// The stable network ids a list of interfaces belongs to, each once.
    fn chips_of(&self, ifs: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for i in ifs {
            let c = match &self.platform {
                Some(platform) => chip_of(platform, i),
                None => i.clone(),
            };
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }

    /// The engine ids a chip stands for: all interfaces of its system network.
    fn group(&self, id: &str) -> Vec<String> {
        match &self.platform {
            Some(platform) => group_of(platform, id),
            None => vec![id.to_owned()],
        }
    }

    /// Mobile data, by the system's word where there is one.
    fn mobile(&self, n: &bandwidthgoblin_core::NetworkView) -> bool {
        match &self.platform {
            Some(p) => p.iter().any(|p| p.kind == NetKind::Mobile && p.interfaces.contains(&n.network.id)),
            None => is_mobile(n),
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn network_ids_survive_interface_renames() {
        let net = |label: &str, kind, ifs: &[&str]| PlatformNet { label: label.into(), kind, interfaces: ifs.iter().map(|s| s.to_string()).collect() };
        let today = vec![net("Mobile data", NetKind::Mobile, &["v4-rmnet1", "rmnet1"]), net("Wi-Fi", NetKind::Wifi, &["v4-wlan0", "wlan0"])];
        let tomorrow = vec![net("Mobile data", NetKind::Mobile, &["v4-rmnet2", "rmnet2"]), net("Wi-Fi", NetKind::Wifi, &["v4-wlan0", "wlan0"])];
        assert_eq!(stable_id(&today[0], &today), "mobile");
        assert_eq!(stable_id(&tomorrow[0], &tomorrow), "mobile");
        assert_eq!(stable_id(&today[1], &today), "wifi");
        // The same id finds today's interfaces, whatever they are called.
        assert_eq!(group_of(&tomorrow, "mobile"), vec!["v4-rmnet2", "rmnet2"]);
        // An interface name still finds its network (older saved choices).
        assert_eq!(group_of(&tomorrow, "wlan0"), vec!["v4-wlan0", "wlan0"]);
        // Two USB adapters keep apart.
        let two = vec![net("USB", NetKind::UsbEthernet, &["usb0"]), net("USB", NetKind::UsbEthernet, &["usb1"])];
        assert_ne!(stable_id(&two[0], &two), stable_id(&two[1], &two));
    }

    #[test]
    fn gone_interfaces_still_count_under_their_network() {
        let net = |label: &str, kind, ifs: &[&str]| PlatformNet { label: label.into(), kind, interfaces: ifs.iter().map(|s| s.to_string()).collect() };
        let now = vec![net("Mobile data", NetKind::Mobile, &["v4-rmnet2", "rmnet2"]), net("Wi-Fi", NetKind::Wifi, &["wlan0"])];
        assert_eq!(chip_of(&now, "rmnet2"), "mobile");
        // Bytes counted on yesterday's interface still belong to mobile data.
        assert_eq!(chip_of(&now, "v4-rmnet1"), "mobile");
        assert_eq!(chip_of(&now, "wlan0"), "wifi");
    }
    use super::*;

    #[test]
    fn a_network_with_two_interfaces_shares_its_limit() {
        let caps = HashMap::from([("v4-rmnet1".to_owned(), 100u64)]);
        let group = |_: &str| vec!["v4-rmnet1".to_owned(), "rmnet1".to_owned()];
        // Each interface reports the network's total (80 of 100): the network may use 20 more.
        let used = HashMap::from([("v4-rmnet1".to_owned(), 80u64), ("rmnet1".to_owned(), 80u64)]);
        let out = split_caps(&caps, group, &used);
        assert_eq!(out["v4-rmnet1"], 100);
        assert_eq!(out["rmnet1"], 100);
        // At the limit: no more.
        let used = HashMap::from([("v4-rmnet1".to_owned(), 100u64), ("rmnet1".to_owned(), 100u64)]);
        let out = split_caps(&caps, group, &used);
        assert_eq!(out["v4-rmnet1"], 100);
        // Past it (counted late): still none (the cap stays at what was used).
        let used = HashMap::from([("v4-rmnet1".to_owned(), 130u64), ("rmnet1".to_owned(), 130u64)]);
        let out = split_caps(&caps, group, &used);
        assert_eq!(out["rmnet1"], 130);
    }

    #[test]
    fn reads_links_like_the_engine() {
        assert_eq!(
            kind_of("https://www.youtube.com/watch?v=aqz-KE-bpKQ"),
            Some(Kind::YouTube)
        );
        assert_eq!(
            kind_of("magnet:?xt=urn:btih:08ada5a7a6183aae1e09d831df6748d566095a10"),
            Some(Kind::Torrent)
        );
        assert_eq!(
            kind_of("https://www.instagram.com/reel/abc/"),
            Some(Kind::Social("Instagram"))
        );
        assert_eq!(kind_of("https://example.com/file.zip"), Some(Kind::Direct));
        assert_eq!(kind_of("hello"), None);
        assert_eq!(kind_of("https://vimeo.com/76979871"), Some(Kind::Social("Vimeo")));
        assert_eq!(kind_of("https://www.youtube.com/@blender"), None);
        assert_eq!(
            kind_of("https://www.youtube.com/playlist?list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG"),
            Some(Kind::YouTube)
        );
    }
}

/// The engine's video choices from the settings.
fn video_prefs(p: &Prefs) -> bandwidthgoblin_core::youtube::VideoPrefs {
    use bandwidthgoblin_core::youtube::{SoundFormat, VideoPrefs};
    VideoPrefs {
        max_height: p.max_height(),
        av1: p.av1,
        subtitles: p.subtitles,
        audio_only: p.sound_only,
        sound: [SoundFormat::M4a, SoundFormat::Mp3, SoundFormat::Wav][p.sound.min(2)],
    }
}

/// Each interface's cap from a network's limit: its own use plus what is left for the network.
/// A system network's id for the screens and the settings: by its kind ("mobile", "wifi", …),
/// not by an interface name, which Android changes when mobile data reconnects (rmnet1 one day,
/// rmnet2 the next). A second network of the same kind gets a number.
fn stable_id(p: &PlatformNet, all: &[PlatformNet]) -> String {
    let base = match p.kind {
        NetKind::Mobile => "mobile".to_owned(),
        NetKind::Wifi => "wifi".to_owned(),
        _ => format!("net-{}", p.label.to_ascii_lowercase().replace(' ', "-")),
    };
    let before = all.iter().take_while(|q| !std::ptr::eq(*q, p)).filter(|q| q.kind == p.kind && (p.kind != NetKind::UsbEthernet || q.label == p.label)).count();
    if before == 0 { base } else { format!("{base}-{}", before + 1) }
}

/// The stable id of the network an interface belongs to; one that is gone (renamed since) is
/// placed by its kind from its name, so bytes counted on it still add up under its network.
fn chip_of(platform: &[PlatformNet], iface: &str) -> String {
    match platform.iter().find(|p| p.interfaces.iter().any(|i| i == iface)) {
        Some(p) => stable_id(p, platform),
        None => bg_ui::prefs::stable_net_key(iface),
    }
}

/// The interfaces a network id stands for now: a stable id's network, or the one an interface
/// belongs to (older settings and lists name interfaces).
fn group_of(platform: &[PlatformNet], id: &str) -> Vec<String> {
    platform
        .iter()
        .find(|p| stable_id(p, platform) == id || p.interfaces.iter().any(|i| i == id))
        .map_or_else(|| vec![id.to_owned()], |p| p.interfaces.clone())
}

fn split_caps(caps: &HashMap<String, u64>, group: impl Fn(&str) -> Vec<String>, used: &HashMap<String, u64>) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    for (id, limit) in caps {
        let members = group(id);
        // Each member reports the whole network's count (the engine's set_same_network).
        let together: u64 = members.iter().map(|m| used.get(m).copied().unwrap_or(0)).max().unwrap_or(0);
        let left = limit.saturating_sub(together);
        for m in members {
            // Two settings on one network (an old key and its stable id): the stricter wins.
            let v = used.get(&m).copied().unwrap_or(0) + left;
            out.entry(m).and_modify(|c: &mut u64| *c = (*c).min(v)).or_insert(v);
        }
    }
    out
}

/// A data limit's unit, as the screens count it.
const MB: u64 = 1 << 20;

/// Mobile data, as "Use mobile data too" means it. A VPN that carries all traffic (the only
/// network the engine then shows) is not: what it runs over only Android's ConnectivityManager
/// can tell, and switching it off would leave every download waiting.
fn is_mobile(n: &bandwidthgoblin_core::NetworkView) -> bool {
    matches!(n.network.kind, NetworkKind::Bridge | NetworkKind::Other) && n.network.label != bandwidthgoblin_core::net::VPN
}

/// Bytes free for this app where `dir` is (the nearest folder that exists), if the system says.
#[cfg(unix)]
fn free_bytes(dir: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let mut d = dir;
    while !d.exists() {
        d = d.parent()?;
    }
    let c = std::ffi::CString::new(d.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the result.
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(not(unix))]
fn free_bytes(_dir: &std::path::Path) -> Option<u64> {
    None
}

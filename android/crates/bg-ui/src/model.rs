//! What the screens show, and the two things they talk to: the download engine (`Backend`)
//! and the phone itself (`Host`). Plain data, so the screens never depend on bg-core
//! directly: `bg-engine` wraps the real engine, `demo::Demo` stands in where it cannot run.

use egui::Color32;

pub type Id = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum St {
    Queued,
    /// Asking the server what the file is.
    Starting,
    Downloading,
    Paused,
    Done,
    Failed(String),
}

impl St {
    pub fn active(&self) -> bool {
        matches!(self, St::Starting | St::Downloading)
    }
}

/// What kind of link it is: it picks the colour and the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    YouTube,
    Torrent,
    Direct,
    /// A social site, by name ("Instagram reel", "Reddit video", ...).
    Social(&'static str),
}

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::YouTube => "YouTube",
            Kind::Torrent => "Torrent",
            Kind::Direct => "Direct link",
            Kind::Social(name) => name,
        }
    }

    /// The type colours from the spec, for light and OLED dark.
    pub fn color(&self, dark: bool) -> Color32 {
        let (l, d) = match self {
            Kind::YouTube => (0xd63a1b, 0xf2623f),
            Kind::Torrent => (0x3f7f2a, 0x7cc35a),
            Kind::Direct => (0x2f66cc, 0x6fa0f2),
            Kind::Social(_) => (0x6d4fd8, 0xa891f5),
        };
        crate::theme::hex(if dark { d } else { l })
    }

    pub fn video(&self) -> bool {
        matches!(self, Kind::YouTube | Kind::Social(_))
    }
}

/// The network id a download is given when every network was switched off for it: no network
/// has it, so the download waits until it is given one.
pub const NO_NETWORK: &str = "none";

/// What is chosen for one download on the New download sheet; `None` is "as in Settings".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    /// The only networks it may use.
    pub networks: Option<Vec<String>>,
    /// Quality (an index into prefs::QUALITIES) and sound only.
    pub video: Option<(usize, bool)>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: Id,
    pub url: String,
    pub name: String,
    pub kind: Kind,
    pub status: St,
    pub total: Option<u64>,
    pub done: u64,
    /// Bytes a second.
    pub speed: f64,
    pub eta: Option<f64>,
    /// Bytes each network brought, by network id.
    pub by_network: Vec<(String, u64)>,
    /// Where it is saved, for showing ("Downloads/BandwidthGoblin").
    pub folder: String,
    /// The only networks it may use, when some were chosen for it.
    pub networks: Option<Vec<String>>,
    /// Running, but no network it may use is there (or all are at their data limit); it
    /// carries on by itself when one is.
    pub waiting: bool,
    /// A running torrent no one has sent anything for a while, though a network is there.
    pub unanswered: bool,
}

impl Item {
    /// Its state in a word or two, the same on every screen.
    pub fn status_word(&self) -> &'static str {
        match &self.status {
            _ if self.waiting && self.status.active() => "Waiting for a network",
            // (Words the desktop uses too: a torrent no one shares looks like a broken app otherwise.)
            St::Downloading | St::Starting if self.unanswered => "Nobody is sharing this right now. Still looking.",
            St::Queued => "Queued",
            St::Starting => "Starting",
            St::Downloading => "Downloading",
            St::Paused => "Paused",
            St::Done => "Saved",
            St::Failed(_) => "Needs a look",
        }
    }

    pub fn fraction(&self) -> f32 {
        match self.total {
            // Never full before it is Done (checking or renaming at the end still counts as not done).
            Some(t) if t > 0 && self.status != St::Done => (self.done as f64 / t as f64).clamp(0.0, 0.9999) as f32,
            Some(t) if t > 0 => (self.done as f64 / t as f64).clamp(0.0, 1.0) as f32,
            _ if self.status == St::Done => 1.0,
            _ => 0.0,
        }
    }
}

/// A network as the phone's system sees it. Its interfaces are the engine's ids for it: on
/// Android a mobile network can have two (rmnet1, and v4-rmnet1 for IPv4 over IPv6).
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformNet {
    pub label: String,
    pub kind: NetKind,
    pub interfaces: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetKind {
    Wifi,
    Mobile,
    UsbEthernet,
}

impl NetKind {
    pub fn color(self) -> Color32 {
        crate::theme::hex(match self {
            NetKind::Wifi => 0x1f8a70,
            NetKind::Mobile => 0xd97706,
            NetKind::UsbEthernet => 0x4f64a5,
        })
    }

    pub fn icon(self) -> crate::draw::Icon {
        match self {
            NetKind::Wifi => crate::draw::Icon::Wifi,
            NetKind::Mobile => crate::draw::Icon::Cellular,
            NetKind::UsbEthernet => crate::draw::Icon::Ethernet,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NetInfo {
    pub id: String,
    pub name: String,
    pub kind: NetKind,
    pub speed: f64,
    /// Downloads may use it.
    pub selected: bool,
    /// Bytes it brought this month, and whether it has reached its data limit.
    pub used: u64,
    pub over_limit: bool,
    /// The icon the user picked for it (otherwise the one for its kind).
    pub icon: Option<crate::draw::Icon>,
}

impl NetInfo {
    pub fn glyph(&self) -> crate::draw::Icon {
        self.icon.unwrap_or(self.kind.icon())
    }
}

/// What the user set for each network on the Networks screen, by network id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetPrefs {
    pub names: std::collections::HashMap<String, String>,
    pub icons: std::collections::HashMap<String, crate::draw::Icon>,
    /// MB/s.
    pub speed_limits: std::collections::HashMap<String, u32>,
    /// MB a month (1 GB = 1024 MB).
    pub data_caps: std::collections::HashMap<String, u64>,
    /// Networks the user switched off, kept from one launch to the next.
    pub off: std::collections::BTreeSet<String>,
}

impl NetPrefs {
    /// Puts the user's names and icons on the engine's list.
    pub fn apply(&self, nets: &mut [NetInfo]) {
        for n in nets {
            if let Some(name) = self.names.get(&n.id).filter(|s| !s.trim().is_empty()) {
                n.name = name.trim().to_owned();
            }
            n.icon = self.icons.get(&n.id).copied();
        }
    }
}

/// The icons a network can wear, as on the desktop (`NET_ICONS`), without iPhone and Android:
/// on a phone those would mean the phone itself.
pub const NET_ICONS: [(crate::draw::Icon, &str); 9] = [
    (crate::draw::Icon::Wifi, "Wi-Fi"),
    (crate::draw::Icon::Hotspot, "Hotspot"),
    (crate::draw::Icon::Phone, "Phone"),
    (crate::draw::Icon::Dongle, "Dongle"),
    (crate::draw::Icon::Lan, "LAN"),
    (crate::draw::Icon::Router, "Router"),
    (crate::draw::Icon::Cellular, "Mobile data"),
    (crate::draw::Icon::Ethernet, "Computer"),
    (crate::draw::Icon::Globe, "Internet"),
];

/// The download engine as the screens see it. Only networks that are available are listed:
/// a missing USB Ethernet adapter is simply not there.
pub trait Backend {
    /// Moves time on (the stand-in engine uses it; the real one runs by itself).
    fn step(&mut self, _now: f64, _dt: f64) {}
    fn items(&self) -> Vec<Item>;
    fn networks(&self) -> Vec<NetInfo>;
    fn total_speed(&self) -> f64 {
        self.items().iter().map(|i| i.speed).sum()
    }
    /// Whether a link is one it can download, and what kind; quick, no network calls.
    fn check(&self, url: &str) -> Option<Kind> {
        crate::link::kind(url)
    }
    fn add(&mut self, url: &str, start_now: bool) -> Result<Id, String>;
    /// Adds with choices for this download only (networks, video); `add` where unsupported.
    fn add_with(&mut self, url: &str, start_now: bool, _choices: &Choices) -> Result<Id, String> {
        self.add(url, start_now)
    }
    /// Lets a download that was given only some networks use every one.
    fn use_every_network(&mut self, _id: Id) {}
    fn pause(&mut self, id: Id);
    fn resume(&mut self, id: Id);
    fn pause_all(&mut self);
    fn resume_all(&mut self);
    /// Whether this link, with these choices, may start by itself after the countdown. Asks the
    /// disk, so it is for when the link or choices change, not for every frame. (The stand-in:
    /// torrents ask, the rest may start.)
    fn may_start(&mut self, url: &str, _choices: &Choices) -> StartCheck {
        if crate::link::kind(url) == Some(Kind::Torrent) {
            StartCheck::Ask("Torrents wait for you: what's inside shows once it starts".to_owned())
        } else {
            StartCheck::Yes
        }
    }
    fn remove(&mut self, id: Id, delete_files: bool);
    /// Takes several off the list at once (Clear finished).
    fn remove_all(&mut self, ids: &[Id], delete_files: bool) {
        for id in ids {
            self.remove(*id, delete_files);
        }
    }
    fn set_network(&mut self, id: &str, on: bool);
    /// Networks a setting keeps off (mobile data with "Use mobile data too" off): tapping one
    /// on would do nothing, so it isn't offered.
    fn locked_networks(&self) -> Vec<String> {
        Vec::new()
    }
    /// The networks the phone's system says reach the internet (Android's
    /// ConnectivityManager); `None` where the system can't say.
    fn set_platform_networks(&mut self, _nets: Option<Vec<PlatformNet>>) {}
    /// A data limit for a network in MB a month, or none.
    fn set_data_cap(&mut self, _id: &str, _mb: Option<u64>) {}
    /// Starts a network's data count again from zero.
    fn reset_data_used(&mut self, _id: &str) {}
    /// A speed limit for a network in MB/s, or none. (The engine has one limit for all
    /// networks so far; per-network limits are kept here until it has them.)
    fn set_speed_limit(&mut self, _id: &str, _mbps: Option<u32>) {}
    /// Asks to be drawn again when something changes by itself (the real engine's waker).
    fn set_waker(&mut self, _wake: Box<dyn Fn() + Send + Sync>) {}
    /// Hands over the settings the engine uses: downloads at once, video and sound choices,
    /// sharing torrents, the download folder, data limits.
    fn apply_prefs(&mut self, _prefs: &crate::prefs::Prefs) {}
    /// What a link is, looked up in the background: call it every frame while the sheet shows
    /// the link; it returns `Looking` until the answer is in.
    fn preview(&mut self, _url: &str) -> Preview {
        Preview::Nothing
    }
    /// Where downloads go now.
    fn folder(&self) -> String {
        "Downloads/BandwidthGoblin".to_owned()
    }
}

/// A link's title, channel and picture, before it is downloaded.
#[derive(Clone, Debug, Default)]
pub enum Preview {
    /// Not looked up (the stand-in engine, or a link that has nothing to show).
    #[default]
    Nothing,
    Looking,
    Found(Found),
}

#[derive(Clone, Debug)]
pub struct Found {
    pub title: String,
    pub channel: Option<String>,
    /// A file's size, when the server says it.
    pub size: Option<u64>,
    /// RGBA pixels, width and height.
    pub picture: Option<std::sync::Arc<(Vec<u8>, usize, usize)>>,
    /// A web page that names no video, on a site the engine has no reader for: shown as a web
    /// page, not a file.
    pub page: bool,
}

/// What the screens ask of the phone.
pub trait Host {
    /// The clipboard's text, read only while the app is in front (Android 10+ allows nothing else).
    fn read_clipboard(&mut self) -> Option<String>;
    fn write_clipboard(&mut self, text: &str);
    /// The last shared link came from a web page or a link another app opened (not the Share
    /// button): it always opens the sheet for a look, whatever the setting says.
    fn shared_must_ask(&mut self) -> bool {
        false
    }
    /// Whether mobile data is switched on for downloads (the phone keeps it usable only then).
    fn set_mobile_wanted(&mut self, _on: bool) {}
    /// Text another app shared to this one (a link, or a message with links in it), once.
    fn take_shared(&mut self) -> Option<String> {
        None
    }
    /// The system share sheet for a link.
    fn share(&mut self, _text: &str) {}
    fn show_in_folder(&mut self, _item: &Item) {}
    /// Open a finished file in the app the phone picks.
    fn open(&mut self, _item: &Item) {}
    /// KetChi (the movie app, Android) is on this phone.
    fn ketchi_installed(&mut self) -> bool {
        false
    }
    /// Open a finished video in KetChi (its subtitles are inside the file).
    fn watch_in_ketchi(&mut self, _item: &Item) {}
    /// The app's own folder for its settings file.
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        None
    }
    /// Folders a download can go to: (what to call it, its path).
    fn folders(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// Back on the home screen: leave the app (downloads carry on).
    fn leave(&mut self) {}
    /// Told every frame: how many downloads are moving and their speed in bytes a second, and
    /// whether the user wants a notification and downloads to carry on in the background. The
    /// phone keeps the app working (foreground service, wake lock) only while `active > 0`.
    fn running(&mut self, _active: usize, _speed: f64, _notify: bool, _background: bool) {}
    /// The "Pause while Battery Saver is on" setting, told every frame.
    fn set_saver_pause(&mut self, _on: bool) {}
    /// Whether the phone lets the app run without battery restrictions; None where unknown.
    fn battery_unrestricted(&mut self) -> Option<bool> {
        None
    }
    /// Asks the phone to let the app run without battery restrictions.
    fn ask_battery(&mut self) {}
    /// Whether the phone lets the app show notifications; None where unknown.
    fn notifications_allowed(&mut self) -> Option<bool> {
        None
    }
    /// Asks the phone to let the app show notifications (or opens its notification settings).
    fn ask_notifications(&mut self) {}
    /// Opens a web page in the phone's browser.
    fn open_url(&mut self, _url: &str) {}
    /// Storage permission, where the phone needs one to save (Android 8 and 9): Some(given).
    fn storage_allowed(&mut self) -> Option<bool> {
        None
    }
    fn ask_storage(&mut self) {}
    /// Android's own settings page for a permission ("notifications", "battery", "storage"),
    /// where the user can change or take it back.
    fn open_permission_settings(&mut self, _which: &str) {}
    /// Gives a picked folder's access back (then downloads go to the default folder); false if
    /// that didn't work.
    fn release_folder(&mut self, _tree: &str) -> bool {
        false
    }
    /// A finished download still waits to be moved into this picked folder.
    fn folder_in_use(&mut self, _tree: &str) -> bool {
        false
    }
    /// The debug app keeps logs that can be shared.
    fn has_logs(&self) -> bool {
        false
    }
    /// Sends the logs with the phone's Share sheet.
    fn share_logs(&mut self) {}
    /// Opens the phone's folder picker (the app gets access to that one folder only).
    fn pick_folder(&mut self) {}
    /// A folder just picked there, once (a value for the folder setting).
    fn take_picked_folder(&mut self) -> Option<String> {
        None
    }
    /// A download was added to go to `folder` (a picked folder is filled when it finishes).
    fn download_added(&mut self, _id: Id, _folder: &str) {}
    /// The name of the picked folder a finished download was moved into, if it was.
    fn moved_to(&mut self, _id: Id) -> Option<String> {
        None
    }
    /// The share sheet for a download: its saved file once done, its link before.
    fn share_item(&mut self, item: &Item) {
        if item.status == St::Done && !item.folder.is_empty() {
            self.share(&format!("{}/{}", item.folder.trim_end_matches('/'), item.name));
        } else {
            self.share(&item.url);
        }
    }
    /// The phone's file picker can choose a .torrent file (it comes back like a shared link).
    fn can_pick_torrent(&self) -> bool {
        false
    }
    fn pick_torrent(&mut self) {}
    /// Opens a page in Firefox itself (the extension installs from there); without Firefox,
    /// offers Firefox in the phone's app store instead.
    fn open_in_firefox(&mut self, url: &str) {
        self.open_url(url);
    }
    /// A link has come in from the Firefox extension (through `bandwidthgoblin://add?url=…`)
    /// since the app started.
    fn extension_linked(&mut self) -> bool {
        false
    }
    /// A message the phone wants shown once ("No app on this phone opens .zip files").
    fn take_notice(&mut self) -> Option<String> {
        None
    }
}

/// For tests and for places with nothing to give.
pub struct NoHost;

impl Host for NoHost {
    fn read_clipboard(&mut self) -> Option<String> {
        None
    }
    fn write_clipboard(&mut self, _text: &str) {}
}

/// A video file, by its name (what a movie app can play).
pub fn is_video(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "ts" | "3gp")
}

/// The folder entry that opens the phone's folder picker instead of being a folder.
pub const PICK_FOLDER: &str = "pick:";

#[cfg(test)]
mod fraction_tests {
    use super::*;

    #[test]
    fn never_full_before_done() {
        let mut it = Item { id: 1, name: "x".into(), kind: Kind::Direct, status: St::Downloading, total: Some(100_000_000), done: 99_999_999, speed: 0.0, eta: None, by_network: vec![], folder: String::new(), networks: None, waiting: false, unanswered: false, url: String::new() };
        assert!(it.fraction() < 1.0);
        assert_eq!(crate::fmt::percent(it.fraction()), "99%");
        it.done = 100_000_000;
        assert_eq!(crate::fmt::percent(it.fraction()), "99%", "all bytes in, but not Done yet");
        it.status = St::Done;
        assert_eq!(crate::fmt::percent(it.fraction()), "100%");
    }
}

/// A folder setting that is a folder picked with the phone's picker (a content:// tree).
pub fn is_picked_folder(folder: &str) -> bool {
    folder.starts_with("content://")
}

/// With a VPN on, it is the only network the engine gets (as on the computers): whoever turned it
/// on wants nothing to go around it. Android lists a VPN only to the apps it carries, so one that
/// leaves this app out isn't in the list and counts as no VPN. When it goes off, the others are back.
pub fn vpn_only(mut nets: Vec<PlatformNet>) -> Vec<PlatformNet> {
    if nets.iter().any(|n| n.label == "VPN") {
        nets.retain(|n| n.label == "VPN");
    }
    nets
}

#[cfg(test)]
mod vpn_tests {
    use super::*;

    fn net(label: &str, iface: &str) -> PlatformNet {
        PlatformNet { label: label.into(), kind: NetKind::UsbEthernet, interfaces: vec![iface.into()] }
    }

    #[test]
    fn a_vpn_is_the_only_way_out_while_it_is_on() {
        let off = vec![net("Mobile data", "rmnet1"), net("Wi-Fi", "wlan0")];
        assert_eq!(vpn_only(off.clone()).len(), 2, "no VPN: all networks");
        let mut on = off.clone();
        on.push(net("VPN", "tun0"));
        let only = vpn_only(on);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].interfaces, vec!["tun0".to_owned()]);
        // Off again: both are back.
        assert_eq!(vpn_only(off).len(), 2);
    }
}

/// Whether a link may start by itself (the engine's shared rules, Engine::may_start).
#[derive(Clone, Debug, PartialEq)]
pub enum StartCheck {
    /// Still being looked up: no countdown yet.
    Looking,
    Yes,
    /// It waits for the user; the one line that says why.
    Ask(String),
}

//! App state, the frame loop, and the sheets (New download, Settings, About).

use crate::anim::{Drift, Roll};
use crate::draw::{self, Icon, Weight};
use crate::pet::{Mood, Pet};
use crate::theme::{self, Pal, Situation};
use bandwidthgoblin_core::{DownloadId, DownloadView, Engine, EngineConfig, NetworkView, SoundFormat, Status};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, StrokeKind};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How the window is divided this frame. Worked out from its size alone, so any shape of
/// window gets a layout made for it: wide ones put the panel beside the list, tall or
/// narrow ones put it on top.
#[derive(Clone, Copy)]
pub struct Shape {
    pub stacked: bool,
    pub hero: Rect,
    pub side: Rect,
    /// How much larger than the design's size the panel's big figures are drawn (1.0 to 1.22).
    pub scale: f32,
    pub slide: f32,
    /// The whole window.
    pub full: Rect,
}

impl Shape {
    /// Below this width the panel goes on top of the list.
    pub const STACK_BELOW: f32 = 860.0;
    /// The title row's height in a narrow window.
    pub const TITLE: f32 = 52.0;

    /// `slide` is how far the panel is in: 1 beside the list, 0 gone (a narrow window),
    /// in between while it slides.
    pub fn of(full: Rect, slide: f32) -> Self {
        let (w, h) = (full.width(), full.height());
        // About a third of the window, within what the panel's contents can use.
        let hero_w = (w * 0.34).clamp(348.0, 480.0);
        let hero = Rect::from_min_size(full.min, vec2(hero_w, h));
        let scale = (hero_w / 372.0).min(h / 640.0).clamp(1.0, 1.22);
        // The list takes the room the panel leaves, and moves down under the title row
        // that is left behind when the panel has gone.
        let side = Rect::from_min_max(pos2(full.left() + hero_w * slide, full.top() + Self::TITLE * (1.0 - slide)), full.max);
        Self { stacked: w < Self::STACK_BELOW, hero, side, scale, slide, full }
    }
}

/// The widest the list's column gets; on a very wide window it is centred rather than stretched.
pub const COLUMN: f32 = 1180.0;
const MIB: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// "system", "light" or "dark".
    pub theme: String,
    pub detailed: bool,
    /// 60 or 120.
    pub fps: u32,
    /// 30 fps and no idle motion, for slow computers.
    pub performance: bool,
    pub slow_mode: bool,
    pub slow_limit_mb: u64,
    pub max_active: usize,
    /// Networks the user switched off, by id.
    pub skipped_networks: Vec<String>,
    /// Ask before a network that was never seen before is used. Off: it joins in by itself.
    pub ask_networks: bool,
    /// Say so when one has joined in by itself.
    pub tell_networks: bool,
    /// Every network seen so far (with `ask_networks`: and answered for), by id.
    pub known_networks: Vec<String>,
    /// The total speed limit in MB/s; none = no limit.
    pub speed_limit_mb: Option<u64>,
    /// Where downloads are saved; none = the system's Downloads folder.
    pub download_dir: Option<String>,
    /// The user's own names for networks, by id.
    pub network_names: std::collections::BTreeMap<String, String>,
    /// Videos no taller than this; none = the best there is.
    pub video_height: Option<u32>,
    /// AV1 instead of H.264 for videos.
    pub video_av1: bool,
    /// Finished torrents are shared with others until as much was sent as downloaded.
    pub seed: bool,
    /// Whether other people's torrent programs may connect to this one: it opens a port at the router.
    pub reachable: bool,
    /// Only a video's sound, as an M4A file.
    pub audio_only: bool,
    /// With `audio_only`: the kind of file the sound is saved as.
    pub sound: SoundFormat,
    /// How the choice of MP3 was kept before there was `sound`: read once, never written.
    #[serde(skip_serializing)]
    pub audio_mp3: bool,
    /// The icon chosen for a network, by id (a key of `NET_ICONS`); none = by its kind.
    pub network_icons: std::collections::BTreeMap<String, String>,
    /// Fetch a video's subtitles with it: its own language, then English.
    pub subtitles: bool,
    /// The most data a network may carry, in GB, by id; none = no limit. (The engine cannot
    /// hold a network to it yet.)
    pub data_caps: std::collections::BTreeMap<String, u32>,
    /// The most a network may carry a second, in MB, by id; none = no limit but the total one.
    pub net_limits: std::collections::BTreeMap<String, u64>,
    /// Whether a copied link may be put in the box of New download.
    pub read_clipboard: bool,
    /// Whether the browser extension may send links.
    pub from_browser: bool,
    /// The page that explains the permissions was seen.
    pub permissions_seen: bool,
}

/// The icons a network can wear: (what is saved, what it is called, the drawing).
pub const NET_ICONS: [(&str, &str, Icon); 11] = [
    ("wifi", "Wi-Fi", Icon::Wifi),
    ("hotspot", "Hotspot", Icon::Hotspot),
    ("iphone", "iPhone", Icon::IPhone),
    ("android", "Android", Icon::Android),
    ("phone", "Phone", Icon::Phone),
    ("dongle", "Dongle", Icon::Dongle),
    ("lan", "LAN", Icon::Lan),
    ("router", "Router", Icon::Router),
    ("cellular", "Mobile data", Icon::Cellular),
    ("computer", "Computer", Icon::Ethernet),
    ("globe", "Internet", Icon::Globe),
];

/// "Show in Finder" on a Mac, "Show in folder" elsewhere: the same words wherever it is offered.
pub const SHOW_IN_FOLDER: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };

impl Default for Settings {
    fn default() -> Self {
        Self { theme: "system".into(), detailed: false, fps: 60, performance: false, slow_mode: false, slow_limit_mb: 2, max_active: 2, skipped_networks: Vec::new(), ask_networks: false, tell_networks: true, known_networks: Vec::new(), speed_limit_mb: None, download_dir: None, network_names: Default::default(), video_height: None, video_av1: false, network_icons: Default::default(), subtitles: true, data_caps: Default::default(), net_limits: Default::default(), seed: false, reachable: false, audio_only: false, audio_mp3: false, sound: SoundFormat::M4a, read_clipboard: false, from_browser: false, permissions_seen: false }
    }
}

/// The heights a video can be kept to, and what they are called.
const HEIGHTS: [(Option<u32>, &str); 6] = [(None, "Best"), (Some(2160), "4K"), (Some(1440), "1440p"), (Some(1080), "1080p"), (Some(720), "720p"), (Some(480), "480p")];

impl Settings {
    fn video(&self) -> bandwidthgoblin_core::VideoPrefs {
        bandwidthgoblin_core::VideoPrefs { max_height: self.video_height, av1: self.video_av1, subtitles: self.subtitles, audio_only: self.audio_only, sound: self.sound }
    }

    /// The settings with another quality for one video: a place in `HEIGHTS`, or past its end
    /// for the sound alone.
    fn video_as(&self, choice: usize) -> bandwidthgoblin_core::VideoPrefs {
        let Some((height, _)) = HEIGHTS.get(choice) else { return bandwidthgoblin_core::VideoPrefs { audio_only: true, ..self.video() } };
        // Above 1080p there is only AV1 / VP9.
        bandwidthgoblin_core::VideoPrefs { max_height: *height, av1: self.video_av1 || height.is_some_and(|h| h > 1080), audio_only: false, ..self.video() }
    }

    /// Takes every value on its own, so that one that can't be used costs only itself. Also says
    /// whether all of them could.
    fn read(bytes: &[u8]) -> (Self, bool) {
        if let Ok(all) = serde_json::from_slice(bytes) {
            return (all, true);
        }
        let mut good = Self::default();
        if let Ok(serde_json::Value::Object(given)) = serde_json::from_slice(bytes) {
            for (key, value) in given {
                let Ok(serde_json::Value::Object(mut so_far)) = serde_json::to_value(&good) else { break };
                so_far.insert(key, value);
                if let Ok(next) = serde_json::from_value(serde_json::Value::Object(so_far)) {
                    good = next;
                }
            }
        }
        (good, false)
    }

    /// A version that didn't ask yet read copied links and took the browser's: for whoever had it
    /// that goes on, and the page that comes up now says so.
    fn from_before(&mut self, bytes: &[u8]) {
        if !String::from_utf8_lossy(bytes).contains("\"read_clipboard\"") {
            (self.read_clipboard, self.from_browser) = (true, true);
        }
    }

    /// Keeps hand-edited or old values inside what the controls can show.
    fn tidy(&mut self) {
        if std::mem::take(&mut self.audio_mp3) && self.sound == SoundFormat::M4a {
            self.sound = SoundFormat::Mp3;
        }
        self.max_active = self.max_active.clamp(1, 4);
        self.fps = if self.fps >= 120 { 120 } else { 60 };
        self.slow_limit_mb = self.slow_limit_mb.clamp(1, 200);
        self.speed_limit_mb = self.speed_limit_mb.map(|mb| mb.clamp(1, 200));
        self.network_names.retain(|_, name| {
            *name = name.trim().chars().take(24).collect();
            !name.is_empty()
        });
        self.network_icons.retain(|_, key| NET_ICONS.iter().any(|(k, ..)| k == key));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sheet {
    None,
    New,
    Settings,
    About,
    Permissions,
    Confirm,
}

/// A question asked before something is thrown away.
#[derive(Clone, Copy, PartialEq)]
pub enum Confirm {
    Cancel(DownloadId),
    Remove(DownloadId),
    Delete(DownloadId),
    ClearFinished,
    EraseAll,
}

/// The Detailed list's filter menu.
#[derive(Clone, Copy, PartialEq)]
pub enum ListFilter {
    All,
    InProgress,
    Finished,
    Attention,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    All,
    Active,
    Done,
}

/// The open file picker; it answers without the window having to wait for it.
type TorrentPick = std::pin::Pin<Box<dyn std::future::Future<Output = Option<rfd::FileHandle>>>>;

/// Draws a frame when the file picker has its answer.
struct Redraw(egui::Context);

impl std::task::Wake for Redraw {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.request_repaint();
    }
}

pub enum Action {
    Pause(DownloadId),
    Resume(DownloadId),
    PauseAll,
    ResumeAll,
    Remove(DownloadId, bool),
    ClearFinished,
    Reveal(PathBuf),
    CopyLink(String),
    Select(DownloadId),
    /// Open a download's own page, or (None) go back to the list.
    Page(Option<DownloadId>),
    /// Forgets all the app has stored: the list, the settings, the counts.
    EraseAll,
    ToggleNetwork(String),
    /// Takes one that isn't connected any more off the list.
    ForgetNetwork(String),
    Open(Sheet),
    Ask(Confirm),
    Submit,
    PickTorrent,
}

/// The parts of the window that arrive one after another, each from its own side, as the
/// opening picture steps aside.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    /// The panel with the big figure: from the left (from the top when it is stacked).
    Panel,
    /// The mark, the name and the Simple/Detailed switch: from the top.
    Brand,
    /// The list's toolbar: from the top.
    Toolbar,
    /// The list itself: from the right.
    List,
    /// The line under the list: from the bottom.
    Footer,
    /// The cat button and its words: from the bottom.
    Cat,
}

/// How long the opening picture holds, how long it takes to fade, and how long after the
/// hold the last part of the window has landed.
const INTRO_HOLD: f64 = 1.75;
const INTRO_LEAVE: f64 = 0.42;
const INTRO_ARRIVE: f64 = 0.85;

/// Where the drawing has got to: taken before a part is drawn, and given to `App::land` after.
pub fn drawn_so_far(ui: &egui::Ui) -> egui::layers::ShapeIdx {
    ui.ctx().graphics(|g| g.get(ui.layer_id()).map_or(egui::layers::ShapeIdx(0), |list| list.next_idx()))
}

/// What `App::hold` found: how far the hold has got (0 to 1), whether it has just gone all
/// the way, and whether the control was only tapped.
pub struct Held {
    pub progress: f32,
    pub fired: bool,
    pub tapped: bool,
}

/// Moves everything drawn since `from` by `offset`, and fades it to `shown` (1 = as drawn).
/// Only the picture moves; what can be clicked stays where it was laid out.
pub fn shift(ui: &egui::Ui, from: egui::layers::ShapeIdx, offset: egui::Vec2, shown: f32) {
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        let end = list.next_idx();
        if shown < 1.0 {
            for i in from.0..end.0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |s| egui::epaint::shape_transform::adjust_colors(&mut s.shape, move |c| *c = c.gamma_multiply(shown)));
            }
        }
        if offset != egui::Vec2::ZERO {
            list.transform_range(from, end, egui::emath::TSTransform::from_translation(offset));
        }
    });
}

/// Developer hooks, set through environment variables: BG_SHOT=<png path> saves a
/// picture of the window after BG_SHOT_AFTER seconds and quits; BG_MEASURE=<secs>
/// prints the frame rate and quits.
struct Dev {
    unplug: Option<String>,
    shot: Option<PathBuf>,
    shot_after: f64,
    shot_sent: bool,
    shot_done: Arc<AtomicBool>,
    measure: Option<f64>,
    frames: u64,
    cpu: f32,
    started: Instant,
    /// With BG_MEASURE: what the frames were drawn for, and who asked for them.
    why: std::collections::BTreeMap<&'static str, u64>,
    causes: std::collections::BTreeMap<String, u64>,
}

/// The app's own page, which a double click on its logo opens.
const REPO: &str = "https://github.com/artsbyankit/BandwidthGoblin";

pub struct App {
    pub engine: Engine,
    pub settings: Settings,
    saved: Settings,
    settings_path: PathBuf,
    pub downloads: Vec<Arc<DownloadView>>,
    /// What was looked up on the disk away from the drawing: the room left, and whether the
    /// chosen folder is there.
    looked: Arc<std::sync::Mutex<Option<(Option<u64>, bool)>>>,
    folder_there: bool,
    /// The chosen folder as it was last looked for from here.
    folder_asked: Option<String>,
    /// A look at the drive is still under way: one that hangs must not be joined by more.
    looking: Arc<AtomicBool>,
    /// Who opens torrent files, as asked on a thread of its own.
    opener_said: Arc<std::sync::Mutex<Option<crate::opens::Opener>>>,
    /// The folder picker while it is open, and whether it is for the settings being edited.
    folder_pick: Option<(TorrentPick, bool)>,
    taken_in: Instant,
    pub networks: Vec<NetworkView>,
    /// New networks to say something about, by id: the first has the card.
    fresh: Vec<String>,
    /// When the card came up.
    fresh_at: f64,
    pub history: Vec<f32>,
    refreshed: f64,
    completed_seen: Option<usize>,
    pub selected: Option<DownloadId>,
    /// The download whose own page is open in place of the list.
    pub page: Option<DownloadId>,
    /// The torrent's list of files is open on its page.
    pub files_open: bool,
    /// Where the search control was drawn last frame: the pointer coming to it opens it.
    pub search_rect: Rect,
    /// How far a download's page is scrolled, how far it can be, and whose page it is.
    pub page_scroll: f32,
    pub page_over: f32,
    pub page_of: Option<DownloadId>,
    pub filter: Filter,
    pub sheet: Sheet,
    pub confirm: Option<Confirm>,
    /// Settings are edited on a copy and applied on Save.
    draft: Settings,
    settings_page: usize,
    default_dir: PathBuf,
    pub free: Option<u64>,
    free_checked: f64,
    pub search: String,
    pub focus_search: bool,
    pub list_filter: ListFilter,
    pub filter_open: bool,
    new_url: String,
    new_error: String,
    focus_field: bool,
    /// The New download sheet is open in a window in front, and for how many
    /// more frames the clipboard's answer to it is awaited (time won't do: a slow computer can
    /// take long over one frame).
    box_ready: bool,
    clipboard_wait: u8,
    /// For the download being added alone: the networks left out of it, and its quality (see
    /// `Settings::video_as`; none = as the settings say).
    new_skip: Vec<String>,
    new_quality: Option<usize>,
    /// What is in the box and since when: a link is looked at once it has stood there a moment.
    new_seen: (String, f64),
    new_preview: Option<Arc<bandwidthgoblin_core::Found>>,
    /// Its picture, with the link it belongs to.
    new_picture: Option<(String, egui::TextureHandle)>,
    /// The file picker for a .torrent, while it is open.
    torrent_pick: Option<TorrentPick>,
    pub pet: Pet,
    pub g1: Drift,
    pub g2: Drift,
    /// The glow's colour at nine places across the panel (see `hero`).
    pub glow_cols: [Drift; 9],
    /// The glow moves 24 times a second, whatever the screen and the settings: the step it
    /// last moved on, and whether it is still on its way somewhere.
    pub glow_tick: f64,
    pub glow_moving: bool,
    /// Each network's threads in the Simple panel's picture, by the network's id.
    pub threads: std::collections::HashMap<String, crate::page::Threads>,
    /// How far the point where the threads meet has opened (0 to 1).
    pub join_grown: f32,
    pub shown_speed: f64,
    /// The time this frame, and until when a one-off animation still needs frames.
    pub now: f64,
    /// When the frame before this one was drawn.
    before: f64,
    /// The time since the frame before.
    pub dt: f32,
    pub anim_until: f64,
    /// Until when something that is rising into place needs frames.
    pub rise_until: std::cell::Cell<f64>,
    /// Rolling figures, by name ("speed", "title").
    pub rolls: std::collections::HashMap<&'static str, Roll>,
    /// Words that roll in and away, by place.
    pub words: std::collections::HashMap<&'static str, Roll>,
    /// When the opening picture began; none once it has stepped aside.
    intro_at: Option<f64>,
    speed_sampled: f64,
    /// When the hero body last changed (layout or situation): it rises in from there.
    pub rise_at: f64,
    last_view: (bool, Situation),
    sheet_at: f64,
    /// When the sheet on show last changed (also from one sheet to another).
    sheet_changed_at: f64,
    sheet_scroll: f32,
    /// The sheet's card as last drawn, and when the last sheet was closed: it shrinks away.
    sheet_shell: egui::Vec2,
    sheet_closed_at: f64,
    /// Another copy of the app was started: bring this window forward.
    wake_window: bool,
    /// Which of the two icons is worn; `None` before the first.
    icon_dark: Option<bool>,
    /// Who opens .torrent files, and when that was asked (the Settings page shows it).
    opener: (crate::opens::Opener, f64),
    /// Pressing the button there changed nothing.
    opener_stuck: bool,
    /// When each download first appeared in the list, for its entrance.
    pub born: std::collections::HashMap<DownloadId, f64>,
    /// When the list was last swapped (tab, filter, layout): its rows rise in again from there.
    pub list_at: f64,
    /// When a download's page was opened or left.
    page_at: f64,
    /// The speed chart's readings, each stamped with when it came, and its eased height.
    pub chart_samples: std::collections::VecDeque<(f64, f32)>,
    pub chart_scale: f32,
    pub chart_vel: f32,
    pub menu_at: f64,
    /// When each download finished while the app was open: its tick pops in.
    pub done_at: std::collections::HashMap<DownloadId, f64>,
    pub hold: f32,
    pub shape: Shape,
    /// The download the cancel button was pressed on, and whether that press already fired.
    pub hold_id: Option<egui::Id>,
    /// Figures in list rows that roll when they change, by what they are and whose.
    pub row_rolls: std::collections::HashMap<(u8, DownloadId), Roll>,
    pub hold_fired: bool,
    about_from_settings: bool,
    /// The download the chart's readings belong to.
    chart_id: Option<DownloadId>,
    /// The selected download's speed, sampled twice a second like the big total.
    pub shown_dl_speed: f64,
    /// The widest picture the graphics card takes.
    card_allows: Option<usize>,
    pub actions: Vec<Action>,
    pub mark: egui::TextureHandle,
    /// Where and when the logo was last clicked, and whether that opened About.
    logo: Option<(Rect, f64, bool)>,
    dark_applied: Option<bool>,
    /// Light to dark and back: a picture of the window as it was, fading over the new look.
    fade: Fade,
    last_frame: Instant,
    /// No graphics card (a virtual machine, say): the processor draws every frame.
    no_card: bool,
    /// When the window was last in front, or something was done in it.
    touched: f64,
    /// Where the window is and how big, and since when.
    place: ((Option<egui::Rect>, egui::Vec2), Instant),
    dev: Dev,
}

fn home() -> PathBuf {
    // Git Bash sets HOME on Windows too, in a form Windows itself can't read.
    let (first, second) = if cfg!(windows) { ("USERPROFILE", "HOME") } else { ("HOME", "USERPROFILE") };
    std::env::var_os(first).or_else(|| std::env::var_os(second)).map_or_else(|| PathBuf::from("."), PathBuf::from)
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = crate::dev_var("BG_DATA_DIR") {
        return dir.into();
    }
    // A test that didn't name a folder of its own must never open the user's.
    if cfg!(test) {
        panic!("a test needs BG_DATA_DIR");
    }
    // Its own folder, so it never touches the Electron app's data.
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/BandwidthGoblin Rust")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map_or_else(home, PathBuf::from).join("BandwidthGoblin Rust")
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".local/share")).join("bandwidthgoblin-rust")
    }
}

/// The folder downloads go to unless another is chosen. Elsewhere than on macOS it may have been
/// moved or have a name in the system's language ("Téléchargements"), so the system is asked.
fn downloads_dir() -> PathBuf {
    #[cfg(not(target_os = "macos"))]
    if let Some(dir) = directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(Path::to_path_buf)) {
        return dir;
    }
    home().join("Downloads")
}

/// A folder, or while it isn't there the one it will be in.
fn nearest(folder: &Path) -> &Path {
    folder.ancestors().find(|up| up.is_dir()).unwrap_or(folder)
}

fn setup_fonts(ctx: &egui::Context) {
    // All text is Inter: one variable font file, set in several weights (headlines are the
    // same face, bolder). It travels inside the app (SIL Open Font License; see fonts/), so
    // it looks the same on every system.
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let system = Some(Arc::new(include_bytes!("../fonts/Inter.ttf").to_vec()));
    for (name, weight) in [("medium", 500.0), ("thin", 200.0), ("light", 300.0), ("semi", 600.0), ("display", 700.0)] {
        let mut list = fallback.clone();
        if let Some(bytes) = &system {
            let key = format!("system-{name}");
            let tweak = egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([(b"wght", weight)]), ..Default::default() };
            fonts.font_data.insert(key.clone(), Arc::new(egui::FontData::from_blob(bytes.clone(), 0).tweak(tweak)));
            list.insert(0, key);
        }
        let family = if name == "medium" { egui::FontFamily::Proportional } else { egui::FontFamily::Name(name.into()) };
        fonts.families.insert(family, list);
    }
    ctx.set_fonts(fonts);
    crate::fonts::install(ctx);
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        setup_fonts(&cc.egui_ctx);
        let data_dir = data_dir();
        let download_dir = crate::dev_var("BG_DOWNLOAD_DIR").map_or_else(downloads_dir, PathBuf::from);
        std::fs::create_dir_all(&data_dir)?;
        // Not fatal: the engine makes the folder again when a download starts.
        let _ = std::fs::create_dir_all(&download_dir);
        let settings_path = data_dir.join("settings.json");
        let mut settings = Settings::default();
        if let Ok(bytes) = std::fs::read(&settings_path) {
            let whole;
            (settings, whole) = Settings::read(&bytes);
            if !whole {
                // Something in it can't be used: kept, before it is written over.
                let _ = std::fs::write(settings_path.with_extension("json.bad"), &bytes);
            }
            settings.from_before(&bytes);
        }
        settings.tidy();
        let explain = !settings.permissions_seen;
        let default_dir = download_dir.clone();
        // BG_UNPLUG (dev): this network is "disconnected" 6 seconds in, and back at 14.
        let unplug = crate::dev_text("BG_UNPLUG");
        let engine = Engine::new(EngineConfig { data_dir, download_dir, networks: unplug.is_some().then(bandwidthgoblin_core::net::list_networks) })?;
        let ctx = cc.egui_ctx.clone();
        engine.set_waker(move || ctx.request_repaint());
        let mark = cc.egui_ctx.load_texture("mark", draw::mark_image(120), egui::TextureOptions::LINEAR);
        let env_secs = |name: &str| crate::dev_text(name).and_then(|v| v.parse::<f64>().ok());
        let mut app = Self {
            engine,
            saved: settings.clone(),
            settings,
            settings_path,
            downloads: Vec::new(),
            looked: Default::default(),
            folder_there: true,
            folder_asked: None,
            looking: Arc::default(),
            opener_said: Default::default(),
            folder_pick: None,
            taken_in: Instant::now(),
            networks: Vec::new(),
            fresh: Vec::new(),
            fresh_at: 0.0,
            history: Vec::new(),
            refreshed: -1.0,
            completed_seen: None,
            selected: None,
            page: None,
            files_open: false,
            search_rect: Rect::NOTHING,
            page_scroll: 0.0,
            page_over: 0.0,
            page_of: None,
            filter: Filter::All,
            sheet: match crate::dev_text("BG_SHEET").as_deref() {
                Some("new") => Sheet::New,
                Some("settings") => Sheet::Settings,
                Some("about") => Sheet::About,
                Some("permissions") => Sheet::Permissions,
                None if explain => Sheet::Permissions,
                _ => Sheet::None,
            },
            confirm: None,
            draft: Settings::default(),
            // BG_SETTINGS_PAGE (dev): which page of Settings is open, for pictures.
            settings_page: crate::dev_text("BG_SETTINGS_PAGE").and_then(|v| v.parse().ok()).unwrap_or(0),
            default_dir,
            free: None,
            free_checked: -10.0,
            search: crate::dev_text("BG_SEARCH").unwrap_or_default(),
            focus_search: false,
            list_filter: ListFilter::All,
            filter_open: false,
            new_url: String::new(),
            new_error: String::new(),
            focus_field: true,
            box_ready: false,
            clipboard_wait: 0,
            new_skip: Vec::new(),
            new_quality: None,
            new_seen: (String::new(), 0.0),
            new_preview: None,
            new_picture: None,
            torrent_pick: None,
            pet: Pet::default(),
            g1: Drift::new(Color32::from_rgb(0xee, 0xec, 0xe9)),
            g2: Drift::new(Color32::from_rgb(0xee, 0xec, 0xe9)),
            glow_cols: [Drift::new(Color32::from_rgb(0xee, 0xec, 0xe9)); 9],
            glow_tick: 0.0,
            glow_moving: false,
            threads: Default::default(),
            join_grown: 0.0,
            shown_speed: 0.0,
            now: 0.0,
            before: 0.0,
            dt: 0.0,
            anim_until: 0.0,
            rise_until: Default::default(),
            rolls: Default::default(),
            words: Default::default(),
            intro_at: Some(-1.0),
            speed_sampled: -1.0,
            rise_at: -10.0,
            last_view: (false, Situation::Empty),
            sheet_at: -10.0,
            sheet_changed_at: -10.0,
            sheet_scroll: 0.0,
            sheet_shell: egui::Vec2::ZERO,
            sheet_closed_at: -10.0,
            wake_window: false,
            icon_dark: None,
            opener: (crate::opens::Opener::Unknown, f64::MIN),
            opener_stuck: false,
            born: Default::default(),
            list_at: -10.0,
            page_at: -10.0,
            chart_samples: Default::default(),
            chart_scale: 0.0,
            chart_vel: 0.0,
            menu_at: -10.0,
            done_at: Default::default(),
            hold: 0.0,
            shape: Shape::of(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 720.0)), 1.0),
            hold_id: None,
            row_rolls: Default::default(),
            hold_fired: false,
            about_from_settings: false,
            chart_id: None,
            shown_dl_speed: 0.0,
            card_allows: None,
            actions: Vec::new(),
            mark,
            logo: None,
            dark_applied: None,
            fade: Fade::default(),
            last_frame: Instant::now(),
            touched: 0.0,
            no_card: cc.wgpu_render_state.as_ref().is_some_and(|r| r.adapter.get_info().device_type == eframe::wgpu::DeviceType::Cpu),
            place: ((None, egui::Vec2::ZERO), Instant::now()),
            dev: Dev {
                unplug,
                shot: crate::dev_var("BG_SHOT").map(PathBuf::from),
                shot_after: env_secs("BG_SHOT_AFTER").unwrap_or(3.0),
                shot_sent: false,
                shot_done: Arc::new(AtomicBool::new(false)),
                measure: env_secs("BG_MEASURE"),
                frames: 0,
                cpu: 0.0,
                started: Instant::now(),
                why: Default::default(),
                causes: Default::default(),
            },
        };
        app.draft = app.settings.clone();
        app.apply_settings();
        // Links given on the command line start downloading straight away.
        let known: Vec<String> = app.engine.downloads().into_iter().filter(still_there).map(|d| d.url).collect();
        for arg in std::env::args_os().skip(1).filter_map(|a| crate::opens::link_of(&a.to_string_lossy())).filter(|a| !known.contains(a)) {
            if let Err(why) = app.engine.add(&arg) {
                eprintln!("{arg}: {why}");
            }
        }
        Ok(app)
    }

    fn apply_settings(&mut self) {
        let s = &self.settings;
        // Slow mode can only slow things down: the lower of the two limits wins while it is on.
        let limit = if s.slow_mode { Some(s.speed_limit_mb.map_or(s.slow_limit_mb, |total| total.min(s.slow_limit_mb))) } else { s.speed_limit_mb };
        self.engine.set_speed_limit(limit.map(|mb| mb.clamp(1, 100_000).saturating_mul(MIB)));
        self.engine.set_max_active(s.max_active.clamp(1, 4));
        self.engine.set_data_caps(s.data_caps.iter().map(|(id, gb)| (id.clone(), *gb as u64 * 1_073_741_824)).collect());
        self.engine.set_network_limits(s.net_limits.iter().map(|(id, mb)| (id.clone(), (*mb).clamp(1, 100_000) * MIB)).collect());
        self.engine.set_seeding(s.seed);
        self.engine.set_open_to_browser(s.from_browser);
        // (The test that clicks everywhere must not open anything at the real router.)
        self.engine.set_reachable(s.reachable && !cfg!(test));
        self.engine.set_video_prefs(s.video());
        // The disk is asked here only about a folder just chosen; after that `refresh` looks, away
        // from the window, because a drive that is gone can take long to answer.
        if self.folder_asked != s.download_dir {
            self.folder_asked = s.download_dir.clone();
            self.folder_there = s.download_dir.as_ref().is_none_or(|d| Path::new(d).is_dir());
        }
        let chosen = s.download_dir.as_ref().map(PathBuf::from).filter(|_| self.folder_there);
        self.engine.set_download_dir(chosen.unwrap_or_else(|| self.default_dir.clone()));
        self.free_checked = -10.0;
        self.apply_networks();
    }

    /// Tells the engine which networks are off; every other one is used, also one connected later.
    fn apply_networks(&mut self) {
        self.engine.set_networks_known(self.settings.ask_networks.then(|| self.settings.known_networks.clone()));
        self.engine.set_networks_off(self.settings.skipped_networks.iter().cloned());
    }

    /// Looks for networks that were never here before.
    fn meet_networks(&mut self, now: f64) {
        let had = self.fresh.first().cloned();
        // Unplugged again before it was dealt with.
        self.fresh.retain(|id| self.networks.iter().any(|n| n.connected && n.network.id == *id));
        let new: Vec<String> = self.networks.iter().filter(|n| n.connected && !self.settings.known_networks.contains(&n.network.id)).map(|n| n.network.id.clone()).collect();
        if self.settings.known_networks.is_empty() {
            // The first start: these are simply the computer's networks.
            new.iter().for_each(|id| self.know_network(id));
            return;
        }
        for id in new {
            if !self.fresh.contains(&id) && (self.settings.ask_networks || self.settings.tell_networks) {
                self.fresh.push(id.clone());
            }
            if !self.settings.ask_networks {
                self.know_network(&id);
            }
        }
        // Only a word that it has joined in goes by itself; a question waits for its answer.
        let asks = self.fresh.first().is_some_and(|id| !self.settings.known_networks.contains(id));
        if !asks && !self.fresh.is_empty() && had == self.fresh.first().cloned() && now - self.fresh_at > 9.0 {
            self.fresh.remove(0);
        }
        if self.fresh.first() != had.as_ref() {
            self.fresh_at = now;
            self.animate_for(0.5);
        }
    }

    fn know_network(&mut self, id: &str) {
        for s in [&mut self.settings, &mut self.draft] {
            if !s.known_networks.iter().any(|known| known == id) {
                s.known_networks.push(id.to_owned());
            }
        }
    }

    /// A yes to a new network: it is known, and not switched off.
    fn use_network(&mut self, id: &str) {
        self.know_network(id);
        for s in [&mut self.settings, &mut self.draft] {
            s.skipped_networks.retain(|s| s != id);
        }
    }

    /// The card at the bottom of the list about a network that was just connected.
    fn network_card(&mut self, ui: &mut egui::Ui, pal: &Pal, side: Rect, now: f64) {
        let live = self.live();
        let Some(n) = self.fresh.first().and_then(|id| self.networks.iter().find(|n| n.network.id == *id)).cloned() else { return };
        let id = n.network.id.clone();
        let asks = !self.settings.known_networks.contains(&id);
        let k = if self.motion() { crate::anim::Motion::Spatial.at((now - self.fresh_at) as f32) } else { 1.0 };
        if now - self.fresh_at < 0.6 {
            self.animate_for(0.1);
        }
        let size = vec2((side.width() - 32.0).min(430.0), 96.0);
        let r = Rect::from_center_size(pos2(side.center().x, side.bottom() - 56.0 - size.y / 2.0 + 24.0 * (1.0 - k)), size);
        let p = &ui.painter().with_clip_rect(side);
        // Nothing under the card is to be clicked through it.
        ui.interact(r, egui::Id::unique("net-card"), Sense::CLICK);
        p.rect_filled(r.expand(1.0), 19.0, pal.line);
        p.rect_filled(r, 18.0, pal.sheet);
        draw::icon(p, pos2(r.left() + 28.0, r.top() + 29.0), 20.0, pal.ink, 1.5, self.network_icon(&n));
        let name = self.network_name(&n);
        let (title, note) = if asks { (format!("New connection: {name}"), "Use it for your downloads too?") } else if n.network.label == bandwidthgoblin_core::net::VPN { (format!("{name} connected"), "Downloads go through it and nothing goes around it") } else { (format!("{name} connected"), "It joins your downloads by itself") };
        let left = r.left() + 50.0;
        draw::text_ex(p, pos2(left, r.top() + 21.0), Align2::LEFT_CENTER, &title, 13.5, Weight::Medium, pal.ink, 0.0, r.right() - left - 16.0);
        draw::text_ex(p, pos2(left, r.top() + 39.0), Align2::LEFT_CENTER, note, 11.5, Weight::Medium, pal.muted, 0.0, r.right() - left - 16.0);
        let y = r.bottom() - 22.0;
        let other = if asks { "Always add automatically" } else { "Don't show me again" };
        if link(ui, p, pos2(r.left() + 18.0, y), Align2::LEFT_CENTER, other, 11.5, pal.muted, pal.ink, "net-card-ask", live).clicked() {
            for s in [&mut self.settings, &mut self.draft] {
                // From here on they join in without a word.
                (s.ask_networks, s.tell_networks) = (false, false);
            }
            self.use_network(&id);
            self.fresh.retain(|f| *f != id);
        }
        let yes = Rect::from_min_size(pos2(r.right() - 78.0, y - 14.0), vec2(64.0, 28.0));
        let no = Rect::from_min_size(pos2(yes.left() - 88.0, y - 14.0), vec2(80.0, 28.0));
        if pill_button(ui, p, yes, if asks { "Use it" } else { "OK" }, 12.0, Some(pal.button), None, pal.button_ink, "net-card-yes", live).clicked() {
            self.use_network(&id);
            self.fresh.retain(|f| *f != id);
        }
        // Without this one there would be nothing to download through: Pause is for that.
        let others = self.networks.iter().any(|n| n.connected && n.network.id != id && self.settings.known_networks.contains(&n.network.id) && !self.settings.skipped_networks.contains(&n.network.id));
        if others && pill_button(ui, p, no, if asks { "Not now" } else { "Don't use" }, 12.0, None, Some(pal.line), pal.ink, "net-card-no", live).clicked() {
            // Switched off like any other: it can be switched on in the list at any time.
            self.know_network(&id);
            for s in [&mut self.settings, &mut self.draft] {
                if !s.skipped_networks.contains(&id) {
                    s.skipped_networks.push(id.clone());
                }
            }
            self.fresh.retain(|f| *f != id);
        }
        if self.fresh.first() != Some(&id) {
            self.fresh_at = now;
        }
    }

    fn refresh(&mut self, ctx: &egui::Context, now: f64) {
        if now - self.refreshed < 0.1 {
            return;
        }
        self.refreshed = now;
        let rank = |s: &Status| match s {
            Status::Downloading | Status::Starting => 0,
            Status::Paused => 1,
            Status::Failed(_) => 2,
            Status::Queued => 3,
            Status::Completed => 4,
        };
        let mut downloads: Vec<Arc<DownloadView>> = self.engine.downloads().into_iter().map(Arc::new).collect();
        downloads.sort_by_key(|d| (rank(&d.status), std::cmp::Reverse(d.added_at)));
        let running: std::collections::HashSet<DownloadId> = self.downloads.iter().filter(|old| old.status != Status::Completed).map(|old| old.id).collect();
        for d in &downloads {
            if d.status == Status::Completed && running.contains(&d.id) {
                self.done_at.insert(d.id, now);
                self.anim_until = self.anim_until.max(now + 0.5);
            }
        }
        let completed = downloads.iter().filter(|d| d.status == Status::Completed).count();
        if self.completed_seen.is_some_and(|seen| completed > seen) {
            self.pet.finished(now);
        }
        self.completed_seen = Some(completed);
        self.downloads = downloads;
        let there: std::collections::HashSet<DownloadId> = self.downloads.iter().map(|d| d.id).collect();
        self.born.retain(|id, _| there.contains(id));
        self.done_at.retain(|id, _| there.contains(id));
        self.row_rolls.retain(|(_, id), _| there.contains(id));
        self.networks = self.engine.networks();
        self.meet_networks(now);
        self.history = self.engine.speed_history();
        // Looked up away from the window: a network drive that is gone can take long to say so.
        if now - self.free_checked > 3.0 && !self.looking.swap(true, Ordering::Relaxed) {
            self.free_checked = now;
            let (into, chosen) = (self.engine.download_dir(), self.settings.download_dir.clone());
            let (looked, looking, ctx) = (self.looked.clone(), self.looking.clone(), ctx.clone());
            std::thread::spawn(move || {
                let there = chosen.is_none_or(|dir| Path::new(&dir).is_dir());
                // (The BandwidthGoblin folder is only made when the first file goes there.)
                let found = (crate::fmt::free_space(nearest(&into)), there);
                *looked.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
                looking.store(false, Ordering::Relaxed);
                ctx.request_repaint();
            });
        }
        let looked = self.looked.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((free, there)) = looked {
            self.free = free;
            // The drive with the chosen folder came or went.
            if there != self.folder_there {
                self.folder_there = there;
                self.apply_settings();
                self.free_checked = now;
            }
        }
    }

    /// Takes in what came from outside: links another copy of the app was started with, and
    /// files opened in Finder. Also while the window is hidden; it is then shown.
    fn take_in(&mut self, ctx: &egui::Context) {
        self.taken_in = Instant::now();
        let inbox = data_dir().join("inbox.txt");
        let mut links: Vec<String> = Vec::new();
        // Moved aside first, so that nothing written meanwhile is lost with it.
        let mine = inbox.with_extension("taken");
        if std::fs::rename(&inbox, &mine).is_ok() {
            links.extend(std::fs::read_to_string(&mine).unwrap_or_default().lines().filter_map(crate::opens::link_of));
            let _ = std::fs::remove_file(&mine);
            self.wake_window = true;
        }
        #[cfg(target_os = "macos")]
        links.extend(crate::opens::handed::take(ctx));
        self.wake_window |= !links.is_empty();
        let mut had: std::collections::HashSet<String> = if links.is_empty() { Default::default() } else { self.engine.downloads().into_iter().filter(still_there).map(|d| d.url).collect() };
        for link in links {
            if had.insert(link.clone()) {
                let _ = self.engine.add(&link);
            }
        }
        if std::mem::take(&mut self.wake_window) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// True while a download really runs: one that waits for a network moves nothing.
    pub fn flowing(&self) -> bool {
        self.downloads.iter().any(|d| matches!(d.status, Status::Downloading | Status::Starting) && !d.waiting)
    }

    pub fn situation(&self) -> Situation {
        let any = |f: fn(&Status) -> bool| self.downloads.iter().any(|d| f(&d.status));
        if any(|s| matches!(s, Status::Downloading | Status::Starting)) {
            Situation::Downloading
        } else if any(|s| matches!(s, Status::Failed(_))) {
            Situation::Error
        } else if any(|s| matches!(s, Status::Paused | Status::Queued)) {
            Situation::Paused
        } else {
            Situation::Empty
        }
    }

    /// The download the Detailed panel is about.
    pub fn current(&self) -> Option<&DownloadView> {
        self.selected.and_then(|id| self.downloads.iter().find(|d| d.id == id)).or_else(|| self.downloads.first()).map(|d| &**d)
    }

    /// A network's name; when two share a name ("Ethernet" twice), the device is added.
    /// What is said of a network downloads can't use now.
    pub fn gone(&self) -> &'static str {
        // With a VPN on the others are only set aside.
        if self.networks.iter().any(|n| n.connected && n.network.label == bandwidthgoblin_core::net::VPN) { "Behind the VPN" } else { "Not connected" }
    }

    pub fn network_name(&self, n: &NetworkView) -> String {
        // The user's own name for it, as typed so far while Settings is open.
        let names = if self.sheet == Sheet::Settings || (matches!(self.sheet, Sheet::About | Sheet::Permissions) && self.about_from_settings) { &self.draft.network_names } else { &self.settings.network_names };
        if let Some(name) = names.get(&n.network.id).map(|name| name.trim()).filter(|name| !name.is_empty()) {
            return name.to_string();
        }
        if self.networks.iter().filter(|o| o.network.label == n.network.label).count() > 1 {
            format!("{} {}", n.network.label, n.network.id)
        } else {
            n.network.label.clone()
        }
    }

    /// The key of the icon a network wears: the one chosen for it, or one that suits its kind.
    fn network_icon_key(&self, n: &NetworkView) -> &'static str {
        let icons = if self.sheet == Sheet::Settings || (matches!(self.sheet, Sheet::About | Sheet::Permissions) && self.about_from_settings) { &self.draft.network_icons } else { &self.settings.network_icons };
        if let Some((key, ..)) = icons.get(&n.network.id).and_then(|chosen| NET_ICONS.iter().find(|(k, ..)| k == chosen)) {
            return key;
        }
        match n.network.kind {
            bandwidthgoblin_core::NetworkKind::Wifi => "wifi",
            bandwidthgoblin_core::NetworkKind::Usb => {
                let label = n.network.label.to_lowercase();
                let has = |words: &[&str]| words.iter().any(|w| label.contains(w));
                if has(&["iphone", "ipad"]) {
                    "iphone"
                } else if has(&["lan", "ethernet"]) {
                    "lan"
                } else if has(&["router"]) {
                    "router"
                } else if has(&["modem", "dongle", "mobile", "hilink"]) {
                    "dongle"
                } else if label.starts_with("usb") || label == n.network.id {
                    "phone"
                } else {
                    "android"
                }
            }
            _ => "computer",
        }
    }

    /// A network's icon, the same wherever the network is shown.
    pub fn network_icon(&self, n: &NetworkView) -> Icon {
        let key = self.network_icon_key(n);
        NET_ICONS.iter().find(|(k, ..)| *k == key).map_or(Icon::Wifi, |(.., icon)| *icon)
    }

    /// False in Performance mode: things change at once instead of animating.
    pub fn motion(&self) -> bool {
        !self.settings.performance
    }

    /// A control that acts at once when pressed and held, and asks first when only tapped.
    /// Call it every frame with the control's response; `key` names the control.
    pub fn hold(&mut self, ui: &egui::Ui, response: &egui::Response, key: egui::Id, live: bool) -> Held {
        // egui stops calling it a press on a click-only button after 0.8 s, so once the press
        // has begun here it is followed by the mouse button itself.
        let down = live && (response.is_pointer_button_down_on() || (self.hold_id == Some(key) && ui.input(|i| i.pointer.primary_down())));
        if !down {
            // Only a plain click asks. A press that was held a while and let go early is a
            // change of mind: it does nothing, and asks nothing.
            let brief = self.hold_id != Some(key) || self.hold < 0.2;
            let tapped = response.clicked() && self.hold_id.is_none_or(|k| k == key) && !self.hold_fired && brief;
            if self.hold_id == Some(key) {
                (self.hold, self.hold_id, self.hold_fired) = (0.0, None, false);
            }
            return Held { progress: 0.0, fired: false, tapped };
        }
        // The press belongs to the control it began on; sliding off it calls the hold off.
        if *self.hold_id.get_or_insert(key) != key {
            return Held { progress: 0.0, fired: false, tapped: false };
        }
        if self.hold_fired || !response.contains_pointer() {
            self.hold = 0.0;
            return Held { progress: 0.0, fired: false, tapped: false };
        }
        self.hold += self.dt / 1.1;
        self.animate_for(0.1);
        if self.hold >= 1.0 {
            (self.hold, self.hold_fired) = (0.0, true);
            return Held { progress: 1.0, fired: true, tapped: false };
        }
        Held { progress: self.hold, fired: false, tapped: false }
    }

    /// A figure in a list row that rolls over when it changes: what it was, what it is, and
    /// how far the roll has got.
    pub fn row_roll(&mut self, kind: u8, id: DownloadId, text: &str) -> (String, String, f32) {
        let (now, motion) = (self.now, self.motion());
        let roll = self.row_rolls.entry((kind, id)).or_default();
        let fresh = roll.to.is_empty();
        roll.set(text, now);
        if fresh || !motion {
            roll.at = -10.0;
        }
        let t = roll.progress(now);
        let out = (roll.from.clone(), roll.to.clone(), t);
        if t < 1.0 {
            self.animate_for(Roll::SECS);
        }
        out
    }

    /// Asks for frames for the next `secs` seconds (a one-off animation is running).
    pub fn animate_for(&mut self, secs: f64) {
        self.anim_until = self.anim_until.max(self.now + secs);
    }

    /// Draws a word that rolls in when it first appears and rolls away before the next one
    /// rolls in (see `draw::roll_word`). Returns where the word sits.
    #[allow(clippy::too_many_arguments)]
    pub fn word(&mut self, p: &Painter, key: &'static str, text: &str, x: f32, align: f32, cy: f32, size: f32, weight: Weight, spacing: f32, color: Color32) -> Rect {
        let (now, before, motion) = (self.now, self.before, self.motion());
        let roll = self.words.entry(key).or_insert_with(|| Roll { from: String::new(), to: String::new(), at: now, seen: 0.0 });
        roll.set(text, now);
        // Seen again after a while away (another layout showed in its place): it arrives afresh.
        // (Not when the window itself rested: then it was there in the frame before.)
        if now - roll.seen > 0.25 && roll.seen > 0.0 && roll.seen < before {
            roll.from.clear();
            roll.at = now;
        }
        roll.seen = now;
        // Behind the opening picture the words wait, and roll in as it steps aside.
        if let Some(intro) = self.intro_at {
            roll.at = roll.at.max(if intro < 0.0 { now } else { intro } + INTRO_HOLD + 0.1);
        }
        let secs = if motion { (now - roll.at) as f32 } else { f32::INFINITY };
        let (from, to) = (roll.from.clone(), roll.to.clone());
        let (rect, moving) = draw::roll_word(p, &from, &to, secs, x, align, cy, size, weight, spacing, color);
        if moving {
            self.animate_for(0.2);
        }
        rect
    }

    /// How far a part still is from its place, and how much of it shows, while the window
    /// assembles itself at start-up. At rest (and always in Performance mode): no way, all of it.
    pub fn arrive(&self, part: Part) -> (egui::Vec2, f32) {
        let Some(at) = self.intro_at else { return (egui::Vec2::ZERO, 1.0) };
        let hero = self.shape.hero;
        // (wait after the opening picture starts to leave, seconds on the way, where from)
        let (wait, secs, from) = match part {
            Part::Panel if self.shape.stacked => (0.0, 0.55, vec2(0.0, -Shape::TITLE)),
            Part::Panel => (0.0, 0.55, vec2(-hero.width(), 0.0)),
            Part::Toolbar => (0.06, 0.5, vec2(0.0, -40.0)),
            Part::Brand => (0.12, 0.5, vec2(0.0, -40.0)),
            Part::List => (0.12, 0.55, vec2(72.0, 0.0)),
            Part::Footer => (0.2, 0.5, vec2(0.0, 36.0)),
            Part::Cat => (0.24, 0.55, vec2(0.0, 56.0)),
        };
        let _ = secs;
        let since = (self.now - at.max(0.0) - INTRO_HOLD - wait) as f32;
        // The panel is a solid surface: it slides in whole, on the slow spring, and stops at
        // its edge (running past would open a gap). The rest spring into place, a little past
        // and back, and fade in as they come.
        if part == Part::Panel {
            return (from * (1.0 - crate::anim::Motion::SlowSpatial.at(since).min(1.0)), 1.0);
        }
        (from * (1.0 - crate::anim::Motion::Spatial.at(since)), crate::anim::Motion::Effects.at(since).min(1.0))
    }

    /// Puts everything drawn since `from` where its part is on its way in (see `arrive`).
    /// Only the picture moves; what can be clicked is where it will land, and is held back
    /// until the window has assembled.
    pub fn land(&self, ui: &egui::Ui, from: egui::layers::ShapeIdx, part: Part) {
        if self.intro_at.is_none() {
            return;
        }
        let (mut offset, shown) = self.arrive(part);
        // These two are drawn inside the panel, which is moved as a whole afterwards.
        if matches!(part, Part::Brand | Part::Cat) {
            offset -= self.arrive(Part::Panel).0;
        }
        shift(ui, from, offset, shown);
    }

    /// Sets a rolling figure and returns (old text, new text, progress).
    pub fn roll(&mut self, key: &'static str, text: &str) -> (String, String, f32) {
        let (now, motion) = (self.now, self.motion());
        let roll = self.rolls.entry(key).or_default();
        let fresh = roll.to.is_empty();
        roll.set(text, now);
        if fresh || !motion {
            roll.at = -10.0;
        }
        let t = roll.progress(now);
        let out = (roll.from.clone(), roll.to.clone(), t);
        if t < 1.0 {
            self.animate_for(Roll::SECS);
        }
        out
    }

    /// How far a rise-in that started at `since` has come: (lift in points, opacity).
    pub fn rise(&self, since: f64, secs: f64, lift: f32) -> (f32, f32) {
        if !self.motion() {
            return (0.0, 1.0);
        }
        // Small, quick arrivals ride the fast springs; larger ones the plain ones. The place
        // runs a little past and settles; the fade never overshoots.
        let (place, fade) = if secs <= 0.25 { (crate::anim::Motion::FastSpatial, crate::anim::Motion::FastEffects) } else { (crate::anim::Motion::Spatial, crate::anim::Motion::Effects) };
        self.rise_on(since, place, fade, lift)
    }

    /// `rise` on springs of the caller's choosing.
    pub fn rise_on(&self, since: f64, place: crate::anim::Motion, fade: crate::anim::Motion, lift: f32) -> (f32, f32) {
        if !self.motion() {
            return (0.0, 1.0);
        }
        let t = (self.now - since) as f32;
        self.rise_until.set(self.rise_until.get().max(since + place.settle()));
        ((1.0 - place.at(t)) * lift, fade.at(t).min(1.0))
    }

    /// The figure for the big speed number. It is sampled twice a second so the digits can roll.
    /// The controls of the list and the page answer: no sheet is over them, and the page hasn't
    /// only just come or gone, when the second half of a double click would land on them.
    pub fn live(&self) -> bool {
        self.sheet == Sheet::None && self.now - self.page_at > DOUBLE_CLICK
    }

    fn run_actions(&mut self, ctx: &egui::Context, now: f64) {
        if self.actions.is_empty() {
            return;
        }
        for action in std::mem::take(&mut self.actions) {
            match action {
                Action::Pause(id) => self.engine.pause(id),
                Action::Resume(id) => self.engine.resume(id),
                Action::PauseAll => self.engine.pause_all(),
                Action::ResumeAll => self.engine.resume_all(),
                Action::Remove(id, delete_files) => self.engine.remove(id, delete_files),
                Action::ClearFinished => {
                    // Only the ones on show: a search may be hiding the rest.
                    let ids: Vec<DownloadId> = self.downloads.iter().filter(|d| d.status == Status::Completed && self.listed(d)).map(|d| d.id).collect();
                    self.engine.remove_all(&ids, false);
                }
                Action::Reveal(path) => reveal(&path),
                Action::CopyLink(link) => ctx.copy_text(link),
                Action::Select(id) => self.selected = Some(id),
                Action::Page(id) => {
                    if let Some(id) = id {
                        self.selected = Some(id);
                    }
                    self.page = id;
                    (self.list_at, self.page_at) = (now, now);
                    self.animate_for(0.5);
                }
                Action::EraseAll => {
                    let ids: Vec<DownloadId> = self.engine.downloads().iter().map(|d| d.id).collect();
                    self.engine.remove_all(&ids, false);
                    self.engine.reset_data_used(None);
                    for n in self.networks.iter().filter(|n| !n.connected) {
                        self.engine.forget_network(&n.network.id);
                    }
                    // Saved over the old ones like any other change.
                    self.settings = Settings::default();
                    self.draft = Settings::default();
                    self.about_from_settings = false;
                    for left in ["engine.json.bad", "settings.json.bad", "inbox.txt"] {
                        let _ = std::fs::remove_file(data_dir().join(left));
                    }
                    // Torrent files go back to nobody (macOS has no way to do that).
                    if !cfg!(test) {
                        crate::opens::forget();
                    }
                    (self.page, self.selected, self.confirm) = (None, None, None);
                }
                Action::ToggleNetwork(id) if self.settings.ask_networks && !self.settings.known_networks.contains(&id) => {
                    // Its switch was off because the question is still open: this is a yes.
                    self.use_network(&id);
                    self.fresh.retain(|f| *f != id);
                }
                Action::ToggleNetwork(id) => {
                    // The last one connected can't be turned off: Pause is for that.
                    let known = self.settings.ask_networks.then_some(&*self.settings.known_networks);
                    toggle_network(&mut self.settings.skipped_networks, known, &self.networks, &id);
                }
                Action::ForgetNetwork(id) => {
                    self.engine.forget_network(&id);
                    self.networks.retain(|n| n.network.id != id);
                    // Connected again it is a new one, with nothing kept of what was set for it.
                    for s in [&mut self.settings, &mut self.draft] {
                        s.skipped_networks.retain(|s| *s != id);
                        s.known_networks.retain(|s| *s != id);
                        s.network_names.remove(&id);
                        s.network_icons.remove(&id);
                        s.data_caps.remove(&id);
                        s.net_limits.remove(&id);
                    }
                    self.settings_page = 0;
                    self.animate_for(0.3);
                }
                Action::Ask(what) => {
                    drop_focus(ctx);
                    self.filter_open = false;
                    self.confirm = Some(what);
                    if self.sheet == Sheet::None {
                        self.sheet_at = now;
                        self.animate_for(0.3);
                    }
                    // Its buttons wait for a moment, see `sheet_confirm`.
                    self.sheet_changed_at = now;
                    self.sheet = Sheet::Confirm;
                }
                Action::Open(sheet) => {
                    self.filter_open = false;
                    // Leaving About any way at all (Done, Escape, a click outside) goes back to
                    // the settings it was opened from.
                    let sheet = match self.sheet {
                        Sheet::About | Sheet::Permissions if sheet == Sheet::None && self.about_from_settings => Sheet::Settings,
                        // That question is asked on About, and a no goes back to it.
                        Sheet::Confirm if sheet == Sheet::None && matches!(self.confirm, Some(Confirm::EraseAll)) => Sheet::About,
                        _ => sheet,
                    };
                    if sheet == Sheet::None && self.sheet != Sheet::None {
                        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("overlay-closed"), now));
                        self.sheet_closed_at = now;
                        self.animate_for(0.2);
                    }
                    // Coming back from About keeps what was being edited.
                    if sheet == Sheet::Settings && !matches!(self.sheet, Sheet::About | Sheet::Permissions) {
                        self.draft = self.settings.clone();
                    }
                    if self.sheet == Sheet::Permissions {
                        self.permit(|s| s.permissions_seen = true);
                    }
                    if matches!(sheet, Sheet::About | Sheet::Permissions) && self.sheet != Sheet::Confirm {
                        self.about_from_settings = self.sheet == Sheet::Settings;
                    }
                    if sheet != Sheet::New {
                        drop_focus(ctx);
                    }
                    if self.sheet == Sheet::None {
                        self.sheet_at = now;
                        self.animate_for(0.3);
                    }
                    if sheet != self.sheet {
                        self.sheet_scroll = 0.0;
                        self.sheet_changed_at = now;
                    }
                    self.sheet = sheet;
                    self.new_error.clear();
                    self.focus_field = true;
                    if sheet == Sheet::None {
                        self.empty_box();
                    }
                }
                Action::Submit if links_in(&self.new_url).len() > 1 => {
                    let mut refused = Vec::new();
                    let mut seen = std::collections::HashSet::new();
                    for link in links_in(&self.new_url) {
                        if seen.insert(link.clone()) && self.on_list(&link).is_none() {
                            if let Err(why) = self.engine.add_with(&link, self.new_choices()) {
                                self.new_error = why;
                                refused.push(link);
                            }
                        }
                    }
                    // What it can't take stays in the box, with the reason.
                    self.new_url = refused.join(" ");
                    if refused.is_empty() {
                        self.sheet = Sheet::None;
                        self.empty_box();
                        self.pet.react(Mood::Happy, now, 1.5);
                    } else {
                        self.focus_field = true;
                    }
                }
                Action::Submit => match self.engine.add_with(self.new_url.trim(), self.new_choices()) {
                    Ok(id) => {
                        self.selected = Some(id);
                        self.sheet = Sheet::None;
                        self.empty_box();
                        self.pet.react(Mood::Happy, now, 1.5);
                    }
                    Err(why) => {
                        self.new_error = why;
                        self.focus_field = true;
                    }
                },
                Action::PickTorrent => {
                    if self.torrent_pick.is_none() && !cfg!(test) {
                        self.torrent_pick = Some(Box::pin(rfd::AsyncFileDialog::new().add_filter("Torrent", &["torrent"]).pick_file()));
                    }
                }
            }
        }
        self.refreshed = -1.0;
    }

    /// The New download sheet as it starts out.
    fn empty_box(&mut self) {
        self.new_url.clear();
        self.new_skip.clear();
        (self.new_quality, self.new_preview, self.new_picture) = (None, None, None);
    }

    /// What was chosen on the New download sheet for this download alone.
    fn new_choices(&self) -> bandwidthgoblin_core::Choices {
        let some = self.networks.iter().any(|n| n.selected && self.new_skip.contains(&n.network.id));
        bandwidthgoblin_core::Choices {
            networks: some.then(|| self.networks.iter().filter(|n| n.selected && !self.new_skip.contains(&n.network.id)).map(|n| n.network.id.clone()).collect()),
            video: self.new_quality.filter(|_| self.new_is_video()).map(|choice| self.settings.video_as(choice)),
        }
    }

    /// Whether a link in the box is a video's, so that there is a quality to choose.
    fn new_is_video(&self) -> bool {
        use bandwidthgoblin_core::youtube;
        self.new_url.split_whitespace().any(|link| youtube::video_id(link).is_some() || youtube::playlist_id(link).is_some() || youtube::other_video_site(link))
    }

    /// Finds out what the link in the box leads to, once it has stood there for a moment (not at
    /// every letter typed).
    fn look_ahead(&mut self, ctx: &egui::Context) {
        if self.new_seen.0 != self.new_url {
            self.new_seen = (self.new_url.clone(), self.now);
            self.new_preview = None;
        }
        let link = self.new_url.trim();
        if self.new_preview.is_some() || links_in(link).len() != 1 || link.starts_with("magnet:") {
            return;
        }
        if self.now - self.new_seen.1 < 0.6 {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        if let bandwidthgoblin_core::Preview::Found(found) = self.engine.preview(link) {
            self.new_picture = found.picture.as_ref().map(|p| (link.to_owned(), ctx.load_texture("preview", egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.rgba), egui::TextureOptions::LINEAR)));
            self.new_preview = Some(found);
        }
    }

    /// Starts the torrent chosen in the file picker, once there is one.
    fn torrent_picked(&mut self, ctx: &egui::Context) {
        let Some(pick) = &mut self.torrent_pick else { return };
        let waker = std::task::Waker::from(std::sync::Arc::new(Redraw(ctx.clone())));
        let std::task::Poll::Ready(file) = pick.as_mut().poll(&mut std::task::Context::from_waker(&waker)) else { return };
        self.torrent_pick = None;
        let Some(link) = file.and_then(|f| bandwidthgoblin_core::torrent_file_link(f.path())) else { return };
        if let Some(id) = self.on_list(&link) {
            // Already in the list: show it instead of adding it twice.
            self.selected = Some(id);
            self.actions.push(Action::Open(Sheet::None));
        } else {
            self.new_url = link;
            self.actions.push(Action::Submit);
        }
    }

    /// The download on the list that `link` would only repeat.
    fn on_list(&self, link: &str) -> Option<DownloadId> {
        self.downloads.iter().find(|d| d.url == link && still_there(d)).map(|d| d.id)
    }

    /// A link that was copied somewhere else is in the box already when the New download sheet
    /// opens, or when the window comes back to the front with the box still empty. The clipboard is
    /// looked at then and at no other time, and anything in it but a link is dropped.
    fn copied_link(&mut self, ctx: &egui::Context) {
        let ready = self.settings.read_clipboard && self.sheet == Sheet::New && ctx.input(|i| i.focused);
        let was = std::mem::replace(&mut self.box_ready, ready);
        let came = ready && !was;
        if came && self.new_url.is_empty() {
            self.clipboard_wait = 4;
            // The answer comes as if it had been pasted, on every system.
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            self.animate_for(0.5);
        }
        if self.clipboard_wait == 0 {
            return;
        }
        self.clipboard_wait -= 1;
        // Taken out of what was typed, or the box would be given the whole clipboard.
        let answer = ctx.input_mut(|i| i.events.iter().position(|e| matches!(e, egui::Event::Paste(_))).map(|at| i.events.remove(at)));
        let Some(egui::Event::Paste(text)) = answer else { return };
        self.clipboard_wait = 0;
        // One that is on the list already was most likely copied for that.
        let mut links = links_to_box(&text);
        links.retain(|link| !self.downloads.iter().any(|d| d.url == *link));
        if self.new_url.is_empty() && !links.is_empty() {
            self.new_url = links.join(" ");
            self.new_error.clear();
            // Marked, so that typing or pasting something else takes its place.
            self.focus_field = true;
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        // A torrent file dropped on the window starts like a pasted link.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        let links: Vec<String> = dropped.iter().filter_map(|path| bandwidthgoblin_core::torrent_file_link(path)).collect();
        for link in &links {
            if self.on_list(link).is_none() {
                let _ = self.engine.add(link);
            }
        }
        self.copied_link(ctx);
        let (escape, new, pasted) = ctx.input(|i| {
            let pasted = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) => Some(links_to_box(text).join(" ")).filter(|links| !links.is_empty()),
                _ => None,
            });
            (i.key_pressed(egui::Key::Escape), i.modifiers.command && i.key_pressed(egui::Key::N), pasted)
        });
        let (comma, find, delete) = ctx.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::Comma), i.modifiers.command && i.key_pressed(egui::Key::F), i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)));
        if self.sheet == Sheet::None {
            if comma {
                self.actions.push(Action::Open(Sheet::Settings));
            }
            if find {
                self.settings.detailed = true;
                self.page = None;
                self.focus_search = true;
            }
            if delete && !ctx.text_edit_focused() && !self.focus_search {
                // The one whose page is open; else the one the outline is on in Detailed, which
                // the panel shows. (The Simple list marks none.)
                let marked = match self.page {
                    Some(id) => self.downloads.iter().find(|d| d.id == id).map(|d| &**d),
                    None => self.current().filter(|d| self.settings.detailed && self.listed(d)),
                };
                if let Some(d) = marked {
                    self.actions.push(Action::Ask(if d.status == Status::Completed { Confirm::Remove(d.id) } else { Confirm::Cancel(d.id) }));
                }
            }
        }
        if escape && self.filter_open {
            self.filter_open = false;
        }
        if escape && self.sheet != Sheet::None {
            self.actions.push(Action::Open(Sheet::None));
        } else if escape && self.page.is_some() && !ctx.text_edit_focused() {
            // Escape is always a way back to the list.
            self.actions.push(Action::Page(None));
        }
        if new && self.sheet == Sheet::None {
            self.actions.push(Action::Open(Sheet::New));
        }
        // Pasting a link anywhere opens the New download sheet with it.
        if let (Some(link), Sheet::None, false) = (pasted, self.sheet, ctx.text_edit_focused()) {
            self.new_url = link;
            self.sheet = Sheet::New;
            self.sheet_at = self.now;
            self.animate_for(0.3);
            self.focus_field = true;
        }
    }

    // ---------- Sheets ----------

    /// The opening picture, as in the Beta: the cat pops in, the name rolls up letter by
    /// letter, and once it has landed the picture steps aside for the app behind it.
    /// Starts the opening picture's clock, and ends it once the window has assembled.
    fn intro_tick(&mut self) {
        let Some(at) = self.intro_at else { return };
        // Not in Performance mode, and not while a developer picture is being taken.
        if !self.motion() || (self.dev.shot.is_some() && crate::dev_var("BG_INTRO").is_none()) {
            self.intro_at = None;
            return;
        }
        let at = if at < 0.0 { self.now } else { at };
        self.intro_at = (self.now - at < INTRO_HOLD + INTRO_ARRIVE).then_some(at);
        self.animate_for(0.2);
    }

    fn intro(&mut self, ui: &mut egui::Ui, pal: &Pal, full: Rect) {
        let Some(at) = self.intro_at else { return };
        let t = (self.now - at) as f32;
        const HOLD: f32 = INTRO_HOLD as f32;
        const LEAVE: f32 = INTRO_LEAVE as f32;
        // Nothing behind it is clicked until every part has landed.
        ui.interact(full, egui::Id::unique("intro-hold"), Sense::CLICK | Sense::DRAG);
        if t >= HOLD + LEAVE {
            return;
        }
        let leave = crate::anim::Motion::Effects.at(t - HOLD).min(1.0);
        let mut p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("intro")));
        p.set_opacity(1.0 - leave);
        p.rect_filled(full, 0.0, pal.bg);
        let grow = 1.0 + 0.03 * leave;
        let c = full.center();
        // The cat: up from 60 % with a little overshoot.
        let k = (t / 0.62).clamp(0.0, 1.0);
        let back = crate::anim::Motion::Spatial.at(t);
        let scale = (0.6 + 0.4 * back) * grow;
        let size = vec2(46.0 * 0.9, 46.0) * scale;
        let mark = Rect::from_center_size(pos2(c.x, c.y - 22.0 * grow + (1.0 - back) * 6.0), size);
        p.image(self.mark.id(), mark, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), pal.ink.gamma_multiply((k * 3.0).min(1.0)));
        // It wakes like a tube light: two soft flickers that don't quite catch, then the eyes
        // open for good. Each move is eased, so it reads as blinking, not as a fault.
        const KEYS: [(f32, f32); 7] = [(0.42, 0.0), (0.54, 0.5), (0.66, 0.0), (0.80, 0.72), (0.93, 0.06), (1.30, 1.0), (9.0, 1.0)];
        let open = KEYS.windows(2).find(|w| t < w[1].0).map_or(1.0, |w| {
            let k = crate::anim::Motion::FastEffects.at(t - w[0].0).min(1.0);
            w[0].1 + (w[1].1 - w[0].1) * k
        });
        if open < 0.995 {
            let ink = pal.ink.gamma_multiply((k * 3.0).min(1.0));
            // The eyes are holes in the mark (its drawing is 367 by 410, from 190, 110):
            // each is filled in, and reopened as a pill as tall as the eye is open.
            for (x0, x1) in [(293.0, 337.0), (409.0, 453.0)] {
                let at = |x: f32, y: f32| pos2(mark.left() + (x - 190.0) / 367.0 * mark.width(), mark.top() + (y - 110.0) / 410.0 * mark.height());
                let eye = Rect::from_min_max(at(x0, 320.0), at(x1, 441.0));
                p.rect_filled(eye.expand(0.7), eye.width() / 2.0 + 0.7, ink);
                let gap = Rect::from_center_size(eye.center(), vec2(eye.width(), eye.height() * open));
                if gap.height() > 0.4 {
                    p.rect_filled(gap, (gap.width().min(gap.height())) / 2.0, pal.bg);
                }
            }
        }
        // The name: each letter rolls up into a clipped line, 32 ms after the one before.
        let name = "BandwidthGoblin";
        let font = 22.0 * grow;
        let width = draw::roll_width(&p, name, font, Weight::Medium, -0.4);
        let cy = c.y + 30.0 * grow;
        let lined = p.with_clip_rect(Rect::from_center_size(pos2(c.x, cy), vec2(width + 12.0, font * 1.5)));
        let places = draw::starts(&p, name, font, Weight::Medium, -0.4);
        for (i, ch) in name.chars().enumerate() {
            let x = c.x - width / 2.0 + places[i];
            let mut buf = [0; 4];
            let glyph = &*ch.encode_utf8(&mut buf);
            let e = crate::anim::Motion::FastSpatial.at(t - 0.22 - i as f32 * 0.032);
            draw::text_ex(&lined, pos2(x, cy + (1.0 - e) * font * 1.6), Align2::LEFT_CENTER, glyph, font, Weight::Medium, pal.ink, -0.4, f32::INFINITY);
        }
    }

    fn sheet_ui(&mut self, ui: &mut egui::Ui, pal: &Pal, full: Rect) {
        let (lift, shown) = self.rise_on(self.sheet_at, crate::anim::Motion::CalmSpatial, crate::anim::Motion::FastEffects, 10.0);
        let mut p = ui.painter().clone();
        p.rect_filled(full, 0.0, Color32::from_black_alpha(((if pal.dark { 150.0 } else { 70.0 }) * shown) as u8));
        p.set_opacity(shown);
        let scrim = ui.interact(full, egui::Id::unique("scrim"), Sense::CLICK);
        if self.sheet == Sheet::New {
            self.look_ahead(ui.ctx());
        }
        let size = match self.sheet {
            Sheet::New => vec2(480.0, 264.0 + if self.new_preview.is_some() { PREVIEW_H } else { 0.0 } + if self.new_is_video() { 36.0 } else { 0.0 }),
            // Room for seven networks beside the settings, and more when there are more.
            Sheet::Settings => vec2(660.0, 706.0 + 48.0 * self.networks.len().saturating_sub(7) as f32),
            Sheet::Confirm => vec2(400.0, 168.0),
            Sheet::About => vec2(460.0, 512.0),
            Sheet::Permissions => vec2(500.0, 478.0),
            _ => vec2(460.0, 400.0),
        };
        // Never wider than the window: what is on the sheet makes room (see `sheet_settings`).
        let fits = full.width() - 28.0;
        let squeezed = size.x > fits;
        let size = vec2(size.x.min(fits), size.y);
        // The card pops open a touch small and springs to size; going from one sheet to
        // another (Settings to About) it reshapes itself instead of being swapped.
        let quick = if self.motion() { 1.0 } else { 0.0 };
        if self.now - self.sheet_at < 0.02 && quick > 0.0 {
            // Just opened: start the spring from a little under the size.
            crate::anim::spring_set(ui.ctx(), "sheet-w", size.x * 0.96);
            crate::anim::spring_set(ui.ctx(), "sheet-h", size.y * 0.96);
        }
        let shell = vec2(crate::anim::motion(ui.ctx(), "sheet-w", size.x, crate::anim::Motion::CalmSpatial, 0.2 * quick > 0.0), crate::anim::motion(ui.ctx(), "sheet-h", size.y, crate::anim::Motion::CalmSpatial, 0.2 * quick > 0.0));
        // While the window itself is being narrowed the card keeps to it, without trailing.
        let shell = if squeezed && self.now - self.sheet_changed_at > 0.4 {
            crate::anim::spring_set(ui.ctx(), "sheet-w", size.x);
            vec2(size.x, shell.y)
        } else {
            shell
        };
        self.sheet_shell = shell;
        // A sheet taller than the window starts at the top and scrolls, so its last row and its
        // buttons can always be reached; nothing is ever cut off for good.
        let over = (size.y + 44.0 + 14.0 - full.height()).max(0.0);
        if over > 0.0 {
            self.sheet_scroll = (self.sheet_scroll - ui.input(|i| i.smooth_scroll_delta.y)).clamp(0.0, over);
        } else {
            self.sheet_scroll = 0.0;
        }
        let middle = if over > 0.0 { pos2(full.center().x, full.top() + 44.0 + size.y / 2.0 - self.sheet_scroll.round()) } else { full.center() };
        let card = Rect::from_center_size(middle + vec2(0.0, lift), size);
        let shell = Rect::from_center_size(card.center(), shell);
        ui.interact(card, egui::Id::unique("sheet"), Sense::CLICK);
        p.rect_filled(shell.expand(1.0), 23.0, pal.line);
        p.rect_filled(shell, 22.0, pal.sheet);
        // What is on it arrives a beat after the card moves: it rises a little and clears.
        let (settle, clear) = self.rise_on(self.sheet_changed_at, crate::anim::Motion::CalmFastSpatial, crate::anim::Motion::FastEffects, 7.0);
        let mut p = p.with_clip_rect(shell.intersect(p.clip_rect()));
        p.set_opacity(shown * clear);
        let card = card.translate(vec2(0.0, settle));
        if clear < 1.0 {
            self.animate_for(0.1);
        }
        // Not in its first moments: the second half of a double click must not shut it again.
        if scrim.clicked() && self.now - self.sheet_changed_at > 0.3 {
            self.actions.push(Action::Open(Sheet::None));
        }
        let inner = card.shrink2(vec2(24.0, 22.0));
        match self.sheet {
            Sheet::New => self.sheet_new(ui, &p, pal, inner),
            Sheet::Settings => self.sheet_settings(ui, &p, pal, inner),
            Sheet::Confirm => self.sheet_confirm(ui, &p, pal, inner),
            Sheet::Permissions => self.sheet_permissions(ui, &p, pal, inner),
            _ => self.sheet_about(ui, &p, pal, inner),
        }
    }

    /// Opens the folder picker; the answer comes later (see `folder_picked`), so the window
    /// goes on meanwhile.
    fn pick_folder(&mut self, for_draft: bool) {
        if self.folder_pick.is_none() && !cfg!(test) {
            self.folder_pick = Some((Box::pin(rfd::AsyncFileDialog::new().set_directory(nearest(&self.engine.download_dir())).pick_folder()), for_draft));
        }
    }

    fn folder_picked(&mut self, ctx: &egui::Context) {
        let Some((pick, for_draft)) = &mut self.folder_pick else { return };
        let waker = std::task::Waker::from(std::sync::Arc::new(Redraw(ctx.clone())));
        let std::task::Poll::Ready(folder) = pick.as_mut().poll(&mut std::task::Context::from_waker(&waker)) else { return };
        let to = if *for_draft { &mut self.draft } else { &mut self.settings };
        if let Some(folder) = folder {
            to.download_dir = Some(folder.path().display().to_string());
        }
        self.folder_pick = None;
    }

    fn sheet_confirm(&mut self, ui: &mut egui::Ui, p: &Painter, pal: &Pal, r: Rect) {
        let Some(what) = self.confirm else { return };
        let (title, body, keep, go, action) = match what {
            Confirm::Cancel(id) => ("Cancel download?", "The part already downloaded will be deleted.", "Keep", "Cancel download", Action::Remove(id, false)),
            Confirm::Remove(id) => ("Remove from list?", "The downloaded file stays on your computer.", "Cancel", "Remove", Action::Remove(id, false)),
            Confirm::Delete(id) => ("Delete file?", "The file will be deleted from your computer.", "Keep", "Delete file", Action::Remove(id, true)),
            Confirm::ClearFinished => ("Clear finished list?", "The downloaded files stay on your computer.", "Cancel", "Clear list", Action::ClearFinished),
            Confirm::EraseAll => ("Erase everything the app keeps?", "Your list, settings and data counts go. Finished files stay; unfinished ones are deleted.", "Cancel", "Erase", Action::EraseAll),
        };
        let about = match what {
            Confirm::Cancel(id) | Confirm::Remove(id) | Confirm::Delete(id) => self.downloads.iter().find(|d| d.id == id),
            _ => None,
        };
        // One that failed isn't running: it is only taken off.
        let (title, go) = if matches!(what, Confirm::Cancel(_)) && about.is_some_and(|d| matches!(d.status, Status::Failed(_))) { ("Remove from list?", "Remove") } else { (title, go) };
        draw::text(p, pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, title, 16.0, Weight::Display, pal.ink);
        let mut top = r.top() + 34.0;
        if let Some(d) = about {
            draw::text_ex(p, pos2(r.left(), top + 9.0), Align2::LEFT_CENTER, &d.file_name, 12.5, Weight::Medium, pal.ink, 0.0, r.width());
            top += 20.0;
        }
        draw::paragraph(p, pos2(r.left(), top), r.width(), body, 12.5, pal.muted);
        let go_w = draw::measure(p, go, 13.0, Weight::Medium, 0.0).x + 36.0;
        let go_rect = Rect::from_min_size(pos2(r.right() - go_w, r.bottom() - 32.0), vec2(go_w, 32.0));
        let keep_rect = Rect::from_min_size(pos2(go_rect.left() - 92.0, go_rect.top()), vec2(84.0, 32.0));
        // Enter means "go" only while no button has the keyboard (Tab can put it on Keep).
        // A key still held down from what brought the question up doesn't answer it.
        let enter = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. }))) && !ui.ctx().egui_wants_keyboard_input();
        // It finished while the question was up: there is nothing left to cancel, so its file stays.
        let action = match (what, action) {
            (Confirm::Cancel(id), _) if self.downloads.iter().any(|d| d.id == id && d.status == Status::Completed) => Action::Remove(id, false),
            (_, action) => action,
        };
        // The second half of a double click on what asked must not answer.
        let live = self.now - self.sheet_changed_at > DOUBLE_CLICK;
        if !live {
            self.animate_for(DOUBLE_CLICK);
        }
        // The question itself is only drawn; a screen reader hears it with the button.
        let spoken = format!("{go}. {title} {} {body}", self.downloads.iter().find(|d| matches!(what, Confirm::Cancel(id) | Confirm::Remove(id) | Confirm::Delete(id) if d.id == id)).map_or("", |d| &d.file_name));
        if pill_button(ui, p, keep_rect, keep, 13.0, None, Some(pal.line), pal.ink, "confirm-keep", live).clicked() {
            self.actions.push(Action::Open(Sheet::None));
        }
        if pill_button(ui, p, go_rect, go, 13.0, Some(pal.button), None, pal.button_ink, "confirm-go", live).says(spoken).clicked() || enter {
            self.actions.push(action);
            self.actions.push(Action::Open(Sheet::None));
        }
    }

    fn sheet_new(&mut self, ui: &mut egui::Ui, p: &Painter, pal: &Pal, r: Rect) {
        draw::text(p, pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, "New download", 16.0, Weight::Display, pal.ink);
        let label = "Open .torrent…";
        let w = draw::measure(p, label, 11.5, Weight::Medium, 0.0).x + 28.0;
        let torrent = Rect::from_min_size(pos2(r.right() - w, r.top() - 3.0), vec2(w, 26.0));
        if pill_button(ui, p, torrent, label, 11.5, None, Some(pal.line), pal.ink, "new-torrent", true).clicked() {
            self.actions.push(Action::PickTorrent);
        }
        let field = Rect::from_min_size(pos2(r.left(), r.top() + 34.0), vec2(r.width(), 44.0));
        p.rect_filled(field, 12.0, pal.sheet_field);
        let edit = egui::TextEdit::singleline(&mut self.new_url)
                .align(egui::Align2::LEFT_CENTER)
            .frame(egui::Frame::NONE)
            .hint_text("Paste a link: https://")
            .font(draw::font(13.0, Weight::Medium))
            .text_color(pal.ink)
            .desired_width(f32::INFINITY);
        let response = ui.put(field.shrink2(vec2(14.0, 12.0)).translate(vec2(0.0, -draw::sag(p, 13.0, Weight::Medium))), edit);
        if std::mem::take(&mut self.focus_field) {
            response.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(self.new_url.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), response.id);
        }
        if response.changed() {
            self.new_error.clear();
        }
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        // What the link leads to.
        let mut y = field.bottom();
        if let Some(found) = self.new_preview.clone() {
            let row = Rect::from_min_size(pos2(r.left(), y + 12.0), vec2(r.width(), PREVIEW_H - 12.0));
            let mut x = row.left() + 2.0;
            if let Some((_, picture)) = &self.new_picture {
                let at = Rect::from_min_size(row.min, vec2(row.height() * 16.0 / 9.0, row.height()));
                // Filled out, whatever the picture's shape: what is over is cut off evenly.
                let [w, h] = picture.resolution().map(|n| n as f32);
                let (fits_w, fits_h) = ((h * 16.0 / 9.0 / w).min(1.0), (w * 9.0 / 16.0 / h).min(1.0));
                let part = Rect::from_center_size(pos2(0.5, 0.5), vec2(fits_w, fits_h));
                p.add(egui::epaint::RectShape::filled(at, 8.0, Color32::WHITE).with_texture(picture.id(), part));
                x = at.right() + 14.0;
            }
            draw::text_ex(p, pos2(x, row.center().y - 10.0), Align2::LEFT_CENTER, &found.title, 13.0, Weight::Medium, pal.ink, 0.0, row.right() - x);
            let about: Vec<String> = found.size.map(crate::fmt::size).into_iter().chain(found.page.then(|| "Web page".to_string())).chain(found.from.clone()).collect();
            draw::text_ex(p, pos2(x, row.center().y + 11.0), Align2::LEFT_CENTER, &about.join(" · "), 11.5, Weight::Medium, pal.muted, 0.0, row.right() - x);
            let said = ui.interact(row, egui::Id::unique("new-preview"), Sense::hover());
            said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}, {}", found.title, about.join(", "))));
            y += PREVIEW_H;
        }

        // Save to: the folder, how much room it has, and a way to change it.
        y += 24.0;
        draw::text(p, pos2(r.left(), y), Align2::LEFT_CENTER, "Save to", 11.5, Weight::Medium, pal.muted);
        let folder = draw::text_ex(p, pos2(r.left() + 72.0, y), Align2::LEFT_CENTER, &crate::fmt::tilde(&self.engine.download_dir()), 12.5, Weight::Medium, pal.ink, 0.0, r.width() - 260.0);
        if let Some(free) = self.free {
            draw::text(p, pos2(folder.right() + 8.0, y), Align2::LEFT_CENTER, &format!("({} free)", crate::fmt::size(free)), 11.5, Weight::Medium, pal.muted);
        }
        let change = Rect::from_min_size(pos2(r.right() - 72.0, y - 13.0), vec2(72.0, 26.0));
        if pill_button(ui, p, change, "Change", 11.5, None, Some(pal.line), pal.ink, "new-folder", true).clicked() {
            self.pick_folder(false);
        }

        // Networks: a chip each; click to leave one out of this download (at least one stays on).
        y += 36.0;
        draw::text(p, pos2(r.left(), y), Align2::LEFT_CENTER, "Networks", 11.5, Weight::Medium, pal.muted);
        let mut x = r.left() + 72.0;
        let networks: Vec<(usize, String, String, bool, Icon)> = self.networks.iter().enumerate().filter(|(_, n)| n.connected).map(|(i, n)| (i, n.network.id.clone(), self.network_name(n), n.selected && !self.new_skip.contains(&n.network.id), self.network_icon(n))).collect();
        let widths: Vec<f32> = networks.iter().map(|n| draw::measure(p, &n.2, 12.0, Weight::Medium, 0.0).x + 36.0).collect();
        // Too many for the row: each gets an even share, and long names are shortened.
        let gaps = 6.0 * networks.len().saturating_sub(1) as f32;
        let most = if x + widths.iter().sum::<f32>() + gaps > r.right() { (r.right() - x - gaps) / networks.len() as f32 } else { f32::INFINITY };
        for ((i, id, name, on, icon), w) in networks.iter().zip(widths) {
            let w = w.min(most);
            let chip = Rect::from_min_size(pos2(x, y - 13.0), vec2(w, 26.0));
            let tint = crate::app::net_color(*i);
            // One that is off for every download is switched on in the list, not here.
            let off = !self.networks.iter().any(|n| n.network.id == *id && n.selected);
            let response = hit(ui, chip, ("new-net", id), !off).says_on(name, *on).on_hover_text(if off { "Off for all downloads" } else { "Use it for this download" });
            p.rect_filled(chip, 13.0, if *on { tint.gamma_multiply(0.14) } else { Color32::TRANSPARENT });
            p.rect_stroke(chip, 13.0, Stroke::new(1.0, if *on { tint.gamma_multiply(0.45) } else { pal.line }), StrokeKind::Inside);
            draw::icon(p, pos2(chip.left() + 14.0, y), 12.0, if *on { tint } else { pal.faint }, 1.3, *icon);
            draw::text_ex(p, pos2(chip.left() + 24.0, y), Align2::LEFT_CENTER, name, 12.0, Weight::Medium, if *on { pal.ink } else { pal.muted }, 0.0, w - 34.0);
            if response.clicked() {
                if !*on {
                    self.new_skip.retain(|s| s != id);
                } else if networks.iter().filter(|n| n.3).count() > 1 {
                    self.new_skip.push(id.clone());
                }
            }
            x += w + 6.0;
        }

        // Quality, for a video: the settings' own until another is chosen for this one.
        if self.new_is_video() {
            y += 36.0;
            draw::text(p, pos2(r.left(), y), Align2::LEFT_CENTER, "Quality", 11.5, Weight::Medium, pal.muted);
            let usual = if self.settings.audio_only { HEIGHTS.len() } else { HEIGHTS.iter().position(|(h, _)| *h == self.settings.video_height).unwrap_or(0) };
            let names: Vec<&str> = HEIGHTS.iter().map(|(_, name)| *name).chain(["Sound"]).collect();
            if let Some(i) = seg(ui, p, pal, r.right(), r.width() - 60.0, y, "new-quality", &names, self.new_quality.unwrap_or(usual)) {
                self.new_quality = (i != usual).then_some(i);
            }
        }

        if !self.new_error.is_empty() {
            let tall = draw::paragraph(p, pos2(r.left(), y + 15.0), r.width(), &self.new_error, 11.5, pal.bad);
            // For screen readers, which can't see what is only drawn.
            let said = ui.interact(Rect::from_min_size(pos2(r.left(), y + 15.0), vec2(r.width(), tall)), egui::Id::unique("new-error"), Sense::hover());
            said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &self.new_error));
        }
        let busy = self.downloads.iter().filter(|d| matches!(d.status, Status::Downloading | Status::Starting)).count() >= self.settings.max_active;
        let label = if busy { "Add to queue" } else { "Download" };
        let go_w = draw::measure(p, label, 13.0, Weight::Medium, 0.0).x + 40.0;
        let go = Rect::from_min_size(pos2(r.right() - go_w, r.bottom() - 32.0), vec2(go_w, 32.0));
        let cancel = Rect::from_min_size(pos2(go.left() - 92.0, go.top()), vec2(84.0, 32.0));
        if pill_button(ui, p, cancel, "Cancel", 13.0, None, Some(pal.line), pal.ink, "new-cancel", true).clicked() {
            self.actions.push(Action::Open(Sheet::None));
        }
        let ready = !self.new_url.trim().is_empty();
        let fill = if ready { pal.button } else { pal.faint };
        if (pill_button(ui, p, go, label, 13.0, Some(fill), None, pal.button_ink, "new-go", true).clicked() || enter) && ready {
            self.actions.push(Action::Submit);
        }
    }

    fn sheet_settings(&mut self, ui: &mut egui::Ui, p: &Painter, pal: &Pal, r: Rect) {
        draw::text(p, pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, "Settings", 16.0, Weight::Display, pal.ink);

        // Left: the pages. General first, then one per network, as in the Beta.
        // Without room for it beside the settings, it folds to a column of icons (0 = open,
        // 1 = folded); names are then shown on hover.
        let fold = crate::anim::motion(ui.ctx(), "set-fold", (r.width() < 600.0) as u8 as f32, crate::anim::Motion::Spatial, self.motion()).clamp(0.0, 1.0);
        let nav_w = 168.0 - 128.0 * fold;
        let mut named = p.clone();
        named.set_opacity(p.opacity() * (1.0 - fold * 1.6).max(0.0));
        let mut ny = r.top() + 40.0;
        let limit_note = if self.draft.slow_mode {
            "Slow mode on".to_owned()
        } else {
            self.draft.speed_limit_mb.map_or_else(|| "No limit".to_owned(), |mb| format!("Limit {mb} MB/s"))
        };
        let mut pages: Vec<(String, String, Option<Color32>)> = vec![("All downloads".into(), limit_note, None)];
        for (i, n) in self.networks.iter().enumerate() {
            let on = !self.draft.skipped_networks.contains(&n.network.id);
            pages.push((self.network_name(n), if !n.connected { self.gone() } else if !on { "Off" } else if self.draft.ask_networks && !self.draft.known_networks.contains(&n.network.id) { "New: use it?" } else if n.over_limit { "At its limit" } else { "In use" }.into(), Some(if n.connected { crate::app::net_color(i) } else { pal.faint })));
        }
        pages.push(("Permissions".into(), String::new(), None));
        pages.push(("About and credits".into(), String::new(), None));
        let nav_icons: Vec<Icon> = self.networks.iter().map(|n| self.network_icon(n)).collect();
        let last = pages.len() - 1;
        // The last two open a sheet of their own; they are never a page. A network that went away
        // falls back to General.
        let more = last - 1;
        if self.settings_page >= more {
            self.settings_page = 0;
        }
        for (i, (name, note, dot)) in pages.iter().enumerate() {
            if i == 0 || i == 1 || i == more {
                // A new group stands a little clear of the entry above it.
                if i != 0 {
                    ny += 8.0;
                }
                let head = if i == 0 { "General" } else if i == more { "More" } else { "Networks" };
                draw::text(&named, pos2(r.left(), ny + 8.0), Align2::LEFT_CENTER, head, 11.0, Weight::Medium, pal.muted);
                if fold > 0.0 && i != 0 {
                    p.line_segment([pos2(r.left(), ny + 8.0), pos2(r.left() + 28.0, ny + 8.0)], Stroke::new(1.0, pal.line.gamma_multiply(fold)));
                }
                ny += 24.0;
            }
            let h = if note.is_empty() { 34.0 } else { 46.0 };
            let item = Rect::from_min_size(pos2(r.left() - 6.0, ny), vec2(nav_w, h));
            let mut response = hit(ui, item, ("set-page", i), true).says(name);
            if fold > 0.5 {
                response = response.on_hover_text(if note.is_empty() { name.clone() } else { format!("{name} · {note}") });
            }
            if i == self.settings_page {
                // The highlight glides to the entry that was picked.
                let secs = if self.motion() { 0.17 } else { 0.0 };
                let top = crate::anim::motion(ui.ctx(), "set-nav-top", item.top(), crate::anim::Motion::FastSpatial, secs > 0.0);
                let tall = crate::anim::motion(ui.ctx(), "set-nav-tall", h, crate::anim::Motion::FastSpatial, secs > 0.0);
                p.rect_filled(Rect::from_min_size(pos2(item.left(), top), vec2(nav_w, tall)), 12.0, pal.seg);
            }
            match (dot, i.checked_sub(1).and_then(|n| nav_icons.get(n))) {
                (Some(tint), Some(icon)) => draw::icon(p, pos2(item.left() + 14.0 + 6.0 * fold, item.top() + 17.0 + (h / 2.0 - 17.0) * fold), 13.0 + 3.0 * fold, *tint, 1.4, *icon),
                _ => {
                    // A dot beside a name; on its own in the folded column, a picture of the page.
                    let c = pos2(item.left() + 14.0 + 6.0 * fold, item.top() + 17.0 + (h / 2.0 - 17.0) * fold);
                    p.circle_filled(c, 3.5 * (1.0 - fold), pal.muted);
                    if fold > 0.05 && i == last {
                        p.image(self.mark.id(), Rect::from_center_size(c, vec2(16.2, 18.0) * fold), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), pal.muted.gamma_multiply(fold));
                    } else if fold > 0.05 {
                        draw::icon(p, c, 16.0 * fold, pal.muted.gamma_multiply(fold), 1.4, if i == more { Icon::Check } else { Icon::Sliders });
                    }
                }
            }
            draw::text_ex(&named, pos2(item.left() + 26.0, item.top() + 17.0), Align2::LEFT_CENTER, name, 12.5, Weight::Medium, pal.ink, 0.0, 134.0);
            if !note.is_empty() {
                draw::text(&named, pos2(item.left() + 26.0, item.top() + 33.0), Align2::LEFT_CENTER, note, 11.0, Weight::Medium, pal.muted);
            }
            if response.clicked() {
                if i == last {
                    if fold > 0.5 {
                        self.logo_clicked(&response, true);
                    }
                    self.actions.push(Action::Open(Sheet::About));
                } else if i == more {
                    self.actions.push(Action::Open(Sheet::Permissions));
                } else {
                    self.settings_page = i;
                }
            }
            ny += h + 2.0;
        }
        let x0 = r.left() + nav_w + 14.0;
        p.line_segment([pos2(x0 - 10.0, r.top() + 34.0), pos2(x0 - 10.0, r.bottom() - 44.0)], Stroke::new(1.0, pal.line));

        // Right: the chosen page.
        let y = std::cell::Cell::new(r.top() + 34.0);
        // The first page has the most rows: a little closer together, all of them fit.
        let tall = if self.settings_page == 0 { 38.0 } else { 44.0 };
        // How far the words of the row just drawn reach: its control keeps clear of them.
        let words = std::cell::Cell::new(0.0f32);
        let room = || r.right() - x0 - words.get() - 14.0;
        // `taken` is the room the row's control needs; the words are cut short before it.
        let row_for = |p: &Painter, label: &str, note: &str, taken: f32| -> f32 {
            let cy = y.get() + tall / 2.0;
            if note.is_empty() {
                words.set(draw::text(p, pos2(x0, cy), Align2::LEFT_CENTER, label, 13.0, Weight::Medium, pal.ink).width());
            } else {
                let a = draw::text(p, pos2(x0, cy - 8.0), Align2::LEFT_CENTER, label, 13.0, Weight::Medium, pal.ink);
                let b = draw::text_ex(p, pos2(x0, cy + 9.0), Align2::LEFT_CENTER, note, 11.0, Weight::Medium, pal.muted, 0.0, r.right() - x0 - taken);
                words.set(a.width().max(b.width()));
            }
            p.line_segment([pos2(x0, y.get() + tall), pos2(r.right(), y.get() + tall)], Stroke::new(1.0, pal.line));
            y.set(y.get() + tall);
            cy
        };
        let row = |p: &Painter, label: &str, note: &str| row_for(p, label, note, 170.0);
        const SPEEDS: [u64; 8] = [1, 2, 5, 10, 20, 50, 100, 200];
        let step_speed = |now: u64, delta: i32| -> u64 {
            let i = SPEEDS.iter().position(|v| *v >= now).unwrap_or(SPEEDS.len() - 1) as i32;
            SPEEDS[(i + delta).clamp(0, SPEEDS.len() as i32 - 1) as usize]
        };

        if self.settings_page == 0 {
            let folder = format!("{}, sorted", crate::fmt::tilde(&self.save_dir(&self.draft)));
            let cy = row(p, "Default download folder", &folder);
            let change = Rect::from_min_size(pos2(r.right() - 72.0, cy - 13.0), vec2(72.0, 26.0));
            if pill_button(ui, p, change, "Change", 11.5, None, Some(pal.line), pal.ink, "set-folder", true).clicked() {
                self.pick_folder(true);
            }
            if self.draft.download_dir.is_some() && link(ui, p, pos2(change.left() - 12.0, cy), Align2::RIGHT_CENTER, "Reset", 11.5, pal.muted, pal.ink, "set-folder-reset", true).clicked() {
                self.draft.download_dir = None;
            }
            let s = &mut self.draft;
            let cy = row(p, "Appearance", "");
            let now = ["system", "light", "dark"].iter().position(|t| *t == s.theme).unwrap_or(0);
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-theme", &["Follow device", "Light", "Dark"], now) {
                s.theme = ["system", "light", "dark"][i].into();
            }
            let cy = row_for(p, "Performance mode", "Less animation, 30 fps. Easier on slow computers.", 44.0);
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, s.performance, "set-perf");
            if hit(ui, sw.expand(6.0), "set-perf-hit", true).says_on("Performance mode", s.performance).clicked() {
                s.performance = !s.performance;
            }
            let cy = row(p, "Smoothness", if s.performance { "Off while Performance mode is on" } else { "How often moving things are redrawn" });
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-fps", &["60 Hz", "120 Hz"], (s.fps >= 120) as usize) {
                s.fps = [60, 120][i];
            }
            let cy = row_for(p, "Total speed", "For all downloads", if s.speed_limit_mb.is_some() { 260.0 } else { 170.0 });
            if let Some(mb) = s.speed_limit_mb {
                let delta = stepper(ui, p, pal, r.right() - 132.0, cy, "set-total", &format!("{mb} MB/s"));
                if delta != 0 {
                    s.speed_limit_mb = Some(step_speed(mb, delta));
                }
            }
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-total-on", &["No limit", "Limit"], s.speed_limit_mb.is_some() as usize) {
                s.speed_limit_mb = (i == 1).then(|| s.speed_limit_mb.unwrap_or(20));
            }
            let cy = row(p, "Slow mode", "A lower limit to switch on and off");
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, s.slow_mode, "set-slow");
            if hit(ui, sw.expand(6.0), "set-slow-hit", true).says_on("Slow mode", s.slow_mode).clicked() {
                s.slow_mode = !s.slow_mode;
            }
            let delta = stepper(ui, p, pal, sw.left() - 12.0, cy, "set-slow-speed", &format!("{} MB/s", s.slow_limit_mb));
            if delta != 0 {
                s.slow_limit_mb = step_speed(s.slow_limit_mb, delta);
            }
            let cy = row(p, "Downloads at once", "The rest wait their turn");
            let delta = stepper(ui, p, pal, r.right(), cy, "set-active", &s.max_active.to_string());
            s.max_active = (s.max_active as i32 + delta).clamp(1, 4) as usize;
            let cy = row(p, "Video quality", match (s.video_height, s.video_av1) {
                (None, true) => "The best there is",
                (None, false) => "Up to 1080p",
                _ => "No sharper than this",
            });
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-video-height", &HEIGHTS.map(|(_, name)| name), HEIGHTS.iter().position(|(h, _)| *h == s.video_height).unwrap_or(0)) {
                s.video_height = HEIGHTS[i].0;
                // Above 1080p there is only AV1 / VP9, so asking for it switches the format too.
                if s.video_height.is_some_and(|h| h > 1080) {
                    s.video_av1 = true;
                }
            }
            let cy = row(p, "Video format", if s.video_av1 { "Up to 4K; plays in VLC and IINA" } else { "Plays everywhere, up to 1080p" });
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-video-av1", &["H.264", "AV1 / VP9"], s.video_av1 as usize) {
                s.video_av1 = i == 1;
                // H.264 stops at 1080p: a sharper choice comes down to it.
                if !s.video_av1 && s.video_height.is_some_and(|h| h > 1080) {
                    s.video_height = Some(1080);
                }
            }
            // M4A is YouTube's own sound untouched; the others are made from it, for players and
            // editors that need them, and cannot sound better than it.
            const SOUNDS: [Option<SoundFormat>; 4] = [None, Some(SoundFormat::M4a), Some(SoundFormat::Mp3), Some(SoundFormat::Wav)];
            let sound = s.audio_only.then_some(s.sound);
            let cy = row(p, "Sound only", match sound {
                None => "Save just the audio (YouTube)",
                Some(SoundFormat::M4a) => "The sound exactly as YouTube has it",
                Some(SoundFormat::Mp3) => "320 kbps; plays on anything",
                Some(SoundFormat::Wav) => "For editing; about 10 MB a minute",
            });
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-audio", &["Off", "M4A", "MP3", "WAV"], SOUNDS.iter().position(|x| *x == sound).unwrap_or(0)) {
                s.audio_only = SOUNDS[i].is_some();
                s.sound = SOUNDS[i].unwrap_or(s.sound);
            }

            let cy = row_for(p, "Subtitles", "The video's own language, then English (YouTube)", 44.0);
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, s.subtitles, "set-subs");
            if hit(ui, sw.expand(6.0), "set-subs-hit", true).says_on("Subtitles", s.subtitles).clicked() {
                s.subtitles = !s.subtitles;
            }

            let cy = row_for(p, "Share finished torrents", "Sends back as much as you downloaded", 44.0);
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, s.seed, "set-seed");
            if hit(ui, sw.expand(6.0), "set-seed-hit", true).says_on("Share finished torrents", s.seed).clicked() {
                s.seed = !s.seed;
            }
            let cy = row_for(p, "Let others connect to you", "More people for torrents. Opens a port on your router.", 44.0);
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, s.reachable, "set-reach");
            if hit(ui, sw.expand(6.0), "set-reach-hit", true).says_on("Let others connect to you", s.reachable).clicked() {
                s.reachable = !s.reachable;
            }

            // Asking takes a moment, and it can change outside the app.
            if self.now - self.opener.1 > 3.0 {
                self.opener.1 = self.now;
                let (said, ctx) = (self.opener_said.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    let answer = crate::opens::opener();
                    *said.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
                    ctx.request_repaint();
                });
            }
            let said = self.opener_said.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(said) = said {
                self.opener_stuck &= said == self.opener.0;
                self.opener.0 = said;
            }
            use crate::opens::Opener;
            let (note, button) = match &self.opener.0 {
                _ if self.opener_stuck => ("Change it in Windows Settings, Default apps".to_owned(), None),
                Opener::Nobody => ("No app opens them on this computer yet".to_owned(), Some("Open them here")),
                Opener::Us => ("Open in BandwidthGoblin".to_owned(), (!cfg!(target_os = "macos")).then_some("Stop")),
                Opener::Other(name) => (format!("Open in {name}"), None),
                Opener::Unknown => ("Drop one on the window to download it".to_owned(), None),
            };
            let wide = button.map_or(0.0, |b| if b == "Stop" { 60.0 } else { 118.0 });
            let cy = row_for(p, "Torrent files", &note, wide + 16.0);
            if let Some(label) = button {
                let at = Rect::from_min_size(pos2(r.right() - wide, cy - 13.0), vec2(wide, 26.0));
                if pill_button(ui, p, at, label, 11.5, None, Some(pal.line), pal.ink, "set-torrents", true).clicked() && !cfg!(test) {
                    // Shown from what the system says next, so a failure isn't passed off as done.
                    let done = if self.opener.0 == Opener::Us { crate::opens::release() } else { crate::opens::claim() };
                    if let Err(why) = done {
                        eprintln!("torrent files: {why}");
                    }
                    // Windows keeps a choice made under "Open with" above anything an app sets.
                    self.opener_stuck = cfg!(windows) && crate::opens::opener() == self.opener.0;
                    self.opener.1 = self.now - 2.5;
                }
            }

            let cy = row_for(p, "New connections", if s.ask_networks { "You are asked first" } else { "They join by themselves" }, 270.0);
            let now = if s.ask_networks { 2 } else { s.tell_networks as usize };
            if let Some(i) = seg(ui, p, pal, r.right(), room(), cy, "set-ask-net", &["Just add", "Add and tell me", "Ask me"], now) {
                (s.ask_networks, s.tell_networks) = (i == 2, i == 1);
            }

            // In line with Cancel and Save.
            let reset = Rect::from_center_size(pos2(x0 + 64.0, r.bottom() - 16.0), vec2(128.0, 26.0));
            if pill_button(ui, p, reset, "Reset to defaults", 11.5, None, Some(pal.line), pal.ink, "set-reset", true).clicked() {
                // Only what this page shows: the layout and the networks' switches stay.
                self.draft = Settings { detailed: self.draft.detailed, skipped_networks: self.draft.skipped_networks.clone(), known_networks: self.draft.known_networks.clone(), network_names: self.draft.network_names.clone(), network_icons: self.draft.network_icons.clone(), data_caps: self.draft.data_caps.clone(), net_limits: self.draft.net_limits.clone(), read_clipboard: self.draft.read_clipboard, from_browser: self.draft.from_browser, permissions_seen: true, ..Settings::default() };
            }
        } else if let Some(n) = self.networks.get(self.settings_page - 1).cloned() {
            draw::text(p, pos2(x0, y.get() + 14.0), Align2::LEFT_CENTER, &self.network_name(&n), 17.0, Weight::Display, pal.ink);
            let about = format!("{} · {} · {} downloaded since the app opened", n.network.kind.label(), if n.connected { n.network.address.to_string() } else { self.gone().into() }, crate::fmt::size(n.session_bytes));
            draw::text_ex(p, pos2(x0, y.get() + 36.0), Align2::LEFT_CENTER, &about, 11.5, Weight::Medium, pal.muted, 0.0, r.right() - x0);
            y.set(y.get() + 54.0);
            p.line_segment([pos2(x0, y.get()), pos2(r.right(), y.get())], Stroke::new(1.0, pal.line));
            // Off while the question about it is open, as in the list.
            let open = self.draft.ask_networks && !self.draft.known_networks.contains(&n.network.id);
            let on = !open && !self.draft.skipped_networks.contains(&n.network.id);
            if !n.connected {
                let cy = row_for(p, "Take off the list", "Connected again, it comes back as a new network", 90.0);
                let button = Rect::from_min_size(pos2(r.right() - 82.0, cy - 14.0), vec2(82.0, 28.0));
                if pill_button(ui, p, button, "Remove", 12.0, None, Some(pal.line), pal.ink, "set-net-forget", true).clicked() {
                    self.actions.push(Action::ForgetNetwork(n.network.id.clone()));
                }
            }
            let cy = row_for(p, "Use this network", if n.connected { "Let downloads come over this network" } else { "Let downloads use it when it is connected" }, 44.0);
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, on, ("set-net", &n.network.id));
            if hit(ui, sw.expand(6.0), ("set-net-hit", &n.network.id), true).says_on("Use this network", on).clicked() {
                if open {
                    self.draft.known_networks.push(n.network.id.clone());
                    self.draft.skipped_networks.retain(|s| *s != n.network.id);
                } else {
                    let known = self.draft.ask_networks.then_some(&*self.draft.known_networks);
                    toggle_network(&mut self.draft.skipped_networks, known, &self.networks, &n.network.id);
                }
            }
            let cy = row_for(p, "Name", "Your own name for this network", 204.0);
            let field = Rect::from_min_max(pos2(r.right() - 190.0, cy - 15.0), pos2(r.right(), cy + 15.0));
            p.rect_stroke(field, 15.0, Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
            let name = self.draft.network_names.entry(n.network.id.clone()).or_default();
            let edit = egui::TextEdit::singleline(name)
                .align(egui::Align2::LEFT_CENTER)
                .id(egui::Id::unique(("set-net-name", &n.network.id)))
                .frame(egui::Frame::NONE)
                .hint_text(n.network.label.as_str())
                .font(draw::font(12.5, Weight::Medium))
                .text_color(pal.ink)
                .char_limit(24)
                .desired_width(f32::INFINITY);
            ui.put(Rect::from_min_max(pos2(field.left() + 14.0, cy - 10.0), pos2(field.right() - 12.0, cy + 10.0)).translate(vec2(0.0, -draw::sag(p, 12.5, Weight::Medium))), edit);
            // A data limit: for a phone plan with only so much in it. Off, or so many GB; past
            // that the network is left alone and the others carry on.
            let cap = self.draft.data_caps.get(&n.network.id).copied();
            let used = n.used_bytes;
            // By the limit as it stands here, saved or not.
            let over = cap.is_some_and(|gb| used >= gb as u64 * 1_073_741_824);
            let note = match cap {
                // Folded there is less room: "Start again" stands after these words.
                Some(gb) if fold > 0.5 && over => format!("{gb} GB used up"),
                Some(gb) if fold > 0.5 => format!("{} of {gb} GB used", crate::fmt::size(used)),
                Some(gb) if over => format!("{gb} GB used up; off until the 1st"),
                Some(gb) => format!("{} of {gb} GB this month", crate::fmt::size(used)),
                None => "Stop using this network after so much data".to_owned(),
            };
            let cy = row_for(p, "Data limit", &note, if cap.is_some() { 236.0 } else { 44.0 });
            // The count starts again by itself each month; this starts it again now.
            if cap.is_some() && used > 0 {
                let after = x0 + draw::measure(p, &note, 11.0, Weight::Medium, 0.0).x.min(r.right() - x0 - 236.0) + 10.0;
                if link(ui, p, pos2(after, cy + 9.0), Align2::LEFT_CENTER, "Start again", 11.0, pal.ink, pal.muted, ("cap-again", &n.network.id), true).on_hover_text("Count this network's data from zero again").clicked() {
                    self.engine.reset_data_used(Some(&n.network.id));
                    self.animate_for(0.3);
                }
            }
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, cap.is_some(), ("set-cap", &n.network.id));
            if hit(ui, sw.expand(6.0), ("set-cap-hit", &n.network.id), true).says_on("Data limit", cap.is_some()).clicked() {
                match cap {
                    Some(_) => self.draft.data_caps.remove(&n.network.id),
                    None => self.draft.data_caps.insert(n.network.id.clone(), 2),
                };
            }
            // The amount slides in beside the switch when the limit is on.
            let shown = crate::anim::motion(ui.ctx(), ("cap-shown", &n.network.id), cap.is_some() as u8 as f32, crate::anim::Motion::FastSpatial, self.motion()).clamp(0.0, 1.0);
            if let Some(gb) = cap.filter(|_| shown > 0.05) {
                let mut dim = p.clone();
                dim.set_opacity(shown);
                let step = stepper(ui, &dim, pal, sw.left() - 12.0 + (1.0 - shown) * 10.0, cy, "set-cap-gb", &format!("{gb} GB"));
                if step != 0 {
                    // Fine steps while small, coarser as it grows.
                    let by = if gb < 10 { 1 } else if gb < 50 { 5 } else { 10 };
                    let next = if step > 0 { gb + by } else { gb.saturating_sub(if gb <= 10 { 1 } else if gb <= 50 { 5 } else { 10 }) };
                    self.draft.data_caps.insert(n.network.id.clone(), next.clamp(1, 500));
                }
                // How much of it is gone, as a thin line under the row.
                let far = (used as f64 / (gb as f64 * 1_073_741_824.0)).min(1.0) as f32;
                draw::bar(&dim, Rect::from_min_size(pos2(x0, y.get() - 3.0), vec2(r.right() - x0, 2.0)), far, pal.track, &[if far >= 1.0 { theme::WARN } else { pal.ink.gamma_multiply(0.7) }]);
            }
            let id = &n.network.id;
            let limit = self.draft.net_limits.get(id).copied();
            let cy = row_for(p, "Speed limit", "The total limit counts too", if limit.is_some() { 236.0 } else { 44.0 });
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, limit.is_some(), ("set-pace", id));
            if hit(ui, sw.expand(6.0), ("set-pace-hit", id), true).says_on("Speed limit", limit.is_some()).clicked() {
                match limit {
                    Some(_) => self.draft.net_limits.remove(id),
                    None => self.draft.net_limits.insert(id.clone(), 5),
                };
            }
            if let Some(mb) = limit {
                let step = stepper(ui, p, pal, sw.left() - 12.0, cy, "set-pace-mb", &format!("{mb} MB/s"));
                if step != 0 {
                    self.draft.net_limits.insert(id.clone(), step_speed(mb, step));
                }
            }
            // Its icon: one of a set, worn wherever the network is shown.
            let top = y.get();
            let step = ((r.right() - x0 - 30.0) / (NET_ICONS.len() - 1) as f32).min(37.0);
            let current = self.network_icon_key(&n);
            draw::text(p, pos2(x0, top + 20.0), Align2::LEFT_CENTER, "Icon", 13.0, Weight::Medium, pal.ink);
            let chosen = NET_ICONS.iter().find(|(k, ..)| *k == current).map_or("", |(_, label, _)| *label);
            draw::text(p, pos2(r.right(), top + 20.0), Align2::RIGHT_CENTER, chosen, 11.5, Weight::Medium, pal.muted);
            // The ring glides to the icon that was picked; an icon grows a touch under the pointer.
            let quick = if self.motion() { 1.0 } else { 0.0 };
            if let Some(at) = NET_ICONS.iter().position(|(k, ..)| *k == current) {
                let slot = crate::anim::motion(ui.ctx(), ("icon-ring", &n.network.id), at as f32, crate::anim::Motion::FastSpatial, 0.18 * quick > 0.0);
                let c = pos2(x0 + 15.0 + step * slot, top + 54.0);
                p.circle_filled(c, 15.0, pal.seg);
                p.circle_stroke(c, 14.5, Stroke::new(1.0, pal.line));
            }
            for (i, (key, label, icon)) in NET_ICONS.iter().enumerate() {
                let c = pos2(x0 + 15.0 + step * i as f32, top + 54.0);
                let response = hit(ui, Rect::from_center_size(c, vec2(32.0, 32.0)), ("set-net-icon", key), true).says(label).on_hover_text(*label);
                let on = *key == current;
                let near = crate::anim::motion(ui.ctx(), ("icon-near", key), (response.hovered() && !on) as u8 as f32, crate::anim::Motion::FastEffects, 0.12 * quick > 0.0).max(0.0);
                if near > 0.01 {
                    p.circle_filled(c, 15.0, pal.seg.gamma_multiply(0.6 * near));
                }
                draw::icon(p, c, 16.0 + 2.0 * near, if on { pal.ink } else { crate::anim::mix(pal.muted, pal.ink, near) }, 1.4, *icon);
                if response.clicked() {
                    self.draft.network_icons.insert(n.network.id.clone(), key.to_string());
                }
            }
            p.line_segment([pos2(x0, top + 82.0), pos2(r.right(), top + 82.0)], Stroke::new(1.0, pal.line));
            y.set(top + 82.0);
        }

        // Nothing applies until Save.
        let save = Rect::from_min_size(pos2(r.right() - 84.0, r.bottom() - 32.0), vec2(84.0, 32.0));
        let cancel = Rect::from_min_size(pos2(save.left() - 92.0, save.top()), vec2(84.0, 32.0));
        if pill_button(ui, p, cancel, "Cancel", 13.0, None, Some(pal.line), pal.ink, "set-cancel", true).clicked() {
            self.actions.push(Action::Open(Sheet::None));
        }
        if pill_button(ui, p, save, "Save", 13.0, Some(pal.button), None, pal.button_ink, "set-save", true).clicked() {
            self.draft.detailed = self.settings.detailed;
            self.draft.tidy();
            self.settings = self.draft.clone();
            self.actions.push(Action::Open(Sheet::None));
        }
    }

    /// The app's own logo was clicked. A second click on that spot, quick enough to be a double
    /// click, opens the app's page: see [`Self::logo_twice`]. `opens`: one click opens About.
    pub fn logo_clicked(&mut self, response: &egui::Response, opens: bool) {
        if response.clicked() {
            self.logo = Some((response.rect, self.now, opens));
        }
    }

    /// Looked at apart from the logo itself, as the first click may already have put About over it.
    fn logo_twice(&mut self, ctx: &egui::Context) {
        let Some((rect, at, opens)) = self.logo else { return };
        if self.now - at < 0.5 && ctx.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary) && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))) {
            self.logo = None;
            ctx.open_url(egui::OpenUrl::new_tab(REPO));
            if opens {
                self.actions.push(Action::Open(Sheet::None));
            }
        }
    }

    /// The app's own folder in the one these settings name.
    fn save_dir(&self, s: &Settings) -> PathBuf {
        let root = bandwidthgoblin_core::folders::ROOT;
        let dir = s.download_dir.as_ref().map_or_else(|| self.default_dir.clone(), PathBuf::from);
        if dir.file_name().is_some_and(|n| n == root) { dir } else { dir.join(root) }
    }

    /// Changes a permission at once, also in what Settings is about to save.
    fn permit(&mut self, change: impl Fn(&mut Settings)) {
        change(&mut self.settings);
        change(&mut self.draft);
    }

    /// What the app may do on this computer and why, each with its switch. It comes up at the first
    /// start, and any time from Settings.
    fn sheet_permissions(&mut self, ui: &mut egui::Ui, p: &Painter, pal: &Pal, r: Rect) {
        const ROW: f32 = 62.0;
        let first = !self.settings.permissions_seen;
        draw::text(p, pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, if first { "Before you begin" } else { "Permissions" }, 16.0, Weight::Display, pal.ink);
        draw::text(p, pos2(r.left(), r.top() + 33.0), Align2::LEFT_CENTER, if first { "Allow what you like. Change it any time in Settings." } else { "What you switch on or off here applies at once." }, 12.0, Weight::Medium, pal.muted);
        let words = |i: usize, label: &str, why: &str, taken: f32| -> f32 {
            let top = r.top() + 50.0 + ROW * i as f32;
            draw::text(p, pos2(r.left(), top + 17.0), Align2::LEFT_CENTER, label, 13.0, Weight::Medium, pal.ink);
            draw::paragraph(p, pos2(r.left(), top + 27.0), r.width() - taken, why, 11.0, pal.muted);
            p.line_segment([pos2(r.left(), top + ROW), pos2(r.right(), top + ROW)], Stroke::new(1.0, pal.line));
            top + ROW / 2.0
        };
        let dir = self.save_dir(&self.settings);
        let cy = words(0, "Save files", "", 96.0);
        // (The folder on a line of its own, cut short where it is long.)
        draw::text_ex(p, pos2(r.left(), cy + 4.0), Align2::LEFT_CENTER, &crate::fmt::tilde(&dir), 11.0, Weight::Medium, pal.muted, 0.0, r.width() - 96.0);
        draw::text(p, pos2(r.left(), cy + 20.0), Align2::LEFT_CENTER, if cfg!(target_os = "macos") { "Your downloads go here, sorted. macOS may ask you first." } else { "Your downloads go here, sorted." }, 11.0, Weight::Medium, pal.muted);
        let change = Rect::from_min_size(pos2(r.right() - 72.0, cy - 13.0), vec2(72.0, 26.0));
        if pill_button(ui, p, change, "Change", 11.5, None, Some(pal.line), pal.ink, "allow-folder", true).clicked() {
            self.pick_folder(false);
        }
        type Turn = fn(&mut Settings, bool);
        let rows: [(&str, &str, bool, Turn); 4] = [
            ("Read copied links", "When you open New download, a link you have copied is filled in. Nothing else you copy is kept.", self.settings.read_clipboard, |s, on| s.read_clipboard = on),
            ("Take links from your browser", "For the BandwidthGoblin browser extension, on this computer only. Without it, paste links yourself.", self.settings.from_browser, |s, on| s.from_browser = on),
            ("Use new connections by itself", "Faster when you plug in a phone or a cable, but a phone's data can cost money. Off: you are asked first.", !self.settings.ask_networks, |s, on| s.ask_networks = !on),
            ("Let others connect to you", "Finds more people for torrents. It opens a port on your router while one runs. Your firewall may ask.", self.settings.reachable, |s, on| s.reachable = on),
        ];
        for (i, (label, why, on, turn)) in rows.into_iter().enumerate() {
            let cy = words(i + 1, label, why, 60.0);
            let sw = Rect::from_center_size(pos2(r.right() - 14.0, cy), vec2(28.0, 16.0));
            switch(ui, p, pal, sw, on, ("allow", i));
            if hit(ui, sw.expand(6.0), ("allow-hit", i), true).says_on(format!("{label}. {why}"), on).clicked() {
                self.permit(|s| turn(s, !on));
            }
        }
        let foot = r.bottom() - 16.0;
        if cfg!(target_os = "macos") && !first {
            // Files are the one thing macOS itself gives and takes back.
            if link(ui, p, pos2(r.left(), foot), Align2::LEFT_CENTER, "Open macOS privacy settings", 11.5, pal.muted, pal.ink, "allow-system", true).clicked() && !cfg!(test) {
                let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders").spawn();
            }
        } else {
            draw::text(p, pos2(r.left(), foot), Align2::LEFT_CENTER, "No account, no ads, no tracking.", 11.5, Weight::Medium, pal.muted);
        }
        let any = self.settings.read_clipboard || self.settings.from_browser || self.settings.reachable;
        let done = Rect::from_min_size(pos2(r.right() - 96.0, r.bottom() - 32.0), vec2(96.0, 32.0));
        if pill_button(ui, p, done, if !first { "Done" } else if any { "Continue" } else { "Skip" }, 13.0, Some(pal.button), None, pal.button_ink, "allow-done", true).clicked() {
            self.actions.push(Action::Open(Sheet::None));
        }
    }

    fn sheet_about(&mut self, ui: &mut egui::Ui, p: &Painter, pal: &Pal, r: Rect) {
        let mark = Rect::from_min_size(pos2(r.left(), r.top() + 2.0), vec2(26.0, 29.0));
        p.image(self.mark.id(), mark, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), pal.ink);
        draw::text(p, pos2(mark.right() + 10.0, r.top() + 9.0), Align2::LEFT_CENTER, "BandwidthGoblin", 17.0, Weight::Display, pal.ink);
        let logo = hit(ui, mark, "about-logo", true).says("BandwidthGoblin on GitHub").on_hover_text("Double-click to open it on GitHub");
        self.logo_clicked(&logo, false);
        let version = format!("Version {} · free and open source (MIT)", env!("CARGO_PKG_VERSION"));
        draw::text(p, pos2(mark.right() + 10.0, r.top() + 28.0), Align2::LEFT_CENTER, &version, 11.5, Weight::Medium, pal.muted);

        let mut y = r.top() + 56.0;
        for line in [
            "BandwidthGoblin is not original work. It is based on Plexo by Anmol Kapil (MIT licence): the idea of one download over several networks, the design, and the download logic all come from Plexo.",
            "Reading video sites follows the methods of yt-dlp (Unlicense). This edition does that, and the joining FFmpeg does in the original app, in its own Rust code; neither program is inside.",
            "The work on top of Plexo is vibe coded with AI (Claude).",
            "Torrents run on librqbit (Apache 2.0). Sound is decoded by Symphonia (MPL 2.0) and saved as MP3 by rusty_mp3 (Apache 2.0). Built with egui, tokio, reqwest, hyper and rustls. The font is Inter (SIL Open Font License).",
            "The rules for how many connections to open follow Gopeed, aria2 and Surge, as Plexo's notes say.",
            "Privacy: no account, no ads, no tracking, and nothing is sent to us. Your list and settings stay on this computer. Save only what you have the right to save.",
        ] {
            y += draw::paragraph(p, pos2(r.left(), y), r.width(), line, 12.5, pal.ink) + 10.0;
        }
        if link(ui, p, pos2(r.right(), r.top() + 9.0), Align2::RIGHT_CENTER, "Erase my data", 11.5, pal.muted, pal.ink, "about-erase", true).clicked() {
            self.actions.push(Action::Ask(Confirm::EraseAll));
        }
        let mut x = r.left();
        for (label, url) in [("Plexo", "https://github.com/anmolkapil/plexo"), ("yt-dlp", "https://github.com/yt-dlp/yt-dlp"), ("FFmpeg", "https://ffmpeg.org"), ("librqbit", "https://github.com/ikatson/rqbit"), ("Symphonia", "https://github.com/pdeljanov/Symphonia")] {
            let response = link(ui, p, pos2(x, r.bottom() - 16.0), Align2::LEFT_CENTER, label, 12.0, pal.muted, pal.ink, ("about", label), true);
            if response.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
            x = response.rect.right() + 16.0;
        }
        let done = Rect::from_min_size(pos2(r.right() - 84.0, r.bottom() - 32.0), vec2(84.0, 32.0));
        if pill_button(ui, p, done, "Done", 13.0, Some(pal.button), None, pal.button_ink, "about-done", true).clicked() {
            self.actions.push(Action::Open(if self.about_from_settings { Sheet::Settings } else { Sheet::None }));
        }
    }

    fn dev_hooks(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.dev.frames += 1;
        self.dev.cpu += frame.info().cpu_usage.unwrap_or(0.0);
        let elapsed = self.dev.started.elapsed().as_secs_f64();
        if let Some(id) = &self.dev.unplug {
            let gone = (6.0..14.0).contains(&elapsed);
            self.engine.set_networks(bandwidthgoblin_core::net::list_networks().into_iter().filter(|n| !gone || n.id != *id).collect());
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if let Some(path) = self.dev.shot.clone() {
            ctx.request_repaint();
            if !self.dev.shot_sent && elapsed >= self.dev.shot_after {
                self.dev.shot_sent = true;
                let done = self.dev.shot_done.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |shot| {
                    let [w, h] = shot.resolution();
                    if let Err(why) = image::save_buffer(&path, shot.as_raw(), w as u32, h as u32, image::ColorType::Rgba8) {
                        eprintln!("screenshot: {why}");
                    }
                    done.store(true, Ordering::SeqCst);
                })));
            }
            if self.dev.shot_done.load(Ordering::SeqCst) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.dev.measure.is_some_and(|secs| elapsed >= secs) {
            self.dev.measure = None;
            println!(
                "{} frames in {:.1} s = {:.1} fps, {:.2} ms of CPU per frame",
                self.dev.frames,
                elapsed,
                self.dev.frames as f64 / elapsed,
                self.dev.cpu / self.dev.frames as f32 * 1000.0
            );
            println!("drawn for {:?}\nasked by {:#?}", self.dev.why, self.dev.causes);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[derive(Default)]
struct Fade {
    /// When the picture was asked for; it comes a frame or two later.
    asked: Option<f64>,
    shot: std::sync::Arc<std::sync::Mutex<Option<egui::ColorImage>>>,
    over: Option<(egui::TextureHandle, f64)>,
}

impl App {
    /// The look to wear in this frame. When it is to change, the old one stays until there is a
    /// picture of it to fade out from; at once in Performance mode, or if none comes.
    fn fade_theme(&mut self, ctx: &egui::Context, wanted: bool, now: f64) -> bool {
        let Some(worn) = self.dark_applied.filter(|worn| *worn != wanted) else {
            self.fade.asked = None;
            return wanted;
        };
        if !self.motion() || self.intro_at.is_some() {
            return wanted;
        }
        let Some(asked) = self.fade.asked else {
            self.fade.asked = Some(now);
            // A new place for it, so a late picture of an earlier change is never taken for this one.
            self.fade.shot = Default::default();
            let shot = self.fade.shot.clone();
            let again = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |picture| {
                let image = egui::ColorImage::from_rgba_unmultiplied(picture.resolution(), picture.as_raw());
                *shot.lock().unwrap_or_else(|e| e.into_inner()) = Some(image);
                again.request_repaint();
            })));
            self.animate_for(0.3);
            return worn;
        };
        let picture = self.fade.shot.lock().unwrap_or_else(|e| e.into_inner()).take();
        if picture.is_none() && now - asked < 0.25 {
            return worn;
        }
        self.fade.asked = None;
        self.fade.over = picture.map(|image| (ctx.load_texture("old-look", image, egui::TextureOptions::LINEAR), now));
        wanted
    }

    fn paint_fade(&mut self, ctx: &egui::Context, now: f64) {
        const SECS: f64 = 0.28;
        let Some((picture, since)) = &self.fade.over else { return };
        let k = ((now - since) / SECS).clamp(0.0, 1.0) as f32;
        if k >= 1.0 {
            self.fade.over = None;
            return;
        }
        // Eased at both ends.
        let left = 1.0 - k * k * (3.0 - 2.0 * k);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("old-look"))).image(picture.id(), ctx.content_rect(), whole, Color32::WHITE.gamma_multiply(left));
        self.animate_for(0.1);
    }
}

/// The widest picture asked for. egui keeps the letters it has drawn in one as wide as the graphics
/// card allows, which took 128 MB on a Mac; it need only hold a picture of the whole window.
fn widest_picture(allowed: Option<usize>, window: egui::Vec2) -> usize {
    (window.max_elem().max(0.0) as usize).next_power_of_two().max(4096).min(allowed.unwrap_or(4096))
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        // (Told by eframe once at the start, not with every frame.)
        self.card_allows = input.max_texture_side.or(self.card_allows);
        let window = input.screen_rect.unwrap_or_else(|| ctx.content_rect()).size() * ctx.pixels_per_point();
        input.max_texture_side = Some(widest_picture(self.card_allows, window));
    }

    /// Runs before each frame, and also while the window is minimised or hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        const EVERY: Duration = Duration::from_millis(500);
        if self.taken_in.elapsed() >= EVERY {
            self.take_in(ctx);
        }
        // (Wayland never says that a window is hidden, so on Linux it always comes back.)
        if cfg!(target_os = "linux") || ctx.input(|i| i.viewport().minimized == Some(true) || i.viewport().visible() == Some(false)) {
            ctx.request_repaint_after(EVERY);
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let fps = if self.settings.performance || self.no_card { 30.0 } else { self.settings.fps.clamp(30, 240) as f64 };
        let budget = Duration::from_secs_f64(1.0 / fps);
        // A hard cap: frames asked for early (mouse movement, say) wait their turn.
        let since = self.last_frame.elapsed();
        // Not while the window is dragged or pulled by an edge: that happens on this same thread,
        // so it would trail behind the mouse. (Each change of size draws twice, the second time
        // with nothing changed: so for a moment after, too.)
        // Wayland tells no window where it is, only how big.
        let place = ctx.input(|i| (i.viewport().outer_rect, i.viewport_rect().size()));
        if place != self.place.0 {
            self.place = (place, Instant::now());
        }
        let dragged = self.place.1.elapsed() < Duration::from_millis(250);
        if since + Duration::from_micros(700) < budget && !cfg!(test) && !dragged {
            std::thread::sleep(budget - since - Duration::from_micros(500));
        }
        self.last_frame = Instant::now();

        #[cfg(target_os = "macos")]
        place_traffic_lights(frame);
        // The real gap since the last frame: egui's steadier figure assumes 60 a second whenever
        // a frame was asked for later rather than at once, which would slow every animation.
        let (now, dt) = ctx.input(|i| (i.time, i.unstable_dt.min(0.05)));
        self.before = std::mem::replace(&mut self.now, now);
        self.dt = dt;
        self.refresh(&ctx, now);
        // BG_PAGE (dev): open the first download's page, for pictures.
        if now < 1.0 && self.page.is_none() && crate::dev_var("BG_PAGE").is_some() {
            self.files_open = crate::dev_var("BG_FILES").is_some();
            let nth = crate::dev_text("BG_PAGE").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
            self.page = self.downloads.get(nth - 1).map(|d| d.id);
            if crate::dev_text("BG_PAGE").is_some_and(|v| v == "torrent") {
                self.page = self.downloads.iter().find(|d| d.url.starts_with("magnet:")).map(|d| d.id);
            }
        }
        let view = (self.settings.detailed, self.situation());
        if view != self.last_view {
            // Empty <-> busy and Simple <-> Detailed swap the panel's contents: let them rise in.
            if view.0 != self.last_view.0 || (view.1 == Situation::Empty) != (self.last_view.1 == Situation::Empty) {
                self.rise_at = now;
                self.animate_for(0.5);
            }
            if view.0 != self.last_view.0 {
                self.list_at = now;
            }
            self.last_view = view;
        }
        if !self.settings.detailed {
            self.filter_open = false;
        }
        // While Settings is open the app wears what is picked there, saved or not.
        let previewing = self.sheet == Sheet::Settings || (self.about_from_settings && (matches!(self.sheet, Sheet::About | Sheet::Permissions) || (self.sheet == Sheet::Confirm && matches!(self.confirm, Some(Confirm::EraseAll)))));
        let dark = match if previewing { &self.draft.theme } else { &self.settings.theme }.as_str() {
            "light" => false,
            "dark" => true,
            _ => ctx.system_theme() == Some(egui::Theme::Dark),
        };
        wear_icon(&ctx, &mut self.icon_dark, dark);
        let dark = self.fade_theme(&ctx, dark, now);
        let pal = if dark { Pal::dark() } else { Pal::light() };
        if self.dark_applied != Some(dark) {
            self.dark_applied = Some(dark);
            // The layout is made for its own sizes; the window's minimum doesn't follow a zoom.
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            visuals.override_text_color = Some(pal.ink);
            visuals.panel_fill = pal.bg;
            visuals.selection.bg_fill = theme::WEB.gamma_multiply(0.35);
            // For both of the toolkit's own themes: it picks one by the system's, which is not
            // always the one worn here, and it can change at any time.
            for theme in [egui::Theme::Light, egui::Theme::Dark] {
                ctx.set_visuals_of(theme, visuals.clone());
            }
            *root.visuals_mut() = visuals;
        }
        // A hold whose control went away while it was pressed.
        if ctx.input(|i| !i.pointer.primary_down() && !i.pointer.any_released()) {
            (self.hold, self.hold_id, self.hold_fired) = (0.0, None, false);
        }
        self.torrent_picked(&ctx);
        self.folder_picked(&ctx);
        self.keys(&ctx);
        // Below the size the layout is drawn for, the whole picture shrinks with the window
        // instead of stopping it: everything keeps its place and simply gets smaller.
        let native = ctx.content_rect().size() * ctx.zoom_factor();
        // Text keeps its size in every window; the layout makes room instead.
        let fit = if crate::dev_var("BG_SHRINK").is_some() { (native.x / 720.0).min(native.y / 560.0).clamp(0.5, 1.0) } else { 1.0 };
        if (fit - ctx.zoom_factor()).abs() > 0.002 {
            ctx.set_zoom_factor(fit);
            ctx.request_repaint();
        }
        // The big number follows the engine's figure, refreshed twice a second so its digits can roll.
        let target = self.engine.total_speed();
        if now - self.speed_sampled >= 0.5 {
            self.speed_sampled = now;
            self.shown_speed = target;
            self.shown_dl_speed = self.current().map_or(0.0, |d| d.speed);
        }
        // One reading a second for the chart; it is drawn a little behind real time, so it
        // always has the next reading in hand and can glide toward it.
        // The Detailed chart is about the download on show; the Simple one about everything.
        let (chart_id, reading) = match self.current() {
            Some(d) if self.settings.detailed => (Some(d.id), d.speed),
            _ => (None, target),
        };
        // A different download, or a gap (the window was hidden, the Mac slept): start afresh
        // rather than draw a line across readings that don't belong together.
        if chart_id != self.chart_id || self.chart_samples.back().is_some_and(|(t, _)| now - t > 3.0) {
            if chart_id != self.chart_id {
                // The figure and the chart's height belong to the download just left.
                self.shown_dl_speed = reading;
                self.chart_scale = 0.0;
            }
            self.chart_id = chart_id;
            self.chart_samples.clear();
        }
        if self.chart_samples.back().is_none_or(|(t, _)| now - t >= 1.0) {
            self.chart_samples.push_back((now, reading as f32));
            while self.chart_samples.len() > 3 && self.chart_samples[1].0 < now - 21.0 {
                self.chart_samples.pop_front();
            }
        }
        let mut moving = false;
        // Another app is in front and nobody has touched this one for a minute.
        if ctx.input(|i| i.focused || !i.events.is_empty()) {
            self.touched = now;
        }
        self.pet.quiet = now - self.touched > 60.0;
        self.logo_twice(&ctx);
        self.intro_tick();

        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(root, |ui| {
            let full = ui.max_rect();
            let wide = full.width() >= Shape::STACK_BELOW;
            let slide = crate::anim::motion(ui.ctx(), "panel-slide", wide as u8 as f32, crate::anim::Motion::Spatial, self.motion()).clamp(0.0, 1.0);
            self.shape = Shape::of(full, slide);
            let Shape { hero, side, .. } = self.shape;
            moving |= self.hero(ui, &pal, hero, now, dt);
            self.side(ui, &pal, side);
            self.network_card(ui, &pal, side, now);
            if self.sheet != Sheet::None {
                self.sheet_ui(ui, &pal, full);
            } else if self.motion() && now - self.sheet_closed_at < 0.14 {
                // A sheet that was just closed draws in on itself and fades: gone in a blink,
                // but not cut.
                let k = crate::anim::Motion::FastEffects.at((now - self.sheet_closed_at) as f32).min(1.0);
                let p = ui.painter();
                p.rect_filled(full, 0.0, Color32::from_black_alpha(((if pal.dark { 150.0 } else { 70.0 }) * (1.0 - k)) as u8));
                let ghost = Rect::from_center_size(full.center() + vec2(0.0, 6.0 * k), self.sheet_shell * (1.0 - 0.06 * k));
                p.rect_filled(ghost.expand(1.0), 23.0, pal.line.gamma_multiply(1.0 - k));
                p.rect_filled(ghost, 22.0, pal.sheet.gamma_multiply(1.0 - k));
                self.animate_for(0.1);
            }
            self.intro(ui, &pal, full);
        });
        self.paint_fade(&ctx, now);

        self.run_actions(&ctx, now);
        if self.settings != self.saved {
            self.saved = self.settings.clone();
            self.apply_settings();
            if let Ok(json) = serde_json::to_vec_pretty(&self.settings) {
                // Written beside the real file and moved over it, so a crash never leaves half a file.
                let tmp = self.settings_path.with_extension("json.tmp");
                let write = |path: &Path| std::fs::File::create(path).and_then(|mut file| { std::io::Write::write_all(&mut file, &json)?; file.sync_all() });
                if let Err(why) = write(&tmp).and_then(|_| bandwidthgoblin_core::engine::move_file(&tmp, &self.settings_path)) {
                    eprintln!("settings: {why}");
                }
            }
            moving = true;
        }
        self.dev_hooks(&ctx, frame);

        // Redraw at the chosen rate while something moves; otherwise sleep until
        // the engine has news or the cat is due a blink.
        let sit = self.situation();
        let busy = moving || self.flowing() || now < self.anim_until || now < self.rise_until.get();
        if self.dev.measure.is_some() {
            for (why, so) in [("panel", moving), ("flow", self.flowing()), ("animation", now < self.anim_until), ("rise", now < self.rise_until.get()), ("none", !busy)] {
                *self.dev.why.entry(why).or_default() += so as u64;
            }
            *self.dev.why.entry(self.pet.stirs(now).unwrap_or("cat still")).or_default() += 1;
            for cause in ctx.repaint_causes() {
                *self.dev.causes.entry(cause.to_string()).or_default() += 1;
            }
        }
        if busy {
            ctx.request_repaint_after(budget.saturating_sub(self.last_frame.elapsed()));
        } else {
            let mut next = if sit == Situation::Empty {
                // Standby: only the glow's slow colour walk is moving. 20 steps a second is plenty for
                // a 40-second lap, and 4 while nobody has touched the app for a minute.
                if self.pet.quiet { 0.25 } else if self.settings.performance { 1.0 / 6.0 } else { 0.05 }
            } else if self.settings.performance {
                1.0
            } else {
                self.pet.next_event(now).clamp(0.05, 1.0)
            };
            if self.pet.stirs(now).is_some() {
                // Only the z's of a sleeping cat are left here: slow enough for half the pace.
                next = next.min(1.0 / 30.0);
            }
            ctx.request_repaint_after(Duration::from_secs_f64(next));
        }
    }
}

// ---------- Small shared controls ----------

/// The top strip of a panel moves the window when dragged, and zooms it on a double click,
/// as a title bar would. Call it before the strip's own controls, so they stay on top.
pub fn drag_strip(ui: &egui::Ui, rect: Rect, id: &str) {
    let strip = ui.interact(Rect::from_min_size(rect.min, vec2(rect.width(), BAR_Y * 2.0)), egui::Id::unique(id), Sense::CLICK | Sense::DRAG);
    // A real drag only: holding a button in the strip still is not one.
    if strip.drag_started() && ui.input(|i| i.pointer.is_moving()) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    // Not the tail of a double click that just closed a sheet, and not in full screen.
    let now = ui.input(|i| i.time);
    let just_closed = ui.ctx().data(|d| d.get_temp::<f64>(egui::Id::unique("overlay-closed"))).is_some_and(|t| now - t < 0.4);
    let full_screen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
    if strip.double_clicked() && !just_closed && !full_screen {
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }
}

/// Takes the keyboard away from whatever had it (the search field, under a sheet that opens).
fn drop_focus(ctx: &egui::Context) {
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
}

pub fn hit(ui: &egui::Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, live: bool) -> egui::Response {
    let response = ui.interact(rect, egui::Id::unique(id), if live { Sense::click() } else { Sense::hover() });
    if response.has_focus() {
        // Reached with the Tab key: Space or Enter presses it, and the ring shows where one is.
        let ring = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("focus-ring"))).with_clip_rect(ui.clip_rect());
        ring.rect_stroke(rect.expand(2.0), (rect.height() / 2.0 + 2.0).min(14.0), Stroke::new(2.0, theme::WEB), StrokeKind::Outside);
    }
    if live {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// What a screen reader says for a control the app draws itself.
pub trait Says {
    fn says(self, label: impl ToString) -> Self;
    fn says_on(self, label: impl ToString, on: bool) -> Self;
}

impl Says for egui::Response {
    fn says(self, label: impl ToString) -> Self {
        self.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, self.enabled(), label.to_string()));
        self
    }
    fn says_on(self, label: impl ToString, on: bool) -> Self {
        self.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, self.enabled(), on, label.to_string()));
        self
    }
}

/// A pill-shaped button. `fill` for the solid kind, `line` for the outlined kind.
#[allow(clippy::too_many_arguments)]
pub fn pill_button(ui: &egui::Ui, p: &Painter, rect: Rect, label: &str, size: f32, fill: Option<Color32>, line: Option<Color32>, ink: Color32, id: impl std::hash::Hash + std::fmt::Debug, live: bool) -> egui::Response {
    let response = hit(ui, rect, id, live).says(label);
    // It gives a little under the finger.
    // It squashes under the finger and springs back a touch past its size.
    let press = crate::anim::motion(ui.ctx(), ("pill-press", response.id), response.is_pointer_button_down_on() as u8 as f32, crate::anim::Motion::FastSpatial, true);
    let rect = rect.shrink2(vec2(1.2 * press, 2.0 * press));
    let r = rect.height() / 2.0;
    // On the dark theme's black an outline alone is lost: the outlined kind gets a faint
    // fill and a firmer edge there. The background itself stays black.
    let dark = ui.visuals().dark_mode;
    let (fill, line) = match (fill, line) {
        (None, Some(_)) if dark => (Some(Color32::from_white_alpha(if response.hovered() { 26 } else { 14 })), Some(Color32::from_white_alpha(58))),
        other => other,
    };
    let outlined = line.is_some();
    if let Some(fill) = fill {
        p.rect_filled(rect, r, if response.hovered() { fill.gamma_multiply(0.86) } else { fill });
    }
    if let Some(line) = line {
        p.rect_stroke(rect, r, Stroke::new(1.0, line), StrokeKind::Inside);
    }
    let ink = if outlined && response.hovered() { ui.visuals().text_color() } else { ink };
    draw::text(p, rect.center(), Align2::CENTER_CENTER, label, size, Weight::Medium, ink);
    response
}

/// Text that acts as a button.
#[allow(clippy::too_many_arguments)]
pub fn link(ui: &egui::Ui, p: &Painter, pos: Pos2, anchor: Align2, label: &str, size: f32, color: Color32, hover: Color32, id: impl std::hash::Hash + std::fmt::Debug, live: bool) -> egui::Response {
    let rect = anchor.anchor_size(pos, draw::measure(p, label, size, Weight::Medium, 0.0));
    let response = hit(ui, rect.expand(4.0), id, live).says(label);
    draw::text(p, pos, anchor, label, size, Weight::Medium, if response.hovered() { hover } else { color });
    response
}

pub fn switch(ui: &egui::Ui, p: &Painter, pal: &Pal, rect: Rect, on: bool, id: impl std::hash::Hash + std::fmt::Debug) {
    let knob = if pal.dark && on {
        Color32::BLACK
    } else if pal.dark {
        pal.faint
    } else {
        Color32::WHITE
    };
    draw::switch(p, ui.ctx(), egui::Id::unique(id), rect, on, pal.ink, pal.track, knob);
}

/// A segmented control, right-aligned at `right`. Returns the option clicked.
#[allow(clippy::too_many_arguments)]
pub fn seg(ui: &egui::Ui, p: &Painter, pal: &Pal, right: f32, room: f32, cy: f32, id: &str, options: &[&str], current: usize) -> Option<usize> {
    // The choices stand closer together when the row is short of room.
    let mut widths: Vec<f32> = options.iter().map(|o| draw::measure(p, o, 11.5, Weight::Medium, 0.0).x).collect();
    let air = ((room - 6.0 - widths.iter().sum::<f32>()) / widths.len() as f32).clamp(9.0, 22.0);
    widths.iter_mut().for_each(|w| *w += air);
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let outer = Rect::from_min_size(pos2(right - total, cy - 14.0), vec2(total, 28.0));
    p.rect_filled(outer, 14.0, pal.seg);
    // The white pill glides to the chosen option.
    let before: f32 = widths.iter().take(current).sum();
    let pill_x = crate::anim::motion(ui.ctx(), (id, "pill-x"), before, crate::anim::Motion::FastSpatial, true);
    let pill_w = crate::anim::motion(ui.ctx(), (id, "pill-w"), widths[current.min(widths.len() - 1)], crate::anim::Motion::FastSpatial, true);
    let pill = Rect::from_min_size(pos2(outer.left() + 3.0 + pill_x, outer.top() + 3.0), vec2(pill_w, 22.0));
    p.rect_filled(pill, 11.0, pal.seg_on);
    if !pal.dark {
        p.rect_stroke(pill, 11.0, Stroke::new(1.0, Color32::from_black_alpha(14)), StrokeKind::Outside);
    }
    let mut x = outer.left() + 3.0;
    let mut clicked = None;
    for (i, (label, w)) in options.iter().zip(widths.iter().copied()).enumerate() {
        let cell = Rect::from_min_size(pos2(x, outer.top() + 3.0), vec2(w, 22.0));
        let response = hit(ui, cell, (id, i), true).says_on(label, i == current);
        let ink = if i == current || response.hovered() { pal.ink } else { pal.muted };
        draw::text(p, cell.center(), Align2::CENTER_CENTER, label, 11.5, Weight::Medium, ink);
        if response.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

/// The one line every header control sits on, from the window's top: the traffic lights,
/// the name, the layout switch and the list's toolbar.
pub const BAR_Y: f32 = 26.0;

/// Moves macOS's close/minimise/zoom buttons down onto the header line (they sit at 14 pt
/// by default) by making the system's title bar strip as tall as our header, the way
/// Electron's `trafficLightPosition` does. Redone each frame because resizing resets it.
#[cfg(target_os = "macos")]
#[allow(unused_unsafe)]
fn place_traffic_lights(frame: &eframe::Frame) {
    use objc2_app_kit::{NSView, NSWindowButton, NSWindowStyleMask};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = frame.window_handle() else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // Safety: the handle is this window's live NSView, and eframe calls us on the main thread.
    unsafe {
        let view: &NSView = handle.ns_view.cast::<NSView>().as_ref();
        let Some(window) = view.window() else { return };
        // In full screen the buttons live in a window of AppKit's own: leave them to it.
        if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            return;
        }
        let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else { return };
        let Some(strip) = close.superview().and_then(|bar| bar.superview()) else { return };
        let height = (BAR_Y * 2.0) as f64;
        let mut frame = strip.frame();
        let y = window.frame().size.height - height;
        if (frame.size.height - height).abs() > 0.5 || (frame.origin.y - y).abs() > 0.5 {
            frame.origin.y = y;
            frame.size.height = height;
            strip.setFrame(frame);
        }
        // The buttons keep their distance from the strip's bottom edge when it grows, so each
        // is put back on its centre line, a little in from the window's corner.
        for (i, which) in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton].into_iter().enumerate() {
            let Some(button) = window.standardWindowButton(which) else { continue };
            let mut at = button.frame();
            let (x, y) = (20.0 + 20.0 * i as f64, (height - at.size.height) / 2.0);
            if (at.origin.x - x).abs() > 0.5 || (at.origin.y - y).abs() > 0.5 {
                at.origin.x = x;
                at.origin.y = y;
                button.setFrame(at);
            }
        }
    }
}

/// Ten colours for networks, set apart so neighbours never look alike: the Beta's six
/// (Teal, Steel, Amber, Rose, Violet, Lime) and four more.
pub const NET_COLORS: [Color32; 10] = [
    Color32::from_rgb(0x2f, 0x9e, 0x8f),
    Color32::from_rgb(0x4f, 0x6b, 0xc4),
    Color32::from_rgb(0xd9, 0x94, 0x2b),
    Color32::from_rgb(0xd6, 0x5a, 0x7a),
    Color32::from_rgb(0x8a, 0x63, 0xec),
    Color32::from_rgb(0x8c, 0xb3, 0x3a),
    Color32::from_rgb(0x2b, 0xa3, 0xd4),
    Color32::from_rgb(0xe0, 0x6c, 0x3c),
    Color32::from_rgb(0xc2, 0x5f, 0xc9),
    Color32::from_rgb(0x4c, 0xae, 0x62),
];

/// The colour of the network in place `i`. The first ten are the set above; past that each
/// gets a hue of its own, a golden-angle step on from the one before, so no two are close.
pub fn net_color(i: usize) -> Color32 {
    if let Some(color) = NET_COLORS.get(i) {
        return *color;
    }
    let hue = ((i - NET_COLORS.len()) as f32 * 0.618_034 + 0.08).fract();
    egui::ecolor::Hsva::new(hue, 0.58, 0.78, 1.0).into()
}

/// The room the look at a link takes on the New download sheet.
const PREVIEW_H: f32 = 68.0;

/// How long the second press of a double click may take (egui's own limit is 0.3 s).
const DOUBLE_CLICK: f64 = 0.35;

/// Switches a network on or off in the list of those that are off. Of the ones connected, one
/// always stays on; one that isn't connected can be switched either way.
/// `known`: the only ones in use, when new networks are asked about first.
fn toggle_network(off: &mut Vec<String>, known: Option<&[String]>, all: &[NetworkView], id: &str) {
    if off.iter().any(|s| s == id) {
        off.retain(|s| s != id);
    } else if all.iter().any(|n| n.connected && n.network.id != id && !off.contains(&n.network.id) && known.is_none_or(|k| k.contains(&n.network.id))) || all.iter().any(|n| !n.connected && n.network.id == id) {
        off.push(id.to_owned());
    }
}

/// "− value +", right-aligned at `right`. Returns -1, 0 or +1.
pub fn stepper(ui: &egui::Ui, p: &Painter, pal: &Pal, right: f32, cy: f32, id: &str, value: &str) -> i32 {
    let w = draw::measure(p, value, 12.0, Weight::Medium, 0.0).x.max(18.0) + 68.0;
    let outer = Rect::from_min_size(pos2(right - w, cy - 14.0), vec2(w, 28.0));
    p.rect_filled(outer, 14.0, pal.seg);
    draw::text(p, outer.center(), Align2::CENTER_CENTER, value, 12.0, Weight::Medium, pal.ink);
    let mut delta = 0;
    for (sign, x, label) in [(-1, outer.left() + 15.0, "−"), (1, outer.right() - 15.0, "+")] {
        let cell = Rect::from_center_size(pos2(x, cy), vec2(24.0, 24.0));
        let response = hit(ui, cell, (id, sign), true).says(if sign < 0 { format!("Less than {value}") } else { format!("More than {value}") });
        if response.hovered() {
            p.circle_filled(cell.center(), 11.0, pal.seg_on);
        }
        draw::text(p, cell.center(), Align2::CENTER_CENTER, label, 14.0, Weight::Medium, pal.ink);
        if response.clicked() {
            delta = sign;
        }
    }
    delta
}

/// A round outlined button with an icon.
#[allow(clippy::too_many_arguments)]
pub fn round_button(ui: &egui::Ui, p: &Painter, center: Pos2, radius: f32, fill: Color32, line: Color32, ink: Color32, which: Icon, icon_size: f32, id: impl std::hash::Hash + std::fmt::Debug, live: bool) -> egui::Response {
    let response = hit(ui, Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0)), id, live);
    p.circle_filled(center, radius, if response.hovered() { line.gamma_multiply(0.6) } else { fill });
    p.circle_stroke(center, radius - 0.5, Stroke::new(1.0, line));
    draw::icon(p, center, icon_size, ink, 1.5, which);
    response
}

/// Shows a file in Finder / Explorer / the file manager.
fn reveal(path: &Path) {
    use std::process::Command;
    // (The test that clicks everywhere opens nothing on the computer it runs on.)
    if cfg!(test) {
        return;
    }
    // An unfinished download is still its part file; failing both, the folder itself.
    let mut part = path.as_os_str().to_owned();
    part.push(".bgpart");
    let part = PathBuf::from(part);
    let target = if path.exists() {
        path.to_path_buf()
    } else if part.exists() {
        part
    } else {
        // Not named yet, or its folder has gone: the nearest folder that is still there.
        match path.ancestors().skip(1).find(|a| !a.as_os_str().is_empty() && a.exists()) {
            Some(folder) => folder.to_path_buf(),
            None => return,
        }
    };
    // A folder with an ending may be a program ("Film.app" in a torrent), which opening would
    // start: it is only pointed at.
    #[cfg(target_os = "macos")]
    let result = if target.is_dir() && target.extension().is_none() { Command::new("open").arg(&target).spawn() } else { Command::new("open").arg("-R").arg(&target).spawn() };
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        // Explorer wants the quotes around the path only, not around the whole argument.
        // By its full path: a program of that name elsewhere is not to be started instead.
        let explorer = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("explorer.exe");
        Command::new(explorer).raw_arg(format!("/select,\"{}\"", target.display())).spawn()
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let result = Command::new("xdg-open").arg(if target.is_dir() { target.as_path() } else { target.parent().unwrap_or(&target) }).spawn();
    match result {
        // Waited for, so it doesn't linger as a dead process.
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(why) => eprintln!("could not show {}: {why}", target.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Settings {
        let mut s: Settings = serde_json::from_str(json).unwrap();
        s.tidy();
        s
    }

    /// Clicks, keys, scrolling and sizes at random on every screen: nothing may crash or hang.
    /// `BG_SEED=n` and `BG_FRAMES=n` try another, longer run.
    #[test]
    fn clicking_everywhere_does_no_harm() {
        let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
        let (seed, frames) = (number("BG_SEED", 1), number("BG_FRAMES", 1500));
        let dir = std::env::temp_dir().join(format!("bandwidthgoblin-clicks-{}", std::process::id()));
        let (state, folder) = (dir.join("state"), dir.join("downloads"));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("done.mp4"), [0u8; 100]).unwrap();
        // Safety: this is the only test here that reads or sets these.
        unsafe {
            std::env::set_var("BG_DATA_DIR", &state);
            std::env::set_var("BG_DOWNLOAD_DIR", &folder);
        }
        let at = folder.to_string_lossy().replace('\\', "/");
        let one = |id: u32, name: &str, status: &str, total: &str, more: &str| format!(r#"{{"id":{id},"url":"http://127.0.0.1:9/{id}","final_url":"http://127.0.0.1:9/{id}","file_name":"{name}","path":"{at}/{name}","status":{status},"total":{total},"splittable":true,"validator":null,"block_size":1000000,"block_count":3,"blocks":{{"progress":{{"en0":[1000000,5,0]}},"complete":false}},"added_at":1766000000{more}}}"#);
        let list = [
            one(1, "a.bin", r#""Paused""#, "3000000", ""),
            one(2, "\u{202E}مرحبا 你好 नमस्ते 👩‍👩‍👧 a very long name that goes on and on and on.mkv", r#"{"Failed":"The server didn't answer, and this is a long story about why it did not"}"#, "3000000", ""),
            one(3, "done.mp4", r#""Completed""#, "3000000", ""),
            one(4, "Season", r#""Paused""#, "3000000", r#","files":[["Season/One.mkv",1500000,5],["Season/Two.mkv",1500000,0]],"chosen":[1],"uploaded":9"#),
            one(5, "x", r#""Queued""#, "3000000", ""),
        ];
        let more = (6..=number("BG_ROWS", 5) as u32).map(|id| one(id, &format!("file number {id}.mkv"), [r#""Paused""#, r#""Completed""#][id as usize % 2], "3000000", ""));
        let list: Vec<String> = list.into_iter().chain(more).collect();
        std::fs::write(state.join("engine.json"), format!(r#"{{"next_id":100000,"speed_limit":null,"max_active":2,"downloads":[{}]}}"#, list.join(","))).unwrap();

        let ctx = egui::Context::default();
        let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone())).unwrap();
        assert_eq!(app.engine.downloads().len(), list.len());
        let mut times = Vec::new();
        let mut frame = eframe::Frame::_new_kittest();
        let mut dice = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut roll = move |sides: u64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice >> 11) % sides
        };
        // Says so when a frame never ends, as a test alone would only hang.
        let turn = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let watched = turn.clone();
        std::thread::spawn(move || {
            let mut seen = u64::MAX;
            loop {
                std::thread::sleep(Duration::from_secs(20));
                let now = watched.load(Ordering::Relaxed);
                if now == frames {
                    return;
                }
                if now == seen {
                    eprintln!("seed {seed}: the window hangs in frame {now}");
                    std::process::abort();
                }
                seen = now;
            }
        });
        let (mut size, mut mouse, mut down, mut screens) = (vec2(1100.0, 720.0), pos2(1.0, 1.0), 0, std::collections::BTreeSet::new());
        let mut last = String::new();
        for n in 0..frames {
            turn.store(n, Ordering::Relaxed);
            let mut events = Vec::new();
            if down > 0 {
                down -= 1;
                if down == 0 {
                    events.push(egui::Event::PointerButton { pos: mouse, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
                }
            } else {
                match roll(24) {
                    0..=11 => {
                        mouse = pos2(roll(size.x as u64) as f32, roll(size.y as u64) as f32);
                        events.push(egui::Event::PointerMoved(mouse));
                        events.push(egui::Event::PointerButton { pos: mouse, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
                        // Now and then held, as "hold to cancel" wants it.
                        down = if roll(8) == 0 { 90 } else { 2 };
                    }
                    12 | 13 => events.push(egui::Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, roll(900) as f32 - 450.0), phase: egui::TouchPhase::Move, modifiers: Default::default() }),
                    14..=17 => {
                        use egui::Key;
                        let key = [Key::Tab, Key::Tab, Key::Tab, Key::Enter, Key::Space, Key::Escape, Key::ArrowDown, Key::ArrowUp, Key::Backspace, Key::A, Key::N, Key::Comma][roll(12) as usize];
                        let modifiers = if roll(3) == 0 { egui::Modifiers::COMMAND } else { Default::default() };
                        events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                        events.push(egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers });
                    }
                    18 => events.push(egui::Event::Text(["9", "0", "-", "é", "😀", "\u{202E}", "."][roll(7) as usize].into())),
                    19 => events.push(egui::Event::Paste(["http://127.0.0.1:9/new.bin", "not a link", "http://127.0.0.1:9/1 http://127.0.0.1:9/2\nhttp://127.0.0.1:9/3"][roll(3) as usize].into())),
                    20 if roll(6) == 0 => size = [vec2(1100.0, 720.0), vec2(380.0, 560.0), vec2(720.0, 480.0), vec2(1900.0, 1100.0), vec2(300.0, 300.0)][roll(5) as usize],
                    _ => {}
                }
            }
            if !events.is_empty() {
                last = format!("{events:?} at {size:?}");
            }
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(n as f64 / 30.0), focused: true, events, ..Default::default() };
            let began = Instant::now();
            let mut out = ctx.run_ui(input, |ui| {
                eframe::App::logic(&mut app, &ctx, &mut frame);
                eframe::App::ui(&mut app, ui, &mut frame);
            });
            out.textures_delta.clear();
            ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
            times.push(began.elapsed());
            assert!(began.elapsed() < Duration::from_secs(3), "seed {seed}, frame {n} took {:?} after {last}", began.elapsed());
            screens.insert(format!("{} {} {}", app.sheet as u8, app.page.is_some(), app.settings_page));
        }
        turn.store(frames, Ordering::Relaxed);

        // The app keeps to its own theme whatever the system's is, also when that changes while it
        // is open: what the toolkit colours by itself, and where the list melts into the page.
        (app.sheet, app.page) = (Sheet::None, None);
        let mut time = frames as f64 / 30.0;
        for detailed in [false, true] {
            for (own, system) in [("light", egui::Theme::Light), ("light", egui::Theme::Dark), ("dark", egui::Theme::Dark), ("dark", egui::Theme::Light), ("light", egui::Theme::Dark), ("system", egui::Theme::Light), ("system", egui::Theme::Dark), ("system", egui::Theme::Light)] {
                app.settings.detailed = detailed;
                app.settings.theme = own.into();
                let dark = own == "dark" || own == "system" && system == egui::Theme::Dark;
                let mut feet = Vec::new();
                for _ in 0..30 {
                    time += 1.0 / 30.0;
                    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 720.0))), time: Some(time), focused: true, system_theme: Some(system), ..Default::default() };
                    let mut out = ctx.run_ui(input, |ui| {
                        eframe::App::logic(&mut app, &ctx, &mut frame);
                        eframe::App::ui(&mut app, ui, &mut frame);
                    });
                    out.textures_delta.clear();
                    // The list's foot: four rows of two corners.
                    feet = out.shapes.iter().filter_map(|s| match &s.shape { egui::Shape::Mesh(m) if m.vertices.len() == 8 && m.indices.len() == 18 => Some(m.vertices[7].color), _ => None }).collect();
                }
                assert_eq!(ctx.global_style().visuals.dark_mode, dark, "the app on {own}, the system on {system:?}");
                assert_eq!(feet, [if dark { Pal::dark() } else { Pal::light() }.bg], "the app on {own}, the system on {system:?}");
            }
        }
        // The logo: one click opens About, as ever; two open the app's page and leave the window
        // as it was, not maximised by its title bar. The same on the logo in About.
        let mut click = |app: &mut App, at: Pos2, times: usize| {
            let (mut pages, mut asked) = (Vec::new(), Vec::new());
            // (A pause first, so that it is no part of an earlier double click.)
            for n in 0..40 {
                time += 1.0 / 30.0;
                let button = |pressed| vec![egui::Event::PointerMoved(at), egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }];
                let events = if n >= 20 && n < 20 + times * 4 { match n % 4 { 0 => button(true), 1 => button(false), _ => Vec::new() } } else { Vec::new() };
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 720.0))), time: Some(time), focused: true, events, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    eframe::App::logic(app, &ctx, &mut frame);
                    eframe::App::ui(app, ui, &mut frame);
                });
                out.textures_delta.clear();
                pages.extend(out.platform_output.commands.iter().filter_map(|c| match c { egui::OutputCommand::OpenUrl(to) => Some(to.url.clone()), _ => None }));
                asked.extend(out.viewport_output.values().flat_map(|v| v.commands.clone()).filter(|c| matches!(c, egui::ViewportCommand::Maximized(_))));
            }
            assert!(asked.is_empty(), "{asked:?}");
            pages
        };
        let logo = pos2(if cfg!(target_os = "macos") { 103.0 } else { 29.0 }, BAR_Y);
        assert!(click(&mut app, logo, 1).is_empty() && app.sheet == Sheet::About);
        (app.sheet, app.logo) = (Sheet::None, None);
        assert_eq!(click(&mut app, logo, 2), [REPO]);
        assert!(app.sheet == Sheet::None);
        app.sheet = Sheet::About;
        let shell = { click(&mut app, pos2(1.0, 719.0), 0); app.sheet_shell };
        let logo = Rect::from_center_size(pos2(550.0, 360.0), shell).min + vec2(36.0, 38.0);
        assert!(click(&mut app, logo, 1).is_empty() && app.sheet == Sheet::About);
        assert_eq!(click(&mut app, logo, 2), [REPO]);
        assert!(app.sheet == Sheet::About);
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
        times.sort();
        eprintln!("screens seen: {screens:?}; a frame took {:?}, one in a hundred over {:?}, the longest {:?}", times[times.len() / 2], times[times.len() * 99 / 100], times[times.len() - 1]);
        assert!(screens.len() > 2, "it only ever saw {screens:?}");
    }

    #[test]
    fn letters_take_no_more_room_than_they_need() {
        assert_eq!(widest_picture(Some(16384), vec2(2200.0, 1440.0)), 4096);
        // A window on a very large screen still fits in one picture.
        assert_eq!(widest_picture(Some(16384), vec2(7680.0, 4320.0)), 8192);
        assert_eq!(widest_picture(Some(2048), vec2(7680.0, 4320.0)), 2048);
    }

    #[test]
    fn every_link_of_a_paste_goes_in_the_box() {
        assert_eq!(links_to_box("https://a.example/1\nhttps://a.example/2"), ["https://a.example/1", "https://a.example/2"]);
        assert_eq!(links_to_box("https://a.example/1 is the one"), ["https://a.example/1"]);
        assert!(links_to_box("nothing here").is_empty());
    }

    #[test]
    fn one_bad_value_costs_only_itself() {
        let (s, whole) = Settings::read(br#"{"theme":"dark","max_active":"many","data_caps":{"en0":5},"new_thing":1}"#);
        assert!(!whole && s.theme == "dark" && s.max_active == 2 && s.data_caps["en0"] == 5);
        assert!(Settings::read(br#"{"theme":"dark"}"#).1);
        assert!(!Settings::read(b"{\"theme\":").1);
    }

    #[test]
    fn a_permission_that_was_refused_stays_so() {
        let start = |bytes: &[u8]| {
            let (mut s, _) = Settings::read(bytes);
            s.from_before(bytes);
            (s.read_clipboard, s.from_browser, s.permissions_seen)
        };
        // Someone who used the app before goes on as before, and is shown the page once.
        assert_eq!(start(br#"{"theme":"dark"}"#), (true, true, false));
        // A no counts at the next start, also when the page was never closed.
        let no = Settings { from_browser: true, ..Settings::default() };
        assert_eq!(start(&serde_json::to_vec(&no).unwrap()), (false, true, false));
        // Nobody is taken to have said yes.
        let new = Settings::default();
        assert!(!new.read_clipboard && !new.from_browser && !new.reachable && !new.permissions_seen);
    }

    #[test]
    fn the_sound_choice_is_kept() {
        for sound in [SoundFormat::M4a, SoundFormat::Mp3, SoundFormat::Wav] {
            let saved = serde_json::to_string(&Settings { audio_only: true, sound, ..Settings::default() }).unwrap();
            let back = read(&saved);
            assert!(back.audio_only && back.sound == sound);
        }
    }

    #[test]
    fn an_mp3_choice_from_before_wav_carries_over() {
        let old = read(r#"{"audio_only":true,"audio_mp3":true}"#);
        assert!(old.sound == SoundFormat::Mp3 && !old.audio_mp3);
        assert!(read("{}").sound == SoundFormat::M4a);
    }
}

/// The app's icon goes with the theme: a black tile with a white face, and the other way round
/// in the dark. In the Dock on macOS, on the window and the taskbar on Windows and X11. Wayland
/// and an app that isn't running show the one that came with the installer.
fn wear_icon(ctx: &egui::Context, worn: &mut Option<bool>, dark: bool) {
    if *worn == Some(dark) {
        return;
    }
    *worn = Some(dark);
    let png: &[u8] = if dark { include_bytes!("../icon-dark.png") } else { include_bytes!("../icon.png") };
    #[cfg(target_os = "macos")]
    if let Some(app) = objc2::MainThreadMarker::new().map(objc2_app_kit::NSApplication::sharedApplication) {
        use objc2::AllocAnyThread;
        let image = objc2_app_kit::NSImage::initWithData(objc2_app_kit::NSImage::alloc(), &objc2_foundation::NSData::with_bytes(png));
        // Safety: a picture is what it takes, and this is the main thread.
        unsafe { app.setApplicationIconImage(image.as_deref()) };
        let _ = ctx;
    }
    #[cfg(not(target_os = "macos"))]
    if let Ok(icon) = eframe::icon_data::from_png_bytes(png) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
    }
}

/// The link a copied text starts with (only the first of several lines), if it does.
fn link_in(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    let start = first.get(..8).unwrap_or(first).to_ascii_lowercase();
    ["http://", "https://", "magnet:"].iter().any(|s| start.starts_with(s)).then(|| first.to_owned())
}

/// What a pasted text puts in the New download box: every link when it is all links, else the one
/// it starts with.
fn links_to_box(text: &str) -> Vec<String> {
    let all = links_in(text);
    if all.is_empty() { link_in(text).into_iter().collect() } else { all }
}

/// False for a finished download that may be fetched again: its file was deleted, or its torrent
/// file has been replaced by a newer one of the same name.
fn still_there(d: &DownloadView) -> bool {
    d.status != Status::Completed || (d.path.exists() && !bandwidthgoblin_core::torrent_file_newer(&d.url, d.added_at))
}

/// All the links in a text of nothing but links; none when there is anything else in it.
fn links_in(text: &str) -> Vec<String> {
    let parts: Option<Vec<String>> = text.split_whitespace().map(link_in).collect();
    parts.unwrap_or_default()
}

#[cfg(test)]
mod link_tests {
    #[test]
    fn several_links_are_told_from_one_with_spaces() {
        assert_eq!(super::links_in("https://a.example/1  https://a.example/2").len(), 2);
        assert!(super::links_in("https://a.example/my file.zip").is_empty());
    }

    #[test]
    fn a_copied_link_is_told_from_other_text() {
        assert_eq!(super::link_in(" https://youtu.be/jNQXAC9IVRw?si=x\n").as_deref(), Some("https://youtu.be/jNQXAC9IVRw?si=x"));
        assert_eq!(super::link_in("magnet:?xt=urn:btih:abc").as_deref(), Some("magnet:?xt=urn:btih:abc"));
        assert_eq!(super::link_in("https://a.example/1\nhttps://a.example/2").as_deref(), Some("https://a.example/1"));
        for other in ["", "my password", "httpd.conf", "see https://a.example", "é\u{1f600}é"] {
            assert_eq!(super::link_in(other), None, "{other}");
        }
    }
}

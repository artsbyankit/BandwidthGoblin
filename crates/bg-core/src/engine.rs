//! The download engine: a queue of downloads, each fetched in ranged blocks over every selected
//! network at once, with pause, resume and saved progress.
//!
//! The behaviour follows Plexo's `downloadManager.ts` and `httpTransfer.ts` (MIT, Anmol Kapil);
//! the rules it runs on are in `plan.rs`, `scheduler.rs`, `concurrency.rs` and `progress.rs`.
//!
//! The engine owns its own Tokio runtime, so a UI (desktop now, Android later) only calls plain
//! functions and reads snapshots; it never has to be async itself.

use crate::concurrency::{Action, ConcurrencyController, NetworkSnapshot};
use crate::limit::SpeedLimit;
use crate::net::{client_for, list_networks, Network};
use crate::plan::{plan_blocks, plan_cut_blocks, plan_download, starting_streams, Block, BlockStatus, MAX_STREAMS_PER_NETWORK, START_STREAMS_PER_NETWORK};
use crate::probe::{describe, probe, ProbeError};
use crate::progress::{advance_block, restore_blocks, restore_cut_blocks, retract_block, save_blocks, SavedBlocks};
use crate::scheduler::{pick_work, AttemptView, Requester, SchedulerPolicy, SchedulerState, StreamView, WorkKind};
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, RANGE};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub type DownloadId = u64;

/// The part file's suffix while a download is unfinished.
pub const PART_SUFFIX: &str = ".bgpart";

const TICK: Duration = Duration::from_millis(250);
/// A connection that sends nothing for this long is given up on.
const SILENT_AFTER: Duration = Duration::from_secs(20);
/// A download that gains nothing for this long, while its requests fail, is reported as failed.
/// Long enough to wait out a busy server or a network that dropped for a moment.
const GIVE_UP_AFTER: Duration = Duration::from_secs(120);
/// The same while the internet connection itself is gone, though a network is there.
const OFFLINE_FOR: Duration = Duration::from_secs(30 * 60);
/// How long after a network turned out to have no addresses for a video it is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(60);
/// The same when there is no other network to go on with.
const ASK_SOON: Duration = Duration::from_secs(5);
const RETRY_BASE: Duration = Duration::from_millis(500);
const RETRY_MAX: Duration = Duration::from_secs(15);
/// The longest a server's Retry-After is honoured for.
const RETRY_AFTER_MAX: Duration = Duration::from_secs(120);
/// How long nothing starts after the engine opens: the app sets its data limits and choices
/// right after, and downloads left from last time must not run without them.
/// How long a magnet link's details are looked for.
const NOBODY_AFTER: Duration = Duration::from_secs(10 * 60);

/// After this long without data a torrent says that nobody is sharing it. (Tests wait less.)
const UNANSWERED_AFTER: Duration = Duration::from_secs(if cfg!(debug_assertions) { 2 } else { 30 });

/// A torrent nothing arrives for turns to everyone it knows again after this long. (Tests don't
/// wait for minutes.)
const QUIET_FOR: Duration = Duration::from_secs(if cfg!(debug_assertions) { 5 } else { 3 * 60 });
/// What is said when nothing answers, here and in the readers of the sites.
const NO_ANSWER: [&str; 3] = ["Couldn't reach the server", "couldn't be reached", "didn't answer"];
/// How long the queue then waits before the next try.
const HOLD: Duration = Duration::from_secs(60);
const SETTLE: Duration = Duration::from_millis(500);
/// No file is this big (16 TiB): a server that says so would have the memory filled with blocks.
pub(crate) const MOST_BYTES: u64 = 1 << 44;
/// The biggest .torrent file that is read.
const MOST_TORRENT_FILE: usize = 64 * 1024 * 1024;
/// Speed samples kept for the chart: one per tick.
const HISTORY_LEN: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Waiting for a free slot.
    Queued,
    /// Asking the server what the file is.
    Starting,
    Downloading,
    Paused,
    Completed,
    Failed(String),
}

impl Status {
    pub fn is_active(&self) -> bool {
        matches!(self, Status::Starting | Status::Downloading)
    }
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Where the engine keeps its own state (the download list and saved progress).
    pub data_dir: PathBuf,
    /// Where downloads are saved unless one says otherwise.
    pub download_dir: PathBuf,
    /// The networks to use instead of asking the OS. For tests.
    pub networks: Option<Vec<Network>>,
}

/// What a UI shows for one download.
#[derive(Debug, Clone)]
pub struct DownloadView {
    pub id: DownloadId,
    pub url: String,
    pub file_name: String,
    /// Where the finished file is (or will be).
    pub path: PathBuf,
    pub status: Status,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed: f64,
    pub eta_secs: Option<f64>,
    /// How far each block is, 0 to 1, in file order.
    pub blocks: Vec<f32>,
    pub streams: usize,
    /// Bytes each network delivered.
    pub by_network: Vec<(String, u64)>,
    pub added_at: u64,
    /// A torrent's files, once they are known; empty for everything else.
    pub files: Vec<FileView>,
    /// A running torrent's connected peers; `None` for everything else.
    pub peers: Option<u32>,
    /// What a torrent has sent to other people, in all; 0 for everything else.
    pub uploaded_bytes: u64,
    /// A finished torrent that is still being shared (see [`Engine::set_seeding`]).
    pub seeding: bool,
    /// It runs, but no network it may use is connected; it carries on by itself when one is.
    pub waiting: bool,
    /// A running torrent that nothing has come of for a while: nobody who answers has it. It goes
    /// on looking, and this ends with the next data.
    pub unanswered: bool,
    /// The only networks it may use, by id, when some were chosen for it.
    pub networks: Option<Vec<String>>,
}

/// What is chosen for one download, in place of the settings for all of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    /// The only networks it may use, by id; it waits while none of them is there. One that is
    /// switched off for all downloads stays off. `None`: every network in use, new ones too.
    pub networks: Option<Vec<String>>,
    /// What is wanted of a video; `None`: as [`Engine::set_video_prefs`] says.
    pub video: Option<crate::youtube::VideoPrefs>,
}

impl Choices {
    fn none(&self) -> bool {
        *self == Self::default()
    }
}

/// One file of a torrent.
#[derive(Debug, Clone, PartialEq)]
pub struct FileView {
    /// Its place inside the torrent ("Season 1/Episode 2.mkv").
    pub name: String,
    pub size: u64,
    pub downloaded: u64,
    /// Whether it is to be downloaded.
    pub chosen: bool,
}

#[derive(Debug, Clone)]
pub struct NetworkView {
    pub network: Network,
    /// Downloads use it.
    pub selected: bool,
    pub speed: f64,
    /// Bytes it delivered since the engine started.
    pub session_bytes: u64,
    /// Bytes it has carried, with what they were wrapped in, in the current counting period (see [`DataPeriod`]), across launches.
    pub used_bytes: u64,
    /// It has reached its data limit and is left alone until the count starts again.
    pub over_limit: bool,
    /// It is connected, but nothing asked for through it is answered. It keeps being tried.
    pub stuck: bool,
    /// False once it is disconnected.
    pub connected: bool,
}

/// Whether a link may start by itself (see [`Engine::may_start`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// What it leads to isn't known yet; the waker says when there is more.
    Looking,
    Yes,
    /// It waits for the user, and this is why.
    Ask(Why),
}

/// Why a link doesn't start by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Torrent,
    Playlist,
    OnList,
    /// Nothing is known about it: no answer, or a link better left alone.
    Unknown,
    /// A web page with no video in it.
    Page,
    /// The server doesn't say how big it is.
    NoSize,
    Big,
    LittleRoom,
    FileThere,
    /// The network with this id has nearly used up its data limit.
    DataLimit(String),
}

impl Why {
    /// The one line to show. `network` is what the user calls the network of [`Why::DataLimit`].
    pub fn line(&self, network: &str) -> String {
        match self {
            Why::Torrent => "Torrents wait for you: what's inside shows once it starts",
            Why::Playlist => "This is a whole list of videos",
            Why::OnList => "Already in your list",
            Why::Unknown => "Nothing is known about this link",
            Why::Page => "This is a web page, not a file",
            Why::NoSize => "The site doesn't say how big it is",
            Why::Big => "Over 1 GB",
            Why::LittleRoom => "There isn't much room left on this disk",
            Why::FileThere => "A file with this name is already there",
            Why::DataLimit(_) => return format!("Close to the data limit of {network}"),
        }
        .to_string()
    }
}

/// When a network's data count starts again from zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DataPeriod {
    /// At midnight, by this computer's clock.
    Day,
    /// On the first of each month, at midnight by this computer's clock.
    #[default]
    Month,
    /// Only when asked to ([`Engine::reset_data_used`]).
    Never,
}

/// How far this computer's clock is ahead of UTC, in seconds (0 where it can't be asked).
fn local_offset() -> i64 {
    #[cfg(unix)]
    {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
        let mut parts: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are to live values of the right types; localtime_r writes only `parts`.
        if !unsafe { libc::localtime_r(&now, &mut parts) }.is_null() {
            return parts.tm_gmtoff as i64;
        }
    }
    #[cfg(windows)]
    return crate::win::local_offset();
    #[cfg(not(windows))]
    0
}

/// Which period it is now: a number that changes when a new day or month begins.
fn period_key(period: DataPeriod) -> u64 {
    let days = (SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) + local_offset()).max(0) as u64 / 86_400;
    match period {
        DataPeriod::Day => days,
        DataPeriod::Month => {
            // Days since 1970 to a year and month (the civil-calendar arithmetic of H. Hinnant).
            let z = days as i64 + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z.rem_euclid(146_097);
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let month = if mp < 10 { mp + 3 } else { mp - 9 };
            let year = yoe + era * 400 + (month <= 2) as i64;
            (year * 12 + month) as u64
        }
        DataPeriod::Never => 1,
    }
}

const UNREAD_SITE: &str = "The app can't save posts from this site yet";
/// A video site's page that doesn't name one plain video file.
const NO_VIDEO_NAMED: &str = "This site plays its videos in a way the app can't save yet";
/// How often a file that only comes in one piece is begun again without getting any further.
const TRIES_IN_VAIN: u32 = 5;
const THESE_AT_LIMIT: &str = "The networks that can fetch this have reached their data limit. Raise a limit in Settings, or wait until the count starts again";
const PAGE_INSTEAD: &str = "The site sent a web page instead of the file. The link may have run out, or the site is busy: try again later";
const ALL_AT_LIMIT: &str = "Every network in use has reached its data limit. Raise a limit in Settings, or wait until the count starts again";

struct StreamRt {
    id: u64,
    network_id: String,
    idle: bool,
    speed: f64,
    /// How fast it fetched its last finished block.
    last_block_speed: Option<f64>,
    answered: bool,
    refused: bool,
    tick_bytes: u64,
    retiring: bool,
    /// Its network's: set while that is at its data limit.
    over: Arc<AtomicBool>,
    /// Ends this stream's request (its network's end does so too).
    stop: CancellationToken,
}

/// What only exists while a download runs.
struct Rt {
    streams: Vec<StreamRt>,
    attempts: HashMap<usize, Vec<AttemptView>>,
    avoid: HashMap<usize, String>,
    hedges_used: HashMap<usize, u32>,
    next_stream_id: u64,
    last_gain: Instant,
    last_error: Option<String>,
    fatal: Option<String>,
    /// For a file that only comes in one piece: how far the best try got, and how many tries
    /// since then got no further.
    furthest: u64,
    in_vain: u32,
    /// By network id: until when the server asked (Retry-After) not to be sent new requests.
    hold_until: HashMap<String, Instant>,
}

struct Dl {
    id: DownloadId,
    url: String,
    final_url: String,
    file_name: String,
    path: PathBuf,
    choices: Choices,
    status: Status,
    total: Option<u64>,
    splittable: bool,
    validator: Option<String>,
    block_size: u64,
    blocks: Vec<Block>,
    added_at: u64,
    /// A torrent's files (name, size, bytes had), and which to fetch (`None`: all).
    files: Vec<(String, u64, u64)>,
    /// The file or folder a torrent was given, which was not there before it: nothing but the
    /// torrent put anything there unless the user did since.
    place: Option<PathBuf>,
    peers: Option<u32>,
    chosen: Option<Vec<usize>>,
    uploaded: u64,
    seeding: bool,
    waiting: bool,
    unanswered: bool,
    /// How often it was put back in the queue because nothing answered.
    put_back: u32,
    /// While it runs: the progress that is known to be on the disk (the file was flushed after
    /// it was noted). This, not the live progress, is what gets saved, so a power cut can't
    /// leave the list claiming bytes the disk never got.
    safe_blocks: Option<Vec<Block>>,
    running: bool,
    /// Taken off the list: `Some(true)` also deletes its files.
    removed: Option<bool>,
    cancel: Option<CancellationToken>,
    speed: f64,
    tick_gained: u64,
    rt: Option<Rt>,
}

impl Dl {
    fn downloaded(&self) -> u64 {
        self.blocks.iter().map(|b| b.downloaded).sum()
    }
    fn part_path(&self) -> PathBuf {
        part_path(&self.path)
    }
}

pub(crate) fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART_SUFFIX);
    PathBuf::from(name)
}

/// Deletes all that is made on the way to the file at `path`: the unfinished part, and what the
/// joining of a video leaves when it is cut short.
fn remove_working_files(path: &Path) {
    let _ = std::fs::remove_file(part_path(path));
    let mut joined = path.as_os_str().to_owned();
    joined.push(".bgjoin");
    let joined = PathBuf::from(joined);
    for left in crate::hls::leftovers(&joined) {
        let _ = std::fs::remove_file(left);
    }
    let _ = std::fs::remove_file(joined);
}

#[derive(Serialize, Deserialize)]
struct SavedDownload {
    id: DownloadId,
    url: String,
    final_url: String,
    file_name: String,
    path: PathBuf,
    status: Status,
    total: Option<u64>,
    splittable: bool,
    validator: Option<String>,
    block_size: u64,
    block_count: u64,
    blocks: SavedBlocks,
    /// Where the blocks start, when they aren't all of one size (a video in pieces).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cuts: Vec<u64>,
    added_at: u64,
    /// A torrent's chosen files; absent means all.
    #[serde(default)]
    chosen: Option<Vec<usize>>,
    /// What a torrent has sent to other people.
    #[serde(default)]
    uploaded: u64,
    /// A torrent's files, so that deleting it later deletes those and nothing else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<(String, u64, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Choices::none")]
    choices: Choices,
}

#[derive(Serialize, Deserialize, Default)]
struct SavedState {
    next_id: DownloadId,
    speed_limit: Option<u64>,
    max_active: Option<usize>,
    downloads: Vec<SavedDownload>,
    /// Bytes each network has brought in the counting period `data_key`.
    #[serde(default)]
    data_used: HashMap<String, u64>,
    #[serde(default)]
    data_key: u64,
    #[serde(default)]
    data_period: DataPeriod,
}

type DlHandle = Arc<Mutex<Dl>>;

#[derive(Clone)]
struct NetRt {
    id: String,
    /// Its own speed limit, which holds beside the one for all networks together.
    pace: Arc<SpeedLimit>,
    /// The network at the address it has now (see [`net_key`]): with another address it is
    /// another way out, and connections from the old one are of no use.
    key: String,
    address: Option<std::net::IpAddr>,
    /// Ends when the network is disconnected, switched off or has a new address.
    stop: CancellationToken,
    client: reqwest::Client,
    counter: Arc<AtomicU64>,
    sent: Arc<AtomicU64>,
    /// Set while the network is at its data limit.
    over: Arc<AtomicBool>,
    /// Set while nothing asked for through it is answered.
    stuck: Arc<AtomicBool>,
    door: crate::doors::Slot,
}

struct State {
    downloads: Vec<DlHandle>,
    /// Taken off the list while they ran, until that has ended: their files are still theirs.
    leaving: Vec<DlHandle>,
    next_id: DownloadId,
    networks: Vec<Network>,
    /// Were connected earlier while the app was open; shown greyed out until they are back.
    away: Vec<Network>,
    /// Whether networks can be told apart here at all: one has been, since the app opened.
    told_apart: bool,
    /// Switched off by the user (ids, connected or not): never used, whatever else there is.
    networks_off: Off,
    /// By [`net_key`]: ends what still runs over a network once it may no longer be used.
    stops: HashMap<String, CancellationToken>,
    max_active: usize,
    counters: HashMap<String, Arc<AtomicU64>>,
    /// By network id: bytes that count towards its data limit but aren't downloads (what
    /// torrents send, and tracker traffic).
    sent: HashMap<String, Arc<AtomicU64>>,
    /// Data limits in bytes by network id; a network without one is never held back.
    data_caps: HashMap<String, u64>,
    /// What each network had used when the app opened, and how much of this launch's count
    /// (`counters`) doesn't belong to the period (it was counted before the count started again).
    data_base: HashMap<String, u64>,
    data_offset: HashMap<String, u64>,
    /// Which networks are one and the same for the data count (see [`Engine::set_same_network`]).
    same: Option<Arc<dyn Fn(&str) -> String + Send + Sync>>,
    data_period: DataPeriod,
    data_key: u64,
    /// By network id: set while it is at its limit. Running downloads watch these.
    over: HashMap<String, Arc<AtomicBool>>,
    /// By [`net_key`]: whether the last request over it found no way through.
    stuck: HashMap<String, Arc<AtomicBool>>,
    /// By network, as `stuck`.
    doors: HashMap<String, crate::doors::Slot>,
    /// By network id: its speed limit. Running downloads go by these.
    paces: HashMap<String, Arc<SpeedLimit>>,
    net_speeds: HashMap<String, f64>,
    clients: HashMap<String, reqwest::Client>,
    history: VecDeque<f32>,
    dirty: bool,
    /// How many downloads in a row got no answer from anywhere. From a few on it is the internet
    /// connection that is down and not their servers: the queue then waits (until `hold`).
    unreached: u32,
    hold: Option<Instant>,
}

struct Inner {
    config: EngineConfig,
    opened: Instant,
    /// Where new downloads are saved; starts as the configured folder and can be changed.
    download_dir: Mutex<PathBuf>,
    /// `download_dir` is the Downloads folder, to be kept tidy (see [`crate::folders`]); else a folder
    /// the user chose, where files go just so.
    sorted: AtomicBool,
    /// Size and hash of the list as it was last written. Held while writing.
    saved: Mutex<(usize, u64)>,
    state: Mutex<State>,
    limit: Arc<SpeedLimit>,
    video_prefs: Mutex<crate::youtube::VideoPrefs>,
    previews: Mutex<HashMap<String, crate::preview::Preview>>,
    /// The torrent engines in use, by the networks they keep to and whether others can connect.
    torrents: tokio::sync::Mutex<HashMap<String, (Arc<librqbit::Session>, Arc<crate::relay::Relay>)>>,
    dht_nodes: Arc<crate::trackers::DhtNodes>,
    /// Whether finished torrents are shared for a while.
    seeding: AtomicBool,
    /// Whether other people's torrent programs may connect to this one.
    reachable: AtomicBool,
    /// While links are taken from the browser extension: ends that.
    browser: Mutex<Option<CancellationToken>>,
    doors: Arc<crate::doors::Doors>,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    shutdown: CancellationToken,
    handle: tokio::runtime::Handle,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Engine {
    inner: Arc<Inner>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> std::io::Result<Self> {
        std::fs::create_dir_all(&config.data_dir)?;
        // The list of downloads is nobody else's business on a shared computer.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&config.data_dir, std::fs::Permissions::from_mode(0o700));
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            // One worker per processor core, within reason: checking torrent pieces and joining
            // videos use them; plain downloading mostly waits on the network.
            .worker_threads(std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 8))
            .thread_name("bg-engine")
            .enable_all()
            .build()?;

        let state_path = config.data_dir.join("engine.json");
        // (A virus scanner or a backup can hold the file for a moment.)
        let mut read = std::fs::read(&state_path);
        for _ in 0..5 {
            if !read.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            read = std::fs::read(&state_path);
        }
        let mut saved: SavedState = match read {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // Unreadable (cut short by a crash, or from another version): keep it beside the
                // new one instead of writing an empty list over it.
                let _ = std::fs::rename(&state_path, config.data_dir.join("engine.json.bad"));
                SavedState::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SavedState::default(),
            // There, but it can't be read: put aside, never written over.
            Err(_) => {
                std::fs::rename(&state_path, config.data_dir.join("engine.json.bad"))?;
                SavedState::default()
            }
        };
        // Read back from disk, so checked like any input: numbers that would clash are given anew.
        let mut seen = std::collections::HashSet::new();
        if saved.next_id > MOST_BYTES || !saved.downloads.iter().all(|d| d.id < saved.next_id && seen.insert(d.id)) {
            for (id, download) in (1..).zip(&mut saved.downloads) {
                download.id = id;
            }
            saved.next_id = saved.downloads.len() as u64 + 1;
        }
        let limit = Arc::new(SpeedLimit::default());
        limit.set(saved.speed_limit);
        let downloads = saved
            .downloads
            .into_iter()
            .filter_map(|saved| {
                let path = saved.path.clone();
                let restored = restore_download(saved);
                if restored.is_none() && !path.as_os_str().is_empty() {
                    // Its progress can't be read, so it leaves the list, and its part with it.
                    remove_working_files(&path);
                }
                restored
            })
            .collect();
        let networks = config.networks.clone().unwrap_or_else(list_networks);
        say_networks("at the start", &networks);

        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                downloads,
                leaving: Vec::new(),
                next_id: saved.next_id.max(1),
                networks,
                away: Vec::new(),
                told_apart: false,
                networks_off: Default::default(),
                stops: HashMap::new(),
                max_active: saved.max_active.unwrap_or(3).max(1),
                counters: HashMap::new(),
                sent: HashMap::new(),
                data_caps: HashMap::new(),
                data_base: saved.data_used,
                data_offset: HashMap::new(),
                same: None,
                data_period: saved.data_period,
                data_key: if saved.data_key == 0 { period_key(saved.data_period) } else { saved.data_key },
                over: HashMap::new(),
                stuck: HashMap::new(),
                doors: HashMap::new(),
                paces: HashMap::new(),
                net_speeds: HashMap::new(),
                clients: HashMap::new(),
                history: VecDeque::from(vec![0.0; HISTORY_LEN]),
                dirty: false,
                unreached: 0,
                hold: None,
            }),
            download_dir: Mutex::new(config.download_dir.clone()),
            sorted: AtomicBool::new(false),
            saved: Mutex::new((0, 0)),
            video_prefs: Mutex::new(Default::default()),
            previews: Default::default(),
            torrents: Default::default(),
            dht_nodes: Default::default(),
            seeding: AtomicBool::new(false),
            reachable: AtomicBool::new(false),
            browser: Default::default(),
            doors: Default::default(),
            opened: Instant::now(),
            config,
            limit,
            waker: Mutex::new(None),
            shutdown: CancellationToken::new(),
            handle: runtime.handle().clone(),
        });
        runtime.spawn(engine_ticker(inner.clone()));
        runtime.spawn(keep_doors(inner.clone()));
        Ok(Self { inner, runtime: Some(runtime) })
    }

    /// Called (from an engine thread) whenever there is something new to show.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *lock(&self.inner.waker) = Some(Box::new(waker));
    }

    /// Lets the browser extension send links here, for as long as the engine lives.
    pub fn open_to_browser(&self) {
        self.set_open_to_browser(true);
    }

    /// Starts or stops taking links from the browser extension.
    pub fn set_open_to_browser(&self, open: bool) {
        let mut door = lock(&self.inner.browser);
        if open == door.is_some() {
            return;
        }
        if let Some(stop) = door.take() {
            stop.cancel();
            return;
        }
        let stop = CancellationToken::new();
        *door = Some(stop.clone());
        drop(door);
        let inner = Arc::downgrade(&self.inner);
        let shutdown = self.inner.shutdown.clone();
        self.inner.handle.spawn(async move {
            let Some((listener, port)) = crate::bridge::listen().await else { return };
            let asked = inner.clone();
            let check: crate::bridge::Check = Arc::new(move |url, size| {
                let networks = asked.upgrade().and_then(|inner| networks_in_use(&inner).ok()).unwrap_or_default();
                Box::pin(async move { same_file(&networks, &url, size).await })
            });
            let take = Arc::new(move |files: Vec<crate::bridge::Sent>| inner.upgrade().map_or(0, |inner| take_sent(&inner, files)));
            tokio::select! {
                _ = shutdown.cancelled() => {}
                _ = stop.cancelled() => {}
                _ = crate::bridge::serve(listener, port, take, check) => {}
            }
        });
    }

    /// Queues a link. It starts as soon as a slot is free.
    pub fn add(&self, url: &str) -> Result<DownloadId, String> {
        self.add_with(url, Choices::default())
    }

    /// The same, with choices for this download alone. All that comes of it (a playlist's videos,
    /// the further files of a post) has them too.
    pub fn add_with(&self, url: &str, mut choices: Choices) -> Result<DownloadId, String> {
        // With no network at all it could never start.
        choices.networks = choices.networks.filter(|ids| !ids.is_empty());
        let url = url.trim();
        let parsed = url::Url::parse(url).map_err(|_| "That doesn't look like a link".to_string())?;
        if torrent_link(url) {
            if !matches!(parsed.scheme(), "magnet" | "http" | "https" | "file") {
                return Err("That torrent link isn't one this app can open".to_string());
            }
            // A magnet link often carries the torrent's name (dn=); otherwise it is learned later.
            let name = parsed.query_pairs().find(|(k, _)| k == "dn").map(|(_, v)| v.into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Torrent".to_string());
            let id = push_with(&self.inner, url, name, choices);
            pump(&self.inner);
            return Ok(id);
        }
        // A video page is a web page, not a file: saving it would only save the page.
        let video = crate::youtube::video_id(url).is_some();
        let social = crate::social::site(url);
        let playlist = crate::youtube::playlist_id(url).is_some();
        if !video && !playlist && social.is_none() && crate::youtube::other_video_site(url) && parsed.host_str().is_some_and(|h| h.contains("youtu")) {
            return Err("Only YouTube videos and playlists are supported so far, not channels".to_string());
        }
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Only http and https links are supported so far".to_string());
        }
        let waiting = if video {
            "YouTube video".to_string()
        } else if playlist {
            "YouTube playlist".to_string()
        } else if let Some(site) = social {
            format!("{} post", site.name())
        } else {
            parsed.host_str().unwrap_or("download").to_string()
        };
        let id = push_with(&self.inner, url, waiting, choices);
        pump(&self.inner);
        Ok(id)
    }

    fn find(&self, id: DownloadId) -> Option<DlHandle> {
        lock(&self.inner.state).downloads.iter().find(|dl| lock(dl).id == id).cloned()
    }

    /// Stops a download where it is; what it has is kept for `resume`.
    pub fn pause(&self, id: DownloadId) {
        if let Some(handle) = self.find(id) {
            Self::halt(&mut lock(&handle));
        }
        self.mark_dirty();
    }

    fn halt(dl: &mut Dl) {
        if matches!(dl.status, Status::Queued | Status::Starting | Status::Downloading) {
            dl.status = Status::Paused;
            dl.speed = 0.0;
            if let Some(cancel) = dl.cancel.take() {
                cancel.cancel();
            }
        } else if dl.seeding {
            // Finished already: only the sharing stops.
            if let Some(cancel) = dl.cancel.take() {
                cancel.cancel();
            }
        }
    }

    /// Puts a paused or failed download back in the queue.
    pub fn resume(&self, id: DownloadId) {
        if let Some(handle) = self.find(id) {
            let mut dl = lock(&handle);
            if matches!(dl.status, Status::Paused | Status::Failed(_)) {
                dl.status = Status::Queued;
                dl.put_back = 0;
            }
        }
        self.mark_dirty();
        pump(&self.inner);
    }

    pub fn pause_all(&self) {
        let handles = lock(&self.inner.state).downloads.clone();
        for handle in &handles {
            Self::halt(&mut lock(handle));
        }
        self.mark_dirty();
    }

    pub fn resume_all(&self) {
        let handles = lock(&self.inner.state).downloads.clone();
        for handle in &handles {
            let mut dl = lock(handle);
            // The rest of a long playlist only comes when it is asked for itself.
            if matches!(dl.status, Status::Paused | Status::Failed(_)) && !rest_of_playlist(&dl.url) {
                dl.status = Status::Queued;
                dl.put_back = 0;
            }
        }
        self.mark_dirty();
        pump(&self.inner);
    }

    /// Takes a download off the list, stopping it first. `delete_files` also deletes what it
    /// downloaded: always the unfinished part, and the finished file too.
    pub fn remove(&self, id: DownloadId, delete_files: bool) {
        self.remove_all(&[id], delete_files);
    }

    /// The same for several at once.
    pub fn remove_all(&self, ids: &[DownloadId], delete_files: bool) {
        let ids: std::collections::HashSet<DownloadId> = ids.iter().copied().collect();
        let mut done = Vec::new();
        {
            let mut state = lock(&self.inner.state);
            let State { downloads, leaving, .. } = &mut *state;
            downloads.retain(|handle| {
                let mut dl = lock(handle);
                if !ids.contains(&dl.id) {
                    return true;
                }
                Self::take_off(&mut dl, delete_files);
                if dl.running { leaving.push(handle.clone()) } else { done.push(handle.clone()) }
                false
            });
            state.dirty = true;
        }
        // Deleting is for the disk, which may be slow: the window doesn't wait for more than one file.
        let data = self.inner.config.data_dir.clone();
        let many = done.iter().any(|handle| lock(handle).files.len() > 1);
        let clean = move || for handle in &done {
            let dl = lock(handle);
            clean_up_removed(&dl);
            let _ = std::fs::remove_file(kept_torrent(&data, dl.id));
        };
        if ids.len() > 1 || many { drop(self.inner.handle.spawn_blocking(clean)) } else { clean() }
        pump(&self.inner);
    }

    fn take_off(dl: &mut Dl, delete_files: bool) {
        // The finished file goes only if it was finished when the user asked: a cancel that
        // lands while the last bytes are being put in place must not delete the whole file.
        dl.removed = Some(delete_files && dl.status == Status::Completed);
        if let Some(cancel) = dl.cancel.take() {
            cancel.cancel();
        }
        // A running download cleans up after its streams have stopped writing. Its part file
        // goes now all the same, where the system lets an open file go (not on Windows): if
        // the app is closed in the next moment, nothing is left that no entry knows about.
        if dl.running && !dl.path.as_os_str().is_empty() && !torrent_link(&dl.url) {
            let _ = std::fs::remove_file(dl.part_path());
        }
    }

    /// The user did something: it is saved, and tried at once.
    fn mark_dirty(&self) {
        let mut state = lock(&self.inner.state);
        state.dirty = true;
        state.hold = None;
    }

    pub fn downloads(&self) -> Vec<DownloadView> {
        let handles = lock(&self.inner.state).downloads.clone();
        handles.iter().map(|handle| view_of(&lock(handle))).collect()
    }

    pub fn download(&self, id: DownloadId) -> Option<DownloadView> {
        self.find(id).map(|handle| view_of(&lock(&handle)))
    }

    pub fn networks(&self) -> Vec<NetworkView> {
        let state = lock(&self.inner.state);
        let mut all: Vec<(&Network, bool)> = state.networks.iter().map(|n| (n, true)).chain(state.away.iter().map(|n| (n, false))).collect();
        // One that comes or goes keeps its place in the list.
        all.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        all.into_iter()
            .map(|(network, connected)| NetworkView {
                selected: connected && !state.networks_off.contains(&network.id),
                connected,
                speed: state.net_speeds.get(&network.id).copied().unwrap_or(0.0),
                session_bytes: state.counters.get(&network.id).map_or(0, |c| c.load(Ordering::Relaxed)),
                used_bytes: data_used(&state, &network.id),
                over_limit: state.over.get(&network.id).is_some_and(|o| o.load(Ordering::Relaxed)),
                stuck: connected && state.stuck.get(&net_key(network)).is_some_and(|s| s.load(Ordering::Relaxed)),
                network: network.clone(),
            })
            .collect()
    }

    /// A data limit in bytes for each network named; the others have none. A network at its
    /// limit is left alone (running downloads carry on over the others) until the count
    /// starts again. With every network at its limit, downloads stop with a message.
    pub fn set_data_caps(&self, caps: HashMap<String, u64>) {
        let mut state = lock(&self.inner.state);
        state.data_caps = caps;
        refresh_limits(&mut state);
        drop(state);
        wake(&self.inner);
    }

    /// A speed limit in bytes a second for each network named; the others have none. The total
    /// limit ([`Engine::set_speed_limit`]) holds as well.
    pub fn set_network_limits(&self, limits: HashMap<String, u64>) {
        let mut state = lock(&self.inner.state);
        for id in limits.keys() {
            state.paces.entry(id.clone()).or_default();
        }
        for (id, pace) in &state.paces {
            pace.set(limits.get(id).copied());
        }
    }

    /// Lets a download that was given only some networks use every one from now on.
    pub fn use_every_network(&self, id: DownloadId) {
        if let Some(handle) = self.find(id) {
            lock(&handle).choices.networks = None;
        }
        self.mark_dirty();
        wake(&self.inner);
    }

    /// What a link leads to, to show before it is downloaded: the answer so far, starting the
    /// look the first time it is asked for (the waker says when there is more).
    pub fn preview(&self, url: &str) -> crate::preview::Preview {
        use crate::preview::Preview;
        let url = url.trim();
        let mut previews = lock(&self.inner.previews);
        if let Some(known) = previews.get(url) {
            return known.clone();
        }
        let mut networks = networks_in_use(&self.inner).unwrap_or_default();
        networks.retain(|n| !n.over.load(Ordering::Relaxed));
        // (Not kept: there may be a network the next time.)
        if networks.is_empty() {
            return Preview::Nothing;
        }
        let known = lock(&self.inner.state).networks.clone();
        let mut ways: Vec<_> = networks.into_iter().map(|n| (known.iter().find(|k| k.id == n.id).cloned(), n)).collect();
        // Not first one that is known not to answer, nor what may be mobile data.
        ways.sort_by_key(|(way, n)| (n.stuck.load(Ordering::Relaxed), way.as_ref().is_some_and(|w| !matches!(w.kind, crate::net::NetworkKind::Wifi | crate::net::NetworkKind::Ethernet))));
        // Each holds a small picture: with many of them, the old ones go.
        if previews.len() > 32 {
            previews.retain(|_, p| matches!(p, Preview::Looking));
        }
        previews.insert(url.to_owned(), Preview::Looking);
        let (inner, url) = (self.inner.clone(), url.to_owned());
        self.inner.handle.spawn(async move {
            let looks = ways.iter().map(|(way, network)| async {
                tokio::select! {
                    _ = network.stop.cancelled() => None,
                    found = crate::preview::look(way.as_ref(), &url, &network.sent) => found,
                }
            });
            let found = tokio::select! {
                _ = inner.shutdown.cancelled() => return,
                found = crate::preview::first_found(looks) => found,
            };
            lock(&inner.previews).insert(url, found.map_or(Preview::Nothing, |found| Preview::Found(Arc::new(found))));
            wake(&inner);
        });
        Preview::Looking
    }

    /// Whether a link the user pasted or sent may start by itself with these choices, or something
    /// about it is for the user to decide. `free`: the bytes left where it would be saved, if known.
    /// It takes a look at the disk, so it is for when something changed and not for every frame.
    pub fn may_start(&self, link: &str, choices: &Choices, free: Option<u64>) -> Start {
        let link = link.trim();
        if torrent_link(link) {
            return Start::Ask(Why::Torrent);
        }
        if crate::youtube::playlist_id(link).is_some() && crate::youtube::video_id(link).is_none() {
            return Start::Ask(Why::Playlist);
        }
        let listed = lock(&self.inner.state).downloads.clone();
        if listed.iter().any(|dl| { let dl = lock(dl); dl.url == link && (dl.status != Status::Completed || dl.path.exists()) }) {
            return Start::Ask(Why::OnList);
        }
        let found = match self.preview(link) {
            crate::preview::Preview::Looking => return Start::Looking,
            crate::preview::Preview::Nothing => return Start::Ask(Why::Unknown),
            crate::preview::Preview::Found(found) => found,
        };
        self.judge(link, &found, choices, free).map_or(Start::Yes, Start::Ask)
    }

    /// What speaks against starting a link that leads to this.
    fn judge(&self, link: &str, found: &crate::preview::Found, choices: &Choices, free: Option<u64>) -> Option<Why> {
        const BIG: u64 = 1_000_000_000;
        if found.page {
            return Some(Why::Page);
        }
        let video = crate::youtube::video_id(link).is_some() || crate::social::site(link).is_some() || crate::hls::reads(link);
        match found.size {
            None if !video => return Some(Why::NoSize),
            Some(size) if size > BIG => return Some(Why::Big),
            _ => {}
        }
        // (A video's size isn't known beforehand: it is taken for a big one here.)
        if free.is_some_and(|free| free < found.size.unwrap_or(BIG).saturating_add(BIG / 10)) {
            return Some(Why::LittleRoom);
        }
        // Only of a file is the title its name.
        if !video && folder_for(&self.inner, link, &found.title).join(crate::probe::sanitize_file_name(&found.title)).exists() {
            return Some(Why::FileThere);
        }
        let state = lock(&self.inner.state);
        let near = state.networks.iter().filter(|n| !state.networks_off.contains(&n.id) && may_use(&state, choices.networks.as_deref(), &n.id)).find(|n| {
            state.data_caps.get(&n.id).is_some_and(|cap| {
                let left = cap.saturating_sub(data_used(&state, &n.id));
                left < cap / 10 || left < found.size.unwrap_or(0)
            })
        });
        near.map(|n| Why::DataLimit(n.id.clone()))
    }

    /// When the count starts again by itself (each month unless told otherwise).
    pub fn set_data_period(&self, period: DataPeriod) {
        let mut state = lock(&self.inner.state);
        if state.data_period != period {
            state.data_period = period;
            // The count so far is kept; only the next start moves.
            state.data_key = period_key(period);
            state.dirty = true;
        }
    }

    /// For systems that rename a network now and then (Android's mobile data is rmnet1 today and
    /// rmnet2 tomorrow): all ids `name` gives the same name share one data count, which each of them
    /// then shows whole, and a download that may use one of them may use them all. To be set
    /// before the data limits.
    pub fn set_same_network(&self, name: impl Fn(&str) -> String + Send + Sync + 'static) {
        let mut state = lock(&self.inner.state);
        state.same = Some(Arc::new(name));
        refresh_limits(&mut state);
    }

    /// Starts one network's data count (or every network's, with `None`) again from zero.
    pub fn reset_data_used(&self, id: Option<&str>) {
        let mut state = lock(&self.inner.state);
        reset_used(&mut state, id);
        refresh_limits(&mut state);
        drop(state);
        wake(&self.inner);
    }

    /// The networks (by id) that are not to be used; every other one is, also one that is
    /// connected later. Running downloads follow at once. With none left they wait.
    pub fn set_networks_off(&self, ids: impl IntoIterator<Item = String>) {
        let mut state = lock(&self.inner.state);
        state.networks_off.list = ids.into_iter().collect();
        end_unwanted(&mut state);
        drop(state);
        wake(&self.inner);
    }

    /// With a list, only the networks (by id) on it are used: one that is connected for the first
    /// time waits until the user has said yes to it. `None`: a new one joins in by itself.
    pub fn set_networks_known(&self, ids: Option<Vec<String>>) {
        let mut state = lock(&self.inner.state);
        state.networks_off.known = ids.map(|ids| ids.into_iter().collect());
        end_unwanted(&mut state);
        drop(state);
        wake(&self.inner);
    }

    /// Takes a network that isn't connected any more off the list. (Connected again, it is a new one.)
    pub fn forget_network(&self, id: &str) {
        lock(&self.inner.state).away.retain(|n| n.id != id);
        wake(&self.inner);
    }

    /// Stands in for networks being plugged in and out, in tests (see [`EngineConfig::networks`]).
    #[doc(hidden)]
    pub fn set_networks(&self, networks: Vec<Network>) {
        if networks_changed(&mut lock(&self.inner.state), networks) {
            look_again(&self.inner);
        }
        wake(&self.inner);
    }

    /// Bytes per second across every download; `None` is unlimited.
    pub fn set_speed_limit(&self, bytes_per_sec: Option<u64>) {
        self.inner.limit.set(bytes_per_sec);
        self.mark_dirty();
    }

    pub fn speed_limit(&self) -> Option<u64> {
        self.inner.limit.get()
    }

    /// How many downloads run at once; the rest wait in the queue.
    pub fn set_max_active(&self, count: usize) {
        let mut state = lock(&self.inner.state);
        state.max_active = count.max(1);
        state.dirty = true;
        drop(state);
        pump(&self.inner);
    }

    pub fn max_active(&self) -> usize {
        lock(&self.inner.state).max_active
    }

    /// Total speed over the last minute, oldest first, four samples a second.
    pub fn speed_history(&self) -> Vec<f32> {
        lock(&self.inner.state).history.iter().copied().collect()
    }

    pub fn total_speed(&self) -> f64 {
        lock(&self.inner.state).history.back().copied().unwrap_or(0.0) as f64
    }

    /// Chooses which of a torrent's files to download, by their place in `DownloadView::files`.
    /// `None` is all of them. Takes effect at once on a running torrent; files already had stay.
    pub fn set_torrent_files(&self, id: DownloadId, chosen: Option<Vec<usize>>) {
        if let Some(handle) = self.find(id) {
            let mut dl = lock(&handle);
            // What a finished one left out is gone from its folder by now.
            if dl.status == Status::Completed {
                return;
            }
            dl.chosen = chosen;
            drop(dl);
            self.mark_dirty();
        }
    }

    /// Whether finished torrents go on being shared until as much was sent as was downloaded.
    /// Off unless turned on here; turning it off stops the sharing going on now. Pausing a
    /// torrent that is being shared stops it too.
    pub fn set_seeding(&self, on: bool) {
        self.inner.seeding.store(on, Ordering::Relaxed);
    }

    /// Whether other people's torrent programs may connect to this one, which finds more of them.
    /// Off unless turned on here. While it is on and a torrent runs, each network in use has a port
    /// open for them, and the router is asked to pass it on. A running torrent starts anew with it.
    pub fn set_reachable(&self, on: bool) {
        self.inner.reachable.store(on, Ordering::Relaxed);
    }

    pub fn reachable(&self) -> bool {
        self.inner.reachable.load(Ordering::Relaxed)
    }

    pub fn seeding(&self) -> bool {
        self.inner.seeding.load(Ordering::Relaxed)
    }

    /// What to take of a video: applies to videos started (or resumed) from now on.
    pub fn set_video_prefs(&self, prefs: crate::youtube::VideoPrefs) {
        *lock(&self.inner.video_prefs) = prefs;
    }

    pub fn download_dir(&self) -> PathBuf {
        let dir = lock(&self.inner.download_dir).clone();
        if self.inner.sorted.load(Ordering::Relaxed) { dir.join(crate::folders::ROOT) } else { dir }
    }

    /// Changes where new downloads are saved: sorted into folders of their own ("Videos",
    /// "YouTube"…) in a BandwidthGoblin folder in `dir`, or in `dir` itself if that is one.
    /// Downloads already on the list keep their place.
    pub fn set_download_dir(&self, dir: PathBuf) {
        let dir = match dir.parent() {
            Some(up) if dir.file_name().is_some_and(|n| n == crate::folders::ROOT) => up.to_path_buf(),
            _ => dir,
        };
        // (Both under the lock: a download starting now gets the one or the other, not half of each.)
        let mut held = lock(&self.inner.download_dir);
        *held = dir;
        self.inner.sorted.store(true, Ordering::Relaxed);
    }

    /// The same, as the Android app calls it for the Downloads folder.
    pub fn set_sorted_dir(&self, downloads: PathBuf) {
        self.set_download_dir(downloads);
    }

    /// Writes the download list and progress to disk now.
    pub fn save(&self) {
        save_state(&self.inner);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Stop every stream, then write down where each download got to.
        self.inner.shutdown.cancel();
        let (handles, leaving) = {
            let state = lock(&self.inner.state);
            (state.downloads.iter().chain(&state.leaving).cloned().collect::<Vec<_>>(), state.leaving.clone())
        };
        for handle in &handles {
            if let Some(cancel) = lock(handle).cancel.take() {
                cancel.cancel();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && handles.iter().any(|handle| lock(handle).running) {
            std::thread::sleep(Duration::from_millis(10));
        }
        save_state(&self.inner);
        // The router is told to close what it opened; one that doesn't answer isn't waited for long.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !self.inner.doors.closed() {
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
        // What was taken off the list and hadn't ended yet leaves nothing behind either.
        for handle in leaving {
            let dl = lock(&handle);
            if dl.running {
                clean_up_removed(&dl);
            }
        }
    }
}

/// Puts a new download on the list, waiting its turn.
/// Whether the app, without any sign-in, is given a file of just this size for the link.
async fn same_file(networks: &[Arc<NetRt>], url: &str, size: u64) -> bool {
    // All at once, within what the extension waits: the first that gets an answer has it.
    let mut asks: futures_util::stream::FuturesUnordered<_> = networks.iter().map(|n| tokio::time::timeout(Duration::from_secs(8), crate::net::counted(&n.sent, probe(&n.client, url)))).collect();
    while let Some(answer) = futures_util::StreamExt::next(&mut asks).await {
        if let Ok(Ok(seen)) = answer {
            return !seen.html && seen.total_bytes == Some(size);
        }
    }
    false
}

/// Queues what the browser extension sent; says how many are on the list for it.
fn take_sent(inner: &Arc<Inner>, files: Vec<crate::bridge::Sent>) -> usize {
    let count = files.len();
    for file in files {
        let link = match &file.name {
            Some(name) => format!("{}#bg-name={}", file.url, percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC)),
            None => file.url.clone(),
        };
        // A second click while it is still coming doesn't fetch it twice.
        let there = lock(&inner.state).downloads.iter().any(|dl| {
            let mut dl = lock(dl);
            let there = dl.url == link && dl.status != Status::Completed;
            // One that failed or was paused goes on, as the click asked.
            if there && matches!(dl.status, Status::Failed(_) | Status::Paused) {
                dl.status = Status::Queued;
                dl.put_back = 0;
            }
            there
        });
        if !there {
            let shown = file.name.unwrap_or_else(|| url::Url::parse(&file.url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "download".to_string()));
            push_download(inner, &link, shown);
        }
    }
    lock(&inner.state).hold = None;
    pump(inner);
    wake(inner);
    count
}

fn push_download(inner: &Inner, url: &str, file_name: String) -> DownloadId {
    push_with(inner, url, file_name, Choices::default())
}

fn push_with(inner: &Inner, url: &str, file_name: String, choices: Choices) -> DownloadId {
    let mut state = lock(&inner.state);
    let id = state.next_id;
    state.next_id += 1;
    // Tried at once, also while the others wait for the internet to come back.
    state.hold = None;
    state.downloads.push(Arc::new(Mutex::new(Dl {
        id,
        url: url.to_string(),
        final_url: url.to_string(),
        file_name,
        path: PathBuf::new(),
        choices,
        status: Status::Queued,
        total: None,
        splittable: false,
        validator: None,
        block_size: 0,
        blocks: Vec::new(),
        added_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        files: Vec::new(),
        place: None,
        peers: None,
        chosen: None,
        uploaded: 0,
        seeding: false,
        waiting: false,
        unanswered: false,
        put_back: 0,
        safe_blocks: None,
        running: false,
        removed: None,
        cancel: None,
        speed: 0.0,
        tick_gained: 0,
        rt: None,
    })));
    state.dirty = true;
    id
}

/// Puts the further files of the post that `first` downloads on the list, unless an earlier
/// start of it did already. Their addresses are new each time, so they are known by name.
fn add_rest(inner: &Inner, first: DownloadId, post: &str, files: impl IntoIterator<Item = crate::social::Media>) {
    let choices = lock(&inner.state).downloads.iter().map(|dl| lock(dl)).find(|dl| dl.id == first).map(|dl| dl.choices.clone()).unwrap_or_default();
    let plain = |text: &str| percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string();
    for (at, file) in files.into_iter().enumerate() {
        let name = format!("{}.{}", file.name, file.ext);
        // With the post it is from and its place in it: two posts can give the same names, and an
        // address that has run out is asked for again there.
        let mark = format!("#bg-name={}&post={}&item={}", plain(&name), plain(post), at + 1);
        // (Not by its name: the site can word that differently the next time.)
        let its = &mark[mark.find("&post=").expect("just written")..];
        let there = lock(&inner.state).downloads.iter().any(|dl| {
            let dl = lock(dl);
            dl.id > first && dl.url.ends_with(its)
        });
        if !there {
            push_with(inner, &format!("{}{mark}", file.url), crate::probe::sanitize_file_name(&name), choices.clone());
        }
    }
}

/// Whether a link stands for the part of a long playlist that isn't on the list yet.
pub fn rest_of_playlist(url: &str) -> bool {
    url.contains("#bg-from=")
}

/// The most videos of a playlist that go on the list at once.
const LIST_STEP: usize = 200;

/// Turns the download `handle`, a playlist's, into its first video, and puts the others on the
/// list after it. Videos that are on the list already are left out, so that adding a playlist
/// again brings only what is new in it. Of a long one, an entry for the rest stays at the end:
/// trying that again brings the next part. Returns the first one's link.
fn add_playlist(inner: &Inner, handle: &DlHandle, videos: Vec<(String, String)>) -> Result<String, String> {
    let all = videos.len();
    let there: std::collections::HashSet<String> = lock(&inner.state).downloads.iter().filter_map(|dl| crate::youtube::video_id(&lock(dl).url)).collect();
    let (link, choices) = {
        let dl = lock(handle);
        (dl.url.clone(), dl.choices.clone())
    };
    // Where the part before this one ended (its videos may be off the list by now).
    // By the last video itself, as the list may have changed; else by its number.
    let (link, from) = link.split_once("#bg-from=").map_or((link.as_str(), 0), |(link, from)| {
        let (number, after) = from.split_once(':').unwrap_or((from, ""));
        (link, videos.iter().position(|(id, _)| id == after).map_or(number.parse().unwrap_or(0), |at| at + 1))
    });
    let ids: Vec<String> = videos.iter().map(|(id, _)| id.clone()).collect();
    let mut new = videos.into_iter().enumerate().skip(from).filter(|(_, (id, _))| !there.contains(id)).map(|(at, (id, title))| {
        let name = if title.is_empty() { "YouTube video".to_string() } else { crate::probe::sanitize_file_name(&title) };
        (at, format!("https://www.youtube.com/watch?v={id}"), name)
    });
    let (mut last, url, name) = new.next().ok_or_else(|| match all {
        1 => "The one video of this playlist is on your list already".to_string(),
        _ => format!("All {all} videos of this playlist are on your list already"),
    })?;
    {
        let mut dl = lock(handle);
        dl.url = url.clone();
        dl.final_url = url.clone();
        dl.file_name = name;
    }
    for (at, url, name) in new.by_ref().take(LIST_STEP - 1) {
        push_with(inner, &url, name, choices.clone());
        last = at;
    }
    let more = new.count();
    if more > 0 {
        let rest = push_with(inner, &format!("{link}#bg-from={}:{}", last + 1, ids[last]), "The rest of the playlist".to_string(), choices);
        if let Some(dl) = lock(&inner.state).downloads.iter().find(|dl| lock(dl).id == rest) {
            lock(dl).status = Status::Failed(format!("{more} more videos are in this playlist. Try again adds {}", if more > LIST_STEP { format!("the next {LIST_STEP}") } else { "them".to_string() }));
        }
    }
    lock(&inner.state).dirty = true;
    Ok(url)
}

/// A name carried on a file's own link (after "#bg-name="), for the further files of a post:
/// the link without it, and the name.
fn named_link(url: &str) -> Option<Named> {
    let (link, rest) = url.split_once("#bg-name=")?;
    let read = |text: &str| percent_encoding::percent_decode_str(text).decode_utf8_lossy().into_owned();
    let (name, from) = rest.split_once("&post=").map_or((rest, None), |(name, from)| (name, from.split_once("&item=")));
    let post = from.and_then(|(post, item)| Some((read(post), item.parse().ok()?)));
    Some(Named { link: link.to_string(), name: read(name), post })
}

/// The post a further file of a post is from, when its link says so.
pub(crate) fn post_of(link: &str) -> Option<String> {
    named_link(link)?.post.map(|(post, _)| post)
}

/// The folder for a new download, and whether it is one of the sorted ones.
fn chosen_dir(inner: &Inner) -> (PathBuf, bool) {
    let dir = lock(&inner.download_dir);
    (dir.clone(), inner.sorted.load(Ordering::Relaxed))
}

/// Where a file of this name goes.
fn folder_for(inner: &Inner, link: &str, name: &str) -> PathBuf {
    let (dir, sorted) = chosen_dir(inner);
    if sorted { crate::folders::for_file(&dir, link, name) } else { dir }
}

struct Named {
    link: String,
    name: String,
    /// The post it is from, and which of its files it is (the first is 0).
    post: Option<(String, usize)>,
}

/// Asks a site what is in a post, through each network until one gets an answer.
async fn ask_post(networks: &[Arc<NetRt>], cancel: &CancellationToken, post: &str, compatible: bool) -> Result<Vec<crate::social::Media>, String> {
    let mut why = "There is no network to ask through".to_string();
    for network in networks {
        log::debug!("post {}: asking over {}", crate::net::bare(post), network.id);
        let answer = tokio::select! {
            _ = cancel.cancelled() => return Err("Stopped".to_string()),
            _ = network.stop.cancelled() => continue,
            answer = tokio::time::timeout(SILENT_AFTER * 2, crate::net::counted(&network.sent, crate::social::resolve(&network.client, post, compatible))) => answer,
        };
        match answer {
            Ok(Ok(found)) if !found.is_empty() => return Ok(found),
            Ok(Ok(_)) => why = "The post has nothing to download".to_string(),
            Ok(Err(error)) => why = error,
            Err(_) => why = "The site didn't answer".to_string(),
        }
        log::warn!("post {}: nothing over {}: {why}", crate::net::bare(post), network.id);
    }
    Err(why)
}

/// `stem` with the extension the server's own name has, or `ext` if that has none worth keeping.
fn named(stem: &str, served: &str, ext: &str) -> String {
    let known = ["mp4", "mov", "webm", "m4v", "jpg", "jpeg", "png", "gif", "webp", "heic"];
    let served = served.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| known.contains(&e.as_str()));
    crate::probe::sanitize_file_name(&format!("{stem}.{}", served.as_deref().unwrap_or(ext)))
}

fn view_of(dl: &Dl) -> DownloadView {
    let downloaded = dl.downloaded();
    let mut by_network: HashMap<&str, u64> = HashMap::new();
    for block in &dl.blocks {
        for (network, bytes) in &block.by_network {
            *by_network.entry(network).or_default() += bytes;
        }
    }
    let mut by_network: Vec<(String, u64)> = by_network.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    by_network.sort();
    let chosen: Option<std::collections::HashSet<usize>> = dl.chosen.as_ref().map(|c| c.iter().copied().collect());
    DownloadView {
        id: dl.id,
        url: dl.url.clone(),
        file_name: dl.file_name.clone(),
        path: dl.path.clone(),
        status: dl.status.clone(),
        total_bytes: dl.total,
        downloaded_bytes: downloaded,
        speed: dl.speed,
        eta_secs: match dl.total {
            Some(total) if dl.speed > 1.0 && dl.status == Status::Downloading => {
                Some(total.saturating_sub(downloaded) as f64 / dl.speed)
            }
            _ => None,
        },
        blocks: dl
            .blocks
            .iter()
            .map(|b| match (b.status, b.len()) {
                (BlockStatus::Completed, _) => 1.0,
                (_, Some(len)) if len > 0 => b.downloaded as f32 / len as f32,
                _ => 0.0,
            })
            .collect(),
        streams: dl.rt.as_ref().map_or(0, |rt| rt.streams.iter().filter(|s| !s.idle).count()),
        by_network,
        added_at: dl.added_at,
        peers: dl.peers.filter(|_| dl.running),
        uploaded_bytes: dl.uploaded,
        seeding: dl.seeding,
        waiting: dl.waiting && dl.status.is_active(),
        unanswered: dl.unanswered && dl.status.is_active() && !dl.waiting,
        networks: dl.choices.networks.clone(),
        files: dl
            .files
            .iter()
            .enumerate()
            .map(|(i, (name, size, downloaded))| FileView { name: name.clone(), size: *size, downloaded: *downloaded, chosen: chosen.as_ref().is_none_or(|c| c.contains(&i)) })
            .collect(),
    }
}

fn restore_download(saved: SavedDownload) -> Option<DlHandle> {
    if saved.total.is_some_and(|total| total > MOST_BYTES) || saved.block_size > MOST_BYTES {
        return None;
    }
    let torrent = torrent_link(&saved.url);
    let blocks = if saved.block_count == 0 {
        Vec::new()
    } else if torrent {
        // A torrent's progress is read back from its files when it starts again.
        restore_blocks(saved.total.unwrap_or(0), saved.block_size, saved.block_count, &saved.blocks).unwrap_or_default()
    } else if !saved.cuts.is_empty() {
        restore_cut_blocks(saved.total.unwrap_or(0), &saved.cuts, &saved.blocks)?
    } else {
        restore_blocks(saved.total.unwrap_or(0), saved.block_size, saved.block_count, &saved.blocks)?
    };
    // What was running when the app closed carries on, unless its file had already been
    // moved into place (the app stopped before it could note that down).
    let status = if saved.status.is_active() {
        // (A torrent's files are full-sized from the start, so their size proves nothing.)
        let whole = !torrent && saved.total.is_some_and(|total| total > 0 && std::fs::metadata(&saved.path).is_ok_and(|m| m.len() == total));
        if whole && !part_path(&saved.path).exists() { Status::Completed } else { Status::Queued }
    } else {
        saved.status.clone()
    };
    Some(Arc::new(Mutex::new(Dl {
        id: saved.id,
        url: saved.url,
        final_url: saved.final_url,
        file_name: saved.file_name,
        path: saved.path,
        choices: saved.choices,
        status,
        total: saved.total,
        splittable: saved.splittable,
        validator: saved.validator,
        block_size: saved.block_size,
        blocks,
        added_at: saved.added_at,
        files: saved.files,
        place: saved.place,
        peers: None,
        chosen: saved.chosen,
        uploaded: saved.uploaded,
        seeding: false,
        waiting: false,
        unanswered: false,
        put_back: 0,
        safe_blocks: None,
        running: false,
        removed: None,
        cancel: None,
        speed: 0.0,
        tick_gained: 0,
        rt: None,
    })))
}

/// Everything a network has carried since the engine started.
fn carried(state: &State, id: &str) -> u64 {
    [&state.counters, &state.sent].iter().filter_map(|by| by.get(id)).map(|c| c.load(Ordering::Relaxed)).sum()
}

/// What a network has carried in the current counting period, as the phone company counts it: with
/// what the data is wrapped in. Some 52 bytes of addresses go with each 1,400 of data (3.6%), and
/// word that it has arrived goes back, so a twentieth is added.
/// shortcut: worked out, not measured; to be checked against a phone's own count.
fn data_used_as(state: &State, id: &str) -> u64 {
    let now = carried(state, id).saturating_sub(state.data_offset.get(id).copied().unwrap_or(0));
    state.data_base.get(id).copied().unwrap_or(0) + now + now / 20
}

/// The ids that have a count, each once: all of them, or those that are the same network as `id`.
fn counted_ids(state: &State, id: Option<&str>) -> std::collections::BTreeSet<String> {
    let name = |id: &str| state.same.as_ref().map_or_else(|| id.to_string(), |same| same(id));
    let wanted = id.map(name);
    state.data_base.keys().chain(state.counters.keys()).filter(|known| wanted.as_ref().is_none_or(|wanted| *wanted == name(known))).cloned().collect()
}

/// The same under every name the network goes by.
fn data_used(state: &State, id: &str) -> u64 {
    counted_ids(state, Some(id)).iter().map(|id| data_used_as(state, id)).sum()
}

fn reset_used(state: &mut State, id: Option<&str>) {
    let ids = counted_ids(state, id);
    for id in ids {
        state.data_base.remove(&id);
        let now = carried(state, &id);
        state.data_offset.insert(id, now);
    }
    state.dirty = true;
}

/// A clock that shows a time before this app was made (1 January 2026) is wrong.
const THIS_APPS_TIME: u64 = 1_767_225_600;

/// Starts the count again when a new period has begun, and marks which networks are at their limit.
fn refresh_limits(state: &mut State) {
    let key = period_key(state.data_period);
    if key > state.data_key {
        state.data_key = key;
        reset_used(state, None);
    } else if key + 1 < state.data_key && SystemTime::now().duration_since(UNIX_EPOCH).is_ok_and(|d| d.as_secs() >= THIS_APPS_TIME) {
        // The clock was ahead and has been put right. (One that has gone back a day, as on a
        // flight west, or to long ago, with an empty battery, starts nothing again.)
        state.data_key = key;
        state.dirty = true;
    }
    let ids: Vec<String> = state.data_caps.keys().chain(state.over.keys()).cloned().collect();
    for id in ids {
        let over = state.data_caps.get(&id).is_some_and(|cap| data_used(state, &id) >= *cap);
        state.over.entry(id).or_default().store(over, Ordering::Relaxed);
    }
}

fn save_state(inner: &Inner) {
    // One writer at a time, and in the order they looked: the ticker's save, the one when a
    // file is put in place and the one at shutdown share the tmp file.
    let mut last = lock(&inner.saved);
    let saved = {
        let mut state = lock(&inner.state);
        state.dirty = false;
        SavedState {
            next_id: state.next_id,
            speed_limit: inner.limit.get(),
            max_active: Some(state.max_active),
            data_used: counted_ids(&state, None).into_iter().map(|id| (id.clone(), data_used_as(&state, &id))).filter(|(_, used)| *used > 0).collect(),
            data_key: state.data_key,
            data_period: state.data_period,
            downloads: state
                .downloads
                .iter()
                .map(|handle| {
                    let dl = lock(handle);
                    SavedDownload {
                        id: dl.id,
                        url: dl.url.clone(),
                        final_url: dl.final_url.clone(),
                        file_name: dl.file_name.clone(),
                        path: dl.path.clone(),
                        status: dl.status.clone(),
                        total: dl.total,
                        splittable: dl.splittable,
                        validator: dl.validator.clone(),
                        block_size: dl.block_size,
                        block_count: dl.blocks.len() as u64,
                        blocks: save_blocks(dl.safe_blocks.as_ref().filter(|safe| dl.running && safe.len() == dl.blocks.len()).unwrap_or(&dl.blocks)),
                        cuts: if dl.blocks.iter().any(|b| b.start != b.index as u64 * dl.block_size || b.len().is_some_and(|len| len > dl.block_size)) { dl.blocks.iter().map(|b| b.start).collect() } else { Vec::new() },
                        added_at: dl.added_at,
                        chosen: dl.chosen.clone(),
                        uploaded: dl.uploaded,
                        files: dl.files.clone(),
                        place: dl.place.clone(),
                        choices: dl.choices.clone(),
                    }
                })
                .collect(),
        }
    };
    // Written beside the real file and moved over it, so a crash never leaves half a file.
    let path = inner.config.data_dir.join("engine.json");
    let tmp = inner.config.data_dir.join("engine.json.tmp");
    if let Ok(bytes) = serde_json::to_vec(&saved) {
        // Nothing new: the disk is left alone.
        let mark = {
            use std::hash::{Hash, Hasher};
            let mut hash = std::hash::DefaultHasher::new();
            bytes.hash(&mut hash);
            (bytes.len(), hash.finish())
        };
        if std::mem::replace(&mut *last, mark) == mark && path.exists() {
            return;
        }
        let written = File::create(&tmp).and_then(|mut file| {
            use std::io::Write;
            file.write_all(&bytes)?;
            file.sync_all()
        });
        // What couldn't be written is tried again.
        if written.and_then(|_| move_file(&tmp, &path)).is_err() {
            *last = (0, 0);
            lock(&inner.state).dirty = true;
        }
    }
}

fn clean_up_removed(dl: &Dl) {
    if dl.path.as_os_str().is_empty() {
        return;
    }
    // The unfinished part is of no use without its entry in the list.
    remove_working_files(&dl.path);
    let ours = std::fs::metadata(&dl.path).is_ok_and(|m| dl.total.is_none_or(|total| m.len() == total));
    if dl.removed == Some(true) && dl.status == Status::Completed && ours {
        let _ = std::fs::remove_file(&dl.path);
    }
    // A torrent's own files go, then the folders that leaves empty. Never the folder with
    // whatever is in it: the user may have put something there. One that was cancelled goes too,
    // when it had a place of its own.
    let cancelled = dl.status != Status::Completed && dl.place.is_some();
    if torrent_link(&dl.url) {
        let folder = torrent_folder(&dl.path, &dl.files);
        for (name, ..) in &dl.files {
            let file = folder.join(name);
            let part = crate::names::unfinished(&file);
            if part != file && std::fs::remove_file(part).is_ok() {
                remove_empty_folders(&file, dl.place.as_ref().unwrap_or(&dl.path));
            }
        }
    }
    if torrent_link(&dl.url) && (dl.removed == Some(true) || cancelled) {
        let many = dl.files.len() > 1;
        let folder = torrent_folder(&dl.path, &dl.files);
        let top = dl.place.as_ref().unwrap_or(&dl.path);
        for (name, size, _) in &dl.files {
            let file = folder.join(name);
            if many || cancelled || std::fs::metadata(&file).is_ok_and(|m| m.len() == *size) {
                let _ = std::fs::remove_file(&file);
            }
            remove_empty_folders(&file, top);
        }
    }
    crate::folders::tidy(dl.place.as_ref().unwrap_or(&dl.path));
}

fn remove_file_and_empty_folders(file: &Path, top: &Path) {
    let _ = std::fs::remove_file(file);
    remove_empty_folders(file, top);
}

/// Removes the folders `file` was in, as far up as `top`, that have nothing in them now.
pub(crate) fn remove_empty_folders(file: &Path, top: &Path) {
    for up in file.ancestors().skip(1).take_while(|up| up.starts_with(top)) {
        // (Finder's own note about a folder doesn't count as something in it.)
        if !std::fs::read_dir(up).is_ok_and(|mut all| all.all(|e| e.is_ok_and(|e| e.file_name() == ".DS_Store"))) {
            break;
        }
        let _ = std::fs::remove_file(up.join(".DS_Store"));
        let _ = std::fs::remove_dir(up);
    }
}

/// Whether a file name in a torrent stays in the torrent's own folder.
fn stays_inside(name: &Path) -> bool {
    let mut parts = name.components().peekable();
    parts.peek().is_some()
        && parts.all(|part| matches!(part, std::path::Component::Normal(_)))
        // On Windows "C:" is a drive, and what follows a colon a hidden part of the file.
        && !(cfg!(windows) && name.to_string_lossy().contains(':'))
        // It also drops dots and spaces at the end of a name: ".. " would be "..".
        && !(cfg!(windows) && name.components().any(|part| part.as_os_str().to_string_lossy().ends_with(['.', ' '])))
}

/// The folder a torrent's file names start from: `path` itself, or for a single file the folder
/// it is in.
fn torrent_folder(path: &Path, files: &[(String, u64, u64)]) -> PathBuf {
    let up = match files {
        [(name, ..)] => Path::new(name).components().count(),
        [] => 1,
        _ => 0,
    };
    path.ancestors().nth(up).unwrap_or(path).to_path_buf()
}

fn wake(inner: &Inner) {
    if let Some(waker) = lock(&inner.waker).as_ref() {
        waker();
    }
}

/// Starts queued downloads while there are free slots.
fn pump(inner: &Arc<Inner>) {
    // (The heartbeat comes by again once the first moment has passed.)
    if inner.shutdown.is_cancelled() || inner.opened.elapsed() < SETTLE {
        return;
    }
    let state = lock(&inner.state);
    if state.hold.is_some_and(|until| Instant::now() < until) {
        return;
    }
    let mut active = state.downloads.iter().filter(|dl| lock(dl).status.is_active()).count();
    // The allowance was lowered: the newest ones go back to waiting (their progress is kept).
    // One that can't pick up where it stopped is left to finish instead of starting over.
    for handle in state.downloads.iter().rev() {
        if active <= state.max_active {
            break;
        }
        let mut dl = lock(handle);
        if dl.status.is_active() && (dl.splittable || dl.downloaded() == 0) {
            dl.status = Status::Queued;
            if let Some(cancel) = dl.cancel.take() {
                cancel.cancel();
            }
            active -= 1;
        }
    }
    // In the order of the list; those that got no answer lately after the others.
    let mut queue: Vec<(u32, &DlHandle)> = if active < state.max_active { state.downloads.iter().filter_map(|handle| { let dl = lock(handle); (dl.status == Status::Queued).then_some((dl.put_back, handle)) }).collect() } else { Vec::new() };
    queue.sort_by_key(|(put_back, _)| *put_back);
    for (_, handle) in queue {
        if active >= state.max_active {
            break;
        }
        let mut dl = lock(handle);
        // One that was just paused may still be winding down: it starts on a later pump.
        if dl.status != Status::Queued || dl.running {
            continue;
        }
        let cancel = inner.shutdown.child_token();
        dl.status = Status::Starting;
        dl.running = true;
        dl.cancel = Some(cancel.clone());
        active += 1;
        inner.handle.spawn(run_download(inner.clone(), handle.clone(), cancel));
    }
}

/// The engine's heartbeat: network speeds, the chart's history, saving, and the queue.
async fn engine_ticker(inner: Arc<Inner>) {
    let mut last_totals: HashMap<String, u64> = HashMap::new();
    let mut last_save = Instant::now();
    let mut last_look = Instant::now();
    let mut last_network_scan = Instant::now();
    let mut last_tick = Instant::now();
    let mut devices = Vec::new();
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = inner.shutdown.cancelled() => return,
            _ = interval.tick() => {}
        }
        let busy = {
            let mut state = lock(&inner.state);
            refresh_limits(&mut state);
            let passed = std::mem::replace(&mut last_tick, Instant::now()).elapsed().as_secs_f64().max(0.05);
            let mut total = 0.0;
            let counters: Vec<(String, u64)> =
                state.counters.iter().map(|(id, c)| (id.clone(), c.load(Ordering::Relaxed))).collect();
            for (id, now) in counters {
                let before = last_totals.insert(id.clone(), now).unwrap_or(now);
                let instant = (now - before) as f64 / passed;
                let speed = state.net_speeds.entry(id).or_insert(0.0);
                *speed = if instant == 0.0 && *speed < 1024.0 { 0.0 } else { *speed * 0.7 + instant * 0.3 };
                total += *speed;
            }
            state.history.pop_front();
            state.history.push_back(total as f32);
            total > 0.0 || state.downloads.iter().any(|dl| { let dl = lock(dl); dl.status.is_active() && !dl.waiting })
        };
        if busy {
            wake(&inner);
        }
        // Every two seconds; a very long list, which is a big file, less often.
        let every = Duration::from_secs(2 + (lock(&inner.saved).0 as u64 / 200_000).min(28));
        if last_save.elapsed() >= every && (busy || lock(&inner.state).dirty) {
            last_save = Instant::now();
            let inner = inner.clone();
            let _ = tokio::task::spawn_blocking(move || save_state(&inner)).await;
        }
        // Addresses are looked at every second, which costs next to nothing. The full list, with
        // names, is only made when they changed, and now and then in case a name came late.
        if inner.config.networks.is_none() && last_look.elapsed() >= Duration::from_secs(1) {
            last_look = Instant::now();
            let now = tokio::task::spawn_blocking(crate::net::addresses).await.unwrap_or_default();
            if now != devices || last_network_scan.elapsed() >= Duration::from_secs(if inner.opened.elapsed() < Duration::from_secs(60) { 15 } else { 120 }) {
                devices = now;
                last_network_scan = Instant::now();
                if let Ok(networks) = tokio::task::spawn_blocking(list_networks).await {
                    if networks_changed(&mut lock(&inner.state), networks) {
                        look_again(&inner);
                        wake(&inner);
                    }
                }
            }
        }
        pump(&inner);
    }
}

/// A network at its present address.
fn net_key(network: &Network) -> String {
    // Bound to the device, IPv6 connections survive the addresses being changed now and then
    // for privacy; that is not a reason to start them all again.
    if network.address.is_ipv6() && crate::net::binds(&network.id) { format!("{}@v6", network.id) } else { format!("{}@{}", network.id, network.address) }
}

/// With another network a link that led to nothing may lead somewhere.
fn look_again(inner: &Inner) {
    lock(&inner.previews).retain(|_, found| !matches!(found, crate::preview::Preview::Nothing));
}

fn say_networks(when: &str, networks: &[Network]) {
    log::info!("networks {when}: {}", if networks.is_empty() { "none".to_string() } else { networks.iter().map(|n| format!("{} ({})", n.id, n.label)).collect::<Vec<_>>().join(", ") });
}

/// Takes in what is connected now. Returns whether that is anything new.
fn networks_changed(state: &mut State, networks: Vec<Network>) -> bool {
    if state.networks == networks {
        return false;
    }
    say_networks("now", &networks);
    let before = std::mem::replace(&mut state.networks, networks);
    state.away.extend(before);
    let State { away, networks, .. } = state;
    let mut seen = std::collections::HashSet::new();
    away.retain(|n| !networks.iter().any(|now| now.id == n.id) && seen.insert(n.id.clone()));
    end_unwanted(state);
    true
}

/// Which networks aren't to be used.
#[derive(Default)]
struct Off {
    /// Those the user switched off, by id.
    list: std::collections::HashSet<String>,
    /// With a list here, every network that isn't on it as well.
    known: Option<std::collections::HashSet<String>>,
}

impl Off {
    fn contains(&self, id: &str) -> bool {
        self.list.contains(id) || self.known.as_ref().is_some_and(|known| !known.contains(id))
    }

    /// Whether every network there is may be used.
    fn is_empty(&self) -> bool {
        self.list.is_empty() && self.known.is_none()
    }
}

/// Ends everything that runs over a network that is gone, switched off or at another address.
fn end_unwanted(state: &mut State) {
    let State { stops, networks, networks_off, .. } = state;
    stops.retain(|key, stop| {
        // The computer's own way out is only for when no network can be told apart.
        let stays = if key == DEFAULT_WAY { networks.is_empty() && networks_off.is_empty() } else { networks.iter().any(|n| !networks_off.contains(&n.id) && net_key(n) == *key) };
        if !stays {
            stop.cancel();
        }
        stays
    });
}

const DEFAULT_WAY: &str = "default";

/// The networks a download may use at this moment, each with its bound client: every one that
/// is connected and not switched off. One at its data limit is among them, marked `over`.
/// Empty when the user has switched off all there are.
fn networks_in_use(inner: &Inner) -> Result<Vec<Arc<NetRt>>, String> {
    let mut state = lock(&inner.state);
    refresh_limits(&mut state);
    state.told_apart |= !state.networks.is_empty();
    // Where no network was ever found, the OS default route may still work. Not when the user
    // switched one off or all have gone: it could lead over one that isn't to be used.
    let targets: Vec<(String, Option<Network>)> = if !state.told_apart && state.networks_off.is_empty() {
        vec![(DEFAULT_WAY.to_string(), None)]
    } else {
        state.networks.iter().filter(|n| !state.networks_off.contains(&n.id)).map(|n| (n.id.clone(), Some(n.clone()))).collect()
    };
    let mut out = Vec::new();
    for (id, network) in targets {
        let key = network.as_ref().map_or(id.clone(), net_key);
        let client = match state.clients.get(&key) {
            Some(client) => client.clone(),
            None => {
                let client = client_for(network.as_ref()).map_err(|e| describe(&e))?;
                state.clients.insert(key.clone(), client.clone());
                client
            }
        };
        let counter = state.counters.entry(id.clone()).or_default().clone();
        let over = state.over.entry(id.clone()).or_default().clone();
        let sent = state.sent.entry(id.clone()).or_default().clone();
        let stuck = state.stuck.entry(key.clone()).or_default().clone();
        let door = state.doors.entry(key.clone()).or_default().clone();
        let stop = state.stops.entry(key.clone()).or_default().clone();
        let pace = state.paces.entry(id.clone()).or_default().clone();
        out.push(Arc::new(NetRt { id, pace, key, address: network.map(|n| n.address), stop, client, counter, sent, over, stuck, door }));
    }
    Ok(out)
}

/// Those of them that this download may use.
fn networks_for(inner: &Inner, handle: &DlHandle) -> Result<Vec<Arc<NetRt>>, String> {
    let only = lock(handle).choices.networks.clone();
    let mut networks = networks_in_use(inner)?;
    let state = lock(&inner.state);
    networks.retain(|n| may_use(&state, only.as_deref(), &n.id));
    drop(state);
    Ok(networks)
}

/// Whether a download that was given the networks `only` may use this one, under any name it goes by.
fn may_use(state: &State, only: Option<&[String]>, id: &str) -> bool {
    let name = |id: &str| state.same.as_ref().map_or_else(|| id.to_string(), |same| same(id));
    only.is_none_or(|only| only.iter().any(|chosen| chosen == id || name(chosen) == name(id)))
}

/// Whether a network that isn't connected now may be used and has data left: with the ones there
/// at their limit, a download waits for that one instead of giving up.
fn room_elsewhere(inner: &Inner, handle: &DlHandle) -> bool {
    let only = lock(handle).choices.networks.clone();
    let state = lock(&inner.state);
    state.away.iter().any(|n| may_use(&state, only.as_deref(), &n.id) && !state.networks_off.contains(&n.id) && !state.over.get(&n.id).is_some_and(|over| over.load(Ordering::Relaxed)))
}

/// The same network's place in a download, but not bound to its way out to the internet.
fn nearby(network: Arc<NetRt>) -> Arc<NetRt> {
    if cfg!(target_os = "android") {
        // There the system's own way can be mobile data while the Wi-Fi leads to the other device.
        return network;
    }
    match crate::net::unbound_client() {
        Ok(client) if network.address.is_some_and(|a| !a.is_loopback()) => Arc::new(NetRt { client, ..NetRt::clone(&network) }),
        _ => network,
    }
}

/// The networks a download starts with. With none it may use, it waits for one.
async fn networks_to_start(inner: &Inner, handle: &DlHandle, cancel: &CancellationToken) -> Result<Vec<Arc<NetRt>>, String> {
    loop {
        // (Asked first: one that is being connected right now is then seen by either.)
        let elsewhere = room_elsewhere(inner, handle);
        let mut networks = networks_for(inner, handle)?;
        if !networks.is_empty() {
            // One at its data limit is left out; with all of them there, nothing is fetched.
            networks.retain(|n| !n.over.load(Ordering::Relaxed));
            if !networks.is_empty() || !elsewhere {
                lock(handle).waiting = false;
                return if networks.is_empty() { Err(ALL_AT_LIMIT.to_string()) } else { Ok(networks) };
            }
        }
        lock(handle).waiting = true;
        wake(inner);
        tokio::select! {
            _ = cancel.cancelled() => return Err("Stopped".to_string()),
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

/// How a network that is connected while a download runs gets its own addresses for the file.
enum Source {
    /// An ordinary file: it is at the same address for everyone.
    Plain,
    /// The addresses YouTube gives only work from the network that asked. (The streams chosen.)
    Youtube { id: String, prefs: crate::youtube::VideoPrefs, video: Box<crate::youtube::Video> },
    Pieces { link: String, prefs: crate::youtube::VideoPrefs, best: crate::hls::Stream, pieces: Vec<(usize, usize)> },
}

/// Asks through a newly connected network for its addresses, one for each segment. `None`: it
/// can't help with this file.
async fn addresses_for(source: Arc<Source>, client: reqwest::Client) -> Option<Vec<String>> {
    match &*source {
        Source::Plain => Some(Vec::new()),
        Source::Youtube { id, prefs, video } => {
            let own = tokio::time::timeout(SILENT_AFTER, crate::youtube::resolve(&client, id, *prefs, Some(&video.mark(*prefs)))).await.ok()?.ok()?;
            if !own.same_streams(video, prefs.audio_only) {
                return None;
            }
            Some(if prefs.audio_only { vec![own.audio.url] } else { vec![own.video.url, own.audio.url] })
        }
        Source::Pieces { link, prefs, best, pieces } => {
            let own = match tokio::time::timeout(SILENT_AFTER * 2, crate::hls::open(&client, link, *prefs)).await {
                Ok(Ok(crate::hls::Found::Pieces(own))) if own.same(best) => own,
                // No answer, or another cut of the video: it tries the addresses there are.
                _ => best.clone(),
            };
            Some(pieces.iter().map(|(group, piece)| own.groups[*group][*piece].url.clone()).collect())
        }
    }
}

/// Where every other download's file is or will be, also of one that is just leaving the list.
fn paths_taken(state: &State, but: &DlHandle) -> Vec<PathBuf> {
    state.downloads.iter().chain(&state.leaving).filter(|other| !Arc::ptr_eq(other, but)).flat_map(|other| {
        let dl = lock(other);
        // (A torrent also has the folder it is in, when that is its own.)
        [Some(dl.path.clone()), dl.place.clone()]
    }).flatten().filter(|path| !path.as_os_str().is_empty()).collect()
}

/// Where a torrent file is kept while its download is unfinished: the one it was added from may
/// be gone by the time it goes on.
fn kept_torrent(data_dir: &Path, id: DownloadId) -> PathBuf {
    data_dir.join("torrents").join(format!("{id}.torrent"))
}

/// Puts a torrent file there whole or not at all: a crash must not leave half of one to go on from.
fn keep_torrent(kept: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(kept.parent().unwrap_or(Path::new(".")))?;
    let half = kept.with_extension("tmp");
    let mut file = File::create(&half)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    move_file(&half, kept)
}

/// A free path for `name` in `dir`: "file (1).zip" if "file.zip" or its part file exists.
fn unique_path(dir: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (0u32..)
        .map(|n| if n == 0 { dir.join(name) } else { dir.join(format!("{stem} ({n}){extension}")) })
        .find(|path| {
            // Most Mac and Windows drives treat File.zip and file.zip as one file.
            let lower = path.to_string_lossy().to_lowercase();
            !path.exists() && !part_path(path).exists() && !taken.iter().any(|t| t.to_string_lossy().to_lowercase() == lower)
        })
        .expect("some number is free")
}

/// A folder in `dir` that isn't there yet: `name`, or `name (1)` and so on, from `first` up.
fn unique_folder(dir: &Path, name: &str, first: u32, taken: &[PathBuf]) -> PathBuf {
    (first..)
        .map(|n| if n == 0 { dir.join(name) } else { dir.join(format!("{name} ({n})")) })
        .find(|path| {
            let lower = path.to_string_lossy().to_lowercase();
            // (A link that leads nowhere is something too.)
            path.symlink_metadata().is_err() && !taken.iter().any(|t| t.to_string_lossy().to_lowercase() == lower)
        })
        .expect("some number is free")
}

/// A stretch of the part file that comes from its own address: a video's picture track,
/// then its sound track, lie one after the other and are joined at the end.
struct Segment {
    start: u64,
    len: u64,
    /// Where it starts in the file at its address, and that whole file's size.
    from: u64,
    whole: u64,
    /// The file at the address is asked for whole, without a range (a piece of a stream).
    entire: bool,
    /// By network: the addresses YouTube hands out are tied to the address that asked.
    urls: Mutex<HashMap<String, String>>,
}

#[derive(Default)]
struct Renew {
    wanted: bool,
    under_way: bool,
    /// When new addresses came last (or didn't): they aren't asked for over and over.
    done: Option<Instant>,
}

struct RunCtx {
    inner: Arc<Inner>,
    /// Empty for an ordinary file.
    segments: Vec<Segment>,
    dl: DlHandle,
    file: File,
    final_url: String,
    /// The link as it was given, asked afresh once the address it led to stops working
    /// (a signed address that has run out).
    url: String,
    stale: std::sync::atomic::AtomicBool,
    /// It is a web page that is being saved: a page in answer is what was asked for.
    html: bool,
    /// By network id: segments' addresses that stopped working and are to be asked for anew.
    renew: Mutex<HashMap<String, Renew>>,
    /// The file's strong ETag: sent along so a file that changed mid-way isn't stitched together.
    etag: Option<String>,
    splittable: bool,
    /// Wakes idle streams when there may be work again.
    work: Notify,
    cancel: CancellationToken,
    started: Instant,
    policy: SchedulerPolicy,
}

enum Outcome {
    /// Its block is complete (or its body ended, for a file of unknown size).
    Done,
    /// Another attempt finished the block first.
    Lost,
    Cancelled,
    /// 503, 429 or 403: the server wants fewer connections, or is busy. With how long it asked
    /// to be left alone (Retry-After), if it said.
    Refused(String, Option<Duration>),
    /// Trying again won't help.
    Fatal(String),
    Failed(String),
}

/// The system's own words for trouble with the disk ("Permission denied (os error 13)"), said so
/// that anyone knows what to do.
fn in_plain_words(why: String) -> String {
    use std::io::ErrorKind::*;
    let said = || {
        let (rest, code) = why.rsplit_once(" (os error ")?;
        let what = rest.rsplit_once(": ")?.0;
        let plain = match std::io::Error::from_raw_os_error(code.trim_end_matches(')').parse().ok()?).kind() {
            PermissionDenied | ReadOnlyFilesystem => "the app may not write in this folder. Choose another one in Settings",
            StorageFull | QuotaExceeded => "the disk is full. Make some room, then try again",
            NotFound => "the folder isn't there any more. Try again to have it made anew",
            FileTooLarge => "this disk can't hold files this big. Choose a folder on another disk",
            _ => return None,
        };
        Some(format!("{what}: {plain}"))
    };
    said().unwrap_or(why)
}

/// The library's word on what went wrong, which can be ten lines long, as one that can be shown.
fn torrent_trouble(error: &str) -> String {
    if error.contains("valid magnet URL") {
        return "the magnet link is broken, or a part of it is missing".to_string();
    }
    // The last line is the cause itself ("    1: ENOSPC: No space left on device").
    let last = error.trim().lines().last().unwrap_or("").trim();
    let last = last.split_once(": ").filter(|(number, _)| number.parse::<u32>().is_ok()).map_or(last, |(_, rest)| rest);
    // (Writing gives these names, and not a number that `in_plain_words` knows.)
    #[cfg(unix)]
    for (name, code) in [("ENOSPC", libc::ENOSPC), ("EDQUOT", libc::EDQUOT), ("EACCES", libc::EACCES), ("EROFS", libc::EROFS), ("EFBIG", libc::EFBIG)] {
        if last.contains(name) {
            return std::io::Error::from_raw_os_error(code).to_string();
        }
    }
    last.to_string()
}

async fn run_download(inner: Arc<Inner>, handle: DlHandle, cancel: CancellationToken) {
    // A panic (in a library, say) is a failed download, not one that stays "starting" for ever.
    let began = Instant::now();
    let result = loop {
        let run = std::panic::AssertUnwindSafe(run_download_inner(&inner, &handle, &cancel));
        let result = futures_util::FutureExt::catch_unwind(run).await.unwrap_or_else(|_| Err("The download stopped unexpectedly".to_string()));
        // One that has begun has seen its server: it is the internet connection that is gone, and
        // it goes on when that is back.
        let wait = result.as_ref().is_err_and(|why| crate::probe::offline(why)) && began.elapsed() < OFFLINE_FOR && !cancel.is_cancelled();
        {
            let mut dl = lock(&handle);
            if !wait || dl.downloaded() == 0 {
                break result;
            }
            (dl.rt, dl.safe_blocks, dl.speed, dl.waiting) = (None, None, 0.0, true);
        }
        wake(&inner);
        tokio::select! {
            _ = cancel.cancelled() => break result,
            _ = tokio::time::sleep(Duration::from_secs(10)) => {}
        }
    };
    let silent = result.as_ref().is_err_and(|why| NO_ANSWER.iter().any(|part| why.contains(part)) && !crate::probe::REFUSED.iter().any(|part| why.contains(part))) && !cancel.is_cancelled();
    let outage = silent && {
        let mut state = lock(&inner.state);
        state.unreached += 1;
        let outage = state.unreached >= 3;
        if outage {
            state.hold = Some(Instant::now() + HOLD);
        }
        outage
    };
    let mut dl = lock(&handle);
    dl.rt = None;
    dl.speed = 0.0;
    dl.running = false;
    dl.waiting = false;
    dl.unanswered = false;
    dl.safe_blocks = None;
    dl.cancel = None;
    if result.is_ok() {
        // The file is whole and in its place: a pause that landed while it was being moved
        // there must not leave it listed as unfinished (resume would fetch it all again).
        dl.status = Status::Completed;
    }
    let removed = dl.removed.is_some();
    if removed || dl.status == Status::Completed {
        let _ = std::fs::remove_file(kept_torrent(&inner.config.data_dir, dl.id));
    }
    if removed {
        clean_up_removed(&dl);
    } else if dl.status.is_active() {
        // Still active means nobody paused it: it finished or failed by itself.
        dl.status = match result {
            Ok(()) => Status::Completed,
            Err(_) if inner.shutdown.is_cancelled() => Status::Queued,
            // (Not for ever: one that never answers is given up on after half an hour or so.)
            Err(_) if outage && dl.put_back < 30 => {
                dl.put_back += 1;
                Status::Queued
            }
            Err(message) => Status::Failed(in_plain_words(message)),
        };
        // A failed one keeps its part for "Try again" to carry on from. One the server only
        // sends whole, or that got nothing, has nothing to carry on from: its part goes.
        // (One that is all there and only couldn't be given its name is of use.)
        let whole = !dl.blocks.is_empty() && dl.blocks.iter().all(|b| b.status == BlockStatus::Completed);
        let of_no_use = !whole && (!dl.splittable || dl.downloaded() == 0);
        if matches!(dl.status, Status::Failed(_)) && of_no_use && !dl.path.as_os_str().is_empty() && !torrent_link(&dl.url) && dl.validator.as_deref() != Some(JOINED) {
            remove_working_files(&dl.path);
            dl.blocks.clear();
            dl.validator = None;
            dl.total = None;
            dl.block_size = 0;
        }
    }
    drop(dl);
    {
        let mut state = lock(&inner.state);
        state.dirty = true;
        state.leaving.retain(|other| !Arc::ptr_eq(other, &handle));
    }
    wake(&inner);
    pump(&inner);
}

async fn run_download_inner(inner: &Arc<Inner>, handle: &DlHandle, cancel: &CancellationToken) -> Result<(), String> {
    let cancelled = || "Stopped".to_string();
    let mut networks = networks_to_start(inner, handle, cancel).await?;
    let asked: std::collections::HashSet<String> = networks.iter().map(|n| n.key.clone()).collect();
    let mut url = lock(handle).url.clone();
    if torrent_link(&url) {
        loop {
            let done = run_torrent(inner, handle, cancel, networks, &url).await;
            if done.as_ref().err().is_none_or(|why| why != ANEW) {
                return done;
            }
            networks = networks_to_start(inner, handle, cancel).await?;
        }
    }
    // This computer, or another on the user's own network, is reached the way the system knows,
    // not through each network's way to the internet.
    let near = url::Url::parse(&url).is_ok_and(|u| crate::net::inside(&u));
    let through = |networks: Vec<Arc<NetRt>>| if near { networks.into_iter().map(nearby).collect() } else { networks };
    networks = through(networks);
    // On a drive that isn't connected now: what is there of it stays as it is.
    {
        let dl = lock(handle);
        if let Some(folder) = dl.path.parent().filter(|folder| dl.downloaded() > 0 && !folder.exists()).map(Path::to_path_buf) {
            drop(dl);
            if std::fs::create_dir_all(&folder).is_err() {
                return Err(format!("The folder it is in isn't there: {}. Is its drive connected?", folder.display()));
            }
        }
    }
    // A video that was joined just before the app stopped only needs its name.
    {
        let (mark, part, path, total) = {
            let dl = lock(handle);
            (dl.validator.clone(), dl.part_path(), dl.path.clone(), dl.total)
        };
        if mark.as_deref() == Some(JOINED) && !path.as_os_str().is_empty() {
            let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
            let joined = {
                let mut name = path.as_os_str().to_owned();
                name.push(".bgjoin");
                PathBuf::from(name)
            };
            if total.is_some() && size(&joined) == total {
                // (It is finished: if it can't be moved now, it stays for the next try.)
                move_file(&joined, &part).map_err(|e| format!("Couldn't move the finished file into place: {e}"))?;
            }
            if total.is_some() && size(&part) == total {
                return place(inner, handle, &part, path);
            }
            // Neither is there whole: it is fetched again from the start.
            let _ = std::fs::remove_file(&joined);
            let _ = std::fs::remove_file(&part);
            let mut dl = lock(handle);
            dl.validator = None;
            dl.blocks.clear();
            dl.total = None;
            dl.block_size = 0;
        }
    }
    // What to call the file, when the link is a post's and not the file's own: (name, extension).
    let mut called: Option<(String, String)> = None;
    let prefs = lock(handle).choices.video.unwrap_or(*lock(&inner.video_prefs));
    let compatible = !prefs.av1;
    let mut post = None;
    if let Some(Named { link, name, post: from }) = named_link(&url) {
        post = from;
        let (stem, ext) = name.rsplit_once('.').map_or((name.clone(), String::new()), |(s, e)| (s.to_string(), e.to_string()));
        called = Some((stem, ext));
        url = link;
    } else if crate::social::site(&url).is_some() {
        let mut files = ask_post(&networks, cancel, &url, compatible).await?.into_iter();
        let first = files.next().expect("not empty");
        // A post with several pictures: this download is the first, and each of the others
        // joins the list as its own. Only when it is new, not each time it is resumed.
        if lock(handle).path.as_os_str().is_empty() {
            let id = lock(handle).id;
            add_rest(inner, id, &url, files);
            wake(inner);
        }
        called = Some((first.name, first.ext.to_string()));
        url = first.url;
    }

    let mut probed = None;
    let mut last_error = String::new();
    let mut answered = 0;
    let mut segments = Vec::new();
    let mut source = Source::Plain;
    let mut texts: Vec<crate::mux::Text> = Vec::new();
    if let Some(id) = crate::youtube::playlist_id(&url) {
        // A playlist: its videos take its place on the list.
        let mut videos = Err("There is no network to ask through".to_string());
        for network in &networks {
            videos = tokio::select! {
                _ = cancel.cancelled() => return Err(cancelled()),
                videos = crate::net::counted(&network.sent, crate::youtube::playlist(&network.client, &id)) => videos,
            };
            if videos.is_ok() {
                break;
            }
        }
        url = add_playlist(inner, handle, videos?)?;
        wake(inner);
    }
    if let Some(id) = crate::youtube::video_id(&url) {
        // A long list of videos is asked about bit by bit.
        crate::net::pace("youtube", Duration::from_secs(1)).await;
        // A video: every network asks YouTube for itself, since the addresses it hands out
        // only work from the address that asked.
        // What it has begun with, so that it goes on with the same streams while they are there.
        let begun = Some(lock(handle)).filter(|dl| dl.downloaded() > 0).and_then(|dl| dl.validator.clone());
        let mut asks: futures_util::stream::FuturesUnordered<_> = networks.iter().map(|n| async {
            log::debug!("YouTube {id}: asking over {}", n.id);
            let answer = crate::net::counted(&n.sent, crate::youtube::resolve(&n.client, &id, prefs, begun.as_deref())).await;
            if let Err(why) = &answer {
                log::warn!("YouTube {id}: nothing over {}: {why}", n.id);
            }
            (n.id.clone(), answer)
        }).collect();
        let mut until = tokio::time::Instant::now() + SILENT_AFTER;
        let mut answers: Vec<(String, crate::youtube::Video)> = Vec::new();
        last_error = "YouTube didn't answer".to_string();
        loop {
            let answer = tokio::select! {
                _ = cancel.cancelled() => return Err(cancelled()),
                answer = tokio::time::timeout_at(until, futures_util::StreamExt::next(&mut asks)) => answer,
            };
            match answer {
                Ok(Some((id, Ok(video)))) => {
                    // Once one network has its answer, a slow one doesn't hold it up for long.
                    until = until.min(tokio::time::Instant::now() + Duration::from_secs(3));
                    answers.push((id, video));
                }
                Ok(Some((_, Err(error)))) => last_error = error,
                Ok(None) | Err(_) => break,
            }
        }
        drop(asks);
        // Networks can be offered different streams. The ones this download has begun with go first.
        let chosen = answers.iter().position(|(_, video)| begun.as_ref() == Some(&video.mark(prefs))).unwrap_or(0);
        let video = answers.get(chosen).map(|(_, video)| video.clone()).ok_or_else(|| last_error.clone())?;
        // Only networks that were offered the very same streams can share the work.
        let (mut pictures, mut sounds) = (HashMap::new(), HashMap::new());
        for (id, own) in answers.into_iter().filter(|(_, own)| video.same_streams(own, prefs.audio_only)) {
            pictures.insert(id.clone(), own.video.url);
            sounds.insert(id, own.audio.url);
        }
        networks.retain(|n| pictures.contains_key(&n.id));
        // Its subtitles are small: they are fetched now and built into the file at the end.
        if let Some(network) = networks.first() {
            texts = tokio::select! {
                _ = cancel.cancelled() => return Err(cancelled()),
                texts = crate::net::counted(&network.sent, crate::youtube::fetch_captions(&network.client, &video)) => texts,
            };
        }
        let mut title = crate::probe::post_name(&video.channel, &video.title);
        if title.is_empty() {
            title = format!("YouTube video {}", video.id);
        }
        if prefs.audio_only {
            // Only the sound: one piece, wrapped as an M4A file at the end.
            probed = Some(crate::probe::Probe {
                html: false,
                final_url: url.clone(),
                total_bytes: Some(video.audio.bytes),
                splittable: true,
                file_name: crate::probe::sanitize_file_name(&format!("{title}.{}", prefs.sound.ext())),
                validator: Some(video.mark(prefs)),
            });
            segments = vec![Segment { start: 0, len: video.audio.bytes, from: 0, whole: video.audio.bytes, entire: false, urls: Mutex::new(sounds) }];
        } else {
            probed = Some(crate::probe::Probe {
                html: false,
                final_url: url.clone(),
                total_bytes: Some(video.video.bytes + video.audio.bytes),
                splittable: true,
                file_name: crate::probe::sanitize_file_name(&format!("{title}.mp4")),
                validator: Some(video.mark(prefs)),
            });
            segments = vec![
                Segment { start: 0, len: video.video.bytes, from: 0, whole: video.video.bytes, entire: false, urls: Mutex::new(pictures) },
                Segment { start: video.video.bytes, len: video.audio.bytes, from: 0, whole: video.audio.bytes, entire: false, urls: Mutex::new(sounds) },
            ];
        }
        source = Source::Youtube { id, prefs, video: Box::new(video) };
    }
    // A video in pieces: the link of its playlist (or of a page that `hls` reads), and what
    // the page it was on calls it.
    let mut playlist = (segments.is_empty() && crate::hls::reads(&url)).then(|| (url.clone(), None));
    let mut layout: Option<crate::hls::Layout> = None;
    if let Some((link, name)) = &playlist {
        // Vimeo has some videos as one plain file: that is then fetched like any other.
        if let Some((whole, stem)) = read_pieces(prefs, cancel, &networks, link, name.clone(), &mut probed, &mut segments, &mut layout, &mut source).await? {
            called = Some((stem, "mp4".to_string()));
            url = whole;
            playlist = None;
        }
    }
    // Ask through each network in turn until one reaches the server. A server that tells
    // every network it is too busy (429, 503) is left alone for a while and asked again,
    // with longer pauses each time, before the download is given up.
    let mut pauses = [5u64, 15, 30, 60].into_iter();
    // Whether a link that turned out to be a web page has been read for the video it names.
    let mut looked = called.is_some() || !segments.is_empty();
    let mut slips = 0;
    // A page came where there is part of a file already.
    let mut instead = false;
    // One that goes on is first looked for where it came from: a link can lead to another server
    // each time, whose copy doesn't look the same.
    let begun = {
        let dl = lock(handle);
        (dl.downloaded() > 0 && dl.splittable && dl.validator.is_some() && dl.final_url != dl.url && called.is_none() && segments.is_empty() && playlist.is_none()).then(|| (dl.final_url.clone(), dl.total, dl.validator.clone()))
    };
    if let Some((from, total, validator)) = begun {
        let answer = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            answer = tokio::time::timeout(SILENT_AFTER, crate::net::counted(&networks[0].sent, probe(&networks[0].client, &from))) => answer,
        };
        probed = answer.ok().and_then(Result::ok).filter(|found| found.splittable && found.total_bytes == total && found.validator == validator);
    }
    'ask: loop {
    let mut busy = false;
    for (index, network) in networks.iter().enumerate() {
        if probed.is_some() || playlist.is_some() {
            break;
        }
        let answer = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            _ = network.stop.cancelled() => continue,
            answer = tokio::time::timeout(SILENT_AFTER, crate::net::counted(&network.sent, probe(&network.client, &url))) => answer,
        };
        // A server that accepts the connection and then says nothing counts as unreachable.
        let Ok(answer) = answer else {
            last_error = "The server didn't answer".to_string();
            continue;
        };
        match answer {
            Ok(found) => {
                // A page where a file is known to be (a link that ran out, a sign-in page of the
                // Wi-Fi) must not take its place, also when nothing of the file is here yet. Another network may still get the file.
                let page = found.html && {
                    let dl = lock(handle);
                    let ext = dl.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                    // (A page that names its video was read for it the first time too.)
                    let may_be = ["mp4", "webm", "mov", "m4a", "mp3", "wav", "", "html", "htm", "xhtml", "php", "asp", "aspx", "jsp"].contains(&ext.as_str());
                    called.is_none() && !dl.path.as_os_str().is_empty() && !may_be && (dl.total != found.total_bytes || dl.validator != found.validator)
                };
                if page {
                    instead = true;
                    continue;
                }
                if found.html && !looked {
                    // A web page, not a file: if it names its video, that is what is wanted.
                    looked = true;
                    let page = tokio::select! {
                        _ = cancel.cancelled() => return Err(cancelled()),
                        page = tokio::time::timeout(SILENT_AFTER, crate::net::counted(&network.sent, crate::social::any_page(&network.client, &url))) => page,
                    };
                    match page {
                        Ok(Ok(Some(files))) => {
                            if let Some(first) = files.into_iter().next() {
                                if first.ext == "m3u8" {
                                    playlist = Some((first.url, Some(first.name)));
                                    continue 'ask;
                                }
                                called = Some((first.name, first.ext.to_string()));
                                url = first.url;
                                continue 'ask;
                            } else if crate::youtube::other_video_site(&url) {
                                return Err(NO_VIDEO_NAMED.to_string());
                            } else if crate::social::unread_site(&url) {
                                return Err(UNREAD_SITE.to_string());
                            }
                        }
                        // A video or social site's page that couldn't be read is not what was wanted
                        // from it: another network may get to read it, or it says why not.
                        failed @ (Err(_) | Ok(Err(_))) if crate::youtube::other_video_site(&url) || crate::social::unread_site(&url) => {
                            last_error = failed.ok().and_then(Result::err).unwrap_or_else(|| "The server didn't answer".to_string());
                            looked = false;
                            continue;
                        }
                        // Now it is a file: one of the two was a slip of the server's. It is asked
                        // again, until it says the same twice.
                        Ok(Ok(None)) => {
                            slips += 1;
                            if slips > 3 {
                                instead = true;
                                continue;
                            }
                            looked = false;
                            continue 'ask;
                        }
                        // Any other page that can't be read is saved as any link is.
                        _ => {}
                    }
                }
                // A link that leads to a playlist without its own name saying so.
                if crate::hls::is_playlist(&found.final_url) || found.file_name.to_ascii_lowercase().ends_with(".m3u8") {
                    playlist = Some((found.final_url, None));
                    continue 'ask;
                }
                // A page where a video should be (a link that ran out, a site that is busy) must not
                // be saved as the video, nor take the place of what is there of it. A "page" of
                // many megabytes is a file its server has the wrong name for.
                if found.html && found.total_bytes.is_none_or(|total| total < 5 << 20) {
                    let dl = lock(handle);
                    let video = dl.path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["mp4", "webm", "mov", "m4a", "mp3", "wav"].contains(&e.to_ascii_lowercase().as_str()));
                    let other = dl.downloaded() > 0 && (dl.total != found.total_bytes || dl.validator != found.validator);
                    if called.is_some() || (video && other) {
                        instead = true;
                        continue;
                    }
                }
                probed = Some(found);
                answered = index;
                break;
            }
            // The server's own answer is the same on every network, unless it is only busy
            // or (403) has shut out one address.
            // A picture of a post whose address has run out: the post gives a new one.
            Err(ProbeError::Status(status)) if matches!(status.as_u16(), 401 | 403 | 404 | 410) && post.is_some() => {
                let (link, item) = post.take().expect("just looked");
                url = ask_post(&networks, cancel, &link, compatible).await?.into_iter().nth(item).ok_or("The post doesn't have this file any more")?.url;
                continue 'ask;
            }
            Err(ProbeError::Status(status)) if status.is_client_error() && !matches!(status.as_u16(), 403 | 408 | 429) => {
                return Err(status_message(status))
            }
            Err(ProbeError::Status(status)) => {
                busy |= crate::net::busy(status);
                last_error = status_message(status)
            }
            Err(error) => last_error = error.to_string(),
        }
    }
    let Some(pause) = pauses.next().filter(|_| probed.is_none() && busy) else { break 'ask };
    tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled()),
        _ = tokio::time::sleep(Duration::from_secs(pause)) => {}
    }
    // Networks may have come or gone meanwhile.
    networks = through(networks_to_start(inner, handle, cancel).await?);
    }
    if instead && probed.is_none() && playlist.is_none() {
        return Err(PAGE_INSTEAD.to_string());
    }
    if let Some((link, name)) = playlist.filter(|_| probed.is_none()) {
        read_pieces(prefs, cancel, &networks, &link, name, &mut probed, &mut segments, &mut layout, &mut source).await?;
    }
    let mut probed = probed.ok_or(last_error)?;
    if probed.total_bytes.is_some_and(|total| total > MOST_BYTES) {
        return Err("The server gives a size no file has".to_string());
    }
    if let Some((stem, ext)) = called.as_ref().filter(|_| layout.is_none()) {
        probed.file_name = named(stem, &probed.file_name, ext);
    }

    // Other downloads' files, so two started together never pick the same name.
    // The list stays locked until this download has its name, or two could both take it.
    let others = |inner: &Inner| paths_taken(&lock(&inner.state), handle);
    // The disk is asked before the list is locked: a slow or sleeping drive must not hold up
    // the window, which reads the list on every frame.
    let (unnamed, old_part) = {
        let dl = lock(handle);
        (dl.path.as_os_str().is_empty(), dl.part_path())
    };
    // Another kind of file is wanted now than when it began (only the sound, say): that is
    // another file, with a name to match.
    let kind = |name: &str| name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase());
    let unnamed = unnamed || {
        let mut dl = lock(handle);
        let other = !segments.is_empty() && kind(&dl.path.to_string_lossy()) != kind(&probed.file_name);
        if other {
            let old = std::mem::take(&mut dl.path);
            dl.blocks.clear();
            drop(dl);
            remove_working_files(&old);
        }
        other
    };
    // (One of another length isn't the part these blocks are about.)
    let part_there = !unnamed && std::fs::metadata(&old_part).is_ok_and(|m| probed.total_bytes.is_none_or(|total| m.len() == total));
    let candidate = if unnamed {
        let link = lock(handle).url.clone();
        Some(unique_path(&folder_for(inner, &link, &probed.file_name), &probed.file_name, &others(inner)))
    } else {
        None
    };
    let (part, total, splittable, afresh) = {
        let mut naming = lock(&inner.state);
        // Something answered: the internet connection is up.
        naming.unreached = 0;
        let taken = paths_taken(&naming, handle);
        let mut dl = lock(handle);
        dl.put_back = 0;
        let same_file = !dl.blocks.is_empty()
            && dl.total == probed.total_bytes
            && dl.validator == probed.validator
            && dl.splittable == probed.splittable
            && part_there;
        if !same_file {
            // New, or the file changed on the server, or its part is gone: start over.
            let total = probed.total_bytes.unwrap_or(0);
            let plan = plan_download(total, probed.splittable, networks.len());
            if dl.path.as_os_str().is_empty() {
                // The name picked above stands unless another download took it in between.
                let lower = |p: &Path| p.to_string_lossy().to_lowercase();
                dl.path = match candidate {
                    Some(path) if !taken.iter().any(|t| lower(t) == lower(&path)) => path,
                    _ => unique_path(&folder_for(inner, &dl.url, &probed.file_name), &probed.file_name, &taken),
                };
                dl.file_name = dl.path.file_name().map_or(probed.file_name.clone(), |n| n.to_string_lossy().into_owned());
            }
            dl.total = probed.total_bytes;
            dl.splittable = probed.splittable;
            dl.validator = probed.validator.clone();
            dl.block_size = plan.block_size;
            dl.blocks = layout.as_ref().and_then(|l| plan_cut_blocks(total, &l.cuts(plan.block_size))).unwrap_or_else(|| plan_blocks(total, plan.block_size));
        }
        // A block that can't be resumed mid-way starts from its first byte.
        if !dl.splittable {
            for block in &mut dl.blocks {
                if block.status != BlockStatus::Completed {
                    retract_block(block, 0, None);
                }
            }
        }
        for block in &mut dl.blocks {
            if block.status == BlockStatus::Downloading {
                block.status = BlockStatus::Pending;
            }
        }
        dl.final_url = probed.final_url.clone();
        if dl.status != Status::Starting {
            return Err(cancelled());
        }
        dl.status = Status::Downloading;
        (dl.part_path(), dl.total, dl.splittable, !same_file)
    };
    if afresh {
        // Noted down before the part file is touched: a crash in the next moments would otherwise
        // leave one that no entry in the list knows about, or a list that takes the old progress
        // for what is in the new one.
        save_state(inner);
    }
    // A join that a crash cut short is of no use: it is made afresh from the pieces.
    let mut half_joined = part.with_extension("").into_os_string();
    half_joined.push(".bgjoin");
    let half_joined = PathBuf::from(half_joined);
    for left in crate::hls::leftovers(&half_joined) {
        let _ = std::fs::remove_file(left);
    }
    let _ = std::fs::remove_file(half_joined);

    if let Some(parent) = part.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't create the download folder: {e}"))?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&part)
        .map_err(|e| format!("Couldn't create the file: {e}"))?;
    #[cfg(windows)]
    crate::win::make_sparse(&file);
    if let Some(total) = total {
        // Sparse on every modern filesystem: takes no room until written.
        file.set_len(total).map_err(|e| format!("Couldn't make room for the file: {e}"))?;
    }

    // One request has to carry a file that can't be split: one network, one stream.
    if !splittable {
        // The one that reached the server, not just the first on the list.
        networks.swap(0, answered);
        networks.truncate(1);
    }
    let source = Arc::new(source);
    // For a post, the file's own address: the post's page must never be saved in its place.
    let original_url = if called.is_some() { url.clone() } else { lock(handle).url.clone() };
    let ctx = Arc::new(RunCtx {
        inner: inner.clone(),
        segments,
        dl: handle.clone(),
        file,
        url: original_url,
        stale: std::sync::atomic::AtomicBool::new(false),
        html: probed.html,
        renew: Default::default(),
        etag: probed.validator.clone().filter(|v| v.starts_with('"')),
        final_url: probed.final_url,
        splittable,
        work: Notify::new(),
        cancel: cancel.child_token(),
        started: Instant::now(),
        policy: SchedulerPolicy::default(),
    });

    let mut tasks = tokio::task::JoinSet::new();
    {
        let mut dl = lock(handle);
        dl.rt = Some(Rt {
            streams: Vec::new(),
            attempts: HashMap::new(),
            avoid: HashMap::new(),
            hedges_used: HashMap::new(),
            next_stream_id: 1,
            last_gain: Instant::now(),
            last_error: None,
            fatal: None,
            furthest: 0,
            in_vain: 0,
            hold_until: HashMap::new(),
        });
        // What was restored is on the disk already.
        dl.safe_blocks = Some(dl.blocks.clone());
        let waiting = dl.blocks.iter().filter(|b| b.status == BlockStatus::Pending).count();
        let each = starting_streams(waiting, networks.len(), START_STREAMS_PER_NETWORK);
        for index in 0..networks.len() {
            for _ in 0..each {
                spawn_stream(&ctx, &mut dl, &networks[index], &mut tasks);
            }
        }
    }

    let mut controller = ConcurrencyController::new(MAX_STREAMS_PER_NETWORK);
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut looked_at = Instant::now();
    let mut ticks = 0u64;
    let mut flushed_at = Instant::now();
    let mut flush_failed = false;
    // Networks on their way in, and until when one that couldn't help is not asked again.
    let mut joining = tokio::task::JoinSet::new();
    let mut later: HashMap<String, Instant> = HashMap::new();
    let mut asking = std::collections::HashSet::new();
    let mut renewing = tokio::task::JoinSet::new();
    if splittable {
        // One that was asked at the start and had nothing to offer. (One that was connected since
        // then wasn't asked: it joins in.)
        for other in networks_for(inner, handle).unwrap_or_default() {
            if asked.contains(&other.key) && !networks.iter().any(|n| n.key == other.key) {
                later.insert(other.key.clone(), Instant::now() + ASK_AGAIN);
            }
        }
    }
    let result = loop {
        tokio::select! {
            _ = cancel.cancelled() => break Err(cancelled()),
            _ = interval.tick() => {}
        }
        ticks += 1;
        // Networks come and go while it runs. One that is gone (or switched off) has let go of its
        // blocks already, with what they have: the others take them up. A new one joins in.
        if networks.iter().any(|n| n.stop.is_cancelled()) {
            let mut dl = lock(handle);
            for gone in networks.iter().filter(|n| n.stop.is_cancelled()) {
                let rt = dl.rt.as_mut().expect("set above");
                for stream in rt.streams.iter_mut().filter(|s| s.network_id == gone.id) {
                    stream.retiring = true;
                }
                rt.avoid.retain(|_, id| *id != gone.id);
            }
            networks.retain(|n| !n.stop.is_cancelled());
        }
        if networks.is_empty() {
            // With nothing else to go on with, one that couldn't help is asked again soon.
            let soon = Instant::now() + ASK_SOON;
            later.values_mut().for_each(|until| *until = (*until).min(soon));
        }
        for fresh in through(networks_for(inner, handle).unwrap_or_default()) {
            let known = networks.iter().any(|n| n.key == fresh.key) || asking.contains(&fresh.key) || later.get(&fresh.key).is_some_and(|until| Instant::now() < *until);
            // A file that can't be split has one network at a time.
            if known || fresh.over.load(Ordering::Relaxed) || (!splittable && !(networks.is_empty() && joining.is_empty())) {
                continue;
            }
            asking.insert(fresh.key.clone());
            let source = source.clone();
            joining.spawn(async move {
                let own = tokio::select! {
                    _ = fresh.stop.cancelled() => None,
                    own = crate::net::counted(&fresh.sent, addresses_for(source, fresh.client.clone())) => own,
                };
                (fresh, own)
            });
        }
        while let Some(Ok((fresh, own))) = joining.try_join_next() {
            asking.remove(&fresh.key);
            let Some(own) = own.filter(|_| !fresh.stop.is_cancelled()) else {
                later.insert(fresh.key.clone(), Instant::now() + ASK_AGAIN);
                continue;
            };
            later.remove(&fresh.key);
            for (segment, address) in ctx.segments.iter().zip(own) {
                lock(&segment.urls).insert(fresh.id.clone(), address);
            }
            let mut dl = lock(handle);
            let waiting = dl.blocks.iter().filter(|b| b.status == BlockStatus::Pending).count();
            let count = if splittable { starting_streams(waiting, 1, START_STREAMS_PER_NETWORK).max(1) } else { 1 };
            for _ in 0..count {
                spawn_stream(&ctx, &mut dl, &fresh, &mut tasks);
            }
            networks.push(fresh);
        }
        // Addresses run out after some hours: new ones are asked for, through the same network.
        for network in &networks {
            if lock(&ctx.renew).get_mut(&network.id).is_some_and(|r| {
                let start = r.wanted && !r.under_way;
                r.under_way |= start;
                start
            }) {
                let (source, network) = (source.clone(), network.clone());
                renewing.spawn(async move {
                    let own = tokio::select! {
                        _ = network.stop.cancelled() => None,
                        own = crate::net::counted(&network.sent, addresses_for(source, network.client.clone())) => own,
                    };
                    (network.id.clone(), own)
                });
            }
        }
        while let Some(Ok((id, own))) = renewing.try_join_next() {
            for (segment, address) in ctx.segments.iter().zip(own.into_iter().flatten()) {
                lock(&segment.urls).insert(id.clone(), address);
            }
            lock(&ctx.renew).insert(id, Renew { done: Some(Instant::now()), ..Default::default() });
        }
        // (Its finished tasks are cleared away, as networks can come and go many times.)
        while tasks.try_join_next().is_some() {}
        // Every one is at its data limit, and none that is connected has room.
        let spent = !networks.is_empty() && joining.is_empty() && networks.iter().all(|n| n.over.load(Ordering::Relaxed));
        // (Asked in this order, one that is being connected right now is seen by either.)
        let elsewhere = spent && room_elsewhere(inner, handle);
        let with_room: Vec<_> = if spent { networks_for(inner, handle).unwrap_or_default().into_iter().filter(|n| !n.over.load(Ordering::Relaxed)).collect() } else { Vec::new() };
        let room = !with_room.is_empty();
        // One that has only just come joins in on the next round.
        let no_help = with_room.iter().all(|n| later.contains_key(&n.key));
        {
            let mut dl = lock(handle);
            dl.waiting = networks.is_empty() || (elsewhere && !room);
            if dl.waiting {
                // Not the server's fault: the silence doesn't count against it.
                dl.speed = 0.0;
                let rt = dl.rt.as_mut().expect("set above");
                rt.last_gain = Instant::now();
                rt.last_error = None;
            }
        }
        if spent && !room && !elsewhere {
            break Err(ALL_AT_LIMIT.to_string());
        }
        if spent && splittable && room && no_help {
            break Err(THESE_AT_LIMIT.to_string());
        }
        if spent && !splittable {
            // A file in one piece moves to a network that has room left (a later round lets it in).
            let mut dl = lock(handle);
            for stream in &mut dl.rt.as_mut().expect("set above").streams {
                stream.retiring = true;
                stream.stop.cancel();
            }
            drop(dl);
            networks.clear();
            ctx.work.notify_waiters();
            continue;
        }
        // Every few seconds the file is flushed to the disk; progress noted before the flush is
        // then safe to save.
        if flushed_at.elapsed() >= Duration::from_secs(3) {
            let noted = lock(handle).blocks.clone();
            if let Ok(file) = ctx.file.try_clone() {
                match tokio::task::spawn_blocking(move || file.sync_data()).await {
                    Ok(Ok(())) => lock(handle).safe_blocks = Some(noted),
                    // The system says this only once, and what it couldn't write is lost.
                    Ok(Err(e)) => {
                        flush_failed = true;
                        break Err(format!("Couldn't write to the file: {e}"));
                    }
                    Err(_) => {}
                }
            }
            flushed_at = Instant::now();
        }
        let mut dl = lock(handle);
        if dl.blocks.iter().all(|b| b.status == BlockStatus::Completed) {
            break Ok(());
        }
        let gained = std::mem::take(&mut dl.tick_gained);
        // By the time that really passed: a slow disk can hold a round up.
        let passed = std::mem::replace(&mut looked_at, Instant::now()).elapsed().as_secs_f64().max(0.05);
        let instant = gained as f64 / passed;
        dl.speed = if dl.speed == 0.0 { instant } else { dl.speed * 0.75 + instant * 0.25 };
        let waiting = dl.blocks.iter().filter(|b| b.status == BlockStatus::Pending).count();
        let rt = dl.rt.as_mut().expect("set above");
        if let Some(fatal) = rt.fatal.take() {
            break Err(fatal);
        }
        // A server that asked for a wait is given that wait before the silence counts.
        // Only so much, though: one that keeps asking would otherwise never be given up on.
        let waiting_out = rt.hold_until.values().any(|until| Instant::now() < *until);
        let patience = patience(rt.last_error.as_deref(), !rt.hold_until.is_empty());
        let offline = rt.last_gain.elapsed() > Duration::from_secs(5) && rt.last_error.as_deref().is_some_and(crate::probe::offline);
        if rt.last_gain.elapsed() >= patience && !(waiting_out && rt.last_gain.elapsed() < patience + RETRY_AFTER_MAX) {
            if let Some(error) = rt.last_error.take() {
                break Err(if error.starts_with(char::is_lowercase) { format!("The download stopped: {error}") } else { error });
            }
        }
        dl.waiting |= offline;
        let rt = dl.rt.as_mut().expect("set above");
        for stream in &mut rt.streams {
            let instant = std::mem::take(&mut stream.tick_bytes) as f64 / passed;
            stream.speed = stream.speed * 0.7 + instant * 0.3;
        }
        // Stream counts are looked at once a second: long enough for a request to be answered.
        if splittable && ticks % 4 == 0 {
            let idle = rt.streams.iter().filter(|s| s.idle).count();
            let snapshots: Vec<NetworkSnapshot> = networks
                .iter()
                .map(|network| {
                    let mine = || rt.streams.iter().filter(|s| s.network_id == network.id && !s.retiring);
                    NetworkSnapshot {
                        id: network.id.clone(),
                        streams: mine().count(),
                        answered: mine().filter(|s| s.answered).count(),
                        refused: mine().filter(|s| s.refused).count(),
                        // Being served means bytes are arriving now, not that some arrived a minute ago.
                        served: mine().filter(|s| !s.refused && s.speed > 1024.0).count(),
                    }
                })
                .collect();
            let actions = controller.tick(ctx.started.elapsed().as_millis() as u64, &snapshots, waiting.saturating_sub(idle));
            for action in actions {
                match action {
                    Action::Add { network_id, count } => {
                        if let Some(index) = networks.iter().position(|n| n.id == network_id) {
                            for _ in 0..count {
                                spawn_stream(&ctx, &mut dl, &networks[index], &mut tasks);
                            }
                        }
                    }
                    Action::Retire { network_id, count } => {
                        // The refused ones go first: they are the ones the server turned away.
                        let rt = dl.rt.as_mut().expect("set above");
                        let mut mine: Vec<&mut StreamRt> =
                            rt.streams.iter_mut().filter(|s| s.network_id == network_id && !s.retiring).collect();
                        mine.sort_by_key(|s| !s.refused);
                        for stream in mine.into_iter().take(count) {
                            stream.retiring = true;
                        }
                    }
                }
            }
            for stream in &mut dl.rt.as_mut().expect("set above").streams {
                stream.refused = false;
            }
        }
        drop(dl);
        ctx.work.notify_waiters();
    };

    // Every stream stops writing before the file is touched again.
    ctx.cancel.cancel();
    ctx.work.notify_waiters();
    while tasks.join_next().await.is_some() {}
    let flushed = ctx.file.sync_all();
    if flush_failed || flushed.is_err() {
        // Only what was on the disk before that counts as there.
        let mut dl = lock(handle);
        if let Some(safe) = dl.safe_blocks.take().filter(|safe| safe.len() == dl.blocks.len()) {
            dl.blocks = safe;
            for block in &mut dl.blocks {
                if block.status == BlockStatus::Downloading {
                    block.status = BlockStatus::Pending;
                }
            }
        }
    }
    result?;
    flushed.map_err(|e| format!("Couldn't write to the file: {e}"))?;

    let (part, path, total, downloaded) = {
        let dl = lock(handle);
        (dl.part_path(), dl.path.clone(), dl.total, dl.downloaded())
    };
    if !ctx.segments.is_empty() {
        // A video: its picture and sound, downloaded one after the other into the part file,
        // are joined into the file that plays. That takes the part's place.
        let joined = {
            let mut name = path.as_os_str().to_owned();
            name.push(".bgjoin");
            PathBuf::from(name)
        };
        let source = ctx.file.try_clone().map_err(|e| format!("Couldn't read the downloaded video: {e}"))?;
        let parts: Vec<(u64, u64)> = ctx.segments.iter().map(|s| (s.start, s.len)).collect();
        let target = joined.clone();
        // Sound asked for as an MP3 or WAV is decoded for it; everything else is joined as it is.
        let sound = path.extension().map(|e| e.to_ascii_lowercase()).filter(|_| parts.len() == 1);
        let made = tokio::task::spawn_blocking(move || match (layout, sound.as_ref().and_then(|e| e.to_str())) {
            // A stream's pieces are put together first; its sound is converted there too.
            (Some(layout), _) => crate::hls::join(&source, &layout, &target),
            (None, Some("mp3")) => crate::audio::to_mp3(source, &target),
            (None, Some("wav")) => crate::audio::to_wav(source, &target),
            (None, _) => crate::mux::join(&source, &parts, &texts, &target),
        }).await.map_err(|_| "Joining the video stopped unexpectedly".to_string());
        if let Err(error) = made.and_then(|r| r) {
            let _ = std::fs::remove_file(&joined);
            return Err(error);
        }
        if lock(handle).removed.is_some() {
            // Cancelled meanwhile: it doesn't turn up in the folder after all.
            let _ = std::fs::remove_file(&joined);
            return Err(cancelled());
        }
        die("made");
        // Noted down before the joined file takes the part's place: after a crash from here on,
        // the next start finds a finished video waiting to be named, not pieces to join again.
        let size = std::fs::metadata(&joined).map(|m| m.len()).map_err(|e| format!("Couldn't read the finished video: {e}"))?;
        {
            let mut dl = lock(handle);
            dl.validator = Some(JOINED.to_string());
            dl.total = Some(size);
            dl.splittable = false;
            dl.block_size = size;
            dl.blocks = vec![Block { index: 0, start: 0, end: Some(size.saturating_sub(1)), status: BlockStatus::Completed, downloaded: size, by_network: dl.blocks.iter().flat_map(|b| b.by_network.iter()).fold(Default::default(), |mut all: std::collections::BTreeMap<String, u64>, (k, v)| { *all.entry(k.clone()).or_default() += v; all }) }];
            dl.safe_blocks = None;
            // The pieces were bigger than the joined file by a little: the shares are scaled to fit.
            let had: u64 = dl.blocks[0].by_network.values().sum();
            if had > 0 && had != size {
                let mut left = size;
                let last = dl.blocks[0].by_network.len();
                for (i, bytes) in dl.blocks[0].by_network.values_mut().enumerate() {
                    *bytes = if i + 1 == last { left } else { (*bytes as u128 * size as u128 / had as u128) as u64 };
                    left = left.saturating_sub(*bytes);
                }
            }
        }
        save_state(inner);
        die("noted");
        if lock(handle).removed.is_some() {
            return Err(cancelled());
        }
        // Closed first: some Windows drives won't put a file in the place of an open one.
        drop(ctx);
        move_file(&joined, &part).map_err(|e| format!("Couldn't move the finished file into place: {e}"))?;
        die("moved");
        return place(inner, handle, &part, path);
    }
    if total.is_none() {
        // Its size is whatever arrived.
        ctx.file.set_len(downloaded).map_err(|e| format!("Couldn't finish the file: {e}"))?;
        lock(handle).total = Some(downloaded);
        // Noted down now: without its size, a crash right after would download it all again.
        save_state(inner);
    }
    place(inner, handle, &part, path)
}

/// Reads the playlist of a video in pieces and fills in what is to be fetched: every network
/// asks for itself, since the addresses can be tied to the one that asked, and all of them share
/// the pieces out. Gives back the address and name of a video that is one plain file after all.
#[allow(clippy::too_many_arguments)]
async fn read_pieces(prefs: crate::youtube::VideoPrefs, cancel: &CancellationToken, networks: &[Arc<NetRt>], link: &str, name: Option<String>, probed: &mut Option<crate::probe::Probe>, segments: &mut Vec<Segment>, layout: &mut Option<crate::hls::Layout>, source: &mut Source) -> Result<Option<(String, String)>, String> {
    use crate::hls::{Found, Layout};
    let mut asks: futures_util::stream::FuturesUnordered<_> = networks.iter().enumerate().map(|(i, n)| async move { (i, crate::net::counted(&n.sent, crate::hls::open(&n.client, link, prefs)).await) }).collect();
    let mut best: Option<crate::hls::Stream> = None;
    let mut why = None;
    let mut told: Vec<Option<crate::hls::Stream>> = networks.iter().map(|_| None).collect();
    let mut until = tokio::time::Instant::now() + SILENT_AFTER * 2;
    loop {
        let answer = tokio::select! {
            _ = cancel.cancelled() => return Err("Stopped".to_string()),
            answer = tokio::time::timeout_at(until, futures_util::StreamExt::next(&mut asks)) => answer,
        };
        let Ok(Some((index, answer))) = answer else { break };
        // Once one network has its answer, a slow one doesn't hold the others up for long.
        let grace = Duration::from_secs(if answer.is_ok() { 3 } else { 8 });
        until = until.min(tokio::time::Instant::now() + grace);
        match answer {
            Ok(Found::Whole(url, name)) => return Ok(Some((url, name))),
            Ok(Found::Pieces(stream)) => {
                // A site can offer networks different sizes: the sharpest is the one to get.
                if best.as_ref().is_none_or(|b| stream.sharp > b.sharp) {
                    best = Some(stream.clone());
                }
                told[index] = Some(stream);
            }
            // The first to say no is the site itself; a network that fails takes longer.
            Err(error) => {
                why.get_or_insert(error);
            }
        }
    }
    drop(asks);
    let best = best.ok_or_else(|| why.unwrap_or_else(|| "The server didn't answer".to_string()))?;
    // A network that got no answer, or another cut of the video, tries the addresses of the best one.
    let told: Vec<(reqwest::Client, crate::hls::Stream)> = networks.iter().zip(told).map(|(n, s)| (n.client.clone(), s.filter(|s| s.same(&best)).unwrap_or_else(|| best.clone()))).collect();
    let sizes = tokio::select! {
        _ = cancel.cancelled() => return Err("Stopped".to_string()),
        sizes = crate::hls::measure(&told) => sizes?,
    };
    let laid = Layout::new(&told[0].1, &sizes, prefs)?;
    *segments = laid
        .stretches
        .iter()
        .map(|s| Segment { start: s.start, len: s.len, from: s.from, whole: s.whole, entire: s.entire, urls: Mutex::new(networks.iter().zip(&told).map(|(n, (_, stream))| (n.id.clone(), stream.groups[s.piece.0][s.piece.1].url.clone())).collect()) })
        .collect();
    *source = Source::Pieces { link: link.to_string(), prefs, best: best.clone(), pieces: laid.stretches.iter().map(|s| s.piece).collect() };
    let stem: String = name.unwrap_or(best.name).chars().take(140).collect();
    *probed = Some(crate::probe::Probe {
        html: false,
        final_url: link.to_string(),
        total_bytes: Some(laid.total),
        splittable: true,
        file_name: crate::probe::sanitize_file_name(&format!("{stem}.{}", laid.extension())),
        validator: Some(laid.mark()),
    });
    *layout = Some(laid);
    Ok(None)
}

/// The mark, kept where a server's validator goes, of a video whose pieces are already joined.
const JOINED: &str = "bg:joined";

/// A test hook: with BG_DIE set to `at`, the app stops dead here, as in a crash, so what the
/// next start makes of the half-done work can be checked.
fn die(at: &str) {
    if crate::net::dev_text("BG_DIE").is_some_and(|v| v == at) {
        std::process::abort();
    }
}

/// Marks a file as downloaded from the internet, as browsers do. macOS and Windows then check a
/// program before it runs for the first time, and warn about one they don't know.
fn mark_from_internet(path: &Path) {
    if !path.exists() {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mark = format!("0081;{now:x};BandwidthGoblin;");
        if let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) {
            // SAFETY: both names end in a zero, and `mark` is `mark.len()` bytes long.
            unsafe { libc::setxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), mark.as_ptr().cast(), mark.len(), 0, 0) };
        }
    }
    #[cfg(windows)]
    {
        let mut mark = path.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        let _ = std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

/// Renames a file. On Windows a virus scanner often holds a fresh file for a moment, which
/// refuses the move: it is tried again for two seconds before that counts as a failure.
pub fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..if cfg!(windows) { 20 } else { 0 } {
        match std::fs::rename(from, to) {
            // Access denied, or in use by another program.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
    std::fs::rename(from, to)
}

/// Gives the finished part its real name.
fn place(inner: &Arc<Inner>, handle: &DlHandle, part: &Path, path: PathBuf) -> Result<(), String> {
    mark_from_internet(part);
    let others = |inner: &Inner| paths_taken(&lock(&inner.state), handle);
    // Someone may have made a file of this name while it downloaded.
    let path = if path.exists() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("download").to_string();
        // Not a name another download on the list still points to, even if that file has gone.
        let fresh = unique_path(path.parent().unwrap_or(Path::new(".")), &name, &others(inner));
        let before = {
            let mut dl = lock(handle);
            let new = fresh.file_name().and_then(|n| n.to_str()).unwrap_or(&name).to_string();
            (std::mem::replace(&mut dl.path, fresh.clone()), std::mem::replace(&mut dl.file_name, new))
        };
        // The part takes the new name first and that is noted down before the last move: after
        // a crash in between, the list points at this part, not at the other file of the old name.
        let moved = part_path(&fresh);
        if let Err(e) = move_file(part, &moved) {
            // The part still has the old name, and that is where the next try looks.
            let mut dl = lock(handle);
            (dl.path, dl.file_name) = before;
            return Err(format!("Couldn't move the finished file into place: {e}"));
        }
        save_state(inner);
        return move_file(&moved, &fresh).map_err(|e| format!("Couldn't move the finished file into place: {e}"));
    } else {
        path
    };
    move_file(part, &path).map_err(|e| format!("Couldn't move the finished file into place: {e}"))
}

/// Whether a link is a torrent: a magnet link, or a .torrent file (on the web or on this computer).
/// The link for a torrent file on this computer, as [`Engine::add`] takes it; `None` if the
/// file isn't a torrent.
pub fn torrent_file_link(path: &Path) -> Option<String> {
    let torrent = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("torrent"));
    let link = url::Url::from_file_path(path).ok().filter(|_| torrent).map(String::from)?;
    trust_torrent_file(&link);
    Some(link)
}

/// The torrent files the user picked, dropped or opened since the app started.
static PICKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Says that the user chose this torrent file, so it may be read from another computer too
/// (`\\nas\films\x.torrent`). A link pasted or sent by a page never makes the app go there.
pub fn trust_torrent_file(link: &str) {
    let mut picked = lock(&PICKED);
    if let Some(link) = url::Url::parse(link).ok().map(String::from).filter(|link| !picked.contains(link)) {
        picked.push(link);
    }
}

/// Whether the torrent file a link points to on this computer was made or changed after
/// `added_at` (seconds since 1970): it then isn't the one that was added.
pub fn torrent_file_newer(url: &str, added_at: u64) -> bool {
    if !url.starts_with("file:") || !torrent_link(url) {
        return false;
    }
    let changed = url::Url::parse(url).ok().and_then(|u| u.to_file_path().ok()).and_then(|path| std::fs::metadata(path).ok()?.modified().ok());
    changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).is_some_and(|at| at.as_secs() > added_at)
}

pub fn torrent_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("magnet:") || lower.split(['?', '#']).next().is_some_and(|path| path.ends_with(".torrent"))
}

/// Why a torrent ends that is to begin again at once.
const ANEW: &str = "It starts anew";

/// Opens the doors of the networks torrents use now, and closes those that aren't needed.
async fn keep_doors(inner: Arc<Inner>) {
    let mut open: HashMap<String, crate::doors::Slot> = HashMap::new();
    let mut later: HashMap<String, Instant> = HashMap::new();
    loop {
        tokio::select! {
            _ = inner.shutdown.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
        let wanted = inner.reachable.load(Ordering::Relaxed) && inner.doors.wanted();
        let mut now = if wanted { networks_in_use(&inner).unwrap_or_default() } else { Vec::new() };
        now.retain(|n| n.id != DEFAULT_WAY && !n.over.load(Ordering::Relaxed) && !n.stop.is_cancelled() && inner.doors.used(&n.id));
        open.retain(|key, slot| {
            let stays = now.iter().any(|n| n.key == *key);
            if !stays {
                *lock(slot) = None;
            }
            stays
        });
        for network in now {
            if open.contains_key(&network.key) || later.get(&network.key).is_some_and(|until| Instant::now() < *until) {
                continue;
            }
            let way = way_through(&network);
            match inner.doors.open(&way.route, &way.client).await {
                Ok(door) => {
                    *lock(&network.door) = Some(door);
                    open.insert(network.key.clone(), network.door.clone());
                }
                Err(e) => {
                    eprintln!("door on {}: {e}", network.id);
                    later.insert(network.key.clone(), Instant::now() + ASK_AGAIN);
                }
            }
        }
        // A torrent engine that takes connections listens, if only on this computer: not for longer
        // than something uses it.
        let idle: Vec<_> = {
            let mut sessions = inner.torrents.lock().await;
            let idle: Vec<String> = sessions.iter().filter(|(_, (session, relay))| session.listen_addr().is_some() && Arc::strong_count(relay) == 1).map(|(key, _)| key.clone()).collect();
            idle.into_iter().filter_map(|key| sessions.remove(&key)).collect()
        };
        for (session, _) in idle {
            session.stop().await;
        }
    }
    open.values().for_each(|slot| *lock(slot) = None);
}

/// Tells the relay a torrent's peer list is gone, however its run ends.
struct OwnPort(Arc<crate::relay::Relay>, u16);
impl Drop for OwnPort {
    fn drop(&mut self) {
        self.0.allow_own(self.1, false);
    }
}

/// Downloads a torrent with the librqbit engine. As Plexo does with its torrent library: every
/// peer connection is pinned to one of the networks in use (through `relay`), and nothing is
/// announced on the local network. Peers are looked for through each of the networks (see
/// `trackers`). It stops when it is done, unless finished torrents are to be shared.
async fn run_torrent(inner: &Arc<Inner>, handle: &DlHandle, cancel: &CancellationToken, mut networks: Vec<Arc<NetRt>>, url: &str) -> Result<(), String> {
    use librqbit::{storage::StorageFactoryExt, AddTorrent, AddTorrentOptions, ConnectionOptions, Session, SessionOptions};
    let cancelled = || "Stopped".to_string();
    // One that has its place already stays there, whatever folder new downloads go to by now.
    let placed = {
        let dl = lock(handle);
        dl.path.parent().filter(|_| dl.path.file_name().is_some_and(|n| n.to_string_lossy() == dl.file_name)).map(Path::to_path_buf)
    };
    let fresh = placed.is_none();
    let (chosen, sorted) = chosen_dir(inner);
    let dir = placed.unwrap_or_else(|| chosen.clone());
    // Those that keep to networks of their own have a relay of their own too. (Not a folder: the same
    // torrent added twice is only noticed within one engine. Each says itself where its files go.)
    let reachable = inner.reachable.load(Ordering::Relaxed);
    let key = format!("{reachable}{:?}", lock(handle).choices.networks);
    let nowhere = inner.config.data_dir.clone();
    let (session, relay) = {
        let mut sessions = inner.torrents.lock().await;
        match sessions.get(&key) {
            Some(pair) => pair.clone(),
            None => {
                let relay = Arc::new(crate::relay::Relay::start(inner.limit.clone()).await.map_err(|e| format!("The torrent engine couldn't start: {e}"))?);
                let options = SessionOptions {
                    // Peers are looked for by `trackers`, over every network.
                    dht: None,
                    connect: Some(ConnectionOptions { proxy_url: Some(format!("socks5://127.0.0.1:{}", relay.port)), enable_tcp: true, peer_opts: None }),
                    persistence: None,
                    fastresume: false,
                    disable_local_service_discovery: true,
                    // Only from this computer: those from outside come through a door of ours.
                    listen: reachable.then(|| librqbit::ListenerOptions { listen_addr: (std::net::Ipv4Addr::LOCALHOST, 0).into(), ipv4_only: true, ..Default::default() }),
                    client_name_and_version: Some("BandwidthGoblin".to_string()),
                    ..Default::default()
                };
                let session = Session::new_with_opts(nowhere.clone(), options).await.map_err(|e| format!("The torrent engine couldn't start: {e:#}"))?;
                sessions.insert(key, (session.clone(), relay.clone()));
                (session, relay)
            }
        }
    };
    // Peers are found and reached through the networks in use now.
    let ways: Vec<crate::trackers::Way> = networks.iter().map(|n| way_through(n)).collect();
    relay.set_routes(ways.iter().map(|way| way.route.clone()).collect());
    let client = networks[0].client.clone();
    let lower = url.to_ascii_lowercase();
    // Kept from the first time: the file it came from may be gone.
    let kept = kept_torrent(&inner.config.data_dir, lock(handle).id);
    // (Only for one that began: a list that was lost starts its numbers again.)
    let began = !lock(handle).path.as_os_str().is_empty();
    let again = if began && !lower.starts_with("magnet:") { tokio::fs::read(&kept).await.ok().filter(|bytes| crate::trackers::describe_file(bytes).is_some()) } else { None };
    let keep = again.is_none();
    let file: Option<Vec<u8>> = if lower.starts_with("magnet:") {
        None
    } else if again.is_some() {
        again
    } else if lower.starts_with("file:") {
        // (One with a host is on another computer, which Windows would sign in to.)
        // Unless the user chose the file there.
        let path = url::Url::parse(url).ok().filter(|u| u.host_str().is_none_or(|h| h.is_empty() || h == "localhost") || lock(&PICKED).iter().any(|link| link == u.as_str())).and_then(|u| u.to_file_path().ok()).ok_or("That torrent file's place couldn't be read")?;
        Some(tokio::fs::read(&path).await.map_err(|e| format!("The torrent file couldn't be opened: {e}"))?)
    } else {
        let failed = |e: reqwest::Error| format!("The torrent file couldn't be fetched: {}", describe(&e));
        let fetched = async {
            let mut response = client.get(url).timeout(Duration::from_secs(60)).send().await.map_err(failed)?;
            if !response.status().is_success() {
                return Err(format!("The torrent file couldn't be fetched: {}", status_message(response.status())));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(failed)? {
                networks[0].sent.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                bytes.extend_from_slice(&chunk);
                if bytes.len() > MOST_TORRENT_FILE {
                    return Err("That file is too big to be a torrent file".to_string());
                }
            }
            Ok(bytes)
        };
        Some(tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            fetched = fetched => fetched?,
        })
    };
    let unreadable = || "That isn't a torrent file this app can read".to_string();
    let described = match &file {
        Some(bytes) => crate::trackers::describe_file(bytes).ok_or_else(unreadable)?,
        None => crate::trackers::describe_magnet(url),
    };
    let search = crate::trackers::PeerSearch::start(ways, described, inner.dht_nodes.clone()).await.map_err(|e| format!("The torrent engine couldn't start: {e}"))?;
    relay.allow_own(search.port, true);
    let _own_port = OwnPort(relay.clone(), search.port);
    // The library is told of one tracker only: the search's own.
    let source = match &file {
        Some(bytes) => AddTorrent::from_bytes(crate::trackers::file_with(bytes, &search.link).ok_or_else(unreadable)?),
        None => AddTorrent::from_url(crate::trackers::magnet_with(url, &search.link)),
    };
    // Finding a magnet link's details can take a while, or forever when nobody has the torrent.
    let mut applied = lock(handle).chosen.clone();
    // What is in it comes first, before anything is written: that decides where it goes.
    let mut begun = Instant::now();
    let listing = session.add_torrent(source, Some(AddTorrentOptions { list_only: true, ..Default::default() }));
    tokio::pin!(listing);
    let listed = loop {
        tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled()),
            listed = &mut listing => break listed.map_err(|e| format!("The torrent couldn't be started: {}", torrent_trouble(&format!("{e:#}"))))?,
            _ = tokio::time::sleep(Duration::from_millis(500)) => { follow_networks(inner, handle, &mut networks, &relay, &search); }
        }
        // It would keep others from their turn for ever. (Time without any network doesn't count.)
        if lock(handle).waiting {
            begun = Instant::now();
        }
        unanswered(inner, handle, begun.elapsed() > UNANSWERED_AFTER);
        if begun.elapsed() > NOBODY_AFTER {
            return Err("Nobody seems to have this torrent right now. Try it again later".to_string());
        }
    };
    let librqbit::AddTorrentResponse::ListOnly(listed) = listed else { return Err("The torrent couldn't be started".to_string()) };
    // The library lets a name through that climbs out of the folder ("..", hidden behind a mark
    // that is dropped later) or, on Windows, names another drive. Nothing of such a torrent is written.
    // (Under Windows' rules each part of a name is made to fit first, so none can be a way out.)
    let theirs: Vec<String> = listed.info.iter_file_details().map(|f| f.filename.to_pathbuf().to_string_lossy().into_owned()).collect();
    let names = if crate::names::windows() { crate::names::on_windows(listed.info.iter_file_details().map(|f| f.filename.iter_components().map(|c| c.into_owned()).collect())) } else { theirs };
    // A file that is called .bgpart in the torrent itself would be taken for its neighbour's part.
    let names: Vec<String> = names.into_iter().map(|name| if name.to_lowercase().ends_with(PART_SUFFIX) { name + "_" } else { name }).collect();
    let climbs = listed.info.iter_file_details().any(|f| f.filename.iter_components().any(|c| matches!(c.trim(), "." | "..")));
    if climbs || !names.iter().all(|name| stays_inside(Path::new(name))) {
        return Err("This torrent isn't safe: it has files that would go outside its folder".to_string());
    }
    if let Some(bytes) = file.as_ref().filter(|_| keep) {
        let _ = keep_torrent(&kept, bytes);
    }
    let inside: Vec<(String, u64, u64)> = names.iter().zip(listed.info.iter_file_details()).map(|(name, f)| (name.clone(), f.len, 0)).collect();
    let count = inside.len();
    // Which of the sorted folders it goes into is known only now.
    let home = if fresh && sorted { crate::folders::for_torrent(&chosen, &inside) } else { dir.clone() };
    // The disk is asked before the list is locked, as for any other file.
    let place_for = |taken: &[PathBuf]| match &inside[..] {
        // Never over something that is there already, whoever's it is.
        [(name, ..)] => {
            let top = Path::new(name).iter().next().map_or_else(|| home.join("Torrent"), |first| home.join(first));
            let free = top.symlink_metadata().is_err() && !part_path(&top).exists() && unique_folder(&home, &top.file_name().unwrap_or_default().to_string_lossy(), 0, taken) == top;
            if free { top } else { unique_folder(&home, &Path::new(name).file_stem().unwrap_or_default().to_string_lossy(), 1, taken) }
        }
        _ => {
            let name = listed.output_folder.strip_prefix(&nowhere).ok().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).unwrap_or("Torrent");
            unique_folder(&home, &crate::probe::sanitize_file_name(name), 0, taken)
        }
    };
    let folder = loop {
        let place = fresh.then(|| {
            let taken = paths_taken(&lock(&inner.state), handle);
            place_for(&taken)
        });
        // The list stays locked until this torrent has its place, or two could both take it.
        let state = lock(&inner.state);
        let lower = |p: &Path| p.to_string_lossy().to_lowercase();
        if place.as_ref().is_some_and(|place| paths_taken(&state, handle).iter().any(|t| lower(t) == lower(place))) {
            continue;
        }
        let mut dl = lock(handle);
        if let Some(place) = place {
            dl.path = match &inside[..] {
                // A single file goes into the download folder, or into a folder of its own there.
                [(name, ..)] if home.join(name).starts_with(&place) => home.join(name),
                [(name, ..)] => place.join(name),
                _ => place.clone(),
            };
            dl.file_name = dl.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            dl.place = Some(place);
        }
        if dl.files.len() != inside.len() {
            dl.files = inside.clone();
        }
        break torrent_folder(&dl.path, &dl.files);
    };
    // A magnet link can say which files it is about: those are then the ones ticked.
    if let Some(only) = listed.only_files.filter(|only| fresh && applied.is_none() && only.len() < count) {
        applied = Some(only);
        lock(handle).chosen = applied.clone();
    }
    save_state(inner);
    // One begun before unfinished files had a name of their own gets it now. (Only where all of the
    // place is the torrent's: else the file could be the user's. One that wasn't wanted is shorter.)
    let ours = lock(handle).place.is_none();
    if !fresh && !ours {
        for (name, size, _) in lock(handle).files.iter().filter(|(_, size, had)| had < size) {
            let file = folder.join(name);
            let part = crate::names::unfinished(&file);
            if !part.exists() && std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= *size) {
                let _ = std::fs::rename(&file, part);
            }
        }
    }
    let whole = crate::trackers::file_with(&listed.torrent_bytes, &search.link).ok_or_else(unreadable)?;
    let options = AddTorrentOptions {
        overwrite: true,
        only_files: applied.clone(),
        output_folder: Some(folder.to_string_lossy().into_owned()),
        initial_peers: Some(listed.seen_peers),
        storage_factory: Some(crate::names::Named { folder: folder.clone(), names: Arc::new(names), ours }.boxed()),
        ..Default::default()
    };
    let added = tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled()),
        added = session.add_torrent(AddTorrent::from_bytes(whole), Some(options)) => added.map_err(|e| format!("The torrent couldn't be started: {}", torrent_trouble(&format!("{e:#}"))))?,
    };
    // Two entries on one torrent would stop each other's when either is paused or removed.
    if matches!(added, librqbit::AddTorrentResponse::AlreadyManaged(..)) {
        if fresh {
            let mut dl = lock(handle);
            (dl.path, dl.place, dl.files) = (PathBuf::new(), None, Vec::new());
        }
        return Err("This torrent is on the list already".to_string());
    }
    let torrent = added.into_handle().ok_or("The torrent couldn't be started")?;
    if torrent.with_metadata(|m| m.info.info().private).unwrap_or(false) {
        search.set_private();
    }
    let _hosting = session.listen_addr().filter(|_| reachable).map(|at| inner.doors.host(torrent.info_hash().0, at.port(), relay.clone()));
    let sent_before = lock(handle).uploaded;
    // What came from peers now, beyond what was on the disk already.
    let mut fetched = 0;
    // What it fetched and sent before the library was last stopped and started: that counts anew.
    let (mut earlier, mut sent) = ((0, 0), 0);
    let first = networks[0].id.clone();
    let mut last: Option<(u64, Instant)> = None;
    let mut seen = relay.carried();
    let mut heard: (u64, Instant) = (seen.values().sum(), Instant::now());
    // When data last came; `heard` also starts anew each time everyone is asked again.
    let mut fed = Instant::now();
    // What each network brought, carried over from an earlier run when it still adds up.
    let mut by: std::collections::BTreeMap<String, u64> = lock(handle).blocks.first().map(|b| b.by_network.clone()).unwrap_or_default();
    let mut names: Vec<(String, u64)> = Vec::new();
    let mut marked = std::collections::HashSet::new();
    loop {
        let waited = networks.is_empty();
        // (Asked first: one that is being connected right now is then seen by either.)
        let elsewhere = room_elsewhere(inner, handle);
        follow_networks(inner, handle, &mut networks, &relay, &search);
        // Less than one piece of a file in all that time is only talk.
        let come: u64 = relay.carried().values().sum();
        if come >= heard.0 + 16 * 1024 {
            heard = (come, Instant::now());
            fed = Instant::now();
        }
        if waited || matches!(torrent.stats().state, librqbit::TorrentStatsState::Initializing { .. }) {
            fed = Instant::now();
        }
        unanswered(inner, handle, fed.elapsed() > UNANSWERED_AFTER);
        let quiet = heard.1.elapsed() > QUIET_FOR && !matches!(torrent.stats().state, librqbit::TorrentStatsState::Initializing { .. });
        if (waited || quiet) && !networks.is_empty() {
            heard.1 = Instant::now();
            // The library puts off people it lost for longer and longer. Stopped and started, it
            // turns to all of them again at once.
            if session.pause(&torrent).await.is_ok() {
                earlier = (fetched, sent);
                if let Err(e) = session.unpause(&torrent).await {
                    eprintln!("torrent: {e:#}");
                }
            }
        }
        if !networks.is_empty() && networks.iter().all(|n| n.over.load(Ordering::Relaxed)) && !elsewhere {
            let _ = session.delete(torrent.id().into(), false).await;
            return Err(ALL_AT_LIMIT.to_string());
        }
        if inner.reachable.load(Ordering::Relaxed) != reachable {
            let _ = session.delete(torrent.id().into(), false).await;
            return Err(ANEW.to_string());
        }
        // A changed choice of files is passed on.
        let wanted = lock(handle).chosen.clone();
        let mut stats = torrent.stats();
        // (Not while it checks what is there already: the library doesn't take one then.)
        let checking = matches!(stats.state, librqbit::TorrentStatsState::Initializing { .. });
        if wanted != applied && !names.is_empty() && !checking {
            let set: std::collections::HashSet<usize> = wanted.clone().unwrap_or_else(|| (0..names.len()).collect()).into_iter().collect();
            if let Err(e) = session.update_only_files(&torrent, &set).await {
                lock(handle).chosen = applied.clone();
                eprintln!("torrent files: {e:#}");
            } else {
                applied = wanted;
                // Whether it is finished is another question now.
                stats = torrent.stats();
            }
        }
        if let Some(error) = stats.error {
            let _ = session.delete(torrent.id().into(), false).await;
            return Err(format!("The torrent stopped: {}", torrent_trouble(&error.to_string())));
        }
        if names.is_empty() {
            names = inside.iter().map(|(name, len, _)| (name.clone(), *len)).collect();
        }
        let (total, have) = (stats.total_bytes, stats.progress_bytes.min(stats.total_bytes));
        if checking {
            // Its progress is of the looking, not of the download.
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = session.delete(torrent.id().into(), false).await;
                    return Err(cancelled());
                }
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
            continue;
        }
        if let Some(live) = &stats.live {
            fetched = earlier.0 + live.snapshot.downloaded_and_checked_bytes;
            sent = earlier.1 + stats.uploaded_bytes;
            search.progress(fetched, total - have, sent);
        }
        // This tick's bytes go to the networks in the shares the relay saw them arrive.
        let now = relay.carried();
        let arrived: Vec<(String, u64)> = now.iter().map(|(id, bytes)| (id.clone(), bytes.saturating_sub(seen.get(id).copied().unwrap_or(0)))).filter(|(_, bytes)| *bytes > 0).collect();
        seen = now;
        let known: u64 = by.values().sum();
        if known > have {
            by.clear();
        }
        let mut gained = have.saturating_sub(by.values().sum());
        if last.is_none() || arrived.is_empty() {
            // Found on disk, or nothing seen arriving: it can't be told apart by network.
            *by.entry(first.clone()).or_default() += gained;
        } else {
            let all: u64 = arrived.iter().map(|(_, bytes)| bytes).sum();
            let whole = gained;
            for (i, (id, bytes)) in arrived.iter().enumerate() {
                let share = if i + 1 == arrived.len() { gained } else { (whole as u128 * *bytes as u128 / all as u128) as u64 };
                *by.entry(id.clone()).or_default() += share;
                gained -= share;
            }
        }
        {
            let mut dl = lock(handle);
            dl.total = (total > 0).then_some(total);
            dl.splittable = false;
            if dl.status == Status::Starting && total > 0 {
                dl.status = Status::Downloading;
            }
            dl.peers = stats.live.as_ref().map(|live| live.snapshot.peer_stats.live as u32);
            dl.uploaded = dl.uploaded.max(sent_before + sent);
            dl.files = names.iter().enumerate().map(|(i, (name, size))| (name.clone(), *size, stats.file_progress.get(i).copied().unwrap_or(0).min(*size))).collect();
            // What was already on disk is not speed: only what arrives after the first look counts.
            if let Some((before, at)) = last {
                let instant = have.saturating_sub(before) as f64 / at.elapsed().as_secs_f64().max(0.05);
                dl.speed = if dl.speed == 0.0 { instant } else { dl.speed * 0.75 + instant * 0.25 };
            }
            let done = total > 0 && stats.finished;
            dl.blocks = vec![Block {
                index: 0,
                start: 0,
                end: (total > 0).then(|| total - 1),
                status: if done { BlockStatus::Completed } else { BlockStatus::Downloading },
                downloaded: have,
                by_network: by.clone(),
            }];
        }
        // A file that is whole gets its name and its mark now and not with the last one: it can be opened.
        for (i, (name, size)) in names.iter().enumerate() {
            if stats.file_progress.get(i).is_some_and(|had| had >= size) && !marked.contains(&i) && name_whole(&folder.join(name), false).is_ok() {
                marked.insert(i);
                mark_from_internet(&folder.join(name));
            }
        }
        last = Some((have, Instant::now()));
        lock(&inner.state).dirty = true;
        wake(inner);
        if total > 0 && stats.finished {
            break;
        }
        tokio::select! {
            _ = cancel.cancelled() => {
                // The files stay: starting it again checks them and carries on.
                let _ = session.delete(torrent.id().into(), false).await;
                return Err(cancelled());
            }
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
    }
    // One that couldn't be given its name while it was open.
    let unnamed: Vec<PathBuf> = names.iter().enumerate().filter(|(i, (_, size))| !marked.contains(i) && torrent.stats().file_progress.get(*i).is_some_and(|had| had >= size)).map(|(_, (name, _))| folder.join(name)).collect();
    if !unnamed.is_empty() {
        let _ = session.delete(torrent.id().into(), false).await;
        tokio::task::spawn_blocking(move || unnamed.iter().try_for_each(|file| name_whole(file, true))).await.map_err(|e| e.to_string())??;
    }
    {
        let dl = lock(handle);
        let folder = torrent_folder(&dl.path, &dl.files);
        for (name, ..) in &dl.files {
            // The folders too: a Mac program is one.
            for made in folder.join(name).ancestors().take_while(|made| made.starts_with(&folder) && *made != folder) {
                mark_from_internet(made);
            }
        }
        // (Not for one file: that can be in the user's own folder.)
        if dl.files.len() > 1 {
            mark_from_internet(&folder);
        }
    }
    // Written to the disk for good before the list says it is finished.
    let whole: Vec<PathBuf> = lock(handle).files.iter().filter(|(_, size, had)| had >= size).map(|(name, ..)| folder.join(name)).collect();
    let _ = tokio::task::spawn_blocking(move || for file in whole {
        // (Windows only flushes a file that is open for writing.)
        if let Ok(file) = File::options().write(true).open(file) {
            let _ = file.sync_all();
        }
    }).await;
    let share = inner.seeding.load(Ordering::Relaxed);
    search.finished(fetched > 0, share);
    if share {
        seed(inner, handle, cancel, networks, &relay, &torrent, &search, sent_before, earlier.1, fetched).await;
    }
    let _ = session.delete(torrent.id().into(), false).await;
    // The library makes every file, also those that weren't wanted: they look real and hold
    // nothing, or only what a neighbour's piece brought along.
    let dl = lock(handle);
    for (name, ..) in &dl.files {
        let file = folder.join(name);
        let part = crate::names::unfinished(&file);
        if part != file && std::fs::remove_file(part).is_ok() {
            remove_empty_folders(&file, dl.place.as_ref().unwrap_or(&dl.path));
        }
    }
    if let (Some(place), Some(chosen)) = (&dl.place, &dl.chosen) {
        let chosen: std::collections::HashSet<usize> = chosen.iter().copied().collect();
        for (i, (name, size, had)) in dl.files.iter().enumerate() {
            if !chosen.contains(&i) && had < size {
                remove_file_and_empty_folders(&folder.join(name), place);
            }
        }
    }
    Ok(())
}

/// Gives a torrent's file its real name, now that it is whole; never in place of another file.
/// `patient`: when a virus scanner holds it, that is waited for.
fn name_whole(file: &Path, patient: bool) -> Result<(), String> {
    let part = crate::names::unfinished(file);
    if part == file || !part.exists() {
        return Ok(());
    }
    if file.symlink_metadata().is_ok() {
        return Err(format!("There is another file called {} in its place. Move that one away, then try again", file.file_name().unwrap_or_default().to_string_lossy()));
    }
    if patient { move_file(&part, file) } else { std::fs::rename(&part, file) }.map_err(|e| format!("Couldn't give the finished file its name: {e}"))
}

/// Notes whether a torrent has gone without an answer for a while.
fn unanswered(inner: &Inner, handle: &DlHandle, now: bool) {
    if std::mem::replace(&mut lock(handle).unanswered, now) != now {
        wake(inner);
    }
}

/// The network as torrents use it.
fn way_through(network: &NetRt) -> crate::trackers::Way {
    crate::trackers::Way {
        route: crate::relay::Route { id: network.id.clone(), address: network.address, counter: network.counter.clone(), sent: network.sent.clone(), closed: network.over.clone(), gone: network.stop.clone(), pace: network.pace.clone(), door: network.door.clone() },
        client: network.client.clone(),
    }
}

/// Brings a running torrent's networks up to date: connections over one that is gone have
/// ended by themselves, and one that is new is searched through and shares the peers.
fn follow_networks(inner: &Inner, handle: &DlHandle, networks: &mut Vec<Arc<NetRt>>, relay: &crate::relay::Relay, search: &crate::trackers::PeerSearch) {
    let Ok(now) = networks_for(inner, handle) else { return };
    if now.len() != networks.len() || now.iter().any(|n| !networks.iter().any(|known| known.key == n.key && !known.stop.is_cancelled())) {
        for fresh in now.iter().filter(|n| !networks.iter().any(|known| known.key == n.key && !known.stop.is_cancelled())) {
            search.add_way(way_through(fresh));
        }
        relay.set_routes(now.iter().map(|n| way_through(n).route).collect());
        *networks = now;
    }
    let waiting = networks.iter().all(|n| n.over.load(Ordering::Relaxed)) && (networks.is_empty() || room_elsewhere(inner, handle));
    let mut dl = lock(handle);
    if dl.waiting != waiting {
        dl.waiting = waiting;
        drop(dl);
        wake(inner);
    }
}

/// Shares a finished torrent until as much was sent as was downloaded, sharing is turned off,
/// or it is stopped. The download counts as completed meanwhile and holds up no other. Only
/// peers we can connect to are served: nothing listens for incoming connections.
#[allow(clippy::too_many_arguments)]
async fn seed(inner: &Arc<Inner>, handle: &DlHandle, cancel: &CancellationToken, mut networks: Vec<Arc<NetRt>>, relay: &crate::relay::Relay, torrent: &Arc<librqbit::ManagedTorrent>, search: &crate::trackers::PeerSearch, sent_before: u64, earlier: u64, fetched: u64) {
    {
        let mut dl = lock(handle);
        // Paused or taken off the list in the very last moment.
        if !dl.status.is_active() {
            return;
        }
        dl.status = Status::Completed;
        dl.speed = 0.0;
        dl.seeding = true;
    }
    pump(inner);
    loop {
        let stats = torrent.stats();
        let sent = sent_before + earlier + stats.uploaded_bytes;
        follow_networks(inner, handle, &mut networks, relay, search);
        search.progress(fetched, 0, earlier + stats.uploaded_bytes);
        {
            let mut dl = lock(handle);
            dl.uploaded = dl.uploaded.max(sent);
            dl.peers = stats.live.as_ref().map(|live| live.snapshot.peer_stats.live);
        }
        lock(&inner.state).dirty = true;
        wake(inner);
        if sent >= stats.total_bytes || stats.error.is_some() || !inner.seeding.load(Ordering::Relaxed) || !networks.is_empty() && networks.iter().all(|n| n.over.load(Ordering::Relaxed)) {
            break;
        }
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
    }
    lock(handle).seeding = false;
}

fn status_message(status: StatusCode) -> String {
    match status.as_u16() {
        404 | 410 => "The file isn't there any more (the link may have expired)".to_string(),
        401 | 403 => "The server refused access to this link".to_string(),
        429 | 503 => crate::net::busy_message("The server"),
        _ => format!("The server answered {status}"),
    }
}

fn spawn_stream(ctx: &Arc<RunCtx>, dl: &mut Dl, network: &Arc<NetRt>, tasks: &mut tokio::task::JoinSet<()>) {
    let rt = dl.rt.as_mut().expect("a running download");
    let stop = network.stop.child_token();
    let id = rt.next_stream_id;
    rt.next_stream_id += 1;
    rt.streams.push(StreamRt {
        id,
        network_id: network.id.clone(),
        idle: true,
        speed: 0.0,
        last_block_speed: None,
        answered: false,
        refused: false,
        tick_bytes: 0,
        retiring: false,
        over: network.over.clone(),
        stop: stop.clone(),
    });
    tasks.spawn(stream_loop(ctx.clone(), network.clone(), id, stop));
}

struct Claimed {
    block: usize,
    kind: WorkKind,
    /// The file offset of the block's first byte.
    block_start: u64,
    /// Where in the block this attempt starts.
    offset: u64,
    /// The block's length, if known.
    len: Option<u64>,
}

/// One connection's life: take a block, fetch it, repeat.
async fn stream_loop(ctx: Arc<RunCtx>, network: Arc<NetRt>, id: u64, stop: CancellationToken) {
    let network = &*network;
    let mut failures = 0u32;
    loop {
        if ctx.cancel.is_cancelled() {
            return;
        }
        let claimed = {
            let mut guard = lock(&ctx.dl);
            let dl = &mut *guard;
            let Some(rt) = dl.rt.as_mut() else { return };
            let Some(position) = rt.streams.iter().position(|s| s.id == id) else { return };
            if rt.streams[position].retiring || stop.is_cancelled() {
                rt.streams.remove(position);
                return;
            }
            rt.streams[position].idle = true;
            // The server asked this network to wait: no new request until then.
            let held = rt.hold_until.get(&network.id).is_some_and(|until| Instant::now() < *until) || network.over.load(Ordering::Relaxed);
            let views: Vec<StreamView> = rt
                .streams
                .iter()
                .map(|s| {
                    // A stream told to wait can't take work, so it isn't free for it either.
                    let waits = s.over.load(Ordering::Relaxed) || rt.hold_until.get(&s.network_id).is_some_and(|until| Instant::now() < *until);
                    StreamView { id: s.id, network_id: s.network_id.clone(), idle: s.idle && !waits, speed: s.speed }
                })
                .collect();
            let state = SchedulerState {
                blocks: &dl.blocks,
                streams: &views,
                attempts: &rt.attempts,
                avoid: &rt.avoid,
                hedges_used: &rt.hedges_used,
            };
            let who = Requester { id, network_id: network.id.clone(), speed: rt.streams[position].last_block_speed };
            let now = ctx.started.elapsed().as_millis() as u64;
            let work = if held { None } else { pick_work(&state, &who, now, &ctx.policy) };
            work.map(|work| {
                let block = &mut dl.blocks[work.block];
                if !ctx.splittable {
                    // No Range request is sent for these, so the server starts at byte 0 again:
                    // what an earlier attempt wrote is thrown away rather than written after.
                    // A server that cuts every try off early isn't asked for ever.
                    if block.downloaded > rt.furthest {
                        (rt.furthest, rt.in_vain) = (block.downloaded, 0);
                    } else if block.downloaded > 0 {
                        rt.in_vain += 1;
                        if rt.in_vain >= TRIES_IN_VAIN {
                            rt.fatal = Some("The server cuts this file off before its end every time".to_string());
                        }
                    }
                    retract_block(block, 0, None);
                }
                block.status = BlockStatus::Downloading;
                rt.streams[position].idle = false;
                rt.attempts.entry(work.block).or_default().push(AttemptView {
                    kind: work.kind,
                    stream_id: id,
                    network_id: network.id.clone(),
                    started_at: now,
                });
                if work.kind == WorkKind::Hedge {
                    *rt.hedges_used.entry(work.block).or_default() += 1;
                }
                Claimed { block: work.block, kind: work.kind, block_start: block.start, offset: block.downloaded, len: block.len() }
            })
        };

        let Some(claimed) = claimed else {
            // Nothing to take for now: wait until a block frees up or the download ends.
            tokio::select! {
                _ = ctx.cancel.cancelled() => return,
                _ = ctx.work.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
            continue;
        };

        let began = Instant::now();
        let mut received = 0u64;
        let outcome = fetch(&ctx, network, &stop, id, &claimed, &mut received).await;
        match &outcome {
            // (An answer, even a refusal, came through it.)
            _ if received > 0 => network.stuck.store(false, Ordering::Relaxed),
            Outcome::Refused(..) => network.stuck.store(false, Ordering::Relaxed),
            Outcome::Failed(_) => network.stuck.store(true, Ordering::Relaxed),
            _ => {}
        }

        if crate::net::dev_var("BG_LOG").is_some() {
            let what = match &outcome {
                Outcome::Done => "done".to_string(),
                Outcome::Lost => "lost the race".to_string(),
                Outcome::Cancelled => "cancelled".to_string(),
                Outcome::Refused(m, wait) => format!("refused: {m} (retry after {wait:?})"),
                Outcome::Fatal(m) => format!("fatal: {m}"),
                Outcome::Failed(m) => format!("failed: {m}"),
            };
            eprintln!(
                "[{:>7.2}s] stream {id} on {} block {} from {} ({:?}): {what} after {received} bytes in {:.2}s",
                ctx.started.elapsed().as_secs_f64(), network.id, claimed.block, claimed.offset, claimed.kind, began.elapsed().as_secs_f64()
            );
        }
        let mut backoff = None;
        {
            let mut guard = lock(&ctx.dl);
            let dl = &mut *guard;
            let Some(rt) = dl.rt.as_mut() else { return };
            if let Some(attempts) = rt.attempts.get_mut(&claimed.block) {
                attempts.retain(|a| a.stream_id != id);
                if attempts.is_empty() {
                    rt.attempts.remove(&claimed.block);
                }
            }
            let block = &mut dl.blocks[claimed.block];
            // Nobody left on it: back to the queue, keeping what it has.
            if block.status == BlockStatus::Downloading && !rt.attempts.contains_key(&claimed.block) {
                block.status = BlockStatus::Pending;
            }
            let stream = rt.streams.iter_mut().find(|s| s.id == id);
            match &outcome {
                Outcome::Done => {
                    failures = 0;
                    rt.avoid.remove(&claimed.block);
                    let secs = began.elapsed().as_secs_f64();
                    if let (Some(stream), true) = (stream, secs > 0.0 && received > 0) {
                        stream.last_block_speed = Some(received as f64 / secs);
                    }
                }
                Outcome::Lost | Outcome::Cancelled => {}
                Outcome::Refused(message, _) | Outcome::Failed(message) | Outcome::Fatal(message) => {
                    failures += 1;
                    rt.last_error = Some(message.clone());
                    if matches!(outcome, Outcome::Fatal(_)) {
                        rt.fatal = Some(message.clone());
                    }
                    if received == 0 {
                        rt.avoid.insert(claimed.block, network.id.clone());
                    }
                    // Doubling from RETRY_BASE, so a server that is down isn't hammered; with ±20%
                    // jitter, so streams that failed together don't all come back at one instant.
                    let exact = RETRY_BASE.saturating_mul(1 << (failures - 1).min(8)).min(RETRY_MAX);
                    let jitter = 0.8 + 0.4 * ((id.wrapping_mul(2654435761) ^ began.elapsed().subsec_nanos() as u64) % 1000) as f64 / 1000.0;
                    let mut wait = exact.mul_f64(jitter);
                    if let Outcome::Refused(_, asked) = &outcome {
                        if let Some(stream) = stream {
                            stream.refused = true;
                        }
                        // What the server asked for holds for every stream of this network.
                        if let Some(asked) = asked {
                            let until = Instant::now() + (*asked).min(RETRY_AFTER_MAX);
                            let hold = rt.hold_until.entry(network.id.clone()).or_insert(until);
                            *hold = (*hold).max(until);
                            wait = wait.max((*asked).min(RETRY_AFTER_MAX));
                        }
                    }
                    backoff = Some(wait);
                }
            }
        }
        ctx.work.notify_waiters();

        if let Some(wait) = backoff {
            tokio::select! {
                _ = ctx.cancel.cancelled() => return,
                // (The next round takes this stream off the list.)
                _ = stop.cancelled() => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
    }
}

/// Fetches one attempt's bytes into the file, moving its block's frontier as they land.
/// How one request ended: for good, or at the end of a segment with more of the block to
/// fetch from the next one (from this position in the block).
enum Step {
    End(Outcome),
    Further(u64),
}

/// Holds back what has arrived by both limits that apply: the network's own and the total.
async fn throttle(ctx: &RunCtx, network: &NetRt, bytes: u64) {
    tokio::join!(ctx.inner.limit.throttle(bytes), network.pace.throttle(bytes));
}

async fn fetch(ctx: &RunCtx, network: &NetRt, stop: &CancellationToken, stream_id: u64, claimed: &Claimed, received: &mut u64) -> Outcome {
    let mut offset = claimed.offset;
    loop {
        match fetch_part(ctx, network, stop, stream_id, claimed, offset, received).await {
            Step::End(outcome) => return outcome,
            Step::Further(position) => offset = position,
        }
    }
}

async fn fetch_part(ctx: &RunCtx, network: &NetRt, stop: &CancellationToken, stream_id: u64, claimed: &Claimed, offset: u64, received: &mut u64) -> Step {
    let start = claimed.block_start + offset;
    let stale = ctx.stale.load(std::sync::atomic::Ordering::Relaxed);
    // Within a segment, the request goes to that segment's address and counts from its start.
    let segment = ctx.segments.iter().find(|s| start >= s.start && start < s.start + s.len);
    // `ask` is where the wanted bytes start in the file at `address`.
    let (address, ask, whole) = match segment {
        Some(s) => match lock(&s.urls).get(&network.id).cloned() {
            Some(address) => (address, start - s.start + s.from, Some(s.whole)),
            None => return Step::End(Outcome::Refused("This network has no address for the video".to_string(), None)),
        },
        None => (if stale { ctx.url.clone() } else { ctx.final_url.clone() }, start, None),
    };
    // Where in the block this request stops: the block's end, or the segment's if sooner.
    let limit = match (claimed.len, segment) {
        (Some(len), Some(s)) => Some(len.min(s.start + s.len - claimed.block_start)),
        (len, _) => len,
    };
    let mut request = crate::net::file(&network.client, &address).header(ACCEPT_ENCODING, "identity");
    if ctx.splittable {
        let entire = segment.is_some_and(|s| s.entire);
        let end = claimed.block_start + limit.expect("a splittable file's blocks have lengths") - 1;
        if !entire {
            request = request.header(RANGE, format!("bytes={}-{}", ask, ask + (end - start)));
        }
        if let Some(etag) = &ctx.etag {
            request = request.header(reqwest::header::IF_RANGE, etag);
        }
    }
    let response = tokio::select! {
        _ = ctx.cancel.cancelled() => return Step::End(Outcome::Cancelled),
        _ = stop.cancelled() => return Step::End(Outcome::Cancelled),
        answer = tokio::time::timeout(SILENT_AFTER, request.send()) => match answer {
            Err(_) => return Step::End(Outcome::Failed("The server didn't answer".to_string())),
            Ok(Err(error)) => return Step::End(Outcome::Failed(describe(&error))),
            Ok(Ok(response)) => response,
        },
    };
    let status = response.status();
    if let Some(segment) = segment.filter(|_| matches!(status.as_u16(), 401 | 403 | 404 | 410)) {
        // (Not `Refused`: the server has nothing against the number of connections.)
        if lock(&segment.urls).get(&network.id).is_some_and(|now| *now != address) {
            // New addresses came while this one was being asked.
            return Step::End(Outcome::Failed(status_message(status)));
        }
        let mut renew = lock(&ctx.renew);
        let renew = renew.entry(network.id.clone()).or_default();
        if renew.done.is_none_or(|done| done.elapsed() > ASK_AGAIN) {
            // Asked for once; meanwhile this one waits, as it does when a server is busy.
            renew.wanted = true;
            return Step::End(Outcome::Failed(status_message(status)));
        }
    }
    match status.as_u16() {
        503 | 429 | 403 => {
            // A refusal from the address the link led to: go back through the link next time.
            if status.as_u16() == 403 && ctx.final_url != ctx.url {
                ctx.stale.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // Retry-After in seconds; the HTTP-date form is rare and falls back to the backoff.
            let asked = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            return Step::End(Outcome::Refused(status_message(status), asked));
        }
        // The address the link led to was good for once, or for a while: the link gives another.
        404 | 410 | 401 if segment.is_none() && !stale && ctx.final_url != ctx.url => {
            ctx.stale.store(true, std::sync::atomic::Ordering::Relaxed);
            return Step::End(Outcome::Failed(status_message(status)));
        }
        404 | 410 | 401 => return Step::End(Outcome::Fatal(status_message(status))),
        _ if !status.is_success() => return Step::End(Outcome::Failed(status_message(status))),
        _ => {}
    }
    let page = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|kind| kind.to_ascii_lowercase().contains("html"));
    let mut limit = limit;
    if !ctx.splittable {
        // This is another request than the one that asked what the file is, and the answer can be
        // another too: a page instead of the file, or the file as it is by now.
        if page && !ctx.html {
            return Step::End(Outcome::Fatal(PAGE_INSTEAD.to_string()));
        }
        let size = response.content_length();
        if size.is_some_and(|size| size > MOST_BYTES) {
            return Step::End(Outcome::Fatal("The server gives a size no file has".to_string()));
        }
        let mut dl = lock(&ctx.dl);
        if dl.total != size {
            if ctx.file.set_len(size.unwrap_or(0)).is_err() {
                return Step::End(Outcome::Fatal("Couldn't make room for the file".to_string()));
            }
            dl.total = size;
            dl.block_size = size.unwrap_or(0);
            dl.blocks[claimed.block].end = size.filter(|size| *size > 0).map(|size| size - 1);
            limit = size.filter(|size| *size > 0);
        }
    }
    // Bytes to pass over before the wanted ones.
    let mut skip = 0u64;
    if ctx.splittable {
        // Anything but the range asked for would put the wrong bytes in the file.
        let range = response.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()).and_then(parse_content_range);
        let expected_total = lock(&ctx.dl).total;
        match range {
            Some((from, total)) if status == StatusCode::PARTIAL_CONTENT && from == ask => {
                if total.is_some() && total != whole.or(expected_total) {
                    return Step::End(Outcome::Fatal("The file changed on the server while it was downloading".to_string()));
                }
            }
            // A piece that comes whole: what is already there is passed over.
            _ if status == StatusCode::OK && whole.is_some() && !page && response.content_length().is_none_or(|l| Some(l) == whole) => skip = ask,
            _ => return Step::End(Outcome::Failed("The server stopped answering range requests".to_string())),
        }
    }

    let mut response = response;
    let mut position = offset;
    loop {
        let chunk = tokio::select! {
            _ = ctx.cancel.cancelled() => return Step::End(Outcome::Cancelled),
            _ = stop.cancelled() => return Step::End(Outcome::Cancelled),
            chunk = tokio::time::timeout(SILENT_AFTER, response.chunk()) => match chunk {
                Err(_) => return Step::End(Outcome::Failed("The connection went quiet".to_string())),
                Ok(Err(error)) => return Step::End(Outcome::Failed(describe(&error))),
                Ok(Ok(chunk)) => chunk,
            },
        };
        // All that arrives counts towards the network's data, also what turns out not to be needed.
        network.counter.fetch_add(chunk.as_ref().map_or(0, |c| c.len() as u64), Ordering::Relaxed);
        let Some(mut chunk) = chunk else {
            // The body ended. With a known length that is only right at the block's end.
            return Step::End(match limit {
                Some(limit) if position < limit => Outcome::Failed("The connection closed early".to_string()),
                Some(_) => Outcome::Done,
                None => {
                    lock(&ctx.dl).blocks[claimed.block].status = BlockStatus::Completed;
                    Outcome::Done
                }
            });
        };
        if skip > 0 {
            let passed = skip.min(chunk.len() as u64);
            skip -= passed;
            tokio::select! {
                _ = ctx.cancel.cancelled() => return Step::End(Outcome::Cancelled),
                _ = throttle(ctx, network, passed) => {}
            }
            chunk = chunk.split_off(passed as usize);
        }
        if let Some(limit) = limit {
            chunk.truncate((limit - position).min(chunk.len() as u64) as usize);
        }
        if chunk.is_empty() {
            continue;
        }
        tokio::select! {
            _ = ctx.cancel.cancelled() => return Step::End(Outcome::Cancelled),
            _ = stop.cancelled() => return Step::End(Outcome::Cancelled),
            _ = throttle(ctx, network, chunk.len() as u64) => {}
        }
        if let Err(error) = write_all_at(&ctx.file, &chunk, claimed.block_start + position) {
            return Step::End(Outcome::Fatal(format!("Couldn't write to the file: {error}")));
        }
        position += chunk.len() as u64;
        *received += chunk.len() as u64;

        let mut guard = lock(&ctx.dl);
        let dl = &mut *guard;
        let block = &mut dl.blocks[claimed.block];
        if block.status == BlockStatus::Completed {
            return Step::End(Outcome::Lost);
        }
        let gained = advance_block(block, &network.id, position);
        let complete = Some(block.downloaded) == block.len();
        if complete {
            block.status = BlockStatus::Completed;
        }
        dl.tick_gained += gained;
        if let Some(rt) = dl.rt.as_mut() {
            if gained > 0 {
                rt.last_gain = Instant::now();
                rt.last_error = None;
            }
            if let Some(stream) = rt.streams.iter_mut().find(|s| s.id == stream_id) {
                stream.answered = true;
                stream.tick_bytes += chunk.len() as u64;
            }
        }
        if complete {
            return Step::End(Outcome::Done);
        }
        // At its data limit the network stops here. (A piece that only comes whole is finished.)
        if ctx.splittable && network.over.load(Ordering::Relaxed) && !segment.is_some_and(|s| s.entire) {
            return Step::End(Outcome::Cancelled);
        }
        if limit.is_some_and(|limit| position >= limit) {
            // The segment ends inside this block: the rest comes from the next one.
            drop(guard);
            return Step::Further(position);
        }
    }
}

/// How long a download may go without a byte while its requests fail.
fn patience(error: Option<&str>, asked_to_wait: bool) -> Duration {
    match error {
        Some(why) if crate::probe::offline(why) => OFFLINE_FOR,
        _ if asked_to_wait => GIVE_UP_AFTER + RETRY_AFTER_MAX,
        _ => GIVE_UP_AFTER,
    }
}

/// "bytes 100-199/1000" → (100, Some(1000)); the total is `None` for "/*".
fn parse_content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = value.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    let from = range.split_once('-')?.0.trim().parse().ok()?;
    Some((from, total.trim().parse().ok()))
}

#[cfg(unix)]
fn write_all_at(file: &File, bytes: &[u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, offset)
}

#[cfg(windows)]
fn write_all_at(file: &File, mut bytes: &[u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !bytes.is_empty() {
        let written = file.seek_write(bytes, offset)?;
        bytes = &bytes[written..];
        offset += written as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle_engine(dir: &Path) -> Engine {
        let engine = Engine::new(EngineConfig { data_dir: dir.join("state"), download_dir: dir.into(), networks: Some(Vec::new()) }).unwrap();
        // Nothing starts: these tests look at the list only.
        engine.inner.shutdown.cancel();
        engine
    }

    #[test]
    fn a_post_started_again_does_not_add_its_pictures_twice() {
        let dir = tempfile::tempdir().unwrap();
        let engine = idle_engine(dir.path());
        let media = |n: u32, sign: &str| crate::social::Media { url: format!("https://i.example/{n}.jpg?sign={sign}"), name: format!("Post ({n})"), ext: "jpg" };
        let first = push_download(&engine.inner, "https://www.instagram.com/p/abc/", "Instagram post".into());
        // The site signs its addresses anew each time it is asked.
        add_rest(&engine.inner, first, "https://x.com/a/status/1", vec![media(2, "a"), media(3, "a")]);
        add_rest(&engine.inner, first, "https://x.com/a/status/1", vec![media(2, "b"), media(3, "b")]);
        assert_eq!(engine.downloads().len(), 3);
        // The same post added once more by the user is a download of its own.
        let second = push_download(&engine.inner, "https://www.instagram.com/p/abc/", "Instagram post".into());
        add_rest(&engine.inner, second, "https://x.com/a/status/1", vec![media(2, "c"), media(3, "c")]);
        assert_eq!(engine.downloads().len(), 6);
    }

    #[test]
    fn a_playlist_becomes_its_videos_and_brings_only_new_ones_later() {
        let dir = tempfile::tempdir().unwrap();
        let engine = idle_engine(dir.path());
        let videos = |ids: &[&str]| ids.iter().map(|id| (id.repeat(11), format!("Video {id}"))).collect::<Vec<_>>();
        let link = "https://www.youtube.com/playlist?list=PLabc";
        let list = engine.add(link).unwrap();
        let first = add_playlist(&engine.inner, &engine.find(list).unwrap(), videos(&["a", "b", "c"])).unwrap();
        assert_eq!(first, "https://www.youtube.com/watch?v=aaaaaaaaaaa");
        let names = || engine.downloads().iter().map(|d| d.file_name.clone()).collect::<Vec<_>>();
        assert_eq!(names(), ["Video a", "Video b", "Video c"]);
        // Later the playlist has one more.
        let again = engine.add(link).unwrap();
        add_playlist(&engine.inner, &engine.find(again).unwrap(), videos(&["a", "b", "c", "d"])).unwrap();
        assert_eq!(names(), ["Video a", "Video b", "Video c", "Video d"]);
        let third = engine.add(link).unwrap();
        assert_eq!(add_playlist(&engine.inner, &engine.find(third).unwrap(), videos(&["a", "d"])).unwrap_err(), "All 2 videos of this playlist are on your list already");
    }

    #[test]
    fn a_long_playlist_comes_in_parts() {
        let dir = tempfile::tempdir().unwrap();
        let engine = idle_engine(dir.path());
        let videos = || (0..450).map(|n| (format!("{n:011}"), format!("Video {n}"))).collect::<Vec<_>>();
        let list = engine.add("https://www.youtube.com/playlist?list=PLabc").unwrap();
        add_playlist(&engine.inner, &engine.find(list).unwrap(), videos()).unwrap();
        let rest = engine.downloads().pop().unwrap();
        assert_eq!((engine.downloads().len(), &rest.status), (201, &Status::Failed("250 more videos are in this playlist. Try again adds the next 200".into())));
        assert_eq!(crate::youtube::playlist_id(&rest.url).as_deref(), Some("PLabc"));
        // Even with the first part off the list by now, it goes on where that ended.
        engine.downloads().iter().filter(|d| d.id != rest.id).for_each(|d| engine.remove(d.id, false));
        add_playlist(&engine.inner, &engine.find(rest.id).unwrap(), videos()).unwrap();
        let names: Vec<String> = engine.downloads().into_iter().map(|d| d.file_name).collect();
        assert_eq!((names.len(), names[0].as_str(), names[199].as_str(), names[200].as_str()), (201, "Video 200", "Video 399", "The rest of the playlist"));
        let rest = engine.downloads().pop().unwrap();
        assert_eq!(rest.status, Status::Failed("50 more videos are in this playlist. Try again adds them".into()));
        add_playlist(&engine.inner, &engine.find(rest.id).unwrap(), videos()).unwrap();
        assert_eq!(engine.downloads().len(), 250);
    }

    #[test]
    fn a_failed_file_sent_again_by_the_browser_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let engine = idle_engine(dir.path());
        let sent = || vec![crate::bridge::Sent { url: "https://v.example/a.mp4".into(), name: Some("a.mp4".into()) }];
        take_sent(&engine.inner, sent());
        lock(&engine.find(1).unwrap()).status = Status::Failed("gone".into());
        assert_eq!(take_sent(&engine.inner, sent()), 1);
        assert_eq!(engine.downloads().iter().map(|d| d.status.clone()).collect::<Vec<_>>(), [Status::Queued]);
    }

    /// Files of a torrent are deleted in the background.
    fn goes(path: &Path) -> bool {
        (0..250).any(|_| !path.exists() || { std::thread::sleep(Duration::from_millis(20)); false })
    }

    #[test]
    fn deleting_a_torrent_leaves_other_files_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        // The user had a folder of the torrent's name already.
        let folder = dir.path().join("Music");
        std::fs::create_dir_all(folder.join("disc 1")).unwrap();
        for name in ["mine.mp3", "disc 1/a.mp3", "b.mp3"] {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
        let id = {
            let engine = idle_engine(dir.path());
            let id = push_download(&engine.inner, "magnet:?xt=urn:btih:abc", "Music".into());
            let handle = engine.find(id).unwrap();
            let mut dl = lock(&handle);
            dl.path = folder.clone();
            dl.status = Status::Completed;
            dl.files = vec![("disc 1/a.mp3".into(), 1, 1), ("b.mp3".into(), 1, 1)];
            id
        };
        // Also after the app was closed and opened.
        let engine = idle_engine(dir.path());
        engine.remove(id, true);
        assert!(folder.join("mine.mp3").exists(), "the user's own file was deleted");
        assert!(goes(&folder.join("disc 1")) && goes(&folder.join("b.mp3")));
        assert!(folder.join("mine.mp3").exists(), "the user's own file was deleted");
    }

    #[test]
    fn a_torrent_file_is_kept_whole_and_known_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let kept = kept_torrent(dir.path(), 3);
        keep_torrent(&kept, b"one").unwrap();
        keep_torrent(&kept, b"two").unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(kept.parent().unwrap()).unwrap().count(), 1);
        let link = torrent_file_link(&kept).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert!(torrent_file_newer(&link, now - 100) && !torrent_file_newer(&link, now + 100));
        assert!(!torrent_file_newer("https://a.example/x.torrent", 0) && !torrent_file_newer("file:///not/there.torrent", 0));
    }

    #[test]
    fn a_list_that_cannot_be_read_is_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        // A folder of that name can't be read as a file, on any system.
        std::fs::create_dir_all(dir.path().join("state/engine.json")).unwrap();
        drop(idle_engine(dir.path()));
        assert!(dir.path().join("state/engine.json.bad").exists());
    }

    #[test]
    fn a_network_that_is_renamed_keeps_its_data_count() {
        let dir = tempfile::tempdir().unwrap();
        let network = |id: &str| Network { id: id.into(), label: id.into(), kind: crate::net::NetworkKind::Other, address: std::net::Ipv4Addr::LOCALHOST.into() };
        let same = |id: &str| if id.starts_with("rmnet") { "mobile".to_string() } else { id.to_string() };
        let spend = |engine: &Engine, id: &str, bytes: u64| lock(&engine.inner.state).counters.entry(id.into()).or_default().fetch_add(bytes, Ordering::Relaxed);
        let used = |engine: &Engine, id: &str| engine.networks().iter().find(|n| n.network.id == id).unwrap().used_bytes;
        {
            let engine = idle_engine(dir.path());
            engine.set_same_network(same);
            engine.set_networks(vec![network("rmnet1"), network("wlan0")]);
            spend(&engine, "rmnet1", 1000);
            spend(&engine, "wlan0", 200);
            assert_eq!((used(&engine, "rmnet1"), used(&engine, "wlan0")), (1050, 210));
        }
        // The app was closed, and the network has another name now.
        let engine = idle_engine(dir.path());
        engine.set_same_network(same);
        engine.set_networks(vec![network("rmnet2"), network("wlan0")]);
        spend(&engine, "rmnet2", 1000);
        assert_eq!((used(&engine, "rmnet2"), used(&engine, "wlan0")), (2100, 210));
        engine.set_data_caps([("rmnet2".to_string(), 2000)].into());
        assert!(engine.networks().iter().find(|n| n.network.id == "rmnet2").unwrap().over_limit);
        engine.reset_data_used(Some("rmnet2"));
        assert_eq!((used(&engine, "rmnet2"), used(&engine, "wlan0")), (0, 210));
    }

    #[test]
    fn a_download_keeps_to_its_network_when_that_is_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let network = |id: &str| Network { id: id.into(), label: id.into(), kind: crate::net::NetworkKind::Other, address: std::net::Ipv4Addr::LOCALHOST.into() };
        let engine = idle_engine(dir.path());
        engine.set_networks(vec![network("rmnet2"), network("wlan0")]);
        let given = |ids: &[&str]| {
            let choices = Choices { networks: Some(ids.iter().map(|id| id.to_string()).collect()), video: None };
            engine.find(push_with(&engine.inner, "https://a.example/file.zip", "file.zip".into(), choices)).unwrap()
        };
        let (mobile, by_name, wifi) = (given(&["rmnet1"]), given(&["mobile"]), given(&["wlan0"]));
        let uses = |dl: &DlHandle| networks_for(&engine.inner, dl).unwrap().iter().map(|n| n.id.clone()).collect::<Vec<_>>();
        // Where nothing is said about names, another id is another network.
        assert!(uses(&mobile).is_empty());
        engine.set_same_network(|id| if id.starts_with("rmnet") { "mobile".into() } else { id.into() });
        assert_eq!((uses(&mobile), uses(&by_name), uses(&wifi)), (vec!["rmnet2".to_string()], vec!["rmnet2".to_string()], vec!["wlan0".to_string()]));
        // Gone for now, it is waited for under its new name too.
        engine.set_networks(vec![network("wlan0")]);
        assert!(uses(&mobile).is_empty() && room_elsewhere(&engine.inner, &mobile) && !room_elsewhere(&engine.inner, &wifi));
    }

    #[test]
    fn only_a_plain_choice_starts_by_itself() {
        use crate::preview::{Found, Preview};
        let dir = tempfile::tempdir().unwrap();
        let engine = idle_engine(dir.path());
        engine.set_download_dir(dir.path().into());
        let network = |id: &str| Network { id: id.into(), label: id.into(), kind: crate::net::NetworkKind::Other, address: std::net::Ipv4Addr::LOCALHOST.into() };
        engine.set_networks(vec![network("lan"), network("phone")]);
        let any = Choices::default();
        // What a look would have found.
        let known = |link: &str, size: Option<u64>, page: bool| {
            let title = link.rsplit('/').next().unwrap().to_string();
            lock(&engine.inner.previews).insert(link.to_string(), Preview::Found(Arc::new(Found { title, from: None, size, page, picture: None })));
        };
        let (file, video) = ("https://a.example/file.zip", "https://youtu.be/jNQXAC9IVRw");
        known(file, Some(5_000_000), false);
        known(video, None, false);
        known("https://a.example/big.iso", Some(1_000_000_001), false);
        known("https://a.example/stream", None, false);
        known("https://a.example/news", None, true);
        lock(&engine.inner.previews).insert("https://a.example/gone".into(), Preview::Nothing);
        lock(&engine.inner.previews).insert("https://a.example/slow".into(), Preview::Looking);
        let of = |link: &str, free| engine.may_start(link, &any, free);
        let plenty = Some(50_000_000_000);
        assert_eq!((of(file, plenty), of(&format!(" {file} "), None), of(video, plenty)), (Start::Yes, Start::Yes, Start::Yes));
        assert_eq!(of("https://a.example/slow", plenty), Start::Looking);
        for (link, free, why) in [
            ("magnet:?xt=urn:btih:abc", plenty, Why::Torrent),
            ("https://a.example/x.torrent", plenty, Why::Torrent),
            ("https://www.youtube.com/playlist?list=PLabcdefghijkl", plenty, Why::Playlist),
            ("https://a.example/gone", plenty, Why::Unknown),
            ("https://a.example/news", plenty, Why::Page),
            ("https://a.example/stream", plenty, Why::NoSize),
            ("https://a.example/big.iso", plenty, Why::Big),
            (file, Some(20_000_000), Why::LittleRoom),
            (video, Some(500_000_000), Why::LittleRoom),
        ] {
            assert_eq!(of(link, free), Start::Ask(why), "{link}");
        }
        // A limit that is nearly used up, or too small for this; not on a network it doesn't use.
        engine.set_data_caps([("phone".to_string(), 100_000_000)].into());
        assert_eq!(of(file, plenty), Start::Yes);
        lock(&engine.inner.state).counters.entry("phone".into()).or_default().fetch_add(91_000_000, Ordering::Relaxed);
        assert_eq!(of(file, plenty), Start::Ask(Why::DataLimit("phone".into())));
        assert_eq!(engine.may_start(file, &Choices { networks: Some(vec!["lan".into()]), video: None }, plenty), Start::Yes);
        engine.set_data_caps([("phone".to_string(), 95_550_000 + 4_000_000)].into());
        assert_eq!(of(file, plenty), Start::Ask(Why::DataLimit("phone".into())));
        engine.set_data_caps([].into());
        // A file of that name in the folder it would go to, and a link that is on the list.
        let there = dir.path().join("BandwidthGoblin/Archives");
        std::fs::create_dir_all(&there).unwrap();
        std::fs::write(there.join("file.zip"), "mine").unwrap();
        assert_eq!(of(file, plenty), Start::Ask(Why::FileThere));
        std::fs::remove_file(there.join("file.zip")).unwrap();
        push_download(&engine.inner, file, "file.zip".into());
        assert_eq!(of(file, plenty), Start::Ask(Why::OnList));
    }

    #[test]
    fn a_look_that_found_nothing_is_tried_again_with_another_network() {
        use crate::preview::Preview;
        let dir = tempfile::tempdir().unwrap();
        let engine = idle_engine(dir.path());
        let link = "https://a.example/x";
        lock(&engine.inner.previews).insert(link.into(), Preview::Nothing);
        assert!(matches!(engine.preview(link), Preview::Nothing));
        engine.set_networks(vec![Network { id: "new".into(), label: "New".into(), kind: crate::net::NetworkKind::Other, address: std::net::Ipv4Addr::LOCALHOST.into() }]);
        assert!(lock(&engine.inner.previews).is_empty());
    }

    #[test]
    fn cancelling_a_torrent_takes_only_what_it_made() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Music (1)");
        std::fs::create_dir_all(folder.join("disc 1")).unwrap();
        for name in ["Music (1)/disc 1/a.mp3", "Music (1)/b.mp3", "old.mp3"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let engine = idle_engine(dir.path());
        let add = |path: PathBuf, place: Option<PathBuf>, files: &[&str]| {
            let id = push_download(&engine.inner, "magnet:?xt=urn:btih:abc", "x".into());
            let handle = engine.find(id).unwrap();
            let mut dl = lock(&handle);
            (dl.path, dl.place, dl.status) = (path, place, Status::Paused);
            dl.files = files.iter().map(|f| (f.to_string(), 9, 1)).collect();
            id
        };
        engine.remove(add(folder.clone(), Some(folder.clone()), &["disc 1/a.mp3", "b.mp3"]), false);
        assert!(goes(&folder));
        // One from before places were noted down may lie over the user's own file.
        engine.remove(add(dir.path().join("old.mp3"), None, &["old.mp3"]), false);
        assert!(dir.path().join("old.mp3").exists());
    }

    #[test]
    fn an_internet_connection_that_is_gone_is_waited_for() {
        assert_eq!(patience(Some("there is no such address, or no internet connection"), true), OFFLINE_FOR);
        assert_eq!(patience(Some("Couldn't reach the server: there is no way to it from this network"), false), OFFLINE_FOR);
        assert_eq!(patience(Some("The server didn't answer"), false), GIVE_UP_AFTER);
        assert_eq!(patience(None, true), GIVE_UP_AFTER + RETRY_AFTER_MAX);
    }

    #[test]
    fn disk_trouble_is_said_plainly() {
        let denied = std::io::Error::from_raw_os_error(if cfg!(windows) { 5 } else { 13 });
        assert_eq!(in_plain_words(format!("Couldn't create the file: {denied}")), "Couldn't create the file: the app may not write in this folder. Choose another one in Settings");
        // As the torrent library puts it.
        #[cfg(unix)]
        for said in ["error writing to file 15 (\"\"x.mp3\"\")\n\nCaused by:\n    0: error calling pwritev\n    1: ENOSPC: No space left on device", "error writing: No space left on device (os error 28)"] {
            assert_eq!(in_plain_words(format!("The torrent stopped: {}", torrent_trouble(said))).replace("error writing: ", ""), "The torrent stopped: the disk is full. Make some room, then try again");
        }
        assert_eq!(torrent_trouble("a\n\nCaused by:\n    0: b\n    1: tracker: gone"), "tracker: gone");
        assert!(torrent_trouble("provided path is not a valid magnet URL: did not find infohash").contains("magnet link is broken"));
        for other in ["The server didn't answer", "Odd: thing (os error 9999)", "Odd (os error x)"] {
            assert_eq!(in_plain_words(other.to_string()), other);
        }
    }

    #[test]
    fn content_range_is_parsed() {
        assert_eq!(parse_content_range("bytes 100-199/1000"), Some((100, Some(1000))));
        assert_eq!(parse_content_range("bytes 0-0/*"), Some((0, None)));
        assert_eq!(parse_content_range("items 0-1/2"), None);
    }

    #[test]
    fn unique_paths_skip_taken_names() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_path(dir.path(), "a.zip", &[]), dir.path().join("a.zip"));
        std::fs::write(dir.path().join("a.zip"), b"x").unwrap();
        assert_eq!(unique_path(dir.path(), "a.zip", &[]), dir.path().join("a (1).zip"));
        std::fs::write(dir.path().join("a (1).zip.bgpart"), b"x").unwrap();
        assert_eq!(unique_path(dir.path(), "a.zip", &[]), dir.path().join("a (2).zip"));
        assert_eq!(unique_path(dir.path(), "a.zip", &[dir.path().join("a (2).zip")]), dir.path().join("a (3).zip"));
        assert_eq!(unique_path(dir.path(), "noext", &[]), dir.path().join("noext"));
    }
}

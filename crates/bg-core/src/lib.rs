//! BandwidthGoblin's download engine, with no UI.
//!
//! A Rust reimplementation of the engine of Plexo by Anmol Kapil
//! (<https://github.com/anmolkapil/plexo>, MIT): the same block plan, scheduler, stream-count
//! rules and saved-progress format ideas, ported from its TypeScript. The desktop app and, later,
//! the Android app are thin shells over this crate.

pub mod concurrency;
// Windows says what a device is by itself (see `win`).
#[cfg(any(not(windows), test))]
mod device;
mod doors;
pub mod engine;
pub mod folders;
pub mod hls;
pub mod limit;
pub mod audio;
pub mod bridge;
pub mod mux;
mod names;
pub mod relay;
mod router;
pub mod net;
pub mod plan;
pub mod preview;
pub mod probe;
pub mod progress;
pub mod scheduler;
pub mod social;
pub mod trackers;
#[cfg(unix)]
mod tunnel;
pub mod youtube;
#[cfg(windows)]
mod win;

pub use engine::{torrent_file_link, torrent_file_newer, torrent_link, trust_torrent_file, Choices, DataPeriod, DownloadId, DownloadView, Engine, FileView, EngineConfig, NetworkView, Start, Status, Why, PART_SUFFIX};
pub use preview::{Found, Picture, Preview};
pub use net::{Network, NetworkKind};
pub use youtube::{SoundFormat, VideoPrefs};

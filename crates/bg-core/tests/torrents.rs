//! A torrent on this machine alone: a tracker, a peer that has the file and one that wants it.

use bandwidthgoblin_core::{Engine, EngineConfig, Network, NetworkKind, Status};
use librqbit::{AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: usize = 3 * 1024 * 1024;

/// (event, left, uploaded) of each announce, in order.
type Said = Arc<Mutex<Vec<(u32, u64, u64)>>>;

/// A UDP tracker that names `has` to whoever still needs the file and `wants` to whoever has it.
fn tracker(has: SocketAddr, wants: SocketAddr) -> (SocketAddr, Said) {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (address, said) = (socket.local_addr().unwrap(), Said::default());
    let log = said.clone();
    std::thread::spawn(move || {
        let mut packet = [0u8; 2048];
        loop {
            // (Windows reports here that someone answered before has hung up. That is no reason to stop.)
            let Ok((read, from)) = socket.recv_from(&mut packet) else { continue };
            let packet = &packet[..read];
            let mut answer = packet[8..16].to_vec();
            if read == 16 {
                answer.extend([0, 0, 0, 0, 0, 0, 0, 5]);
            } else {
                let long = |at: usize| u64::from_be_bytes(packet[at..at + 8].try_into().unwrap());
                let (left, uploaded) = (long(64), long(72));
                log.lock().unwrap().push((u32::from_be_bytes(packet[80..84].try_into().unwrap()), left, uploaded));
                let peer = if left == 0 { wants } else { has };
                answer.extend([0, 0, 7, 8, 0, 0, 0, 1, 0, 0, 0, 1, 127, 0, 0, 1]);
                answer.extend(peer.port().to_be_bytes());
            }
            let _ = socket.send_to(&answer, from);
        }
    });
    (address, said)
}

/// A torrent program that only waits to be connected to.
async fn peer(dir: &Path, torrent: &[u8]) -> (Arc<Session>, SocketAddr) {
    let options = SessionOptions {
        dht: None,
        disable_trackers: false,
        disable_local_service_discovery: true,
        listen: Some(ListenerOptions { listen_addr: (Ipv4Addr::LOCALHOST, 0).into(), ipv4_only: true, ..Default::default() }),
        ..Default::default()
    };
    let session = Session::new_with_opts(dir.to_path_buf(), options).await.unwrap();
    session.add_torrent(AddTorrent::from_bytes(torrent.to_vec()), Some(AddTorrentOptions { overwrite: true, ..Default::default() })).await.unwrap();
    let address = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), session.listen_addr().unwrap().port());
    (session, address)
}

struct Swarm {
    _runtime: tokio::runtime::Runtime,
    _sessions: [Arc<Session>; 2],
    dir: tempfile::TempDir,
    data: Vec<u8>,
    said: Said,
    link: String,
}

fn swarm() -> Swarm {
    swarm_of("film.bin", &["film.bin"])
}

/// `top`: the file, or the folder of the files, that the torrent is made of.
fn swarm_of(top: &str, files: &[&str]) -> Swarm {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let data: Vec<u8> = (0..SIZE as u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    at("has");
    for file in files {
        let path = dir.path().join("has").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &data).unwrap();
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (has, wants, file) = runtime.block_on(async {
        let made = librqbit::create_torrent(&dir.path().join("has").join(top), CreateTorrentOptions { piece_length: Some(65536), ..Default::default() }, &librqbit::spawn_utils::BlockingSpawner::new(2)).await.unwrap();
        let file = made.as_bytes().unwrap().to_vec();
        (peer(&at("has"), &file).await, peer(&at("wants"), &file).await, file)
    });
    let (tracker, said) = tracker(has.1, wants.1);
    // The same torrent, naming the tracker.
    let info = file.windows(6).position(|w| w == b"4:info").unwrap();
    let url = format!("udp://{tracker}/announce");
    let named = [format!("d8:announce{}:{url}", url.len()).as_bytes(), &file[info..]].concat();
    let path = dir.path().join("film.torrent");
    std::fs::write(&path, named).unwrap();
    let link = bandwidthgoblin_core::torrent_file_link(&path).unwrap();
    Swarm { _runtime: runtime, _sessions: [has.0, wants.0], dir, data, said, link }
}

fn engine(dir: &Path) -> Engine {
    let network = Network { id: if cfg!(target_os = "macos") { "lo0" } else { "lo" }.into(), label: "Loopback".into(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() };
    let download_dir = dir.join("got");
    std::fs::create_dir_all(&download_dir).unwrap();
    Engine::new(EngineConfig { data_dir: dir.join("state"), download_dir, networks: Some(vec![network]) }).unwrap()
}

fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(40), "waited too long for: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_same_torrent_twice_does_not_stop_the_first() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    engine.set_speed_limit(Some(300_000));
    let first = engine.add(&swarm.link).unwrap();
    until("the first to start", || engine.download(first).unwrap().downloaded_bytes > 0);
    let second = engine.add(&swarm.link).unwrap();
    until("the second to be looked at", || matches!(engine.download(second).unwrap().status, Status::Downloading | Status::Failed(_)));
    engine.remove(second, false);
    std::thread::sleep(Duration::from_millis(800));
    engine.set_speed_limit(None);
    until("the first", || engine.download(first).unwrap().status == Status::Completed);
}

/// Names no Windows disk can have are changed on the disk only; it stops and goes on with them, and
/// removing it takes them all away. (Here as if on Windows: there the other peer couldn't have them.)
#[test]
#[cfg(not(windows))]
fn a_torrent_with_names_windows_cannot_have_arrives() {
    // Safety: the names in the other tests here are the same under both rules.
    unsafe { std::env::set_var("BG_WINDOWS_NAMES", "1") };
    let swarm = swarm_of("Show: one?", &["Show: one?/Part 1: \"Yes\".mkv", "Show: one?/Part 1? \"Yes\".mkv", "Show: one?/Subs /aux.srt", "Show: one?/plain, é.txt"]);
    let engine = engine(swarm.dir.path());
    engine.set_speed_limit(Some(2_000_000));
    let id = engine.add(&swarm.link).unwrap();
    until("some of it", || engine.download(id).unwrap().downloaded_bytes > SIZE as u64 / 2);
    engine.pause(id);
    until("the pause", || engine.download(id).unwrap().status == Status::Paused);
    engine.set_speed_limit(None);
    engine.resume(id);
    until("the download", || engine.download(id).unwrap().status == Status::Completed);
    let view = engine.download(id).unwrap();
    assert_eq!(view.path, swarm.dir.path().join("got/Show_ one_"));
    let mut names: Vec<String> = view.files.iter().map(|f| f.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["Part 1_ _Yes_ (2).mkv", "Part 1_ _Yes_.mkv", "Subs/_aux.srt", "plain, é.txt"]);
    for name in &names {
        assert!(std::fs::read(view.path.join(name)).unwrap() == swarm.data, "{name}");
    }
    engine.remove(id, true);
    until("it to be gone", || !view.path.exists());
    assert_eq!(std::fs::read_dir(swarm.dir.path().join("got")).unwrap().count(), 0);
}

#[test]
fn a_paused_torrent_carries_on_in_its_own_folder() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    engine.set_speed_limit(Some(300_000));
    let id = engine.add(&swarm.link).unwrap();
    until("some of it", || engine.download(id).unwrap().downloaded_bytes > 0);
    engine.pause(id);
    // New downloads go elsewhere from now on; this one is on the list already.
    let elsewhere = swarm.dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    engine.set_download_dir(elsewhere.clone());
    engine.set_speed_limit(None);
    engine.resume(id);
    until("the download", || engine.download(id).unwrap().status == Status::Completed);
    assert_eq!(engine.download(id).unwrap().path, swarm.dir.path().join("got/film.bin"));
    assert!(!elsewhere.join("film.bin").exists());
}

#[test]
fn stops_when_done_unless_told_to_seed() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    assert!(!engine.seeding(), "sharing is off unless asked for");
    let id = engine.add(&swarm.link).unwrap();
    until("the download", || engine.download(id).unwrap().status == Status::Completed);
    assert!(std::fs::read(swarm.dir.path().join("got/film.bin")).unwrap() == swarm.data);
    until("goodbye to the tracker", || swarm.said.lock().unwrap().iter().any(|(event, ..)| *event == 3));
    let view = engine.download(id).unwrap();
    assert!(!view.seeding);
    assert_eq!(view.uploaded_bytes, 0);
    let events: Vec<u32> = swarm.said.lock().unwrap().iter().map(|(event, ..)| *event).collect();
    assert_eq!(events, [2, 1, 3], "started, completed, stopped");
}

#[test]
fn seeds_until_as_much_was_sent_as_downloaded() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    engine.set_seeding(true);
    let id = engine.add(&swarm.link).unwrap();
    until("seeding", || engine.download(id).unwrap().seeding);
    assert_eq!(engine.download(id).unwrap().status, Status::Completed);
    until("the end of seeding", || !engine.download(id).unwrap().seeding);
    let view = engine.download(id).unwrap();
    assert!(view.uploaded_bytes >= SIZE as u64, "sent {}", view.uploaded_bytes);
    until("the other peer's copy", || std::fs::read(swarm.dir.path().join("wants/film.bin")).is_ok_and(|got| got == swarm.data));
    let network = &engine.networks()[0];
    assert!(network.used_bytes > network.session_bytes + SIZE as u64, "what was sent counts as data used");
    assert_eq!(view.status, Status::Completed);
}

#[test]
fn pausing_stops_the_sharing_and_keeps_it_completed() {
    let mut swarm = swarm();
    // Nobody wants the file any more: it would be shared for ever.
    let wants = swarm._sessions[1].clone();
    swarm._runtime.block_on(wants.stop());
    swarm.said.lock().unwrap().clear();
    let engine = engine(swarm.dir.path());
    engine.set_seeding(true);
    let id = engine.add(&swarm.link).unwrap();
    until("seeding", || engine.download(id).unwrap().seeding);
    engine.pause(id);
    until("the end of seeding", || !engine.download(id).unwrap().seeding);
    assert_eq!(engine.download(id).unwrap().status, Status::Completed);
    swarm.data.clear();
}

#[test]
fn a_file_that_is_there_already_is_never_written_over() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    let mine = swarm.dir.path().join("got/film.bin");
    std::fs::write(&mine, b"my own film").unwrap();
    let id = engine.add(&swarm.link).unwrap();
    until("the download", || engine.download(id).unwrap().status == Status::Completed);
    let path = engine.download(id).unwrap().path;
    assert_eq!(path, swarm.dir.path().join("got/film (1)/film.bin"));
    assert_eq!(std::fs::read(&path).unwrap(), swarm.data);
    engine.remove(id, true);
    until("its folder to go", || !swarm.dir.path().join("got/film (1)").exists());
    assert_eq!(std::fs::read(&mine).unwrap(), b"my own film");
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    engine.set_speed_limit(Some(300_000));
    let id = engine.add(&swarm.link).unwrap();
    until("some of it", || engine.download(id).unwrap().downloaded_bytes > 0);
    let path = engine.download(id).unwrap().path;
    assert!(path.exists());
    engine.remove(id, false);
    until("the file to go", || !path.exists());
}

#[test]
fn a_torrent_waits_without_a_network_and_carries_on_with_one() {
    let swarm = swarm();
    let engine = engine(swarm.dir.path());
    let all: Vec<Network> = engine.networks().into_iter().map(|n| n.network).collect();
    engine.set_speed_limit(Some(500_000));
    let id = engine.add(&swarm.link).unwrap();
    until("some of it", || engine.download(id).unwrap().downloaded_bytes > 200_000);
    engine.set_networks_off(all.iter().map(|n| n.id.clone()));
    until("waiting", || engine.download(id).unwrap().waiting);
    std::thread::sleep(Duration::from_secs(1));
    let at = engine.networks()[0].session_bytes;
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(engine.networks()[0].session_bytes, at, "it went on over a network that is off");
    engine.set_speed_limit(None);
    engine.set_networks_off([]);
    let back = Instant::now();
    until("the rest", || engine.download(id).unwrap().status == Status::Completed);
    assert!(back.elapsed() < Duration::from_secs(20), "it took {:?} to pick up again", back.elapsed());
    assert_eq!(std::fs::read(swarm.dir.path().join("got/film.bin")).unwrap(), swarm.data);
}

/// Paused, resumed, cut off, restarted, taken off and added again at random: the file is right in
/// the end, and nothing else is left in the folder. (`BG_SEED=n` tries another run.)
#[test]
fn a_torrent_survives_whatever_is_done_to_it() {
    let swarm = swarm();
    let dir = tempfile::tempdir().unwrap();
    let seed: u64 = std::env::var("BG_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut dice = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut roll = move |sides: u64| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        (dice >> 11) % sides
    };
    let network = || vec![Network { id: if cfg!(target_os = "macos") { "lo0" } else { "lo" }.into(), label: "Loopback".into(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() }];
    let mut one = engine(dir.path());
    let mut id = one.add(&swarm.link).unwrap();
    let mut done = Vec::new();
    for _ in 0..25 {
        let what = roll(8);
        done.push(what);
        match what {
            0 | 1 => one.pause(id),
            2 | 3 => one.resume(id),
            4 => one.set_networks(if roll(2) == 0 { Vec::new() } else { network() }),
            5 => one.set_speed_limit([None, Some(800_000)][roll(2) as usize]),
            6 => {
                drop(one);
                one = engine(dir.path());
                id = one.downloads()[0].id;
            }
            _ => {
                one.remove(id, true);
                id = one.add(&swarm.link).unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(30 + roll(500)));
    }
    one.set_networks(network());
    one.set_speed_limit(None);
    let began = Instant::now();
    loop {
        let now = one.download(id).unwrap();
        match now.status {
            Status::Completed => break,
            Status::Paused | Status::Failed(_) => one.resume(id),
            _ => {}
        }
        assert!(began.elapsed() < Duration::from_secs(60), "seed {seed}: stuck after {done:?}: {now:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    let at = one.download(id).unwrap().path;
    assert!(std::fs::read(&at).unwrap() == swarm.data, "seed {seed}: the file is wrong after {done:?}");
    drop(one);
    let top = |path: &Path| std::fs::read_dir(path).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
    assert_eq!(top(at.parent().unwrap()).iter().filter(|n| !n.starts_with('.') && *n != "state").count(), 1, "seed {seed}: left behind after {done:?}: {:?}", top(at.parent().unwrap()));
}

/// The library puts off someone it lost for ten seconds, then a minute, then six: the app turns to
/// them again itself when nothing arrives.
#[test]
fn a_torrent_gone_quiet_asks_everyone_again() {
    use std::io::Write;
    let swarm = swarm();
    // The only one who has the file hangs up on the first three calls.
    let door = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (at, has) = (door.local_addr().unwrap(), SocketAddr::new(Ipv4Addr::LOCALHOST.into(), swarm._sessions[0].listen_addr().unwrap().port()));
    std::thread::spawn(move || {
        for (n, caller) in door.incoming().flatten().enumerate() {
            if n < 3 {
                continue;
            }
            let there = std::net::TcpStream::connect(has).unwrap();
            for (mut from, mut to) in [(caller.try_clone().unwrap(), there.try_clone().unwrap()), (there, caller)] {
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut from, &mut to);
                    let _ = to.flush();
                    let _ = to.shutdown(std::net::Shutdown::Both);
                });
            }
        }
    });
    let (tracker, _) = tracker(at, at);
    let file = std::fs::read(swarm.dir.path().join("film.torrent")).unwrap();
    let info = file.windows(6).position(|w| w == b"4:info").unwrap();
    let url = format!("udp://{tracker}/announce");
    let path = swarm.dir.path().join("other.torrent");
    std::fs::write(&path, [format!("d8:announce{}:{url}", url.len()).as_bytes(), &file[info..]].concat()).unwrap();
    let engine = engine(swarm.dir.path());
    let id = engine.add(&bandwidthgoblin_core::torrent_file_link(&path).unwrap()).unwrap();
    until("the download", || engine.download(id).unwrap().status == Status::Completed);
    assert!(std::fs::read(engine.download(id).unwrap().path).unwrap() == swarm.data);
}

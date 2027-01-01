//! The engine against a real HTTP server on this machine: whole downloads, checked byte for
//! byte. As in Plexo's e2e tests, nothing here is retried: a download test that only passes
//! sometimes is a failing test.

use bandwidthgoblin_core::{Choices, DownloadView, Engine, EngineConfig, Network, NetworkKind, Status, PART_SUFFIX};
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MIB: usize = 1024 * 1024;

/// How the test server misbehaves.
#[derive(Default)]
struct Behaviour {
    /// Bytes a second down each connection; 0 is as fast as it goes.
    throttle: AtomicU64,
    /// Ignores Range and always sends the whole file with 200.
    no_ranges: AtomicBool,
    /// Every third ranged request is answered 503, and every fourth is cut off half way.
    chaos: AtomicBool,
    /// Answers everything 404.
    gone: AtomicBool,
    /// Until this many milliseconds after the server started, ranged requests are answered
    /// 429 with "Retry-After: 1".
    busy_until_ms: AtomicU64,
    /// The first, one-byte request is refused while busy too.
    busy_from_the_start: AtomicBool,
    /// The most ranged requests it answers at a time; past them it says 429, "Retry-After: 2". 0: any.
    most_at_once: AtomicU64,
    now_at_once: AtomicU64,
    refusals: AtomicU64,
    requests: AtomicU64,
    body_bytes: AtomicU64,
}

struct Server {
    addr: SocketAddr,
    data: Arc<Vec<u8>>,
    behaviour: Arc<Behaviour>,
    started: Instant,
    _runtime: tokio::runtime::Runtime,
}

impl Server {
    fn start(size: usize) -> Self {
        // Not compressible and not periodic, so a block written to the wrong place shows.
        let mut state = 0x2545F4914F6CDD1Du64;
        let data: Arc<Vec<u8>> = Arc::new(
            (0..size)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    (state >> 24) as u8
                })
                .collect(),
        );
        let behaviour = Arc::new(Behaviour::default());
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = runtime.block_on(tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let addr = listener.local_addr().unwrap();
        let (served, how) = (data.clone(), behaviour.clone());
        let started = Instant::now();
        runtime.spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { return };
                tokio::spawn(serve(socket, served.clone(), how.clone(), started));
            }
        });
        Self { addr, data, behaviour, started, _runtime: runtime }
    }

    fn url(&self, name: &str) -> String {
        format!("http://{}/{name}", self.addr)
    }

    fn sha(&self) -> Vec<u8> {
        Sha256::digest(&self.data[..]).to_vec()
    }
}

async fn serve(mut socket: tokio::net::TcpStream, data: Arc<Vec<u8>>, how: Arc<Behaviour>, started: Instant) {
    let mut buffer = Vec::new();
    loop {
        // One request's head.
        let head_end = loop {
            if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let mut chunk = [0u8; 4096];
            match socket.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
        buffer.drain(..head_end);
        let count = how.requests.fetch_add(1, Ordering::Relaxed) + 1;

        let range = head
            .lines()
            .find_map(|line| line.to_ascii_lowercase().strip_prefix("range: bytes=").map(str::to_string))
            .and_then(|range| {
                let (from, to) = range.trim().split_once('-')?;
                let from: usize = from.parse().ok()?;
                let to: usize = if to.is_empty() { data.len() - 1 } else { to.parse().ok()? };
                Some((from, to.min(data.len() - 1)))
            })
            .filter(|_| !how.no_ranges.load(Ordering::Relaxed));

        if how.gone.load(Ordering::Relaxed) {
            let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
            continue;
        }
        // The one-byte probe is always answered, so chaos only hits the download itself.
        let probing = matches!(range, Some((0, 0)));
        if (!probing || how.busy_from_the_start.load(Ordering::Relaxed)) && (started.elapsed().as_millis() as u64) < how.busy_until_ms.load(Ordering::Relaxed) {
            how.refusals.fetch_add(1, Ordering::Relaxed);
            let _ = socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n").await;
            continue;
        }
        let _place = {
            let most = how.most_at_once.load(Ordering::Relaxed);
            let place = Place(how.clone(), how.now_at_once.fetch_add(1, Ordering::Relaxed));
            if most > 0 && !probing && place.1 >= most {
                how.refusals.fetch_add(1, Ordering::Relaxed);
                let _ = socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 2\r\nContent-Length: 0\r\n\r\n").await;
                continue;
            }
            place
        };
        let chaos = how.chaos.load(Ordering::Relaxed) && !probing;
        if chaos && count % 3 == 0 {
            let _ = socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n").await;
            continue;
        }
        let (status, from, to) = match range {
            Some((from, to)) => ("206 Partial Content", from, to),
            None => ("200 OK", 0, data.len() - 1),
        };
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nETag: \"test-v1\"\r\nContent-Disposition: attachment; filename=\"test file.bin\"\r\n",
            to - from + 1
        );
        if range.is_some() {
            response += &format!("Content-Range: bytes {from}-{to}/{}\r\n", data.len());
        }
        response += "\r\n";
        if socket.write_all(response.as_bytes()).await.is_err() {
            return;
        }
        let cut_at = if chaos && count % 4 == 0 { from + (to - from) / 2 } else { usize::MAX };
        let mut at = from;
        while at <= to {
            if at >= cut_at {
                return; // drops the connection mid-body
            }
            let end = (at + 16 * 1024).min(to + 1);
            if socket.write_all(&data[at..end]).await.is_err() {
                return;
            }
            how.body_bytes.fetch_add((end - at) as u64, Ordering::Relaxed);
            let throttle = how.throttle.load(Ordering::Relaxed);
            if throttle > 0 {
                tokio::time::sleep(Duration::from_secs_f64((end - at) as f64 / throttle as f64)).await;
            }
            at = end;
        }
    }
}

/// One request being answered.
struct Place(Arc<Behaviour>, u64);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.now_at_once.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Fixture {
    engine: Engine,
    data: tempfile::TempDir,
    downloads: tempfile::TempDir,
}

/// Two "networks" that both leave through loopback: what the engine sees as two ways out.
fn two_networks() -> Vec<Network> {
    ["net-a", "net-b"]
        .map(|id| Network { id: id.into(), label: id.into(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() })
        .to_vec()
}

fn engine_in(data: &Path, downloads: &Path) -> Engine {
    Engine::new(EngineConfig { data_dir: data.into(), download_dir: downloads.into(), networks: Some(two_networks()) }).unwrap()
}

fn fixture() -> Fixture {
    let (data, downloads) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    Fixture { engine: engine_in(data.path(), downloads.path()), data, downloads }
}

/// Waits until `done` says so, failing the test after `secs`.
fn wait_for(engine: &Engine, id: u64, secs: u64, what: &str, done: impl Fn(&DownloadView) -> bool) -> DownloadView {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let view = engine.download(id).expect("the download is listed");
        if done(&view) {
            return view;
        }
        if let Status::Failed(message) = &view.status {
            panic!("waiting for {what}, the download failed: {message}");
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}: {view:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn sha_of(path: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

fn part_of(path: &Path) -> std::path::PathBuf {
    format!("{}{PART_SUFFIX}", path.display()).into()
}

#[test]
fn downloads_a_file_over_two_networks() {
    let server = Server::start(12 * MIB);
    // Slow enough per connection that both networks have to take part.
    server.behaviour.throttle.store(600_000, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("whatever")).unwrap();
    let view = wait_for(&fx.engine, id, 60, "completion", |v| v.status == Status::Completed);

    assert_eq!(view.file_name, "test file.bin", "named by Content-Disposition");
    assert_eq!(view.path, fx.downloads.path().join("test file.bin"));
    assert_eq!(view.total_bytes, Some(12 * MIB as u64));
    assert_eq!(view.downloaded_bytes, 12 * MIB as u64);
    assert_eq!(sha_of(&view.path), server.sha(), "the file is byte-for-byte what the server has");
    assert!(!part_of(&view.path).exists(), "the part file is gone");
    assert_eq!(view.blocks.len(), 12);

    // Both networks delivered a real share, and the shares add up to the file.
    assert_eq!(view.by_network.len(), 2, "{:?}", view.by_network);
    assert_eq!(view.by_network.iter().map(|(_, bytes)| bytes).sum::<u64>(), 12 * MIB as u64);
    for (network, bytes) in &view.by_network {
        assert!(*bytes >= MIB as u64, "{network} delivered only {bytes} bytes");
    }
}

#[test]
fn pause_keeps_progress_and_resume_fetches_only_the_rest() {
    let server = Server::start(8 * MIB);
    server.behaviour.throttle.store(250_000, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&fx.engine, id, 30, "a third of the file", |v| v.downloaded_bytes > 3 * MIB as u64);

    fx.engine.pause(id);
    let paused = wait_for(&fx.engine, id, 5, "the pause", |v| v.status == Status::Paused && v.streams == 0);
    assert!(part_of(&paused.path).exists(), "the part file is kept");
    assert!(!paused.path.exists());
    std::thread::sleep(Duration::from_millis(400));
    let later = fx.engine.download(id).unwrap();
    assert_eq!(later.downloaded_bytes, paused.downloaded_bytes, "nothing arrives while paused");
    let sent_before = server.behaviour.body_bytes.load(Ordering::Relaxed);

    server.behaviour.throttle.store(0, Ordering::Relaxed);
    fx.engine.resume(id);
    let done = wait_for(&fx.engine, id, 30, "completion", |v| {
        assert!(v.downloaded_bytes >= paused.downloaded_bytes, "progress never goes backwards on resume");
        v.status == Status::Completed
    });
    assert_eq!(sha_of(&done.path), server.sha());

    // What was fetched after the resume is what was missing, not the whole file again.
    let sent_after = server.behaviour.body_bytes.load(Ordering::Relaxed) - sent_before;
    let missing = 8 * MIB as u64 - paused.downloaded_bytes;
    assert!(sent_after <= missing + MIB as u64, "re-fetched {sent_after} bytes for {missing} missing");
}

#[test]
fn a_download_carries_on_after_the_app_restarts() {
    let server = Server::start(8 * MIB);
    server.behaviour.throttle.store(250_000, Ordering::Relaxed);
    let (data, downloads) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

    let engine = engine_in(data.path(), downloads.path());
    let id = engine.add(&server.url("a.bin")).unwrap();
    let before = wait_for(&engine, id, 30, "some of the file", |v| v.downloaded_bytes > 2 * MIB as u64);
    drop(engine); // the app closes mid-download
    // The server notices its old connections are gone on its next write to each; only what it
    // sends after that belongs to the restarted app.
    std::thread::sleep(Duration::from_millis(400));

    let sent_before = server.behaviour.body_bytes.load(Ordering::Relaxed);
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    let engine = engine_in(data.path(), downloads.path());
    let restored = engine.download(id).expect("the download is still listed");
    assert!(restored.downloaded_bytes >= 2 * MIB as u64, "its progress was saved: {restored:?}");
    let done = wait_for(&engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
    let sent_after = server.behaviour.body_bytes.load(Ordering::Relaxed) - sent_before;
    assert!(sent_after <= 8 * MIB as u64 - before.downloaded_bytes + 2 * MIB as u64, "re-fetched {sent_after} bytes");
}

#[test]
fn a_part_file_that_was_cut_short_is_not_built_on() {
    let server = Server::start(8 * MIB);
    server.behaviour.throttle.store(250_000, Ordering::Relaxed);
    let (data, downloads) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let engine = engine_in(data.path(), downloads.path());
    let id = engine.add(&server.url("a.bin")).unwrap();
    let before = wait_for(&engine, id, 30, "some of the file", |v| v.downloaded_bytes > 2 * MIB as u64);
    drop(engine);
    // A crash or a full disk: the list says more is there than is.
    std::fs::File::options().write(true).open(part_of(&before.path)).unwrap().set_len(1000).unwrap();
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    let engine = engine_in(data.path(), downloads.path());
    let done = wait_for(&engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
}

#[test]
fn with_room_only_on_a_network_that_is_away_a_download_waits_for_it() {
    for whole in [false, true] {
        let server = Server::start(6 * MIB);
        server.behaviour.no_ranges.store(whole, Ordering::Relaxed);
        server.behaviour.throttle.store(400_000, Ordering::Relaxed);
        let f = fixture();
        let all = two_networks();
        f.engine.set_networks(vec![all[0].clone()]);
        f.engine.set_data_caps([(all[0].id.clone(), MIB as u64)].into());
        let id = f.engine.add(&server.url("a.bin")).unwrap();
        let view = wait_for(&f.engine, id, 20, "the limit", |v| v.waiting);
        assert!(!matches!(view.status, Status::Failed(_)));
        // One added now waits too.
        let second = f.engine.add(&server.url("b.bin")).unwrap();
        wait_for(&f.engine, second, 5, "waiting", |v| v.waiting);
        std::thread::sleep(Duration::from_millis(600));
        let at = f.engine.download(id).unwrap().downloaded_bytes;
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(f.engine.download(id).unwrap().downloaded_bytes, at, "it stops at the limit");
        server.behaviour.throttle.store(0, Ordering::Relaxed);
        f.engine.set_networks(all.clone());
        for id in [id, second] {
            let view = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
            assert_eq!(sha_of(&view.path), server.sha());
        }
    }
}

#[test]
fn a_server_without_ranges_still_downloads_in_one_piece() {
    let server = Server::start(3 * MIB);
    server.behaviour.no_ranges.store(true, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let done = wait_for(&fx.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(done.blocks.len(), 1);
    assert_eq!(sha_of(&done.path), server.sha());
}

#[test]
fn refusals_and_dropped_connections_dont_corrupt_the_file() {
    let server = Server::start(16 * MIB);
    server.behaviour.chaos.store(true, Ordering::Relaxed);
    server.behaviour.throttle.store(2_000_000, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let done = wait_for(&fx.engine, id, 90, "completion", |v| v.status == Status::Completed);
    assert_eq!(done.downloaded_bytes, 16 * MIB as u64);
    assert_eq!(sha_of(&done.path), server.sha());
}

#[test]
fn a_busy_server_is_left_alone_for_as_long_as_it_asks() {
    let server = Server::start(4 * MIB);
    // Busy for the next 1.5 s, asking each time to be left alone for a second.
    let busy_until = server.started.elapsed().as_millis() as u64 + 1500;
    server.behaviour.busy_until_ms.store(busy_until, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let done = wait_for(&fx.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
    // Four streams started; each network stops asking once it is told to wait, so the server is
    // asked at most twice by each stream (once before the wait, once during the second round),
    // not hammered every few hundred milliseconds.
    let refusals = server.behaviour.refusals.load(Ordering::Relaxed);
    assert!((1..=8).contains(&refusals), "{refusals} requests were refused");
}

#[test]
fn a_server_with_room_for_few_streams_keeps_those_busy() {
    let server = Server::start(32 * MIB);
    server.behaviour.most_at_once.store(4, Ordering::Relaxed);
    server.behaviour.throttle.store(1_000_000, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    // At 4 MB/s, 8 s without a pause; the rest is for finding out how many it takes.
    let start = Instant::now();
    let done = wait_for(&fx.engine, id, 40, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
    let refusals = server.behaviour.refusals.load(Ordering::Relaxed);
    println!("{:?}, {refusals} refused", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(16) && refusals < 40, "{:?}, {refusals} refused", start.elapsed());
}

#[test]
fn a_server_too_busy_for_the_first_request_is_asked_again_later() {
    let server = Server::start(MIB);
    // Every request is refused (429) for the next 3 s, the very first one included.
    server.behaviour.busy_from_the_start.store(true, Ordering::Relaxed);
    server.behaviour.busy_until_ms.store(server.started.elapsed().as_millis() as u64 + 3000, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let done = wait_for(&fx.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
    // It waited instead of asking over and over: a handful of refusals, not hundreds.
    let refusals = server.behaviour.refusals.load(Ordering::Relaxed);
    assert!((1..=6).contains(&refusals), "{refusals} requests were refused");
}

/// Without a folder of the user's own, files are sorted into BandwidthGoblin; with one, they go just
/// there. What is on the list already stays where it is.
#[test]
fn files_are_sorted_until_a_folder_is_chosen() {
    let server = Server::start(12 * MIB);
    server.behaviour.throttle.store(600_000, Ordering::Relaxed);
    let (data, downloads) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let at = |name: &str| downloads.path().join(name);
    let everything = || {
        let (mut found, mut folders) = (Vec::new(), vec![downloads.path().to_path_buf()]);
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                found.push(entry.strip_prefix(downloads.path()).unwrap().to_string_lossy().replace('\\', "/"));
                if entry.is_dir() { folders.push(entry) }
            }
        }
        found.sort();
        found
    };
    let engine = engine_in(data.path(), downloads.path());
    // One begun by a version that put everything straight into Downloads.
    let old = engine.add(&server.url("old.bin")).unwrap();
    wait_for(&engine, old, 20, "a start", |v| v.downloaded_bytes > MIB as u64);
    drop(engine);
    let engine = engine_in(data.path(), downloads.path());
    engine.set_sorted_dir(downloads.path().into());
    assert_eq!(engine.download_dir(), at("BandwidthGoblin"));
    assert_eq!(everything(), ["test file.bin.bgpart"], "a folder was made before it was needed");
    engine.resume(old);
    // Two of the same name, as the server calls it: next to each other, in the folder for their kind.
    let new = [engine.add(&server.url("a")).unwrap(), engine.add(&server.url("b")).unwrap()];
    for id in new.into_iter().chain([old]) {
        let view = wait_for(&engine, id, 90, "completion", |v| v.status == Status::Completed);
        assert_eq!(sha_of(&view.path), server.sha());
    }
    assert_eq!(everything(), ["BandwidthGoblin", "BandwidthGoblin/Other", "BandwidthGoblin/Other/test file (1).bin", "BandwidthGoblin/Other/test file.bin", "test file.bin"]);
    // Cancelled halfway, or deleted: the folders made for it go with it.
    server.behaviour.throttle.store(100_000, Ordering::Relaxed);
    engine.remove_all(&new, true);
    let third = engine.add(&server.url("c")).unwrap();
    wait_for(&engine, third, 20, "a start", |v| v.downloaded_bytes > 0);
    engine.remove(third, false);
    let deadline = Instant::now() + Duration::from_secs(10);
    while everything() != ["test file.bin"] {
        assert!(Instant::now() < deadline, "left behind: {:?}", everything());
        std::thread::sleep(Duration::from_millis(20));
    }
    // A folder of the user's own is sorted as well.
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    std::fs::create_dir(at("mine")).unwrap();
    engine.set_download_dir(at("mine"));
    let id = engine.add(&server.url("d")).unwrap();
    let view = wait_for(&engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert_eq!(view.path, at("mine/BandwidthGoblin/Other/test file.bin"));
    // Choosing the app's own folder doesn't put another one inside it.
    engine.set_download_dir(at("mine/BandwidthGoblin"));
    assert_eq!(engine.download_dir(), at("mine/BandwidthGoblin"));
    let id = engine.add(&server.url("e")).unwrap();
    wait_for(&engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert_eq!(everything(), ["mine", "mine/BandwidthGoblin", "mine/BandwidthGoblin/Other", "mine/BandwidthGoblin/Other/test file (1).bin", "mine/BandwidthGoblin/Other/test file.bin", "test file.bin"]);
}

/// What a file's server sent, and one twentieth more for the wrapping, is what counts as used.
#[test]
fn the_data_used_is_what_the_server_sent() {
    let server = Server::start(24 * MIB);
    server.behaviour.throttle.store(2 * MIB as u64, Ordering::Relaxed);
    let f = fixture();
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 60, "completion", |v| v.status == Status::Completed);
    let used: u64 = f.engine.networks().iter().map(|n| n.used_bytes).sum();
    let sent = server.behaviour.body_bytes.load(Ordering::Relaxed);
    let ratio = used as f64 / (sent as f64 * 1.05);
    assert!((0.98..=1.001).contains(&ratio), "{used} used, {sent} sent: {ratio}");
}

#[test]
fn a_network_at_its_data_limit_is_left_alone_and_the_count_outlives_the_app() {
    let server = Server::start(12 * MIB);
    server.behaviour.throttle.store(600_000, Ordering::Relaxed);
    let (data, downloads) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let engine = engine_in(data.path(), downloads.path());
    let limited = engine.networks()[0].network.id.clone();
    engine.set_data_caps([(limited.clone(), 2 * MIB as u64)].into());
    let id = engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&engine, id, 90, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
    // It stopped at its limit, give or take the pieces already on their way; the other finished the file.
    let brought = view.by_network.iter().find(|(id, _)| *id == limited).map_or(0, |(_, bytes)| *bytes);
    assert!((2 * MIB as u64..=6 * MIB as u64).contains(&brought), "the limited network brought {brought} bytes");
    let seen = engine.networks().into_iter().find(|n| n.network.id == limited).unwrap();
    assert!(seen.over_limit && seen.used_bytes >= 2 * MIB as u64, "{} used, over: {}", seen.used_bytes, seen.over_limit);
    let used = seen.used_bytes;
    drop(engine);

    // The app opens again: the count is still there, and with every network at its limit nothing is fetched.
    let engine = engine_in(data.path(), downloads.path());
    let again = engine.networks();
    assert_eq!(again.iter().find(|n| n.network.id == limited).unwrap().used_bytes, used);
    engine.set_data_caps(again.iter().map(|n| (n.network.id.clone(), 1)).collect());
    let id = engine.add(&server.url("b.bin")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Status::Failed(message) = engine.download(id).unwrap().status {
            assert!(message.contains("data limit"), "{message}");
            break;
        }
        assert!(Instant::now() < deadline, "never stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Starting the count again lets downloads through.
    engine.reset_data_used(None);
    engine.set_data_caps(Default::default());
    engine.resume(id);
    wait_for_or_fail(&engine, id);
}

fn wait_for_or_fail(engine: &Engine, id: u64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while engine.download(id).unwrap().status != Status::Completed {
        assert!(Instant::now() < deadline, "never finished: {:?}", engine.download(id).unwrap().status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_missing_file_fails_with_a_plain_message() {
    let server = Server::start(MIB);
    server.behaviour.gone.store(true, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Status::Failed(message) = fx.engine.download(id).unwrap().status {
            assert!(message.contains("isn't there"), "{message}");
            break;
        }
        assert!(Instant::now() < deadline, "never failed");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::fs::read_dir(fx.downloads.path()).unwrap().next().is_none(), "nothing was created");
}

#[test]
fn removing_a_download_deletes_its_part_file() {
    let server = Server::start(8 * MIB);
    server.behaviour.throttle.store(200_000, Ordering::Relaxed);
    let fx = fixture();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&fx.engine, id, 30, "some of the file", |v| v.downloaded_bytes > MIB as u64);
    assert!(part_of(&view.path).exists());

    fx.engine.remove(id, true);
    assert!(fx.engine.download(id).is_none());
    // Gone at once, not only when the streams have wound down: the app may be closed right after.
    #[cfg(unix)]
    assert!(!part_of(&view.path).exists(), "the part file outlived the removal");
    let deadline = Instant::now() + Duration::from_secs(5);
    while part_of(&view.path).exists() {
        assert!(Instant::now() < deadline, "the part file was left behind");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!view.path.exists());
    assert!(fx.data.path().join("engine.json").exists() || fx.engine.downloads().is_empty());
}

#[test]
fn the_speed_limit_holds() {
    let server = Server::start(3 * MIB);
    let fx = fixture();
    fx.engine.set_speed_limit(Some(MIB as u64));
    let started = Instant::now();
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&fx.engine, id, 30, "completion", |v| v.status == Status::Completed);
    let secs = started.elapsed().as_secs_f64();
    // 3 MiB at 1 MiB/s: about 3 s. Unlimited, loopback does it in milliseconds.
    assert!((2.5..6.0).contains(&secs), "took {secs:.2}s");
}

#[test]
fn the_queue_runs_only_as_many_as_allowed() {
    let server = Server::start(4 * MIB);
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    let fx = fixture();
    fx.engine.set_max_active(1);
    let first = fx.engine.add(&server.url("a.bin")).unwrap();
    let second = fx.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&fx.engine, first, 30, "the first to start", |v| v.downloaded_bytes > 0);
    assert_eq!(fx.engine.download(second).unwrap().status, Status::Queued, "the second waits its turn");

    server.behaviour.throttle.store(0, Ordering::Relaxed);
    let a = wait_for(&fx.engine, first, 30, "the first", |v| v.status == Status::Completed);
    let b = wait_for(&fx.engine, second, 30, "the second", |v| v.status == Status::Completed);
    // Same name from the server: the second gets its own file rather than overwriting.
    assert_eq!(a.path.file_name().unwrap(), "test file.bin");
    assert_eq!(b.path.file_name().unwrap(), "test file (1).bin");
    assert_eq!(sha_of(&b.path), server.sha());
}

#[test]
fn only_http_links_are_accepted() {
    let fx = fixture();
    assert!(fx.engine.add("not a link").is_err());
    assert!(fx.engine.add("ftp://example.com/file").is_err());
    assert!(fx.engine.downloads().is_empty());
}

fn brought(engine: &Engine, id: u64, network: &str) -> u64 {
    engine.download(id).unwrap().by_network.iter().find(|(n, _)| n == network).map_or(0, |(_, bytes)| *bytes)
}

#[test]
fn a_network_connected_during_a_download_joins_it() {
    // Big enough that the first network can't have taken every block before the second is there.
    let server = Server::start(64 * MIB);
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    let f = fixture();
    let [one, two] = <[Network; 2]>::try_from(two_networks()).unwrap();
    let names = [one.id.clone(), two.id.clone()];
    f.engine.set_networks(vec![one.clone()]);
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 20, "a start", |v| v.downloaded_bytes > MIB as u64);
    assert_eq!(brought(&f.engine, id, &names[1]), 0);
    f.engine.set_networks(vec![one, two]);
    let view = wait_for(&f.engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
    assert!(brought(&f.engine, id, &names[1]) > 2 * MIB as u64, "{:?}", view.by_network);
}

/// One that is connected but leads nowhere yet (a phone whose hotspot isn't on, say) is said to be
/// stuck, and joins the same download once it works.
#[test]
fn a_network_that_leads_nowhere_at_first_joins_once_it_works() {
    let server = Server::start(64 * MIB);
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    let f = fixture();
    let [one, two] = <[Network; 2]>::try_from(two_networks()).unwrap();
    let late = two.id.clone();
    let stuck = |f: &Fixture| f.engine.networks().into_iter().map(|n| n.stuck).collect::<Vec<_>>();
    f.engine.set_networks(vec![one.clone()]);
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 20, "a start", |v| v.downloaded_bytes > MIB as u64);
    // From an IPv6 address there is no way to the server's IPv4 one.
    f.engine.set_networks(vec![one.clone(), Network { address: std::net::Ipv6Addr::LOCALHOST.into(), ..two.clone() }]);
    wait_for(&f.engine, id, 20, "it to be stuck", |_| stuck(&f) == [false, true]);
    assert_eq!(brought(&f.engine, id, &late), 0);
    f.engine.set_networks(vec![one, two]);
    wait_for(&f.engine, id, 20, "it to join", |_| brought(&f.engine, id, &late) > MIB as u64);
    assert_eq!(stuck(&f), [false, false]);
    let view = wait_for(&f.engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
}

/// Connected while the server is still being asked about the file, it isn't taken for one that
/// had nothing to offer.
#[test]
fn a_network_connected_just_as_a_download_starts_joins_it() {
    let server = Server::start(64 * MIB);
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    // The first answer, and so the start, is a second away.
    server.behaviour.busy_from_the_start.store(true, Ordering::Relaxed);
    server.behaviour.busy_until_ms.store(1000, Ordering::Relaxed);
    let f = fixture();
    let [one, two] = <[Network; 2]>::try_from(two_networks()).unwrap();
    let late = two.id.clone();
    f.engine.set_networks(vec![one.clone()]);
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    f.engine.set_networks(vec![one, two]);
    wait_for(&f.engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert!(brought(&f.engine, id, &late) > 2 * MIB as u64);
}

#[test]
fn a_network_that_goes_away_lets_go_at_once_and_the_others_finish() {
    // Once by being disconnected, once by being switched off.
    for unplug in [true, false] {
        let server = Server::start(16 * MIB);
        server.behaviour.throttle.store(300_000, Ordering::Relaxed);
        let f = fixture();
        let all = two_networks();
        let gone = all[1].id.clone();
        let id = f.engine.add(&server.url("a.bin")).unwrap();
        wait_for(&f.engine, id, 20, "both networks", |v| v.by_network.len() == 2 && v.downloaded_bytes > 2 * MIB as u64);
        if unplug {
            f.engine.set_networks(vec![all[0].clone()]);
        } else {
            f.engine.set_networks_off([gone.clone()]);
        }
        std::thread::sleep(Duration::from_millis(300));
        let at = brought(&f.engine, id, &gone);
        let seen = f.engine.networks().into_iter().find(|n| n.network.id == gone).unwrap();
        assert_eq!((seen.connected, seen.selected), (!unplug, false));
        let view = wait_for(&f.engine, id, 60, "completion", |v| v.status == Status::Completed);
        assert_eq!(brought(&f.engine, id, &gone), at, "it went on after it was gone");
        assert_eq!(sha_of(&view.path), server.sha());
        // Taken off the list, it stays off.
        if unplug {
            f.engine.forget_network(&gone);
            assert_eq!(f.engine.networks().len(), 1);
        }
    }
}

#[test]
fn with_every_network_off_a_download_waits_and_then_carries_on() {
    let server = Server::start(12 * MIB);
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    let f = fixture();
    let all = two_networks();
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 20, "a start", |v| v.downloaded_bytes > MIB as u64);
    // One is unplugged; the other was switched off and must not be used instead.
    f.engine.set_networks_off([all[1].id.clone()]);
    f.engine.set_networks(vec![all[1].clone()]);
    wait_for(&f.engine, id, 5, "waiting", |v| v.waiting);
    let at = f.engine.download(id).unwrap().downloaded_bytes;
    let had = brought(&f.engine, id, &all[1].id);
    // One added meanwhile waits as well.
    let second = f.engine.add(&server.url("b.bin")).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(f.engine.download(id).unwrap().downloaded_bytes, at);
    assert!(f.engine.download(second).unwrap().waiting);
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    // Nothing connected at all is waited out too.
    f.engine.set_networks(vec![]);
    std::thread::sleep(Duration::from_millis(600));
    assert!(f.engine.download(id).unwrap().waiting);
    f.engine.set_networks(all.clone());
    for id in [id, second] {
        let view = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
        assert!(!view.waiting);
        assert_eq!(sha_of(&view.path), server.sha());
    }
    // The one that is off brought nothing more.
    assert_eq!((brought(&f.engine, id, &all[1].id), brought(&f.engine, second, &all[1].id)), (had, 0));
}

/// A VPN that comes on is the only network then. This one leads nowhere, so whatever still arrives,
/// or still reaches the server, went around it.
#[test]
fn nothing_of_a_file_goes_around_a_vpn() {
    let server = Server::start(12 * MIB);
    let f = fixture();
    let own = two_networks();
    // (Of the other kind of address: this server can't be reached from it.)
    let vpn = vec![Network { id: "utun99".into(), label: bandwidthgoblin_core::net::VPN.into(), kind: NetworkKind::Other, address: std::net::Ipv6Addr::LOCALHOST.into() }];
    // On before the start: the server never hears of it.
    f.engine.set_networks(vpn.clone());
    let early = f.engine.add(&server.url("early.bin")).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!((server.behaviour.requests.load(Ordering::Relaxed), f.engine.download(early).unwrap().downloaded_bytes), (0, 0));
    f.engine.remove(early, true);
    // On halfway: what is open ends at once, and nothing new begins.
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    f.engine.set_networks(own.clone());
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 20, "a start", |v| v.downloaded_bytes > MIB as u64);
    f.engine.set_networks(vpn);
    std::thread::sleep(Duration::from_millis(300));
    let then = (server.behaviour.requests.load(Ordering::Relaxed), f.engine.download(id).unwrap().downloaded_bytes);
    std::thread::sleep(Duration::from_secs(4));
    let now = f.engine.download(id).unwrap();
    assert_eq!((server.behaviour.requests.load(Ordering::Relaxed), now.downloaded_bytes), then);
    // Off again: it goes on to the end, by itself unless it had given up.
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    f.engine.set_networks(own);
    assert!(!matches!(now.status, Status::Failed(_)), "{:?}", now.status);
    let view = wait_for(&f.engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
}

#[test]
fn a_file_in_one_piece_moves_to_another_network() {
    let server = Server::start(4 * MIB);
    server.behaviour.no_ranges.store(true, Ordering::Relaxed);
    server.behaviour.throttle.store(MIB as u64, Ordering::Relaxed);
    let f = fixture();
    let all = two_networks();
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&f.engine, id, 20, "a start", |v| v.downloaded_bytes > MIB as u64 / 2);
    let first = view.by_network[0].0.clone();
    f.engine.set_networks(all.into_iter().filter(|n| n.id != first).collect());
    let view = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
    assert_eq!(view.by_network.len(), 1);
    assert_ne!(view.by_network[0].0, first);
}

#[test]
fn nothing_temporary_is_left_behind() {
    // A failure (here: the data limit is reached) of a file that can be carried on, and one that can't.
    for whole in [false, true] {
        let server = Server::start(16 * MIB);
        server.behaviour.no_ranges.store(whole, Ordering::Relaxed);
        server.behaviour.throttle.store(MIB as u64, Ordering::Relaxed);
        let f = fixture();
        let caps = || two_networks().into_iter().map(|n| (n.id, MIB as u64 / 2)).collect();
        f.engine.set_data_caps(caps());
        let id = f.engine.add(&server.url("a.bin")).unwrap();
        wait_for(&f.engine, id, 20, "the limit", |v| matches!(v.status, Status::Failed(_)));
        let left = || std::fs::read_dir(f.downloads.path()).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect::<Vec<_>>();
        assert_eq!(left().len(), usize::from(!whole), "{:?}", left());
        // It can still be tried again.
        server.behaviour.throttle.store(0, Ordering::Relaxed);
        f.engine.set_data_caps(Default::default());
        f.engine.resume(id);
        let view = wait_for(&f.engine, id, 20, "completion", |v| v.status == Status::Completed);
        assert_eq!(sha_of(&view.path), server.sha());
        assert_eq!(left(), ["test file.bin"]);
        // What a crash in the middle of joining a video leaves goes with its download.
        std::fs::write(f.downloads.path().join("test file.bin.bgjoin.pieces"), b"x").unwrap();
        f.engine.remove(id, true);
        assert_eq!(left(), Vec::<String>::new());
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_finished_file_is_marked_as_from_the_internet() {
    let server = Server::start(MIB);
    let f = fixture();
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&f.engine, id, 20, "completion", |v| v.status == Status::Completed);
    #[cfg(target_os = "macos")]
    {
        let mark = std::process::Command::new("xattr").args(["-p", "com.apple.quarantine"]).arg(&view.path).output().unwrap();
        assert!(String::from_utf8_lossy(&mark.stdout).starts_with("0081;"), "{mark:?}");
    }
    #[cfg(windows)]
    assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", view.path.display())).unwrap().contains("ZoneId=3"));
    assert_eq!(sha_of(&view.path), server.sha());
}

#[test]
fn a_new_network_waits_for_a_yes_when_asked_to() {
    let server = Server::start(64 * MIB);
    server.behaviour.throttle.store(MIB as u64 / 4, Ordering::Relaxed);
    let f = fixture();
    let [a, b]: [Network; 2] = two_networks().try_into().unwrap();
    let ids = [a.id.clone(), b.id.clone()];
    f.engine.set_networks_known(Some(vec![ids[0].clone()]));
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 20, "some progress", |v| v.downloaded_bytes > MIB as u64 / 2);
    let carried = |id: &str| f.engine.networks().into_iter().find(|n| n.network.id == id).map_or(0, |n| n.session_bytes);
    assert!(carried(&ids[0]) > 0);
    assert_eq!(carried(&ids[1]), 0, "not used before the yes");
    f.engine.set_networks_known(Some(ids.to_vec()));
    wait_for(&f.engine, id, 20, "the second joins", |_| carried(&ids[1]) > 0);
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    let view = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
}

#[test]
fn a_network_that_reaches_its_limit_while_waiting_does_not_hold_the_file_up() {
    // One network runs out near the end, when it may be idle; what fails then must go to the other.
    let server = Server::start(6 * MIB);
    server.behaviour.chaos.store(true, Ordering::Relaxed);
    server.behaviour.throttle.store(1_500_000, Ordering::Relaxed);
    let fx = fixture();
    let limited = fx.engine.networks()[0].network.id.clone();
    fx.engine.set_data_caps([(limited, MIB as u64)].into());
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&fx.engine, id, 60, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
}

#[test]
fn a_file_in_one_piece_moves_to_the_network_with_room() {
    let server = Server::start(4 * MIB);
    server.behaviour.no_ranges.store(true, Ordering::Relaxed);
    server.behaviour.throttle.store(3_000_000, Ordering::Relaxed);
    let fx = fixture();
    let first = fx.engine.networks()[0].network.id.clone();
    fx.engine.set_data_caps([(first, MIB as u64)].into());
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&fx.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
}

#[test]
fn cancelling_and_adding_again_at_once_keeps_the_new_one() {
    let server = Server::start(6 * MIB);
    server.behaviour.throttle.store(1_500_000, Ordering::Relaxed);
    let fx = fixture();
    for _ in 0..3 {
        let old = fx.engine.add(&server.url("a.bin")).unwrap();
        wait_for(&fx.engine, old, 10, "some bytes", |v| v.downloaded_bytes > 0);
        fx.engine.remove(old, true);
    }
    let id = fx.engine.add(&server.url("a.bin")).unwrap();
    let view = wait_for(&fx.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&view.path), server.sha());
    assert_eq!(std::fs::read_dir(fx.downloads.path()).unwrap().count(), 1, "nothing of the others is left");
}

#[test]
fn many_are_taken_off_the_list_at_once_and_their_files_stay() {
    let server = Server::start(MIB);
    let fx = fixture();
    let ids: Vec<u64> = (0..3).map(|n| fx.engine.add(&server.url(&format!("{n}"))).unwrap()).collect();
    for id in &ids {
        wait_for(&fx.engine, *id, 30, "completion", |v| v.status == Status::Completed);
    }
    fx.engine.remove_all(&ids[..2], false);
    assert_eq!(fx.engine.downloads().len(), 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read_dir(fx.downloads.path()).unwrap().count(), 3);
}

/// A network's own limit holds it back, and only it.
#[test]
fn a_network_keeps_to_its_own_speed_limit() {
    let server = Server::start(12 * MIB);
    let f = fixture();
    let all = two_networks();
    f.engine.set_networks(vec![all[0].clone()]);
    f.engine.set_network_limits([(all[0].id.clone(), 4 * MIB as u64)].into());
    let started = Instant::now();
    let id = f.engine.add(&server.url("a.bin")).unwrap();
    wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
    let alone = started.elapsed().as_secs_f64();
    assert!((2.5..6.0).contains(&alone), "took {alone:.2}s");

    // With another beside it that has none, that one does the work.
    server.behaviour.throttle.store(1_000_000, Ordering::Relaxed);
    f.engine.set_networks(all.clone());
    f.engine.set_network_limits([(all[0].id.clone(), MIB as u64 / 2)].into());
    let id = f.engine.add(&server.url("b.bin")).unwrap();
    let done = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
    assert!(brought(&f.engine, id, &all[1].id) > 3 * brought(&f.engine, id, &all[0].id), "{:?}", done.by_network);
}

#[test]
fn a_download_keeps_to_the_networks_chosen_for_it() {
    let server = Server::start(8 * MIB);
    server.behaviour.throttle.store(600_000, Ordering::Relaxed);
    let f = fixture();
    let all = two_networks();
    let only = |i: usize| Choices { networks: Some(vec![all[i].id.clone()]), ..Default::default() };
    f.engine.set_networks(all.clone());
    let id = f.engine.add_with(&server.url("a.bin"), only(0)).unwrap();
    let done = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(sha_of(&done.path), server.sha());
    assert_eq!(brought(&f.engine, id, &all[1].id), 0);

    // The one chosen isn't there: it waits, though the other is, until it may use that too.
    f.engine.set_networks(vec![all[0].clone()]);
    let id = f.engine.add_with(&server.url("b.bin"), only(1)).unwrap();
    wait_for(&f.engine, id, 10, "waiting", |v| v.waiting);
    f.engine.use_every_network(id);
    let done = wait_for(&f.engine, id, 30, "completion", |v| v.status == Status::Completed);
    assert_eq!(done.networks, None);
    assert_eq!(brought(&f.engine, id, &all[1].id), 0);
}

#[test]
fn all_paused_midway_go_on_together() {
    let f = fixture();
    let server = Server::start(3 * MIB);
    server.behaviour.throttle.store(200_000, Ordering::Relaxed);
    let engine = engine_in(f.data.path(), f.downloads.path());
    engine.set_max_active(3);
    let ids: Vec<u64> = (0..5).map(|n| engine.add(&server.url(&format!("{n}.bin"))).unwrap()).collect();
    for round in 0..6 {
        wait_for(&engine, ids[0], 10, "running", |d| d.status == Status::Downloading && d.speed >= 0.0);
        std::thread::sleep(Duration::from_millis(300 + round * 40));
        engine.pause_all();
        // At once in some rounds, while they are still winding down.
        std::thread::sleep(Duration::from_millis((round % 3) * 200));
        engine.resume_all();
    }
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    for id in ids {
        let done = wait_for(&engine, id, 30, "finished", |d| d.status == Status::Completed);
        assert_eq!(sha_of(&done.path), server.sha());
    }
}

#[test]
fn removing_a_running_download_with_its_files_does_not_hold_the_window_up() {
    let f = fixture();
    let server = Server::start(20 * MIB);
    server.behaviour.throttle.store(300_000, Ordering::Relaxed);
    let engine = engine_in(f.data.path(), f.downloads.path());
    for round in 0..15 {
        let id = engine.add(&server.url(&format!("{round}.bin"))).unwrap();
        if round % 3 > 0 {
            wait_for(&engine, id, 10, "running", |d| d.downloaded_bytes > 0);
        }
        let began = Instant::now();
        engine.remove(id, true);
        assert!(engine.download(id).is_none());
        engine.downloads();
        assert!(began.elapsed() < Duration::from_millis(500), "round {round} took {:?}", began.elapsed());
    }
}

/// The folder may be read-only, or be deleted under the app: nothing is lost, and "Try again" works.
#[cfg(unix)]
#[test]
fn a_folder_that_is_closed_or_gone_costs_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    let server = Server::start(4 * MIB);
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folder = folder.path().join("in");
    std::fs::create_dir_all(&folder).unwrap();
    let engine = engine_in(data.path(), &folder);
    let failed = |id| {
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            // (Looked at once: it may go from queued to starting between two looks.)
            let status = engine.download(id).unwrap().status;
            if !status.is_active() && status != Status::Queued {
                break status;
            }
            assert!(Instant::now() < deadline, "it neither failed nor ended");
            std::thread::sleep(Duration::from_millis(20));
        };
        let Status::Failed(why) = status else { panic!("{:?}", engine.download(id)) };
        assert!(!why.contains("os error"), "{why}");
    };
    // (Who runs the tests as root may write everywhere.)
    mode(&folder, 0o500);
    if std::fs::write(folder.join("x"), "").is_err() {
        let id = engine.add(&server.url("a.bin")).unwrap();
        failed(id);
        mode(&folder, 0o700);
        engine.resume(id);
        assert_eq!(sha_of(&wait_for(&engine, id, 20, "completion", |v| v.status == Status::Completed).path), server.sha());
    }
    mode(&folder, 0o700);
    server.behaviour.throttle.store(400_000, Ordering::Relaxed);
    let id = engine.add(&server.url("b.bin")).unwrap();
    wait_for(&engine, id, 20, "some progress", |v| v.downloaded_bytes > MIB as u64);
    std::fs::remove_dir_all(&folder).unwrap();
    server.behaviour.throttle.store(0, Ordering::Relaxed);
    failed(id);
    engine.resume(id);
    assert_eq!(sha_of(&wait_for(&engine, id, 20, "completion", |v| v.status == Status::Completed).path), server.sha());
}

/// "Delete all" right before the app is closed: the files are gone all the same.
#[test]
fn files_deleted_just_before_closing_are_gone() {
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for round in 0..20 {
        let list: Vec<String> = (1..=200)
            .map(|id| {
                let path = folder.path().join(format!("{id}.bin"));
                std::fs::write(&path, b"abc").unwrap();
                format!(r#"{{"id":{id},"url":"http://127.0.0.1:9/{id}","final_url":"","file_name":"{id}.bin","path":{:?},"status":"Completed","total":3,"splittable":true,"validator":null,"block_size":1000000,"block_count":1,"blocks":{{"progress":{{}},"complete":true}},"added_at":1766000000}}"#, path.to_str().unwrap())
            })
            .collect();
        std::fs::write(data.path().join("engine.json"), format!(r#"{{"next_id":201,"speed_limit":null,"downloads":[{}]}}"#, list.join(","))).unwrap();
        let engine = engine_in(data.path(), folder.path());
        let ids: Vec<u64> = engine.downloads().iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), 200);
        engine.remove_all(&ids, true);
        drop(engine);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0, "round {round}");
    }
}

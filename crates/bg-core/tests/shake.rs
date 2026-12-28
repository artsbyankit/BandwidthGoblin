//! Several downloads at once from a server that misbehaves at random, while they are paused,
//! stopped, moved between networks and carried over restarts at random. Whatever happens, each
//! file must end up byte for byte right. `BG_SEED=n` (and `BG_SHAKE_SECS=n`) tries another run.

use bandwidthgoblin_core::{Engine, EngineConfig, Network, NetworkKind, Status};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % sides
    }
}

const FILES: u64 = 8;
/// What was done to which download, and what it was then.
static LOG: std::sync::Mutex<Vec<(u64, u64, String)>> = std::sync::Mutex::new(Vec::new());

fn content(n: u64) -> Vec<u8> {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ (n + 1).wrapping_mul(0x1234_5678_9ABC_DEF1));
    (0..700_000 + n as usize * 900_001).map(|_| dice.roll(256) as u8).collect()
}

fn server(files: Arc<Vec<Vec<u8>>>, wild: Arc<AtomicBool>, seed: u64) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let count = AtomicU64::new(seed);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let dice = Dice(count.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let (files, wild) = (files.clone(), wild.clone());
            std::thread::spawn(move || answer(stream, &files, &wild, dice));
        }
    });
    address
}

fn answer(mut stream: TcpStream, files: &[Vec<u8>], wild: &AtomicBool, mut dice: Dice) -> Option<()> {
    let mut buffer = Vec::new();
    loop {
        let end = loop {
            if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let mut piece = [0u8; 4096];
            match stream.read(&mut piece) {
                Ok(n) if n > 0 => buffer.extend_from_slice(&piece[..n]),
                _ => return None,
            }
        };
        let head = String::from_utf8_lossy(&buffer[..end]).to_lowercase();
        buffer.drain(..end);
        let path = head.split(' ').nth(1)?.to_string();
        let wild = wild.load(Ordering::Relaxed);
        let mut say = |text: &str| stream.write_all(text.as_bytes()).ok();
        if let Some(n) = path.strip_prefix("/link") {
            say(&format!("HTTP/1.1 302 Found\r\nLocation: /file{n}\r\nContent-Length: 0\r\n\r\n"))?;
            continue;
        }
        let n: usize = path.strip_prefix("/file")?.parse().ok()?;
        let data = &files[n];
        // Files 2 and 5 can't be split; file 5 doesn't say how long it is either.
        let range = head.lines().find_map(|l| l.strip_prefix("range: bytes=")).filter(|_| n != 2 && n != 5).and_then(|r| {
            let (from, to) = r.trim().split_once('-')?;
            Some((from.parse::<usize>().ok()?, to.parse::<usize>().unwrap_or(data.len() - 1).min(data.len() - 1)))
        });
        if wild {
            match dice.roll(30) {
                0 | 1 => {
                    say("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")?;
                    continue;
                }
                2 => {
                    say("HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n")?;
                    continue;
                }
                3 => return None,
                4 => {
                    say("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\n\r\n<html></html>")?;
                    continue;
                }
                _ => {}
            }
        }
        let (from, to) = range.unwrap_or((0, data.len() - 1));
        let mut top = String::from(if range.is_some() { "HTTP/1.1 206 Partial Content\r\n" } else { "HTTP/1.1 200 OK\r\n" });
        if range.is_some() {
            top += &format!("Content-Range: bytes {from}-{to}/{}\r\n", data.len());
        }
        if n != 5 {
            top += &format!("Content-Length: {}\r\n", to - from + 1);
        }
        // Every second one has the same name.
        let name = if n % 2 == 0 { "same.bin".to_string() } else { format!("own{n}.bin") };
        top += &format!("ETag: \"v{n}\"\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n");
        stream.write_all(top.as_bytes()).ok()?;
        // (A cut can't be told from the end where no length was given.)
        let cut = if wild && n != 5 && dice.roll(5) == 0 { from + dice.roll((to - from + 1) as u64) as usize } else { usize::MAX };
        let mut at = from;
        while at <= to {
            if at >= cut {
                return None;
            }
            let next = (at + 16 * 1024).min(to + 1);
            stream.write_all(&data[at..next]).ok()?;
            if wild {
                std::thread::sleep(Duration::from_millis(dice.roll(60)));
            }
            at = next;
        }
        if n == 5 {
            return None;
        }
    }
}

fn networks(which: &[&str]) -> Vec<Network> {
    which.iter().map(|id| Network { id: id.to_string(), label: id.to_string(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() }).collect()
}

#[test]
fn whatever_happens_the_files_are_right() {
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let seed = number("BG_SEED", 1);
    let mut dice = Dice(seed.wrapping_mul(0xD134_2543_DE82_EF95) | 1);
    let files: Arc<Vec<Vec<u8>>> = Arc::new((0..FILES).map(content).collect());
    let wild = Arc::new(AtomicBool::new(true));
    let address = server(files.clone(), wild.clone(), seed << 32 | 1);
    let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let start = || Engine::new(EngineConfig { data_dir: data.path().into(), download_dir: folder.path().into(), networks: Some(networks(&["a", "b", "c"])) }).unwrap();
    let mut engine = start();
    engine.set_max_active(4);
    let mut ids: Vec<u64> = (0..FILES).map(|n| engine.add(&format!("http://{address}/{}{n}", if n % 3 == 0 { "link" } else { "file" })).unwrap()).collect();
    let right = |engine: &Engine, ids: &[u64], n: usize| {
        let view = engine.download(ids[n]).unwrap();
        assert!(!view.file_name.ends_with(".html") && std::fs::read(&view.path).map_or(true, |t| t != b"<html></html>"), "seed {seed}, file {n} is the page: {view:?}\n{:?}", LOG.lock().unwrap().iter().filter(|(_, id, _)| *id == ids[n]).collect::<Vec<_>>());
        let there = std::fs::read(&view.path).unwrap_or_else(|e| panic!("seed {seed}, file {n}: {}: {e}", view.path.display()));
        assert!(there == files[n], "seed {seed}, file {n} is wrong: {} bytes of {}", there.len(), files[n].len());
    };
    let mut log = Vec::new();
    let ends = Instant::now() + Duration::from_secs(number("BG_SHAKE_SECS", 12));
    while Instant::now() < ends {
        let one = ids[dice.roll(FILES) as usize];
        let what = dice.roll(14);
        log.push((what, one));
        LOG.lock().unwrap().push((what, one, engine.download(one).map_or(String::new(), |v| format!("{:?} {} {}/{:?}", v.status, v.file_name, v.downloaded_bytes, v.total_bytes))));
        match what {
            0..=2 => engine.pause(one),
            3..=6 => engine.resume(one),
            7 => engine.pause_all(),
            8 => engine.resume_all(),
            9 => engine.set_networks(networks(match dice.roll(5) {
                0 => &[],
                1 => &["a"],
                2 => &["b", "c"],
                _ => &["a", "b", "c"],
            })),
            10 => engine.set_max_active(1 + dice.roll(8) as usize),
            11 => engine.set_speed_limit([None, None, Some(400_000), Some(3_000_000)][dice.roll(4) as usize]),
            12 => {
                // Left as after a quit, and the list is read again.
                let waiting: Vec<String> = ids.iter().map(|id| engine.download(*id).unwrap().url).collect();
                engine.save();
                drop(engine);
                engine = start();
                let now: HashMap<String, u64> = engine.downloads().into_iter().map(|d| (d.url, d.id)).collect();
                ids = waiting.iter().map(|url| *now.get(url).unwrap_or_else(|| panic!("seed {seed}: {url} is gone from the list"))).collect();
            }
            _ => {
                // Taken off the list, with its files, and added again.
                let n = ids.iter().position(|id| *id == one).unwrap();
                let url = engine.download(one).unwrap().url;
                engine.remove(one, true);
                ids[n] = engine.add(&url).unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(20 + dice.roll(250)));
        for n in 0..ids.len() {
            let view = engine.download(ids[n]).unwrap();
            assert!(view.total_bytes.is_none_or(|t| view.downloaded_bytes <= t), "seed {seed}: {view:?}");
            if view.status == Status::Completed {
                right(&engine, &ids, n);
            }
        }
    }
    wild.store(false, Ordering::Relaxed);
    engine.set_networks(networks(&["a", "b", "c"]));
    engine.set_speed_limit(None);
    engine.set_max_active(4);
    let ends = Instant::now() + Duration::from_secs(60);
    for n in 0..ids.len() {
        loop {
            match engine.download(ids[n]).unwrap().status {
                Status::Completed => break,
                Status::Paused | Status::Failed(_) => engine.resume(ids[n]),
                _ => {}
            }
            assert!(Instant::now() < ends, "seed {seed}, file {n} is stuck: {:?}\n{:?}", engine.download(ids[n]).unwrap(), &log[log.len().saturating_sub(12)..]);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    (0..ids.len()).for_each(|n| right(&engine, &ids, n));
    drop(engine);
    let mut left: Vec<String> = std::fs::read_dir(folder.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left.len(), FILES as usize, "seed {seed}: something was left behind: {left:?}");
}

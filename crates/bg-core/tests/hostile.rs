//! Servers and pages that misbehave on purpose, or only answer badly at the wrong moment.

use bandwidthgoblin_core::{Engine, EngineConfig, Network, NetworkKind, Status};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Answers each request (its head, and which one it is) with `answer`'s bytes; an empty
/// answer says nothing and keeps the connection open.
fn server(answer: impl Fn(&str, u64) -> Vec<u8> + Send + Sync + 'static) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let (answer, count) = (Arc::new(answer), Arc::new(AtomicU64::new(0)));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (Ok(mut stream), answer, count) = (stream, answer.clone(), count.clone()) else { continue };
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut piece = [0u8; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut piece) {
                        Ok(n) if n > 0 => head.extend_from_slice(&piece[..n]),
                        _ => return,
                    }
                }
                let bytes = answer(&String::from_utf8_lossy(&head).to_lowercase(), count.fetch_add(1, Ordering::SeqCst));
                if bytes.is_empty() {
                    std::thread::sleep(Duration::from_secs(60));
                }
                let _ = stream.write_all(&bytes);
            });
        }
    });
    address
}

fn page(html: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len()).into_bytes()
}

/// The part of `data` the request asks for.
fn part(head: &str, data: &[u8]) -> Vec<u8> {
    let range = head.lines().find_map(|l| l.strip_prefix("range: bytes=")).unwrap_or("0-");
    let (from, to) = range.trim().split_once('-').unwrap();
    let (from, to) = (from.parse::<usize>().unwrap(), to.parse().unwrap_or(data.len() - 1).min(data.len() - 1));
    let mut out = format!("HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nETag: \"v\"\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len(), to - from + 1).into_bytes();
    out.extend(&data[from..=to]);
    out
}

fn engine(dir: &Path) -> Engine {
    let network = Network { id: "net".into(), label: "net".into(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() };
    Engine::new(EngineConfig { data_dir: dir.join("state"), download_dir: dir.join("got"), networks: Some(vec![network]) }).unwrap()
}

/// How the download ends, one way or the other.
fn ended(engine: &Engine, id: u64) -> Status {
    let start = Instant::now();
    loop {
        let view = engine.download(id).unwrap();
        if matches!(view.status, Status::Completed | Status::Failed(_)) {
            return view.status;
        }
        assert!(start.elapsed() < Duration::from_secs(15), "still {:?}", view.status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_page_with_letters_in_awkward_places_does_not_hang_the_download() {
    let head = r#""contentUrl":"#;
    let html = format!("{head}{}é tail", "a".repeat(4000 - head.len() - 1));
    let at = server(move |_, _| page(&html));
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{at}/watch")).unwrap();
    assert_eq!(ended(&engine, id), Status::Completed);
}

#[test]
fn a_page_that_fails_on_resume_does_not_replace_the_video_with_itself() {
    // With the video still where it was, it is finished from there; without, what is there stays.
    page_fails_on_resume(false);
    page_fails_on_resume(true);
}

fn page_fails_on_resume(video_gone: bool) {
    let video: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect();
    let reads = AtomicU64::new(0);
    let served = video.clone();
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let now = gone.clone();
    let at = server(move |head, _| {
        if head.starts_with("get /clip.mp4") && !now.load(Ordering::SeqCst) {
            return part(head, &served);
        }
        // It is asked for twice at the start: what it is, then the page itself. Later the
        // site has nothing for us but a page saying so.
        if reads.fetch_add(1, Ordering::SeqCst) < 2 {
            return page(r#"<title>Clip</title><meta property="og:video" content="/clip.mp4">"#);
        }
        page("<title>Too many visitors</title>")
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    engine.set_speed_limit(Some(500_000));
    let id = engine.add(&format!("http://{at}/watch")).unwrap();
    let start = Instant::now();
    while engine.download(id).unwrap().downloaded_bytes < 200_000 {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    engine.pause(id);
    std::thread::sleep(Duration::from_millis(500));
    let had = engine.download(id).unwrap();
    assert_eq!(had.file_name, "Clip.mp4");
    engine.set_speed_limit(None);
    gone.store(video_gone, Ordering::SeqCst);
    engine.resume(id);
    let end = ended(&engine, id);
    if !video_gone {
        assert_eq!(end, Status::Completed);
        assert!(std::fs::read(&had.path).unwrap() == video, "the file is the video");
        return;
    }
    assert!(matches!(end, Status::Failed(_)), "{end:?}: Clip.mp4 is {:?}", std::fs::read_to_string(&had.path));
    assert_eq!(engine.download(id).unwrap().downloaded_bytes, had.downloaded_bytes, "what was there is kept");
}

#[test]
fn a_page_is_never_saved_as_the_video_it_names() {
    let at = server(|_, _| page(r#"<title>Clip</title><meta property="og:video" content="/clip.mp4">"#));
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{at}/watch")).unwrap();
    let end = ended(&engine, id);
    assert!(matches!(end, Status::Failed(_)), "{end:?}: {:?}", engine.download(id).unwrap().path);
}

/// A video site that shows its page once and then turns the app away: the page must not be saved
/// in the video's place.
#[test]
fn a_video_sites_page_is_not_saved_when_it_cannot_be_read() {
    let address = server(|head, _| {
        if head.contains("mozilla") { b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec() } else { page("<title>A video</title>") }
    });
    // Safety: no other test reads or sets it, and the address is this server's alone.
    unsafe { std::env::set_var("BG_VIDEO_SITE", address.to_string()) };
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{address}/watch/1")).unwrap();
    let Status::Failed(why) = ended(&engine, id) else { panic!("{:?}", engine.download(id).unwrap().status) };
    assert!(why.contains("403"), "{why}");
}

#[test]
fn an_impossible_size_is_refused() {
    let at = server(|_, _| b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-0/18446744073709551615\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx".to_vec());
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{at}/a.bin")).unwrap();
    assert!(matches!(ended(&engine, id), Status::Failed(_)));
}

#[test]
fn a_torrent_link_that_never_answers_can_be_paused_and_tried_again() {
    let asked = Arc::new(AtomicU64::new(0));
    let count = asked.clone();
    let at = server(move |_, _| {
        count.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{at}/a.torrent")).unwrap();
    let wait = |n: u64| {
        let start = Instant::now();
        while asked.load(Ordering::SeqCst) < n {
            assert!(start.elapsed() < Duration::from_secs(8), "asked {} times", asked.load(Ordering::SeqCst));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(1);
    engine.pause(id);
    engine.resume(id);
    wait(2);
}

#[test]
fn a_torrent_file_without_end_is_given_up_on() {
    let at = server(|_, _| {
        let mut out = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        out.resize(80 << 20, b'0');
        out
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{at}/a.torrent")).unwrap();
    let Status::Failed(why) = ended(&engine, id) else { panic!("not refused") };
    assert!(why.contains("too big"), "{why}");
}

#[test]
fn nothing_starts_before_the_app_has_set_its_limits() {
    let asked = Arc::new(AtomicU64::new(0));
    let count = asked.clone();
    let at = server(move |head, _| {
        count.fetch_add(1, Ordering::SeqCst);
        part(head, &[7; 1000])
    });
    let dir = tempfile::tempdir().unwrap();
    let state = format!(
        r#"{{"next_id":2,"selected_networks":null,"speed_limit":null,"max_active":3,"data_used":{{"net":5000}},"data_key":1,"data_period":"Never","downloads":[{{"id":1,"url":"http://{at}/a.bin","final_url":"","file_name":"a.bin","path":"","status":"Queued","total":null,"splittable":false,"validator":null,"block_size":0,"block_count":0,"blocks":{{"progress":{{}},"complete":false}},"added_at":0}}]}}"#
    );
    std::fs::create_dir_all(dir.path().join("state")).unwrap();
    std::fs::write(dir.path().join("state/engine.json"), state).unwrap();
    // As the app does: the engine first, its settings a moment later.
    let engine = engine(dir.path());
    std::thread::sleep(Duration::from_millis(100));
    engine.set_max_active(2);
    engine.set_data_caps([("net".to_string(), 1000)].into());
    assert!(matches!(ended(&engine, 1), Status::Failed(_)), "a network over its limit was used");
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[test]
fn servers_that_turn_down_a_secure_connection_do_not_hold_up_the_queue() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.read(&mut [0u8; 4096]);
            // TLS for "no": a fatal alert, handshake failure.
            let _ = stream.write_all(&[21, 3, 3, 0, 2, 2, 40]);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let ids: Vec<u64> = (0..5).map(|n| engine.add(&format!("https://{address}/{n}.zip")).unwrap()).collect();
    for id in ids {
        let Status::Failed(why) = ended(&engine, id) else { panic!("it was taken") };
        assert!(why.contains("secure enough"), "{why}");
    }
}

fn file(name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).into_bytes();
    out.extend(data);
    out
}

/// Serves these in turn, the last one for ever: a web page (true) or the file (false).
fn moody(answers: &'static [bool]) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for (n, mut client) in listener.incoming().flatten().enumerate() {
            let _ = client.read(&mut [0u8; 4096]);
            let page = answers[n.min(answers.len() - 1)];
            let (kind, body) = if page { ("text/html", "<html></html>".to_string()) } else { ("application/octet-stream", "the file".repeat(5000)) };
            let _ = write!(client, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        }
    });
    address
}

#[test]
fn a_page_sent_by_mistake_does_not_become_the_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("got")).unwrap();
    let engine = engine(dir.path());
    // A page, the file, and a page again.
    let id = engine.add(&format!("http://{}/thing", moody(&[true, false, true, false]))).unwrap();
    assert_eq!(ended(&engine, id), Status::Completed);
    assert_eq!(std::fs::metadata(engine.download(id).unwrap().path).unwrap().len(), 40_000);
    // It never says the same twice.
    let id = engine.add(&format!("http://{}/odd", moody(&[true, false, true, false, true, false, true, false, true]))).unwrap();
    let Status::Failed(why) = ended(&engine, id) else { panic!("it was taken") };
    assert!(why.contains("web page instead of the file"), "{why}");
    // One that always is a page is saved as before.
    let id = engine.add(&format!("http://{}/page", moody(&[true]))).unwrap();
    assert_eq!(ended(&engine, id), Status::Completed);
    assert_eq!(std::fs::read(engine.download(id).unwrap().path).unwrap(), b"<html></html>");
}

#[test]
fn a_torrent_cannot_write_outside_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("got")).unwrap();
    let target = dir.path().join("mine.txt");
    std::fs::write(&target, "mine").unwrap();
    // ".." behind a byte order mark, which the library drops only after it has checked the name.
    let up = b"5:\xef\xbb\xbf..";
    let mut torrent = b"d4:infod5:filesld6:lengthi9e4:pathl".to_vec();
    for piece in [&up[..], &up[..], b"8:mine.txt", b"eed6:lengthi1e4:pathl1:aeee4:name4:Name12:piece lengthi16384e6:pieces20:"] {
        torrent.extend_from_slice(piece);
    }
    torrent.extend([7u8; 20]);
    torrent.extend_from_slice(b"ee");
    let path = dir.path().join("bad.torrent");
    std::fs::write(&path, torrent).unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&bandwidthgoblin_core::torrent_file_link(&path).unwrap()).unwrap();
    let Status::Failed(why) = ended(&engine, id) else { panic!("it was taken") };
    assert!(why.contains("isn't safe"), "{why}");
    engine.remove(id, true);
    assert_eq!(std::fs::read(&target).unwrap(), b"mine");
}

#[test]
fn an_address_that_works_once_is_asked_for_again() {
    let file: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect();
    let (served, used) = (file.clone(), std::sync::Mutex::new(std::collections::HashSet::new()));
    let address = server(move |head, count| {
        if head.starts_with("get /link") {
            return format!("HTTP/1.1 302 Found\r\nLocation: /once/{count}/film.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes();
        }
        let path = head.split_whitespace().nth(1).unwrap().to_string();
        if !used.lock().unwrap().insert(path) {
            return b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
        }
        part(head, &served)
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{address}/link")).unwrap();
    assert_eq!(ended(&engine, id), Status::Completed);
    assert!(std::fs::read(engine.download(id).unwrap().path).unwrap() == file);
}

#[test]
fn a_page_does_not_replace_a_file_that_is_partly_there() {
    // An MP3 or a .MOV that links to a page now is no video named by that page either.
    for name in ["disk.iso", "song.mp3", "film.MOV"] {
        page_instead_of(name);
    }
}

fn page_instead_of(name: &str) {
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let now = gone.clone();
    let address = server(move |head, _| {
        if now.load(Ordering::SeqCst) {
            return page("<html>Sign in to the Wi-Fi</html>");
        }
        let mut answer = part(head, &vec![9u8; 3 << 20]);
        if !head.contains("bytes=0-0") {
            answer.truncate(answer.len() / 2);
        }
        answer
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{address}/{name}")).unwrap();
    let start = Instant::now();
    while engine.download(id).unwrap().downloaded_bytes == 0 {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    engine.pause(id);
    std::thread::sleep(Duration::from_millis(500));
    let before = engine.download(id).unwrap();
    assert!(before.status == Status::Paused, "{:?}", before.status);
    gone.store(true, Ordering::SeqCst);
    engine.resume(id);
    let Status::Failed(why) = ended(&engine, id) else { panic!("the page was saved as the file") };
    assert!(why.contains("page"), "{why}");
    let after = engine.download(id).unwrap();
    assert_eq!((after.file_name, after.downloaded_bytes), (before.file_name, before.downloaded_bytes));
}

#[test]
fn a_file_that_is_always_cut_off_is_given_up_on() {
    let address = server(|_, _| {
        let mut answer = file("a.bin", &vec![1u8; 200_000]);
        answer.truncate(120_000);
        answer
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{address}/a.bin")).unwrap();
    let start = Instant::now();
    let why = loop {
        if let Status::Failed(why) = engine.download(id).unwrap().status {
            break why;
        }
        assert!(start.elapsed() < Duration::from_secs(50), "it is still trying");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(why.contains("cuts this file off"), "{why}");
}

#[test]
fn an_answer_that_changed_since_the_first_look_is_taken_as_it_is() {
    let address = server(|_, n| file("a.bin", &vec![1u8; if n == 0 { 50_000 } else { 90_000 }]));
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let id = engine.add(&format!("http://{address}/a.bin")).unwrap();
    assert_eq!(ended(&engine, id), Status::Completed);
    assert_eq!(std::fs::metadata(engine.download(id).unwrap().path).unwrap().len(), 90_000);
}

#[test]
fn names_as_servers_really_write_them() {
    let address = server(|head, _| {
        let accents = head.contains("/raw");
        let name: &[u8] = if accents { "Übung.pdf".as_bytes() } else { b"notes.txt" };
        let packed = if accents { "" } else { "Content-Encoding: gzip\r\n" };
        [&b"HTTP/1.1 200 OK\r\nContent-Disposition: attachment; filename=\""[..], name, format!("\"\r\n{packed}Content-Length: 3\r\nConnection: close\r\n\r\nabc").as_bytes()].concat()
    });
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    for (link, name) in [("raw", "Übung.pdf"), ("packed", "notes.txt.gz")] {
        let id = engine.add(&format!("http://{address}/{link}")).unwrap();
        assert_eq!(ended(&engine, id), Status::Completed);
        assert_eq!(engine.download(id).unwrap().file_name, name);
    }
}

/// Every connection that is open when the network changes goes silent; new ones work.
#[tokio::test]
async fn a_connection_that_died_unnoticed_is_not_used_again_later() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                // One answer, and then nothing more, without closing.
                let _ = stream.read(&mut [0u8; 4096]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                std::thread::sleep(Duration::from_secs(60));
            });
        }
    });
    let client = bandwidthgoblin_core::net::client_for(None).unwrap();
    let link = format!("http://{address}/");
    assert_eq!(client.get(&link).send().await.unwrap().text().await.unwrap(), "ok");
    tokio::time::sleep(Duration::from_secs(11)).await;
    let again = tokio::time::timeout(Duration::from_secs(5), client.get(&link).send()).await;
    assert!(again.is_ok_and(|answer| answer.is_ok()), "it asked on the dead connection");
}

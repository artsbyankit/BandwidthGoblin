//! Feeds the readers of outside data (pages, torrent files, names, videos) damaged input: they may
//! say no, but not crash, hang or fill the memory. And looks at servers with bad certificates.

use bandwidthgoblin_core::{audio, engine, mux, probe, social, trackers, youtube, Engine, EngineConfig, VideoPrefs};
use std::time::{Duration, Instant};

/// The same numbers on every run, so a failure can be repeated.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.max(1) as u64) as usize
    }
    fn damage(&mut self, good: &[u8]) -> Vec<u8> {
        const NASTY: [&[u8]; 14] = [b"../", b"..\\", b"\0", b"\xff\xfe", b"99999999999999999999", b"-1", b"{", b"[[[[[[[[", b"\"", b"%2e%2e%2f", b"\xf0\x9f", b"\xff\xff\xff\xff", b"\0\0\0\0", b"&#x110000;"];
        let mut out = good.to_vec();
        for _ in 0..1 + self.roll(6) {
            let at = self.roll(out.len());
            match self.roll(5) {
                0 if !out.is_empty() => out[at] = self.roll(256) as u8,
                1 => out.truncate(at),
                2 => drop(out.splice(at..at, NASTY[self.roll(NASTY.len())].iter().copied())),
                3 => drop(out.drain(at..(at + self.roll(12)).min(out.len()))),
                _ => {
                    let again = out[at..(at + 40).min(out.len())].to_vec();
                    out.splice(at..at, again);
                }
            }
        }
        out
    }
}

const PAGE: &str = r#"<html><head><meta property="og:video" content="https://v.example/a.mp4?x=1&amp;y=2"><meta property="og:title" content="A &#128512; title">
<script type="application/json">{"items":[{"code":"AbC","user":{"username":"me"},"video_versions":[{"url":"https:\/\/v.example\/a.mp4","width":720}],"carousel_media":[{"image_versions2":{"candidates":[{"url":"https://v.example/a.jpg","width":1080}]}}]}]}</script>
<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__">{"__DEFAULT_SCOPE__":{"webapp.video-detail":{"itemInfo":{"itemStruct":{"id":"12","video":{"playAddr":"https://v.example/t.mp4"}}}}}}</script>
<video src="/b.mp4"></video><img src="//i.example/c.png"></head></html>"#;
const PLAYER: &str = r#"{"playabilityStatus":{"status":"OK"},"videoDetails":{"videoId":"aqz-KE-bpKQ","title":"T","author":"A","lengthSeconds":"10"},"streamingData":{"expiresInSeconds":"21540","adaptiveFormats":[
{"itag":137,"url":"https://r.example/v","mimeType":"video/mp4; codecs=\"avc1.640028\"","bitrate":4000,"width":1920,"height":1080,"contentLength":"1000","initRange":{"start":"0","end":"9"},"indexRange":{"start":"10","end":"20"},"approxDurationMs":"10000"},
{"itag":140,"url":"https://r.example/a","mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":128,"contentLength":"100","audioSampleRate":"44100","approxDurationMs":"10000"}]},
"captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[{"baseUrl":"https://y.example/c","languageCode":"en","name":{"simpleText":"English"}}]}}}"#;

#[test]
fn damaged_pages_names_and_torrents_are_survived() {
    let torrent = b"d8:announce20:http://t.example/ann13:announce-listll20:http://t.example/annee4:infod6:lengthi9e4:name5:a.txt12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaa7:privatei1eee";
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    for round in 0..3000 {
        let (bytes, slowest) = (dice.damage(PAGE.as_bytes()), Instant::now());
        let html = String::from_utf8_lossy(&bytes);
        social::page_files(&html, "https://v.example/p");
        social::instagram_page_files(&html, "AbC");
        let _ = social::instagram_files(&html, "AbC");
        let _ = social::tiktok_files(&html, "12");
        social::reddit_files(&html, "12");
        let player = dice.damage(PLAYER.as_bytes());
        if let Ok(player) = serde_json::from_slice(&player) {
            let _ = youtube::pick(&player, "aqz-KE-bpKQ", VideoPrefs::default(), None);
            youtube::captions(&player);
            youtube::caption_lines(&player);
            youtube::playlist_part(&player);
            let _ = social::x_files(&player, "12");
            let _ = social::pinterest_files(&player, "12");
        }
        let torrent = dice.damage(torrent);
        trackers::describe_file(&torrent);
        trackers::file_with(&torrent, "http://127.0.0.1/a");
        for good in ["attachment; filename=\"a.txt\"; filename*=UTF-8''%e2%82%ac.txt", "https://www.youtube.com/watch?v=aqz-KE-bpKQ&list=PL12", "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&so=0-9"] {
            let text = dice.damage(good.as_bytes());
            let text = String::from_utf8_lossy(&text);
            probe::disposition_file_name(&text);
            youtube::video_id(&text);
            youtube::playlist_id(&text);
            social::site(&text);
            engine::torrent_link(&text);
            let name = probe::sanitize_file_name(&text);
            assert!(!name.is_empty() && !name.contains(['/', '\\', '\0']) && name != "." && name != "..", "round {round}: {name:?} from {text:?}");
        }
        assert!(slowest.elapsed() < Duration::from_secs(2), "round {round} took {:?}", slowest.elapsed());
    }
}

/// What the app saved, damaged: it starts all the same, and what is added next works.
#[test]
fn a_damaged_list_does_not_keep_the_app_from_starting() {
    const LIST: &str = r#"{"next_id":4,"speed_limit":1000,"max_active":3,"downloads":[
{"id":1,"url":"http://127.0.0.1:9/a.bin","final_url":"http://127.0.0.1:9/a.bin","file_name":"a.bin","path":"FOLDER/a.bin","status":"Paused","total":3000000,"splittable":true,"validator":"\"a\"","block_size":1000000,"block_count":3,"blocks":{"progress":{"a":[1000000,5,0]},"complete":false},"added_at":1766000000},
{"id":2,"url":"magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a","final_url":"","file_name":"t","path":"FOLDER/t","status":{"Failed":"x"},"total":900,"splittable":false,"validator":null,"block_size":100,"block_count":9,"blocks":{"progress":{},"complete":false},"added_at":1766000000,"chosen":[1],"uploaded":7,"files":[["a",500,1],["b",400,0]],"place":"FOLDER/t"},
{"id":3,"url":"http://127.0.0.1:9/v.mp4","final_url":"http://127.0.0.1:9/v.mp4","file_name":"v.mp4","path":"FOLDER/v.mp4","status":"Completed","total":100,"splittable":true,"validator":"yt:v:a:1","block_size":0,"block_count":2,"blocks":{"progress":{"a":[40,60]},"complete":true},"cuts":[0,40],"added_at":1766000000}],
"data_used":{"a":5000},"data_key":24324,"data_period":"Month"}"#;
    let dir = tempfile::tempdir().unwrap();
    let (state, folder) = (dir.path().join("state"), dir.path().join("downloads"));
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let good = LIST.replace("FOLDER", &folder.to_string_lossy().replace('\\', "/"));
    let numbers = ["0", "1", "2", "7", "4294967296", "18446744073709551615"];
    let mut dice = Dice(std::env::var("BG_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(5));
    let mut whole = 0;
    for round in 0..150 {
        let mut text = good.clone().into_bytes();
        // Mostly wrong numbers, which still read as a list.
        if dice.roll(4) == 0 {
            text = dice.damage(&text);
        } else {
            for _ in 0..1 + dice.roll(3) {
                let at: Vec<usize> = (1..text.len()).filter(|i| text[*i].is_ascii_digit() && b":[,".contains(&text[i - 1])).collect();
                let from = at[dice.roll(at.len())];
                let to = (from..text.len()).find(|i| !text[*i].is_ascii_digit()).unwrap();
                text.splice(from..to, numbers[dice.roll(numbers.len())].bytes());
            }
        }
        let shown = String::from_utf8_lossy(&text).into_owned();
        std::fs::write(state.join("engine.json"), &text).unwrap();
        let began = Instant::now();
        let engine = Engine::new(EngineConfig { data_dir: state.clone(), download_dir: folder.clone(), networks: Some(Vec::new()) }).unwrap();
        whole += (engine.downloads().len() > 1) as u32;
        engine.networks();
        engine.resume_all();
        let new = engine.add("http://127.0.0.1:9/new.bin").unwrap();
        let ids: Vec<u64> = engine.downloads().iter().map(|d| d.id).collect();
        assert_eq!(ids.iter().filter(|id| **id == new).count(), 1, "round {round}: {ids:?} from {shown}");
        drop(engine);
        assert!(began.elapsed() < Duration::from_secs(5), "round {round} took {:?}: {shown}", began.elapsed());
    }
    assert!(whole > 50, "only {whole} lists were read at all");
}

/// BG_BROKEN_VIDEO names a real video, for a harder try by hand; else only a skeleton is damaged.
#[test]
fn damaged_videos_are_survived() {
    let mut skeleton = Vec::new();
    for (size, name) in [(16u32, b"ftyp"), (200, b"moov"), (180, b"trak"), (160, b"mdia"), (140, b"minf"), (120, b"stbl"), (100, b"stsd")] {
        skeleton.extend(size.to_be_bytes());
        skeleton.extend(name);
        if name == b"ftyp" {
            skeleton.extend(b"isom\0\0\0\0");
        }
    }
    skeleton.resize(400, 0);
    let real = std::env::var_os("BG_BROKEN_VIDEO").map(|p| std::fs::read(p).unwrap());
    let rounds = if real.is_some() { 400 } else { 300 };
    let good = real.unwrap_or(skeleton);
    let dir = tempfile::tempdir().unwrap();
    let (broken, out) = (dir.path().join("in"), dir.path().join("out"));
    // The part that describes the video is what is worth damaging, not the pictures in it.
    let head = good.windows(4).position(|w| w == b"mdat").filter(|at| *at > 600).unwrap_or(good.len().min(60_000));
    let mut dice = Dice(7);
    for round in 0..rounds {
        let mut bytes = dice.damage(&good[..head]);
        bytes.extend_from_slice(&good[head..]);
        std::fs::write(&broken, &bytes).unwrap();
        let (open, whole, began) = (|| std::fs::File::open(&broken).unwrap(), bytes.len() as u64, Instant::now());
        let _ = mux::join(&open(), &[(0, whole / 2), (whole / 2, whole - whole / 2)], &[], &out);
        let _ = mux::join(&open(), &[(0, whole)], &[], &out);
        let _ = audio::to_wav(open(), &out);
        assert!(began.elapsed() < Duration::from_secs(20), "round {round} took {:?}", began.elapsed());
        let made = std::fs::metadata(&out).map_or(0, |m| m.len());
        assert!(made < 200 * whole.max(1 << 20), "round {round}: {made} bytes out of {whole}");
    }
}

/// Needs the internet, so it runs by hand: cargo test --test broken_input -- --ignored
#[test]
#[ignore = "needs the internet"]
fn bad_certificates_and_old_encryption_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let engine = bandwidthgoblin_core::Engine::new(bandwidthgoblin_core::EngineConfig { data_dir: dir.path().join("state"), download_dir: dir.path().join("got"), networks: None }).unwrap();
    engine.set_max_active(2);
    let ask = |link: &str| engine.add(link).unwrap();
    let bad = ["expired", "wrong.host", "self-signed", "untrusted-root", "tls-v1-0.badssl.com:1010", "tls-v1-1.badssl.com:1011"].map(|n| {
        let host = if n.contains("badssl") { n.to_string() } else { format!("{n}.badssl.com") };
        (n, ask(&format!("https://{host}/")))
    });
    let good = ask("https://sha256.badssl.com/icons/favicon-green.ico");
    let ended = |id| {
        let began = Instant::now();
        loop {
            let view = engine.download(id).unwrap();
            if matches!(view.status, bandwidthgoblin_core::Status::Completed | bandwidthgoblin_core::Status::Failed(_)) {
                return format!("{:?}, {} bytes", view.status, view.downloaded_bytes);
            }
            assert!(began.elapsed() < Duration::from_secs(300), "still {:?}", view.status);
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    println!("good: {}", ended(good));
    for (name, id) in bad {
        let end = ended(id);
        println!("{name}: {end}");
        assert!(end.starts_with("Failed") && end.ends_with(" 0 bytes"), "{name}: {end}");
    }
}

//! Networks a socket can only be tied to with a hook, as on Android: each connection has to be
//! shown to it with its own network's id, and none may leave when the hook says no.
#![cfg(unix)]

use bandwidthgoblin_core::{net::set_socket_hook, Engine, EngineConfig, Network, NetworkKind, Status};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Serves one file in ranges, some 4 MB/s down each connection.
fn server(data: Arc<Vec<u8>>) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://127.0.0.1:{}/file.bin", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let data = data.clone();
            std::thread::spawn(move || {
                let mut request = Vec::new();
                let mut byte = [0u8];
                loop {
                    while !request.ends_with(b"\r\n\r\n") {
                        match client.read(&mut byte) {
                            Ok(1) => request.push(byte[0]),
                            _ => return,
                        }
                    }
                    let text = String::from_utf8_lossy(&request).to_lowercase();
                    request.clear();
                    let range = text.split("range: bytes=").nth(1).and_then(|r| r.lines().next()).unwrap_or("0-").split_once('-').map(|(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(data.len() - 1).min(data.len() - 1))).unwrap();
                    let head = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\n\r\n", range.1 + 1 - range.0, range.0, range.1, data.len());
                    if client.write_all(head.as_bytes()).is_err() {
                        return;
                    }
                    for part in data[range.0..=range.1].chunks(40_000) {
                        if client.write_all(part).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            });
        }
    });
    url
}

#[test]
fn every_connection_is_tied_to_its_own_network() {
    let shown: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
    let log = shown.clone();
    set_socket_hook(move |socket, id| {
        assert!(socket > 2);
        *log.lock().unwrap().entry(id.to_string()).or_default() += 1;
        if id == "off" { Err(std::io::ErrorKind::NetworkUnreachable.into()) } else { Ok(()) }
    });
    let dir = tempfile::tempdir().unwrap();
    let data: Arc<Vec<u8>> = Arc::new((0..40_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect());
    let url = server(data.clone());
    let networks = ["wifi", "mobile", "off"].map(|id| Network { id: id.into(), label: id.into(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() }).to_vec();
    let engine = Engine::new(EngineConfig { data_dir: dir.path().join("state"), download_dir: dir.path().to_path_buf(), networks: Some(networks) }).unwrap();
    let id = engine.add(&url).unwrap();
    let start = Instant::now();
    while engine.download(id).unwrap().status != Status::Completed {
        assert!(start.elapsed() < Duration::from_secs(40), "{:?}", engine.download(id).unwrap().status);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::fs::read(engine.download(id).unwrap().path).unwrap() == *data);
    let shown = shown.lock().unwrap().clone();
    assert!(shown["wifi"] > 1 && shown["mobile"] > 1, "{shown:?}");
    let got: HashMap<String, u64> = engine.networks().into_iter().map(|n| (n.network.id.clone(), n.session_bytes)).collect();
    println!("{shown:?} {got:?}");
    assert!(got["wifi"] > 4_000_000 && got["mobile"] > 4_000_000 && got["off"] == 0, "{got:?}");
}

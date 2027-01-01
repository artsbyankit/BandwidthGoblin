//! Others connecting to this app: two engines on this computer, trackers that say what the test
//! wants, and a stand-in for the router that really passes on the ports it is asked for. No test
//! here talks to the router at home.

use bandwidthgoblin_core::{torrent_file_link, Engine, EngineConfig, Network, NetworkKind, Status};
use librqbit::{AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: usize = 3 * 1024 * 1024;
/// What trackers are told while nobody can connect.
const NO_DOOR: u16 = 4240;

fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(40), "waited too long for: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Names one peer on this computer, by its port (none while that is 0), and notes the port it is told.
struct Tracker {
    address: SocketAddr,
    peer: Arc<AtomicU16>,
    told: Arc<AtomicU16>,
}

fn tracker() -> Tracker {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let it = Tracker { address: socket.local_addr().unwrap(), peer: Arc::default(), told: Arc::default() };
    let (peer, told) = (it.peer.clone(), it.told.clone());
    std::thread::spawn(move || {
        let mut packet = [0u8; 2048];
        loop {
            let Ok((read, from)) = socket.recv_from(&mut packet) else { continue };
            let packet = &packet[..read];
            let mut answer = packet[8..16].to_vec();
            if read == 16 {
                answer.extend([0, 0, 0, 0, 0, 0, 0, 5]);
            } else {
                told.store(u16::from_be_bytes([packet[96], packet[97]]), Ordering::SeqCst);
                answer.extend([0, 0, 7, 8, 0, 0, 0, 1, 0, 0, 0, 1]);
                let peer = peer.load(Ordering::SeqCst);
                if peer != 0 {
                    answer.extend([127, 0, 0, 1]);
                    answer.extend(peer.to_be_bytes());
                }
            }
            let _ = socket.send_to(&answer, from);
        }
    });
    it
}

#[derive(Default)]
struct Router {
    /// The ports it passes on now: (protocol, outside) to inside.
    open: Mutex<BTreeMap<(String, u16), u16>>,
    leases: Mutex<Vec<u32>>,
    /// It only speaks NAT-PMP.
    old: AtomicBool,
}

impl Router {
    /// Passes a TCP port on for as long as it is open.
    fn pass_on(self: &Arc<Self>, outside: u16, inside: u16) {
        let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, outside)) else { return };
        listener.set_nonblocking(true).unwrap();
        let router = self.clone();
        std::thread::spawn(move || {
            while router.open.lock().unwrap().contains_key(&("TCP".to_string(), outside)) {
                let Ok((caller, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                caller.set_nonblocking(false).unwrap();
                let Ok(there) = TcpStream::connect((Ipv4Addr::LOCALHOST, inside)) else { continue };
                for (mut from, mut to) in [(caller.try_clone().unwrap(), there.try_clone().unwrap()), (there, caller)] {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(std::net::Shutdown::Both);
                    });
                }
            }
        });
    }

    fn order(self: &Arc<Self>, text: &str) -> Result<(), u16> {
        let part = |tag: &str| text.split(&format!("<{tag}>")).nth(1).and_then(|t| t.split('<').next()).unwrap_or("").to_string();
        let (protocol, outside) = (part("NewProtocol"), part("NewExternalPort").parse::<u16>().unwrap());
        if text.contains("#DeletePortMapping") {
            return self.open.lock().unwrap().remove(&(protocol, outside)).map(|_| ()).ok_or(714);
        }
        assert!(text.contains("#AddPortMapping") && part("NewInternalClient") == "127.0.0.1", "{text}");
        let inside = part("NewInternalPort").parse().unwrap();
        // That one is somebody else's already. (Router and app are one computer here: with the same
        // number on both sides it would pass everything on to itself.)
        if outside == inside {
            return Err(718);
        }
        self.leases.lock().unwrap().push(part("NewLeaseDuration").parse().unwrap());
        let new = self.open.lock().unwrap().insert((protocol.clone(), outside), inside).is_none();
        if new && protocol == "TCP" {
            self.pass_on(outside, inside);
        }
        Ok(())
    }

    fn start() -> Arc<Router> {
        let router = Arc::new(Router::default());
        let (web, calls) = (TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap(), UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
        let (page, here) = (web.local_addr().unwrap(), calls.local_addr().unwrap());
        // Safety: nothing else here reads or sets it, and it stays for the whole run.
        unsafe { std::env::set_var("BG_ROUTER", here.to_string()) };
        let it = router.clone();
        std::thread::spawn(move || {
            let mut packet = [0u8; 2048];
            loop {
                let Ok((read, from)) = calls.recv_from(&mut packet) else { continue };
                let said = &packet[..read];
                let old = it.old.load(Ordering::SeqCst);
                if said.starts_with(b"M-SEARCH") && !old {
                    let _ = calls.send_to(format!("HTTP/1.1 200 OK\r\nST: x\r\nLocation: http://{page}/desc.xml\r\n\r\n").as_bytes(), from);
                } else if read == 12 && old {
                    let (kind, inside) = (if said[1] == 2 { "TCP" } else { "UDP" }.to_string(), u16::from_be_bytes([said[4], said[5]]));
                    let lease = u32::from_be_bytes(said[8..12].try_into().unwrap());
                    if lease == 0 {
                        it.open.lock().unwrap().retain(|(k, _), port| *k != kind || *port != inside);
                    } else {
                        it.leases.lock().unwrap().push(lease);
                        it.open.lock().unwrap().insert((kind, inside), inside);
                    }
                    let mut answer = vec![0, 128 + said[1], 0, 0, 0, 0, 0, 1];
                    answer.extend(inside.to_be_bytes());
                    answer.extend(inside.to_be_bytes());
                    answer.extend(lease.to_be_bytes());
                    let _ = calls.send_to(&answer, from);
                }
            }
        });
        let it = router.clone();
        std::thread::spawn(move || {
            for mut client in web.incoming().flatten() {
                client.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
                let (mut said, mut piece) = (Vec::new(), [0u8; 4096]);
                while let Ok(read) = client.read(&mut piece) {
                    said.extend_from_slice(&piece[..read]);
                    if read == 0 || said.ends_with(b"</s:Envelope>\r\n") || said.starts_with(b"GET") && said.ends_with(b"\r\n\r\n") {
                        break;
                    }
                }
                let said = String::from_utf8_lossy(&said).into_owned();
                let (status, body) = if said.starts_with("GET /desc.xml") {
                    ("200 OK", "<root><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/ctl</controlURL></service></root>".to_string())
                } else {
                    match it.order(&said) {
                        Ok(()) => ("200 OK", "<s:Envelope/>".to_string()),
                        Err(code) => ("500 Internal Server Error", format!("<UPnPError><errorCode>{code}</errorCode></UPnPError>")),
                    }
                };
                let _ = write!(client, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            }
        });
        router
    }

    fn ports(&self) -> Vec<(String, u16)> {
        self.open.lock().unwrap().keys().cloned().collect()
    }
}

fn engine(dir: &Path) -> Engine {
    let network = Network { id: if cfg!(target_os = "macos") { "lo0" } else { "lo" }.into(), label: "Loopback".into(), kind: NetworkKind::Other, address: Ipv4Addr::LOCALHOST.into() };
    std::fs::create_dir_all(dir.join("got")).unwrap();
    Engine::new(EngineConfig { data_dir: dir.join("state"), download_dir: dir.join("got"), networks: Some(vec![network]) }).unwrap()
}

/// Knocks and says this; gives what comes back before it is shown out.
fn knock(port: u16, words: &[u8]) -> Vec<u8> {
    let mut door = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    door.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    door.write_all(words).unwrap();
    let (mut said, mut piece) = (Vec::new(), [0u8; 256]);
    while let Ok(read) = door.read(&mut piece) {
        said.extend_from_slice(&piece[..read]);
        if read == 0 || said.len() >= 68 {
            break;
        }
    }
    said
}

fn hello(torrent: [u8; 20]) -> Vec<u8> {
    [b"\x13BitTorrent protocol\0\0\0\0\0\0\0\0".as_slice(), &torrent, b"-XX0001-abcdefghijkl"].concat()
}

#[test]
fn others_can_connect_only_with_a_yes_and_while_a_torrent_runs() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let data: Vec<u8> = (0..SIZE as u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    std::fs::create_dir_all(at("has")).unwrap();
    std::fs::write(at("has/film.bin"), &data).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (_has, source, file, identity) = runtime.block_on(async {
        let made = librqbit::create_torrent(&at("has/film.bin"), CreateTorrentOptions { piece_length: Some(65536), ..Default::default() }, &librqbit::spawn_utils::BlockingSpawner::new(2)).await.unwrap();
        let file = made.as_bytes().unwrap().to_vec();
        let options = SessionOptions { dht: None, disable_local_service_discovery: true, listen: Some(ListenerOptions { listen_addr: (Ipv4Addr::LOCALHOST, 0).into(), ipv4_only: true, ..Default::default() }), ..Default::default() };
        let session = Session::new_with_opts(at("has"), options).await.unwrap();
        let torrent = session.add_torrent(AddTorrent::from_bytes(file.clone()), Some(AddTorrentOptions { overwrite: true, ..Default::default() })).await.unwrap().into_handle().unwrap();
        let port = session.listen_addr().unwrap().port();
        (session, port, file, torrent.info_hash().0)
    });
    // The same torrent, each time with a tracker of its own.
    let info = file.windows(6).position(|w| w == b"4:info").unwrap();
    let link = |name: &str, tracker: &Tracker| {
        let url = format!("udp://{}/announce", tracker.address);
        let path = at(&format!("{name}.torrent"));
        std::fs::write(&path, [format!("d8:announce{}:{url}", url.len()).as_bytes(), &file[info..]].concat()).unwrap();
        torrent_file_link(&path).unwrap()
    };
    let router = Router::start();

    // One that knows nobody, and that nobody can reach: nothing comes, and the router isn't asked.
    let (wants, wanting) = (tracker(), engine(&at("wants")));
    let id = wanting.add(&link("wants", &wants)).unwrap();
    until("the tracker to be asked", || wants.told.load(Ordering::SeqCst) != 0);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!((wants.told.load(Ordering::SeqCst), wanting.download(id).unwrap().downloaded_bytes), (NO_DOOR, 0));
    assert!(router.ports().is_empty() && router.leases.lock().unwrap().is_empty());

    // With a yes there is a port, the next one after a port that is somebody else's.
    wanting.set_reachable(true);
    until("the router to open a port", || router.ports().len() == 2);
    let open = router.ports();
    assert_eq!((open[0].0.as_str(), open[1].0.as_str(), open[0].1), ("TCP", "UDP", open[1].1));
    let door = open[0].1;
    assert_ne!(Some(&door), router.open.lock().unwrap().values().next());
    until("the tracker to be told of it", || wants.told.load(Ordering::SeqCst) == door);
    assert!(router.leases.lock().unwrap().iter().all(|lease| (60..=3600).contains(lease)));
    // Whoever asks for something else, or in another language, gets nothing at all.
    assert!(knock(door, &hello([7; 20])).is_empty());
    assert!(knock(door, &[b'x'; 68]).is_empty());
    assert_eq!(&knock(door, &hello(identity))[..20], b"\x13BitTorrent protocol");

    // Turned off, everything is closed again.
    wanting.set_reachable(false);
    until("the router to close it", || router.ports().is_empty());
    until("the tracker to hear of that", || wants.told.load(Ordering::SeqCst) == NO_DOOR);
    assert_eq!(wanting.download(id).unwrap().status, Status::Downloading);
    wanting.set_reachable(true);
    until("the port to be back", || router.ports().len() == 2 && wants.told.load(Ordering::SeqCst) == router.ports()[0].1);

    // A VPN comes on: the port at home is closed, and none is asked for around the VPN.
    let own: Vec<Network> = wanting.networks().into_iter().map(|n| n.network).collect();
    wanting.set_networks(vec![Network { id: "utun99".into(), label: bandwidthgoblin_core::net::VPN.into(), kind: NetworkKind::Other, address: Ipv4Addr::new(10, 99, 0, 2).into() }]);
    until("the port at home to be closed", || router.ports().is_empty());
    wants.told.store(0, Ordering::SeqCst);
    let leases = router.leases.lock().unwrap().len();
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!((router.ports().len(), router.leases.lock().unwrap().len(), wants.told.load(Ordering::SeqCst)), (0, leases, 0));
    wanting.set_networks(own);
    until("the port to be back after the VPN", || router.ports().len() == 2 && wants.told.load(Ordering::SeqCst) == router.ports()[0].1);

    // Another copy of the app gets the file, and is told where the first can be reached.
    let (has, sharing) = (tracker(), engine(&at("shares")));
    has.peer.store(source, Ordering::SeqCst);
    sharing.set_seeding(true);
    sharing.set_speed_limit(Some(2_000_000));
    let other = sharing.add(&link("shares", &has)).unwrap();
    until("some of it", || sharing.download(other).unwrap().downloaded_bytes > 0);
    has.peer.store(wants.told.load(Ordering::SeqCst), Ordering::SeqCst);
    until("the file to come in through the door", || wanting.download(id).unwrap().status == Status::Completed);
    assert_eq!(has.told.load(Ordering::SeqCst), NO_DOOR);
    assert!(std::fs::read(at("wants/got/film.bin")).unwrap() == data);
    let network = wanting.networks().remove(0);
    assert!(network.session_bytes >= SIZE as u64 && network.used_bytes > network.session_bytes, "{} came in, {} counted", network.session_bytes, network.used_bytes);
    // Nothing runs any more: the port isn't needed.
    until("the port to be closed after the end", || router.ports().is_empty());
    drop((wanting, sharing));

    // Closing the app closes the port too; also with a router of the other kind.
    for old in [false, true] {
        router.old.store(old, Ordering::SeqCst);
        let quitting = engine(&at(&format!("quits {old}")));
        quitting.set_reachable(true);
        quitting.add(&link("quits", &tracker())).unwrap();
        until("the port", || router.ports().len() == 2);
        drop(quitting);
        assert!(router.ports().is_empty(), "left open after quitting: {:?}", router.ports());
    }

    // To where TCP doesn't get, uTP does. (No router that answers here: the ports are the doors' own.)
    // Safety: as above; read by the engines' threads only when they connect.
    unsafe { std::env::set_var("BG_ROUTER", "127.0.0.1:9") };
    let (far, near) = (engine(&at("far")), engine(&at("near")));
    let (wants, has) = (tracker(), tracker());
    has.peer.store(source, Ordering::SeqCst);
    far.set_reachable(true);
    near.set_reachable(true);
    near.set_seeding(true);
    near.set_speed_limit(Some(700_000));
    let id = far.add(&link("far", &wants)).unwrap();
    until("its door", || ![0, NO_DOOR].contains(&wants.told.load(Ordering::SeqCst)));
    let other = near.add(&link("near", &has)).unwrap();
    until("some of it", || near.download(other).unwrap().downloaded_bytes > 0);
    // (It asks again once it has a door, and after that only when it has all of the file.)
    until("the other door", || ![0, NO_DOOR].contains(&has.told.load(Ordering::SeqCst)));
    std::thread::sleep(Duration::from_millis(200));
    assert_ne!(near.download(other).unwrap().status, Status::Completed);
    unsafe { std::env::set_var("BG_NO_TCP", "1") };
    has.peer.store(wants.told.load(Ordering::SeqCst), Ordering::SeqCst);
    until("the file to come by uTP", || far.download(id).unwrap().status == Status::Completed);
    assert!(std::fs::read(at("far/got/film.bin")).unwrap() == data);
    assert!(near.networks()[0].used_bytes > near.networks()[0].session_bytes + SIZE as u64, "what went out by uTP counts too");
}

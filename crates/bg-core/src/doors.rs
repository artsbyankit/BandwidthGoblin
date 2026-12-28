//! Lets other people's torrent programs connect to this one: only with the user's yes, and only
//! while a torrent runs.
//!
//! Each network in use gets a door of its own: a port that takes TCP and uTP, which the router is
//! asked to pass on (see `router`). Whoever knocks has to name a torrent that runs here; then the
//! connection goes on to the torrent library through the relay, and is counted and limited there
//! like any other. The door's uTP side is also a second way out, to people TCP doesn't reach.

use crate::relay::{Peer, Relay, Route};
use librqbit_utp::{SocketOpts, UtpSocketUdp, UtpSocketUdpOpts};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio_util::sync::{CancellationToken, DropGuard};

/// The most that may be connected to us at a time, all torrents together.
const MOST_GUESTS: usize = 100;
/// The most that may stand at the door without having said what they want.
const MOST_AT_THE_DOOR: usize = 32;
/// What a torrent program says first: this, eight bytes, and which torrent it is about.
const HELLO: &[u8; 20] = b"\x13BitTorrent protocol";
const HELLO_LEN: usize = 68;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where a network's door is while it has one.
pub type Slot = Arc<Mutex<Option<Arc<Door>>>>;

pub struct Door {
    outside: AtomicU16,
    utp: Option<Arc<UtpSocketUdp>>,
    _stop: Mutex<Option<DropGuard>>,
}

impl Door {
    /// The port others are to be told.
    pub fn port(&self) -> u16 {
        self.outside.load(Ordering::Relaxed)
    }

    pub(crate) async fn utp_to(&self, target: SocketAddr) -> std::io::Result<Peer> {
        let socket = self.utp.as_ref().ok_or(std::io::ErrorKind::Unsupported)?;
        socket.connect(target).await.map(|stream| Peer::of_utp(stream.split())).map_err(std::io::Error::other)
    }
}

/// A torrent that runs, and where its library takes connections (on this computer only).
#[derive(Clone)]
struct Host {
    port: u16,
    relay: Arc<Relay>,
}

pub struct Doors {
    hosts: Mutex<HashMap<[u8; 20], Host>>,
    guests: Arc<Semaphore>,
    waiting: Arc<Semaphore>,
    /// Doors that are open, or still being closed at the router.
    busy: Arc<AtomicUsize>,
}

impl Default for Doors {
    fn default() -> Self {
        Self { hosts: Default::default(), guests: Arc::new(Semaphore::new(MOST_GUESTS)), waiting: Arc::new(Semaphore::new(MOST_AT_THE_DOOR)), busy: Default::default() }
    }
}

/// Keeps a torrent open to others until dropped.
pub struct Hosting(Arc<Doors>, [u8; 20]);
impl Drop for Hosting {
    fn drop(&mut self) {
        lock(&self.0.hosts).remove(&self.1);
    }
}

struct Busy(Arc<AtomicUsize>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Doors {
    pub fn host(self: &Arc<Self>, torrent: [u8; 20], port: u16, relay: Arc<Relay>) -> Hosting {
        lock(&self.hosts).insert(torrent, Host { port, relay });
        Hosting(self.clone(), torrent)
    }

    /// Whether any torrent wants the doors open.
    pub fn wanted(&self) -> bool {
        !lock(&self.hosts).is_empty()
    }

    /// Whether a torrent that wants its doors open uses this network.
    pub fn used(&self, id: &str) -> bool {
        lock(&self.hosts).values().any(|host| host.relay.route(id).is_some())
    }

    /// Whether every door is closed, at the router too.
    pub fn closed(&self) -> bool {
        self.busy.load(Ordering::SeqCst) == 0
    }

    /// Opens the network's door. It closes when it is taken out of its slot.
    pub async fn open(self: &Arc<Self>, route: &Route, client: &reqwest::Client) -> std::io::Result<Arc<Door>> {
        use librqbit_dualstack_sockets::{BindDevice, BindOpts, TcpListener};
        let failed = |e: &dyn std::fmt::Display| std::io::Error::other(e.to_string());
        // Tied to the device where that can be, for IPv4 and IPv6; else to the network's address.
        let device = if crate::net::binds(&route.id) && !crate::net::hooked() { Some(BindDevice::new_from_name(&route.id).map_err(|e| failed(&e))?) } else { None };
        let at = match (&device, route.address) {
            (Some(_), _) => Ipv6Addr::UNSPECIFIED.into(),
            (None, Some(own)) => own,
            // (Open on every network there is? Never.)
            (None, None) => return Err(std::io::ErrorKind::Unsupported.into()),
        };
        let stop = CancellationToken::new();
        let mut made = None;
        // Both are to have the same number.
        for _ in 0..5 {
            let tcp = TcpListener::bind_tcp(SocketAddr::new(at, 0), BindOpts { request_dualstack: true, reuseport: false, device: device.as_ref() }).map_err(|e| failed(&e))?;
            let port = tcp.bind_addr().port();
            let opts = SocketOpts { cancellation_token: stop.child_token(), dont_wait_for_lastack: true, ..Default::default() };
            let utp = UtpSocketUdp::new_udp_with_opts(SocketAddr::new(at, port), opts, UtpSocketUdpOpts { bind_device: device.as_ref() }).await.ok();
            let good = utp.is_some();
            made = Some((tcp, utp, port));
            if good {
                break;
            }
        }
        let (tcp, utp, port) = made.expect("tried at least once");
        #[cfg(unix)]
        if crate::net::hooked() && utp.is_some() {
            crate::trackers::hook_udp(port, &route.id)?;
        }
        let door = Arc::new(Door { outside: AtomicU16::new(port), utp: utp.clone(), _stop: Mutex::new(Some(stop.clone().drop_guard())) });
        self.busy.fetch_add(1, Ordering::SeqCst);
        let busy = Busy(self.busy.clone());
        // (Weak: the door closes when its slot lets go of it, not when this task does.)
        let (sign, mapped, client) = (Arc::downgrade(&door), route.clone(), client.clone());
        let done = stop.clone();
        tokio::spawn(async move {
            let _busy = busy;
            let outside = AtomicU16::new(port);
            let show = async {
                loop {
                    if let Some(door) = sign.upgrade() {
                        door.outside.store(outside.load(Ordering::Relaxed), Ordering::Relaxed);
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            };
            tokio::select! {
                _ = crate::router::keep_open(&mapped, &client, port, &outside, &done) => {}
                _ = show => {}
            }
        });
        let (doors, id) = (self.clone(), route.id.clone());
        tokio::spawn(async move {
            loop {
                let by_utp = async {
                    match &utp {
                        Some(utp) => utp.accept().await.map(|stream| Peer::of_utp(stream.split())).map_err(std::io::Error::other),
                        None => std::future::pending().await,
                    }
                };
                let guest = tokio::select! {
                    _ = stop.cancelled() => return,
                    guest = tcp.accept() => guest.map(|(stream, _)| Peer::of_tcp(stream)),
                    guest = by_utp => guest,
                };
                // Too many open files, for one: that passes.
                let Ok(guest) = guest else {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                };
                let Ok(place) = doors.waiting.clone().try_acquire_owned() else { continue };
                let (doors, id, stop) = (doors.clone(), id.clone(), stop.clone());
                tokio::spawn(async move {
                    let asked = tokio::time::timeout(Duration::from_secs(10), doors.let_in(guest, &id)).await;
                    drop(place);
                    if let Ok(Some((guest, home, relay, route))) = asked {
                        let Ok(_seat) = doors.guests.clone().try_acquire_owned() else { return };
                        tokio::select! {
                            _ = stop.cancelled() => {}
                            _ = relay.bring_in(guest, home, route) => {}
                        }
                    }
                });
            }
        });
        Ok(door)
    }

    /// Hears what the guest has come for. Nothing, unless it is a torrent that runs here and may
    /// use this network now.
    async fn let_in(&self, mut guest: Peer, id: &str) -> Option<(Peer, tokio::net::TcpStream, Arc<Relay>, Route)> {
        let mut hello = [0u8; HELLO_LEN];
        guest.from.read_exact(&mut hello).await.ok()?;
        if hello[..20] != HELLO[..] {
            return None;
        }
        let host = lock(&self.hosts).get(&hello[28..48]).cloned()?;
        let route = host.relay.route(id)?;
        let mut home = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, host.port)).await.ok()?;
        home.write_all(&hello).await.ok()?;
        route.counter.fetch_add(HELLO_LEN as u64, Ordering::Relaxed);
        Some((guest, home, host.relay, route))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route() -> Route {
        Route { id: if cfg!(target_os = "macos") { "lo0" } else { "lo" }.into(), address: Some(Ipv4Addr::LOCALHOST.into()), counter: Default::default(), sent: Default::default(), closed: Default::default(), gone: Default::default(), pace: Default::default(), door: Default::default() }
    }

    /// By uTP from one door to another, and on to the torrent library behind it.
    #[tokio::test]
    async fn a_guest_by_utp_is_let_in_like_any_other() {
        let library = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let relay = Arc::new(Relay::start(Default::default()).await.unwrap());
        let (here, there) = (Arc::new(Doors::default()), Arc::new(Doors::default()));
        let way = route();
        relay.set_routes(vec![way.clone()]);
        let _hosting = here.host([5; 20], library.local_addr().unwrap().port(), relay);
        let client = reqwest::Client::new();
        let (door, other) = (here.open(&way, &client).await.unwrap(), there.open(&route(), &client).await.unwrap());
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, door.port()));
        let mut guest = tokio::time::timeout(Duration::from_secs(5), other.utp_to(at)).await.expect("no answer").unwrap();
        guest.to.write_all(&[&HELLO[..], &[0; 8], &[5; 20], &[1; 20]].concat()).await.unwrap();
        guest.to.flush().await.unwrap();
        let (mut home, _) = library.accept().await.unwrap();
        let mut hello = [0u8; HELLO_LEN];
        home.read_exact(&mut hello).await.unwrap();
        assert_eq!(hello[28..48], [5; 20]);
        // Enough of it to see whether it keeps flowing.
        const MUCH: usize = 20_000_000;
        let (_home, began) = (tokio::spawn(async move {
            home.write_all(&vec![9; MUCH]).await.unwrap();
            home
        }), std::time::Instant::now());
        let mut got = vec![0u8; MUCH];
        tokio::time::timeout(Duration::from_secs(20), guest.from.read_exact(&mut got)).await.expect("it stopped").unwrap();
        println!("{:.0} MB/s", MUCH as f64 / 1e6 / began.elapsed().as_secs_f64());
        assert!(got.iter().all(|b| *b == 9));
        assert_eq!((way.counter.load(Ordering::Relaxed), way.sent.load(Ordering::Relaxed)), (68, MUCH as u64));
        drop((door, other));
        while !here.closed() || !there.closed() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

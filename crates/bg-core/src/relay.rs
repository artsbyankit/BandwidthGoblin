//! A small SOCKS5 relay on this computer, for the torrent engine's peer connections.
//!
//! The torrent library can send every connection through one proxy. This is that proxy: each
//! connection it is asked for leaves through one of the networks in use (the one with the fewest
//! open connections), so a torrent draws on all of them, and what each network carried is counted.
//! It is what Plexo's `connect` hook does for its torrent library.

use crate::limit::SpeedLimit;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

/// One network connections may leave through.
#[derive(Clone)]
pub struct Route {
    /// The network's id (its device name), or "default" for whatever the OS picks.
    pub id: String,
    /// Its address, used where a socket can't be bound to a device.
    pub address: Option<IpAddr>,
    /// The network's count of bytes delivered since the engine started.
    pub counter: Arc<AtomicU64>,
    /// Its count of everything else that uses up its data: what was sent to peers and trackers.
    pub sent: Arc<AtomicU64>,
    /// Set while the network is not to be used (it has reached its data limit): no new
    /// connections go out over it and the open ones are ended.
    pub closed: Arc<AtomicBool>,
    /// Ends when the network is disconnected or switched off, and its connections with it.
    pub gone: CancellationToken,
    /// Its own speed limit.
    pub pace: Arc<SpeedLimit>,
    /// Its door for others to come in, while it has one.
    pub door: crate::doors::Slot,
}

#[derive(Default)]
struct Shared {
    routes: Mutex<Vec<Route>>,
    open: Mutex<HashMap<String, Arc<AtomicUsize>>>,
    carried: Mutex<HashMap<String, Arc<AtomicU64>>>,
    /// Ports on this computer that connections may go to: the app's own peer lists.
    own: Mutex<HashSet<u16>>,
    /// The connections to peers, each with the way to end it, oldest first.
    live: Mutex<std::collections::BTreeMap<u64, CancellationToken>>,
    next: AtomicU64,
}

pub struct Relay {
    pub port: u16,
    limit: Arc<SpeedLimit>,
    shared: Arc<Shared>,
}

impl Relay {
    /// Starts listening on this computer only. Must be called inside the engine's runtime.
    pub async fn start(limit: Arc<SpeedLimit>) -> std::io::Result<Relay> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared::default());
        let (for_task, for_all) = (shared.clone(), limit.clone());
        tokio::spawn(async move {
            loop {
                // Too many open files, for one: that passes, and torrents still need this.
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                };
                let (shared, limit) = (for_task.clone(), limit.clone());
                tokio::spawn(async move {
                    let _ = serve(stream, shared, limit).await;
                });
            }
        });
        Ok(Relay { port, limit: for_all, shared })
    }

    /// The networks to use from now on. When one joins the others, it is given its share of the
    /// peers: that many connections are ended, and are made again through the least busy network.
    pub fn set_routes(&self, routes: Vec<Route>) {
        let ids = |routes: &[Route]| routes.iter().filter(|r| !r.closed.load(Ordering::Relaxed)).map(|r| r.id.clone()).collect::<HashSet<_>>();
        let now = ids(&routes);
        let before = ids(&std::mem::replace(&mut *self.shared.routes.lock().unwrap_or_else(|e| e.into_inner()), routes));
        let fresh = now.difference(&before).count();
        if before.is_empty() || fresh == 0 {
            return;
        }
        let live = self.shared.live.lock().unwrap_or_else(|e| e.into_inner());
        for end in live.values().take(live.len() * fresh / now.len()) {
            end.cancel();
        }
    }

    /// Lets connections through to one of the app's own ports on this computer, or stops that.
    pub fn allow_own(&self, port: u16, allow: bool) {
        let mut own = self.shared.own.lock().unwrap_or_else(|e| e.into_inner());
        if allow {
            own.insert(port);
        } else {
            own.remove(&port);
        }
    }

    /// The network, if connections may go over it now.
    pub(crate) fn route(&self, id: &str) -> Option<Route> {
        let routes = self.shared.routes.lock().unwrap_or_else(|e| e.into_inner());
        routes.iter().find(|route| route.id == id && !route.closed.load(Ordering::Relaxed) && !route.gone.is_cancelled()).cloned()
    }

    /// Carries a connection that came in from outside; `home` is the torrent library's end.
    pub(crate) async fn bring_in(&self, guest: Peer, home: TcpStream, route: Route) {
        let open = self.shared.open.lock().unwrap_or_else(|e| e.into_inner()).entry(route.id.clone()).or_default().clone();
        open.fetch_add(1, Ordering::Relaxed);
        let _open = Open(open);
        carry(home, guest, &route, &self.shared, &self.limit).await;
    }

    /// Bytes each network has delivered through the relay so far.
    pub fn carried(&self) -> HashMap<String, u64> {
        let carried = self.shared.carried.lock().unwrap_or_else(|e| e.into_inner());
        carried.iter().map(|(id, bytes)| (id.clone(), bytes.load(Ordering::Relaxed))).collect()
    }
}

/// Keeps a connection on the list of those that can be ended.
struct Live(Arc<Shared>, u64);
impl Drop for Live {
    fn drop(&mut self) {
        self.0.live.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.1);
    }
}

/// Counts a connection as open on its network until dropped.
struct Open(Arc<AtomicUsize>);
impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Reads what a SOCKS5 client asks for: the command, and the addresses it is about (several for a name).
pub(crate) async fn asked(client: &mut TcpStream) -> std::io::Result<(u8, Vec<SocketAddr>)> {
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    let to = match request[3] {
        1 => {
            let mut raw = [0u8; 6];
            client.read_exact(&mut raw).await?;
            vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3])), u16::from_be_bytes([raw[4], raw[5]]))]
        }
        4 => {
            let mut raw = [0u8; 18];
            client.read_exact(&mut raw).await?;
            let mut ip = [0u8; 16];
            ip.copy_from_slice(&raw[..16]);
            vec![SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip)), u16::from_be_bytes([raw[16], raw[17]]))]
        }
        3 => {
            let mut len = [0u8; 1];
            client.read_exact(&mut len).await?;
            let mut raw = vec![0u8; len[0] as usize + 2];
            client.read_exact(&mut raw).await?;
            let port = u16::from_be_bytes([raw[raw.len() - 2], raw[raw.len() - 1]]);
            let host = String::from_utf8_lossy(&raw[..raw.len() - 2]).into_owned();
            // (An IPv6 address may come as a name, still in the brackets of its link.)
            tokio::net::lookup_host((host.trim_matches(['[', ']']), port)).await.map(|found| found.collect()).unwrap_or_default()
        }
        _ => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "unknown address kind")),
    };
    Ok((request[1], to))
}

async fn serve(mut client: TcpStream, shared: Arc<Shared>, limit: Arc<SpeedLimit>) -> std::io::Result<()> {
    let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string());
    // Greeting: version 5 and the ways to sign in it offers; none is needed here.
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Err(bad("not SOCKS5"));
    }
    let mut methods = vec![0u8; head[1] as usize];
    client.read_exact(&mut methods).await?;
    client.write_all(&[5, 0]).await?;
    let (command, target) = asked(&mut client).await?;
    let target = *target.first().ok_or_else(|| bad("unknown host"))?;
    // Only "connect" is served.
    if command != 1 {
        client.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(bad("only connect is served"));
    }
    if target.ip() == Ipv4Addr::LOCALHOST && shared.own.lock().unwrap_or_else(|e| e.into_inner()).contains(&target.port()) {
        let mut own = TcpStream::connect(target).await?;
        client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        tokio::io::copy_bidirectional(&mut client, &mut own).await?;
        return Ok(());
    }
    // The least busy network first; the others if it can't reach this peer.
    let mut routes = shared.routes.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // Peers tell each other of more peers: none of them may point the app at the local network.
    // (Unless that is all there is, as in tests.)
    if !crate::net::on_the_internet(target.ip()) && !routes.iter().any(|route| route.address.is_some_and(|a| a.is_loopback())) {
        client.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(bad("not on the internet"));
    }
    let open_of = |id: &str| shared.open.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_string()).or_default().clone();
    routes.retain(|route| !route.closed.load(Ordering::Relaxed) && !route.gone.is_cancelled());
    routes.sort_by_key(|route| open_of(&route.id).load(Ordering::Relaxed));
    let tries = routes.into_iter().map(|route| {
        let open = open_of(&route.id);
        open.fetch_add(1, Ordering::Relaxed);
        let guard = Open(open);
        async move {
            let peer = tokio::time::timeout(Duration::from_secs(10), reach(&route, target)).await.ok()?.ok()?;
            Some((peer, route, guard))
        }
    });
    let mut said = [0u8];
    // Once the library has hung up, nobody wants the connection any more. (It says nothing before
    // it has its answer.)
    let connected = tokio::select! {
        connected = first_of(tries) => connected,
        Ok(0) | Err(_) = client.peek(&mut said) => return Ok(()),
    };
    let Some((peer, route, _guard)) = connected else {
        client.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(bad("peer unreachable"));
    };
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    log::debug!("connected to a torrent's peer over {}", route.id);
    let live = Live(shared.clone(), shared.next.fetch_add(1, Ordering::Relaxed));
    let end = CancellationToken::new();
    shared.live.lock().unwrap_or_else(|e| e.into_inner()).insert(live.1, end.clone());
    tokio::select! {
        _ = carry(client, peer, &route, &shared, &limit) => {}
        _ = end.cancelled() => {}
    }
    Ok(())
}

/// The first try that comes to something. The next begins when one fails, or after two seconds with
/// no answer: the library waits ten seconds for a peer, and every network has to get its turn in those.
async fn first_of<T, F: Future<Output = Option<T>>>(mut tries: impl ExactSizeIterator<Item = F>) -> Option<T> {
    use futures_util::StreamExt;
    let mut running = futures_util::stream::FuturesUnordered::new();
    loop {
        running.extend(tries.next());
        tokio::select! {
            done = running.next() => match done {
                Some(None) => {}
                // (Nothing runs any more: all have failed.)
                done => return done.flatten(),
            },
            _ = tokio::time::sleep(Duration::from_secs(2)), if tries.len() > 0 => {}
        }
    }
}

/// A connection to another person's program, whichever way it goes.
pub(crate) struct Peer {
    pub from: Box<dyn AsyncRead + Send + Unpin>,
    pub to: Box<dyn AsyncWrite + Send + Unpin>,
}

impl Peer {
    pub fn of_tcp(stream: TcpStream) -> Peer {
        let (from, to) = stream.into_split();
        Peer { from: Box::new(from), to: Box::new(to) }
    }

    pub fn of_utp((from, to): (librqbit_utp::UtpStreamReadHalf, librqbit_utp::UtpStreamWriteHalf)) -> Peer {
        Peer { from: Box::new(from), to: Box::new(to) }
    }
}

/// Connects over the network: by TCP, and if that takes a second or fails by uTP too, where the
/// network has a door for it. Whichever is there first.
async fn reach(route: &Route, target: SocketAddr) -> std::io::Result<Peer> {
    let door = route.door.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // (BG_NO_TCP, for tests: as with a peer TCP doesn't get to.)
    let by_tcp = async {
        if crate::net::dev_var("BG_NO_TCP").is_some() {
            return Err(std::io::ErrorKind::HostUnreachable.into());
        }
        connect_via(&route.id, route.address, target).await.map(Peer::of_tcp)
    };
    let Some(door) = door else { return by_tcp.await };
    let by_utp = door.utp_to(target);
    tokio::pin!(by_tcp, by_utp);
    let first = tokio::select! {
        done = &mut by_tcp => Some(done),
        _ = tokio::time::sleep(Duration::from_secs(1)) => None,
    };
    match first {
        Some(Ok(peer)) => Ok(peer),
        Some(Err(_)) => by_utp.await,
        None => tokio::select! {
            Ok(peer) = &mut by_tcp => Ok(peer),
            Ok(peer) = &mut by_utp => Ok(peer),
            else => Err(std::io::ErrorKind::HostUnreachable.into()),
        },
    }
}

/// Passes everything on between the torrent library and a peer until either has had enough, the
/// network is gone or it has reached its limit; and counts it.
async fn carry(client: TcpStream, peer: Peer, route: &Route, shared: &Shared, limit: &SpeedLimit) {
    let carried = shared.carried.lock().unwrap_or_else(|e| e.into_inner()).entry(route.id.clone()).or_default().clone();
    let Peer { from: mut from_peer, to: mut to_peer } = peer;
    let (mut from_client, mut to_client) = client.into_split();
    let up = async {
        let mut buffer = vec![0u8; 16 * 1024];
        while let Ok(read) = from_client.read(&mut buffer).await {
            if read == 0 || to_peer.write_all(&buffer[..read]).await.is_err() {
                break;
            }
            route.sent.fetch_add(read as u64, Ordering::Relaxed);
        }
        let _ = to_peer.shutdown().await;
    };
    let down = async {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if route.closed.load(Ordering::Relaxed) {
                break;
            }
            let read = match from_peer.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            tokio::join!(limit.throttle(read as u64), route.pace.throttle(read as u64));
            if to_client.write_all(&buffer[..read]).await.is_err() {
                break;
            }
            carried.fetch_add(read as u64, Ordering::Relaxed);
            route.counter.fetch_add(read as u64, Ordering::Relaxed);
        }
        let _ = to_client.shutdown().await;
    };
    // A peer that only takes would not be noticed when the network reaches its limit.
    let limit_reached = async {
        while !route.closed.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    // Either side closing ends the connection.
    tokio::select! {
        _ = up => {}
        _ = down => {}
        _ = limit_reached => {}
        _ = route.gone.cancelled() => {}
    }
}

/// The network's own address, where a socket can't be tied to the device (Windows, and Linux
/// before 5.7, which keeps that for root): it picks the way out instead.
fn own_address(id: &str, address: Option<IpAddr>, v6: bool) -> Option<IpAddr> {
    address.filter(|address| address.is_ipv6() == v6 && id != "default" && !crate::net::binds(id))
}

/// A UDP socket whose packets leave through the network.
pub(crate) async fn udp_via(route: &Route, v6: bool) -> std::io::Result<tokio::net::UdpSocket> {
    let any: IpAddr = if v6 { Ipv6Addr::UNSPECIFIED.into() } else { Ipv4Addr::UNSPECIFIED.into() };
    let own = own_address(&route.id, route.address, v6);
    let socket = tokio::net::UdpSocket::bind((own.unwrap_or(any), 0)).await?;
    if own.is_none() && route.id != "default" {
        bind(&socket, &route.id, v6)?;
    }
    Ok(socket)
}

pub(crate) async fn connect_via(id: &str, address: Option<IpAddr>, target: SocketAddr) -> std::io::Result<TcpStream> {
    let socket = if target.is_ipv4() { tokio::net::TcpSocket::new_v4()? } else { tokio::net::TcpSocket::new_v6()? };
    if let Some(address) = own_address(id, address, target.is_ipv6()) {
        socket.bind(SocketAddr::new(address, 0))?;
    } else if id != "default" {
        bind(&socket, id, target.is_ipv6())?;
    }
    socket.connect(target).await
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn bind(socket: &impl std::os::fd::AsRawFd, id: &str, v6: bool) -> std::io::Result<()> {
    if let Some(done) = crate::net::hook(socket.as_raw_fd(), id) {
        return done;
    }
    let name = std::ffi::CString::new(id).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
    if index == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let (level, option) = if v6 { (libc::IPPROTO_IPV6, libc::IPV6_BOUND_IF) } else { (libc::IPPROTO_IP, libc::IP_BOUND_IF) };
    let done = unsafe { libc::setsockopt(socket.as_raw_fd(), level, option, &index as *const _ as *const libc::c_void, std::mem::size_of_val(&index) as libc::socklen_t) };
    if done != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn bind(socket: &impl std::os::fd::AsRawFd, id: &str, _v6: bool) -> std::io::Result<()> {
    if let Some(done) = crate::net::hook(socket.as_raw_fd(), id) {
        return done;
    }
    let name = id.as_bytes();
    let done = unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_BINDTODEVICE, name.as_ptr() as *const libc::c_void, name.len() as libc::socklen_t) };
    if done != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

// Windows sends a connection out through the device its source address belongs to; this is for the
// other kind of address, where the device itself is named.
#[cfg(windows)]
fn bind(socket: &impl std::os::windows::io::AsRawSocket, id: &str, v6: bool) -> std::io::Result<()> {
    use windows_sys::Win32::Networking::WinSock::{setsockopt, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IP_UNICAST_IF};
    let index = crate::win::interface_index(id).ok_or(std::io::ErrorKind::NotFound)?;
    // Windows wants the number in network byte order for IPv4 only.
    let (level, option, value) = if v6 { (IPPROTO_IPV6, IPV6_UNICAST_IF, index) } else { (IPPROTO_IP, IP_UNICAST_IF, index.to_be()) };
    // SAFETY: the socket is open and `value` is four bytes.
    let done = unsafe { setsockopt(socket.as_raw_socket() as _, level as _, option as _, (&value as *const u32).cast(), 4) };
    if done != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

// Nothing more to go by here than the address, which is used before this.
#[cfg(not(any(windows, target_os = "macos", target_os = "ios", target_os = "linux", target_os = "android")))]
fn bind<T>(_socket: &T, _id: &str, _v6: bool) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_peer_cannot_be_an_address_inside_the_users_own_network() {
        let relay = Relay::start(Arc::new(SpeedLimit::default())).await.unwrap();
        relay.set_routes(vec![Route { id: "default".into(), address: None, counter: Default::default(), sent: Default::default(), closed: Default::default(), gone: Default::default(), pace: Default::default(), door: Default::default() }]);
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).await.unwrap();
        client.write_all(&[5, 1, 0, 5, 1, 0, 1, 192, 168, 1, 1, 0, 80]).await.unwrap();
        let mut answer = [0u8; 12];
        client.read_exact(&mut answer).await.unwrap();
        assert_eq!(answer[..4], [5, 0, 5, 2]);
    }

    #[tokio::test(start_paused = true)]
    async fn every_network_gets_its_turn_before_the_library_gives_up() {
        // What each network does: after so many seconds, whether it got there.
        async fn after(tries: &[(u64, bool)]) -> (Option<usize>, u64) {
            let begun = tokio::time::Instant::now();
            let found = first_of(tries.iter().enumerate().map(|(i, &(secs, there))| async move {
                tokio::time::sleep(Duration::from_secs(secs)).await;
                there.then_some(i)
            }));
            (found.await, begun.elapsed().as_secs())
        }
        // Two that never answer don't keep the third from it.
        assert_eq!(after(&[(10, false), (10, false), (1, true)]).await, (Some(2), 5));
        // One that fails is followed at once, and a slow one may still be the first.
        assert_eq!(after(&[(0, false), (1, true)]).await, (Some(1), 1));
        assert_eq!(after(&[(3, true), (10, false)]).await, (Some(0), 3));
        assert_eq!(after(&[(1, false), (1, false)]).await, (None, 2));
        assert_eq!(after(&[]).await, (None, 0));
    }

    #[tokio::test]
    async fn a_connection_nobody_wants_any_more_is_given_up_at_once() {
        // Reserved for documentation: nothing ever answers there.
        let relay = Relay::start(Arc::new(SpeedLimit::default())).await.unwrap();
        let route = Route { id: "default".into(), address: None, counter: Default::default(), sent: Default::default(), closed: Default::default(), gone: Default::default(), pace: Default::default(), door: Default::default() };
        relay.set_routes(vec![route]);
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).await.unwrap();
        client.write_all(&[5, 1, 0, 5, 1, 0, 1, 203, 0, 113, 1, 0, 80]).await.unwrap();
        client.read_exact(&mut [0u8; 2]).await.unwrap();
        let open = || relay.shared.open.lock().unwrap().get("default").map_or(0, |n| n.load(Ordering::Relaxed));
        let within = |secs: u64| std::time::Instant::now() + Duration::from_secs(secs);
        let until = within(3);
        while open() == 0 && std::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // (Where such an address is refused at once there is nothing to give up.)
        drop(client);
        let until = within(3);
        while open() > 0 {
            assert!(std::time::Instant::now() < until, "it keeps trying");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn relays_a_connection_and_counts_what_came_back() {
        // A "peer" that answers with a known reply.
        let peer = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let peer_port = peer.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = peer.accept().await.unwrap();
            let mut hello = [0u8; 5];
            stream.read_exact(&mut hello).await.unwrap();
            stream.write_all(&[7u8; 1000]).await.unwrap();
        });
        let relay = Relay::start(Arc::new(SpeedLimit::default())).await.unwrap();
        let counter = Arc::new(AtomicU64::new(0));
        relay.set_routes(vec![Route { id: "default".into(), address: Some(Ipv4Addr::LOCALHOST.into()), counter: counter.clone(), sent: Default::default(), closed: Default::default(), gone: Default::default(), pace: Default::default(), door: Default::default() }]);
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).await.unwrap();
        client.write_all(&[5, 1, 0]).await.unwrap();
        let mut answer = [0u8; 2];
        client.read_exact(&mut answer).await.unwrap();
        assert_eq!(answer, [5, 0]);
        let port = peer_port.to_be_bytes();
        client.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, port[0], port[1]]).await.unwrap();
        let mut reply = [0u8; 10];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[1], 0);
        client.write_all(b"hello").await.unwrap();
        let mut got = vec![0u8; 1000];
        client.read_exact(&mut got).await.unwrap();
        assert!(got.iter().all(|b| *b == 7));
        assert_eq!(counter.load(Ordering::Relaxed), 1000);
        assert_eq!(relay.carried()["default"], 1000);
    }
}

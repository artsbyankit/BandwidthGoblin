//! Finding the machine's networks, and an HTTP client bound to each.
//!
//! Follows Plexo's `src/main/network/` (`interfaces.ts`, `classifyInterface.ts`,
//! `deviceBinding.ts`; MIT, Anmol Kapil). Each network gets its own HTTP client whose sockets
//! are bound to the device itself (`IP_BOUND_IF` on macOS, `SO_BINDTODEVICE` on Linux and
//! Android), so IPv4 and IPv6 both leave through it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkKind {
    Wifi,
    Ethernet,
    /// A tethered phone or another USB adapter.
    Usb,
    Bridge,
    Other,
}

impl NetworkKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Ethernet => "Ethernet",
            Self::Usb => "USB tethering",
            Self::Bridge => "Bridge",
            Self::Other => "Network",
        }
    }
}

/// One way out to the internet: a device with a usable address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    /// The OS device name (en0, wlan0, "Wi-Fi"); also its id in saved progress.
    pub id: String,
    /// What the OS calls it for people ("Wi-Fi", "iPhone USB"), or the device name.
    pub label: String,
    pub kind: NetworkKind,
    /// Its address, for showing: the IPv4 one when it has both.
    pub address: IpAddr,
}

/// What a hardware port's human name says it is.
pub fn classify_interface(hardware_port_name: &str) -> NetworkKind {
    let name = hardware_port_name.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| name.contains(n));
    if has(&["wi-fi", "wifi", "wireless", "wlan", "802.11", "airport"]) {
        NetworkKind::Wifi
    } else if has(&["rndis", "remote ndis", "tether", "apple mobile device", "iphone", "ipad", "usb"]) {
        NetworkKind::Usb
    } else if name.contains("bridge") {
        NetworkKind::Bridge
    } else if has(&["ethernet", "lan"]) {
        NetworkKind::Ethernet
    } else {
        NetworkKind::Other
    }
}

/// Linux names a device by what it is (wlp2s0, enp3s0, enx…, usb0, eth0).
pub fn classify_linux_device(device: &str) -> NetworkKind {
    let usb_port_in_path = device.starts_with("en")
        && device.char_indices().any(|(i, c)| {
            c == 'u' && i > 1 && device[i + 1..].chars().next().is_some_and(|d| d.is_ascii_digit())
        });
    if device.starts_with("wl") {
        NetworkKind::Wifi
    } else if device.starts_with("usb") || device.starts_with("enx") || usb_port_in_path {
        NetworkKind::Usb
    } else if device.starts_with("en") || device.starts_with("eth") {
        NetworkKind::Ethernet
    } else if device.starts_with("br") || device.starts_with("virbr") {
        NetworkKind::Bridge
    } else {
        NetworkKind::Other
    }
}

/// What a Linux device is, going by the driver it runs on as well: an Ethernet adapter in a USB
/// port has the same sort of name as a phone. With a name for people where there is one.
pub fn describe_linux_device(device: &str, driver: Option<&str>) -> (NetworkKind, Option<&'static str>) {
    match (driver, classify_linux_device(device)) {
        (Some("ipheth"), _) => (NetworkKind::Usb, Some("iPhone")),
        (Some("rndis_host" | "cdc_ether" | "cdc_ncm" | "cdc_subset"), _) => (NetworkKind::Usb, Some("USB phone")),
        (Some("bnep"), _) => (NetworkKind::Other, Some("Bluetooth")),
        (Some(_), NetworkKind::Usb) => (NetworkKind::Ethernet, Some("USB LAN adapter")),
        (_, NetworkKind::Ethernet) => (NetworkKind::Ethernet, Some("Ethernet")),
        (_, NetworkKind::Wifi) => (NetworkKind::Wifi, Some("Wi-Fi")),
        (_, NetworkKind::Usb) => (NetworkKind::Usb, Some("USB network")),
        (_, kind) => (kind, None),
    }
}

/// Parses `networksetup -listallhardwareports`. Each block is "Hardware Port: Wi-Fi",
/// "Device: en0", "Ethernet Address: …", always in that order. Read by position, not by label:
/// a Mac in another language translates the labels as well as the names.
pub fn parse_mac_hardware_ports(stdout: &str) -> HashMap<String, String> {
    let mut ports = HashMap::new();
    for block in stdout.split("\n\n") {
        let mut values = block.lines().filter_map(|line| line.split_once(':')).map(|(_, v)| v.trim());
        if let (Some(port), Some(device)) = (values.next(), values.next()) {
            // A BSD device name (en0, bridge0) tells a real block from the trailing VLAN list.
            let letters = device.trim_end_matches(|c: char| c.is_ascii_digit());
            let is_device = !letters.is_empty()
                && letters.len() < device.len()
                && letters.chars().all(|c| c.is_ascii_lowercase());
            if !port.is_empty() && is_device {
                ports.insert(device.to_string(), port.to_string());
            }
        }
    }
    ports
}

#[cfg(target_os = "macos")]
fn hardware_port_names() -> HashMap<String, String> {
    std::process::Command::new("networksetup")
        .arg("-listallhardwareports")
        .output()
        .ok()
        .map(|out| parse_mac_hardware_ports(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn hardware_port_names() -> HashMap<String, String> {
    HashMap::new()
}

/// An address a download can leave from: not loopback, and not link-local (which is all a
/// device has when nothing answered its DHCP request).
fn usable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified(),
        // fe80::/10 is link-local; fc00::/7 (unique local) can still be routed out by a router.
        IpAddr::V6(v6) => !v6.is_loopback() && !v6.is_unspecified() && (v6.segments()[0] & 0xffc0) != 0xfe80,
    }
}

/// The devices the computer's own route table sends "anywhere else" to, from Linux's
/// `/proc/net/route` (IPv4) and `/proc/net/ipv6_route`.
pub fn parse_linux_default_routes(v4: &str, v6: &str) -> std::collections::HashSet<String> {
    let v4 = v4.lines().filter_map(|line| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        (parts.len() > 7 && parts[1] == "00000000" && parts[7] == "00000000").then(|| parts[0].to_string())
    });
    let v6 = v6.lines().filter_map(|line| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        (parts.len() > 9 && parts[1] == "00" && parts[0].bytes().all(|b| b == b'0') && parts[9] != "lo").then(|| parts[9].to_string())
    });
    v4.chain(v6).collect()
}

/// Whether a Linux device isn't a way out of its own: a VPN tunnel, or a made-up device (a
/// container's bridge, say) with no route out. A bridge or bond that carries the computer's own
/// connection has one, and stays.
#[cfg(target_os = "linux")]
fn inner_linux_device(device: &str, routed: &std::collections::HashSet<String>) -> bool {
    let dir = std::path::Path::new("/sys/class/net").join(device);
    let made_up = std::fs::canonicalize(&dir).is_ok_and(|path| path.starts_with("/sys/devices/virtual"));
    made_up && (tunnel(device) || !routed.contains(device))
}

/// Every device's name and address as they are now: a quick way to see that something changed.
pub fn addresses() -> Vec<(String, IpAddr)> {
    let mut all: Vec<(String, IpAddr)> = if_addrs::get_if_addrs().unwrap_or_default().into_iter().map(|i| (i.name.clone(), i.ip())).filter(|(_, ip)| usable(ip)).collect();
    all.sort();
    // A VPN going on or off moves the way out, often without any address changing.
    all.extend(way_out().map(|ip| ("the way out".to_string(), ip)));
    all
}

/// The address this computer would send from to reach the internet. Nothing is sent to find out.
/// (Asked for an address like any other: VPNs that lead to a few places often take the well-known
/// DNS servers along.)
fn way_out() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((std::net::Ipv4Addr::new(130, 0, 0, 1), 443)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// What a network that is a VPN is called.
pub const VPN: &str = "VPN";

/// Whether a device is a VPN's tunnel, by the names systems give them.
// shortcut: an old L2TP VPN is a "ppp" device, but so are PPPoE and mobile modems, so it counts as
// a plain network. Tell them apart if anyone still uses one.
#[cfg(any(not(windows), test))]
fn tunnel(device: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let dir = std::path::Path::new("/sys/class/net").join(device);
        if dir.join("tun_flags").exists() || std::fs::read_to_string(dir.join("uevent")).is_ok_and(|text| text.contains("DEVTYPE=wireguard")) {
            return true;
        }
    }
    ["utun", "ipsec", "tun", "tap", "wg"].iter().any(|prefix| device.strip_prefix(prefix).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit())))
}

/// The VPN's tunnel, when a VPN carries all of the computer's traffic. One that only leads to a
/// few places (a company's own network, Tailscale) is not the way out and doesn't count.
fn vpn() -> Option<Network> {
    let address = way_out()?;
    let device = if_addrs::get_if_addrs().ok()?.into_iter().find(|i| i.ip() == address)?.name;
    #[cfg(windows)]
    // (Some make adapters that say nothing of a VPN. One that is the way out and yet has no router
    // is no ordinary network either.)
    let is = crate::win::vpns().contains(&device) || crate::win::adapters().is_some_and(|all| !all.contains_key(&device));
    #[cfg(not(windows))]
    let is = tunnel(&device);
    is.then(|| Network { id: device, label: VPN.into(), kind: NetworkKind::Other, address })
}

/// Active networks with a usable IPv4 or IPv6 address, in a stable order.
///
/// With a VPN on, that is the only one: whoever turned it on wants nothing to go around it.
pub fn list_networks() -> Vec<Network> {
    if let Some(vpn) = vpn() {
        return vec![vpn];
    }
    let ports = hardware_port_names();
    #[cfg(target_os = "macos")]
    let usb = {
        // Asked only where a port is a USB one, or goes by a name that says nothing (a phone's
        // port is called what the phone is, "Pixel 9a"): it is a long answer.
        let any = if_addrs::get_if_addrs().unwrap_or_default().iter().any(|i| usable(&i.ip()) && ports.get(&i.name).is_some_and(|port| matches!(classify_interface(port), NetworkKind::Usb | NetworkKind::Other)));
        let out = any.then(|| std::process::Command::new("ioreg").args(["-r", "-c", "IOUSBHostDevice", "-l", "-w0"]).output().ok()).flatten();
        out.map(|out| crate::device::parse_ioreg(&String::from_utf8_lossy(&out.stdout))).unwrap_or_default()
    };
    let mut networks: Vec<Network> = Vec::new();
    #[cfg(windows)]
    let adapters = crate::win::adapters();
    #[cfg(target_os = "linux")]
    let routed = {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        parse_linux_default_routes(&read("/proc/net/route"), &read("/proc/net/ipv6_route"))
    };
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        let address = iface.ip();
        // VPN tunnels, Apple's device-to-device links and the inner side of virtual machines
        // and sharing aren't separate ways out.
        let skipped = ["utun", "awdl", "llw", "anpi", "ap", "bridge", "ipsec", "feth", "vmnet", "vboxnet", "docker", "virbr", "veth"].iter().any(|prefix| {
            iface.name.strip_prefix(prefix).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
        });
        if iface.is_loopback() || skipped || !usable(&address) {
            continue;
        }
        #[cfg(windows)]
        if adapters.as_ref().is_some_and(|adapters| !adapters.contains_key(&iface.name)) {
            continue;
        }
        #[cfg(target_os = "linux")]
        if inner_linux_device(&iface.name, &routed) {
            continue;
        }
        if let Some(known) = networks.iter_mut().find(|n| n.id == iface.name) {
            // IPv4 is what people recognise ("192.168.1.23").
            if address.is_ipv4() && !known.address.is_ipv4() {
                known.address = address;
            }
            continue;
        }
        let port = ports.get(&iface.name);
        let linux = {
            // (Android keeps this from apps, and logs every try.)
            let driver = if cfg!(target_os = "linux") { std::fs::canonicalize(format!("/sys/class/net/{}/device/driver", iface.name)).ok() } else { None };
            describe_linux_device(&iface.name, driver.as_deref().and_then(|d| d.file_name()).and_then(|d| d.to_str()))
        };
        let kind = match port {
            Some(port) => classify_interface(port),
            None if cfg!(any(target_os = "linux", target_os = "android")) => linux.0,
            None => classify_interface(&iface.name),
        };
        #[cfg(windows)]
        let kind = adapters.as_ref().and_then(|adapters| adapters.get(&iface.name)).map_or(kind, |(kind, _)| *kind);
        // A phone goes by its own name, where the system lets that be seen.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let device = if kind == NetworkKind::Usb { crate::device::usb_device(&iface.name) } else { None };
        #[cfg(target_os = "macos")]
        let device = usb.get(&iface.name);
        #[cfg(target_os = "macos")]
        let kind = if device.is_some() && kind == NetworkKind::Other { NetworkKind::Usb } else { kind };
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
        let (kind, phone) = match device {
            Some(device) if kind == NetworkKind::Usb && device.is_lan_adapter() => (NetworkKind::Ethernet, Some("USB LAN adapter".to_string())),
            Some(device) => (kind, device.name()),
            None => (kind, None),
        };
        #[cfg(windows)]
        let phone = adapters.as_ref().and_then(|adapters| adapters.get(&iface.name)).and_then(|(_, phone)| phone.map(String::from));
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", windows)))]
        let phone: Option<String> = None;
        networks.push(Network { label: phone.or(port.cloned()).or_else(|| linux.1.filter(|_| cfg!(target_os = "linux")).map(String::from)).unwrap_or_else(|| iface.name.clone()), id: iface.name, kind, address });
    }
    networks.iter_mut().for_each(know_iphone);
    networks.sort_by(|a, b| a.id.cmp(&b.id));
    networks
}

/// An iPhone's hotspot hands out 172.20.10.x whatever the system calls the port it is on. Two
/// networks called "Ethernet" can't be told apart.
fn know_iphone(network: &mut Network) {
    if matches!(network.address, IpAddr::V4(v4) if v4.octets()[..3] == [172, 20, 10]) && network.kind == NetworkKind::Ethernet {
        network.kind = NetworkKind::Usb;
        network.label = "iPhone hotspot".to_string();
    }
}

/// A developer's test switch, set as an environment variable. Only builds made for testing look
/// at them: the released app has none.
pub(crate) fn dev_var(name: &str) -> Option<std::ffi::OsString> {
    if cfg!(debug_assertions) { std::env::var_os(name) } else { None }
}

/// The same, as text.
pub(crate) fn dev_text(name: &str) -> Option<String> {
    dev_var(name)?.into_string().ok()
}

pub const USER_AGENT: &str = concat!("BandwidthGoblin/", env!("CARGO_PKG_VERSION"));

/// Why a redirect from https to http isn't followed.
pub(crate) const NOT_SECURE: &str = "Stopped: this secure link leads to an unsecured one (http)";

/// Why a redirect from the internet to the local network isn't followed.
pub(crate) const INSIDE: &str = "Stopped: this link leads from the internet into your own network";

/// Whether an address is out on the internet, not on the local network or this computer.
pub(crate) fn on_the_internet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            // 100.64.0.0/10 is a phone company's or VPN's own inner network.
            !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_multicast() || v4.is_broadcast() || a == 0 || a >= 240 || (a == 100 && (64..128).contains(&b)))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => on_the_internet(v4.into()),
            None => (v6.segments()[0] & 0xe000) == 0x2000,
        },
    }
}

/// Whether something on the internet (`from`) points the app at the user's own network or
/// computer (`to`). A link there that the user gave is fine, and so is what that leads to.
/// Goes by what the address says; a name that only resolves to an inner address isn't seen.
pub(crate) fn leads_inside(from: &url::Url, to: &url::Url) -> bool {
    !inside(from) && inside(to)
}

/// Whether an address is this computer's, or another's on the user's own network.
pub(crate) fn inside(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => !on_the_internet(ip.into()),
        Some(url::Host::Ipv6(ip)) => !on_the_internet(ip.into()),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || !name.contains('.') || [".localhost", ".local", ".lan", ".internal", ".home.arpa"].iter().any(|end| name.ends_with(end))
        }
        None => false,
    }
}

/// A link as it may stand in a log: without what follows the "?", where keys and names are.
pub(crate) fn bare(link: &str) -> &str {
    let end = link.find(['?', '#']).unwrap_or(link.len());
    // (A name and password before the host are left out with the whole of it.)
    if link[..end].contains('@') && url::Url::parse(link).is_ok_and(|u| !u.username().is_empty() || u.password().is_some()) { "(a link with a sign-in)" } else { &link[..end] }
}

/// The request for a file. TikTok's file servers may want to hear which site it is from, as they
/// do from any page that shows it (yt-dlp always says it).
pub(crate) fn file(client: &reqwest::Client, link: &str) -> reqwest::RequestBuilder {
    let request = client.get(link);
    if crate::folders::site(link) == Some("TikTok") { request.header(reqwest::header::REFERER, "https://www.tiktok.com/") } else { request }
}

fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        // Each stream is its own connection, as in a download manager: HTTP/2 would put every
        // stream of a network on one TCP connection, and one lost packet would stall them all.
        .http1_only()
        .pool_max_idle_per_host(64)
        // Used again only right away: one that died unnoticed (a sleep, a change of network) would
        // cost each try the whole wait for an answer.
        .pool_idle_timeout(Duration::from_secs(10))
        // Some sites hand out a cookie on the way to the file and want it back.
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::custom(|next| {
            if next.previous().len() >= 10 {
                next.error("too many redirects")
            } else if next.previous().last().is_some_and(|from| from.scheme() == "https") && next.url().scheme() == "http" {
                // Anyone on the way could swap the file. A link that is http:// from the start
                // is the user's own choice and still works.
                next.error(NOT_SECURE)
            } else if next.previous().last().is_some_and(|from| leads_inside(from, next.url())) {
                next.error(INSIDE)
            } else {
                next.follow()
            }
        }))
}

/// An HTTP client that goes the way the system knows, for this computer and the user's own network.
pub(crate) fn unbound_client() -> reqwest::Result<reqwest::Client> {
    builder().no_proxy().build()
}

tokio::task_local! {
    /// Where the data of what is being asked right now is counted: its network's `sent`.
    static SPENT: std::sync::Arc<std::sync::atomic::AtomicU64>;
}

/// Runs `ask`, and counts what [`spend`] is told of meanwhile towards `spent`.
pub(crate) async fn counted<T>(spent: &std::sync::Arc<std::sync::atomic::AtomicU64>, ask: impl std::future::Future<Output = T>) -> T {
    SPENT.scope(spent.clone(), ask).await
}

/// Counts bytes that came in answer to a question about a link, not as part of a download.
pub(crate) fn spend(bytes: usize) {
    let _ = SPENT.try_with(|spent| spent.fetch_add(bytes as u64, std::sync::atomic::Ordering::Relaxed));
}

/// Reads an answer whole, and counts it.
pub(crate) async fn body(response: reqwest::Response) -> reqwest::Result<Vec<u8>> {
    let mut response = response;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        spend(chunk.len());
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The same for JSON; `None` when it can't be read as such.
pub(crate) async fn json(response: reqwest::Response) -> Option<serde_json::Value> {
    serde_json::from_slice(&body(response).await.ok()?).ok()
}

/// An HTTP client whose every connection leaves through `network`. `None`: the OS default route.
pub fn client_for(network: Option<&Network>) -> reqwest::Result<reqwest::Client> {
    through(builder(), network, false)
}

/// The same for a look at a link nobody has pressed Download on yet: it only ever reaches
/// addresses on the internet, whatever a name there leads to.
pub(crate) fn preview_client(network: Option<&Network>) -> reqwest::Result<reqwest::Client> {
    through(builder().dns_resolver(std::sync::Arc::new(PublicOnly)), network, true)
}

/// Looks names up and keeps only the addresses on the internet.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found: Vec<std::net::SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.filter(|a| on_the_internet(a.ip())).collect();
            if found.is_empty() {
                return Err(INSIDE.into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// `_public`: whether it may only reach the internet (a resolver sees to that, except in the tunnel).
fn through(mut builder: reqwest::ClientBuilder, network: Option<&Network>, _public: bool) -> reqwest::Result<reqwest::Client> {
    if let Some(network) = network {
        // A proxy set for the whole system would carry every network's traffic out the same
        // way; a connection pinned to a network goes straight out through it.
        builder = builder.no_proxy();
        #[cfg(unix)]
        if hooked() {
            return crate::tunnel::through(builder, &network.id, _public)?.build();
        }
        builder = if network.address.is_loopback() || !binds(&network.id) {
            // Loopback (tests), or a system where the device can't be bound: the source address
            // picks the route.
            builder.local_address(network.address)
        } else {
            // Bound to the device and to no address, so both IPv4 and IPv6 leave through it.
            bind_device(builder, &network.id)
        };
    }
    builder.build()
}

#[cfg(unix)]
type SocketHook = Box<dyn Fn(std::os::fd::RawFd, &str) -> std::io::Result<()> + Send + Sync>;
#[cfg(unix)]
static HOOK: std::sync::OnceLock<SocketHook> = std::sync::OnceLock::new();

/// For Android, where an app can tie a socket to a network only by asking the system: from now on
/// `hook` does that for every socket, given the socket and the id of its network, before it
/// connects. To be set before the engine is opened; only the first one counts.
#[cfg(unix)]
pub fn set_socket_hook(hook: impl Fn(std::os::fd::RawFd, &str) -> std::io::Result<()> + Send + Sync + 'static) {
    let _ = HOOK.set(Box::new(hook));
}

/// Ties the socket to the network with the hook; `None` if there is none.
#[cfg(unix)]
pub(crate) fn hook(socket: std::os::fd::RawFd, id: &str) -> Option<std::io::Result<()>> {
    hooked().then(|| HOOK.get().map(|hook| hook(socket, id))).flatten()
}

pub(crate) fn hooked() -> bool {
    // (BG_HOOK, for tests: everything goes the way it does with a hook.)
    #[cfg(unix)]
    return HOOK.get().is_some() || dev_var("BG_HOOK").is_some_and(|_| {
        set_socket_hook(|_, _| Ok(()));
        true
    });
    #[cfg(not(unix))]
    false
}

/// Whether sockets can be tied to this network itself; else their source address picks the way.
pub(crate) fn binds(id: &str) -> bool {
    hooked() || (DEVICE_BINDING && may_bind(id))
}

/// Whether sockets can be bound to a device here.
const DEVICE_BINDING: bool = cfg!(any(target_os = "android", target_os = "linux", target_os = "macos", target_os = "ios"));

#[cfg(any(target_os = "android", target_os = "linux", target_os = "macos", target_os = "ios"))]
fn bind_device(builder: reqwest::ClientBuilder, device: &str) -> reqwest::ClientBuilder {
    builder.interface(device)
}

/// Whether this program is allowed to bind sockets to a device: Linux before 5.7 keeps that
/// for root, and every connection would fail.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn may_bind(device: &str) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(socket) = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)) else { return true };
    // SAFETY: the socket is open and the name is `device.len()` bytes long.
    let done = unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_BINDTODEVICE, device.as_ptr().cast(), device.len() as libc::socklen_t) };
    done == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::PermissionDenied
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn may_bind(_device: &str) -> bool {
    true
}

// Windows sends a connection out through the device its source address belongs to, so the address
// is enough there. A network with both kinds of address is used for IPv4 only (reqwest takes one).
#[cfg(not(any(target_os = "android", target_os = "linux", target_os = "macos", target_os = "ios")))]
fn bind_device(builder: reqwest::ClientBuilder, _device: &str) -> reqwest::ClientBuilder {
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_iphones_hotspot_is_called_that() {
        let known = |kind, address: &str| {
            let mut network = Network { id: "en0".into(), label: "Ethernet".into(), kind, address: address.parse().unwrap() };
            know_iphone(&mut network);
            (network.kind, network.label)
        };
        assert_eq!(known(NetworkKind::Ethernet, "172.20.10.4"), (NetworkKind::Usb, "iPhone hotspot".to_string()));
        assert_eq!(known(NetworkKind::Ethernet, "172.20.11.4"), (NetworkKind::Ethernet, "Ethernet".to_string()));
        // On Wi-Fi it is a Wi-Fi network like any other.
        assert_eq!(known(NetworkKind::Wifi, "172.20.10.4"), (NetworkKind::Wifi, "Ethernet".to_string()));
    }

    #[tokio::test]
    async fn an_answer_read_for_a_network_is_counted_as_its_data() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let _ = client.read(&mut [0u8; 4096]).await;
                let _ = client.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 7\r\n\r\n{\"a\":1}").await;
            }
        });
        let (client, one, two) = (reqwest::Client::new(), std::sync::Arc::default(), std::sync::Arc::default());
        let ask = || async { json(client.get(&url).send().await.unwrap()).await };
        let (first, _) = tokio::join!(counted(&one, ask()), counted(&two, async { (ask().await, ask().await) }));
        assert_eq!(first.unwrap()["a"], 1);
        // Outside of a count it is read all the same.
        assert!(ask().await.is_some());
        let read = |n: &std::sync::Arc<std::sync::atomic::AtomicU64>| n.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!((read(&one), read(&two)), (7, 14));
    }

    #[test]
    fn knows_when_the_internet_points_inside() {
        let leads = |from: &str, to: &str| leads_inside(&url::Url::parse(from).unwrap(), &url::Url::parse(to).unwrap());
        for inside in ["http://192.168.1.1/", "http://127.0.0.1:80/", "http://[::1]/", "http://localhost/", "http://router.local/", "http://[::ffff:10.0.0.1]/", "http://nas/"] {
            assert!(leads("https://example.com/", inside), "{inside}");
            assert!(!leads("http://192.168.1.20/", inside), "{inside}");
        }
        assert!(!leads("https://example.com/", "https://cdn.example.net/"));
    }

    /// Link lookups, titles and pictures all ask through a client made here.
    #[tokio::test]
    async fn a_lookup_does_not_leave_another_way_when_its_network_is_gone() {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let link = format!("http://{}/", listener.local_addr().unwrap());
        let vpn = Network { id: "utun99".into(), label: VPN.into(), kind: NetworkKind::Other, address: std::net::Ipv4Addr::new(10, 99, 0, 2).into() };
        for client in [client_for(Some(&vpn)), preview_client(Some(&vpn))].into_iter().flatten() {
            assert!(client.get(&link).timeout(Duration::from_secs(5)).send().await.is_err());
        }
        assert!(tokio::time::timeout(Duration::from_millis(200), listener.accept()).await.is_err(), "somebody came");
    }

    #[test]
    fn a_log_says_nothing_private_about_a_link() {
        assert_eq!(bare("https://a.example/v/1?token=secret#name"), "https://a.example/v/1");
        assert_eq!(bare("https://www.tiktok.com/@someone/video/7"), "https://www.tiktok.com/@someone/video/7");
        assert!(!bare("https://me:secret@a.example/x").contains("secret"));
    }

    #[test]
    fn knows_a_vpn_by_its_tunnel() {
        for device in ["utun4", "tun0", "wg0", "ipsec0"] {
            assert!(tunnel(device), "{device}");
        }
        for device in ["en0", "wlp2s0", "eth0", "usb0", "tunnels"] {
            assert!(!tunnel(device), "{device}");
        }
    }

    #[test]
    fn classifies_hardware_port_names() {
        assert_eq!(classify_interface("Wi-Fi"), NetworkKind::Wifi);
        assert_eq!(classify_interface("iPhone USB"), NetworkKind::Usb);
        assert_eq!(classify_interface("Thunderbolt Bridge"), NetworkKind::Bridge);
        assert_eq!(classify_interface("Ethernet"), NetworkKind::Ethernet);
        assert_eq!(classify_interface("USB 10/100/1000 LAN"), NetworkKind::Usb);
        assert_eq!(classify_interface("en7"), NetworkKind::Other);
    }

    #[test]
    fn classifies_linux_device_names() {
        assert_eq!(classify_linux_device("wlp2s0"), NetworkKind::Wifi);
        assert_eq!(classify_linux_device("enp0s20f0u1"), NetworkKind::Usb);
        assert_eq!(classify_linux_device("enx3a5b0c1d2e4f"), NetworkKind::Usb);
        assert_eq!(describe_linux_device("enx3a5b0c1d2e4f", Some("ipheth")), (NetworkKind::Usb, Some("iPhone")));
        assert_eq!(describe_linux_device("enx3a5b0c1d2e4f", Some("r8152")), (NetworkKind::Ethernet, Some("USB LAN adapter")));
        assert_eq!(describe_linux_device("wlp2s0", Some("iwlwifi")), (NetworkKind::Wifi, Some("Wi-Fi")));
        assert_eq!(classify_linux_device("enp3s0"), NetworkKind::Ethernet);
        assert_eq!(classify_linux_device("eth0"), NetworkKind::Ethernet);
        assert_eq!(classify_linux_device("virbr0"), NetworkKind::Bridge);
    }

    #[test]
    fn finds_linux_default_routes() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                  wlp2s0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                  tun0\t00000000\t0108000A\t0003\t0\t0\t0\t00000080\t0\t0\t0\n\
                  docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n";
        let zeros = "0".repeat(32);
        let v6 = format!("{zeros} 00 {zeros} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 enp3s0\n{zeros} 00 {zeros} 00 {zeros} ffffffff 00000001 00000000 00200200 lo\n");
        let mut found: Vec<String> = parse_linux_default_routes(v4, &v6).into_iter().collect();
        found.sort();
        assert_eq!(found, ["enp3s0", "wlp2s0"]);
    }

    #[test]
    fn parses_networksetup_by_position() {
        let out = "\nHardware Port: Wi-Fi\nDevice: en0\nEthernet Address: aa:bb\n\nMatériel: iPhone USB\nPériphérique: en3\nAdresse: cc:dd\n\nVLAN Configurations\n===================\n  interface: en0\n";
        let ports = parse_mac_hardware_ports(out);
        assert_eq!(ports["en0"], "Wi-Fi");
        assert_eq!(ports["en3"], "iPhone USB");
        assert_eq!(ports.len(), 2);
    }
}

/// Whether a server's answer means "too busy, ask again later" (429 Too Many Requests, 503).
pub fn busy(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 429 | 503)
}

/// What to tell the person when a site stays busy after the waits.
pub fn busy_message(site: &str) -> String {
    format!("{site} is getting too many requests right now and asked to be left alone for a bit. Try again in a few minutes")
}

/// Sending a request the polite way: a site that answers "too busy" is given the pause it
/// asks for (Retry-After, at most eight seconds here) and asked again, twice at most. Asking
/// again at once is what gets an address shut out for longer.
pub(crate) trait Patiently {
    async fn patiently(self) -> reqwest::Result<reqwest::Response>;
}

impl Patiently for reqwest::RequestBuilder {
    async fn patiently(self) -> reqwest::Result<reqwest::Response> {
        let mut request = self;
        for pause in [2u64, 5] {
            let Some(again) = request.try_clone() else { break };
            let response = request.send().await?;
            if !busy(response.status()) {
                return Ok(response);
            }
            let asked = response.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
            tokio::time::sleep(std::time::Duration::from_secs(asked.unwrap_or(pause).clamp(1, 8))).await;
            request = again;
        }
        request.send().await
    }
}

/// Keeps requests to one site at least `gap` apart, however many links are waiting: the caller
/// is held until its turn. Sites shut out an address that asks too fast, and stay shut for
/// minutes to hours, so asking slowly is quicker in the end. Never holds longer than 12 s.
pub async fn pace(site: &'static str, gap: std::time::Duration) {
    static NEXT: std::sync::Mutex<Vec<(&'static str, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
    let now = std::time::Instant::now();
    let turn = {
        let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        let at = match next.iter().position(|(s, _)| *s == site) {
            Some(at) => at,
            None => {
                next.push((site, now));
                next.len() - 1
            }
        };
        let turn = next[at].1.max(now).min(now + std::time::Duration::from_secs(12));
        next[at].1 = turn + gap;
        turn
    };
    tokio::time::sleep_until(turn.into()).await;
}

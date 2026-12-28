//! Asks the router at home for a port, so that others can reach this computer from outside: by
//! UPnP, which most routers speak, or by NAT-PMP. What it opens it closes again; and should the app
//! crash, the router forgets the port by itself when the lease runs out.

use crate::relay::Route;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How long the router keeps a port that isn't asked for again.
const LEASE: Duration = Duration::from_secs(20 * 60);
const ASK_AGAIN: Duration = Duration::from_secs(5 * 60);
const NAME: &str = "BandwidthGoblin";

/// Where routers are asked. (Tests name a stand-in: no test may touch the real one.)
#[derive(Clone, Copy)]
struct Places {
    ssdp: SocketAddr,
    pmp: SocketAddr,
}

impl Places {
    fn of(own: Ipv4Addr) -> Option<Places> {
        let stand_in = |name| crate::net::dev_text(name).map(|at| at.parse::<SocketAddr>().expect("an address and port"));
        if let Some(ssdp) = stand_in("BG_ROUTER") {
            return Some(Places { ssdp, pmp: stand_in("BG_ROUTER_PMP").unwrap_or(ssdp) });
        }
        // shortcut: the router is taken to be the first address of the network, as nearly all are;
        // the system's routing table would say for sure.
        let [a, b, c, _] = own.octets();
        let home = own.is_private() && !cfg!(test);
        home.then(|| Places { ssdp: SocketAddr::from(([239, 255, 255, 250], 1900)), pmp: SocketAddr::from(([a, b, c, 1], 5351)) })
    }
}

/// A port the router has opened, and how to have it closed.
enum Opened {
    Upnp { control: String, service: String, port: u16 },
    Pmp { at: SocketAddr, port: u16 },
}

/// Keeps `port` of this computer open at the router until `stop`, and then has it closed. The port
/// others have to use goes into `outside`.
pub(crate) async fn keep_open(route: &Route, client: &reqwest::Client, port: u16, outside: &AtomicU16, stop: &CancellationToken) {
    let Some(IpAddr::V4(own)) = route.address else { return };
    let Some(places) = Places::of(own) else { return };
    let mut opened: Option<Opened> = None;
    loop {
        // Asked for by the port it has, so that it stays the same.
        let wanted = outside.load(Ordering::Relaxed);
        // Not cut short by `stop`: what was opened a moment ago has to be known to be closed.
        let now = match upnp(route, client, places.ssdp, own, port, wanted).await {
            Some(opened) => Some(opened),
            None => pmp(route, places.pmp, port, wanted, LEASE).await.map(|port| Opened::Pmp { at: places.pmp, port }),
        };
        if let Some(now) = now {
            outside.store(match &now { Opened::Upnp { port, .. } | Opened::Pmp { port, .. } => *port }, Ordering::Relaxed);
            opened = Some(now);
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(if opened.is_some() { LEASE / 2 } else { ASK_AGAIN }) => {}
        }
    }
    match opened {
        Some(Opened::Upnp { control, service, port }) => {
            let gone = |protocol: &'static str| {
                let what = format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>{protocol}</NewProtocol>");
                order(client, &control, &service, "DeletePortMapping", what)
            };
            let _ = tokio::join!(gone("TCP"), gone("UDP"));
        }
        Some(Opened::Pmp { at, .. }) => {
            pmp(route, at, port, 0, Duration::ZERO).await;
        }
        None => {}
    }
}

// ---- UPnP ----

const SERVICES: [&str; 3] = ["urn:schemas-upnp-org:service:WANIPConnection:1", "urn:schemas-upnp-org:service:WANIPConnection:2", "urn:schemas-upnp-org:service:WANPPPConnection:1"];

async fn upnp(route: &Route, client: &reqwest::Client, ssdp: SocketAddr, own: Ipv4Addr, port: u16, wanted: u16) -> Option<Opened> {
    for description in find(route, ssdp).await {
        let Some((control, service)) = control_of(client, &description).await else { continue };
        let open = |protocol: &'static str, outside: u16| {
            let what = format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{outside}</NewExternalPort><NewProtocol>{protocol}</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{own}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>{NAME}</NewPortMappingDescription><NewLeaseDuration>{}</NewLeaseDuration>", LEASE.as_secs());
            order(client, &control, &service, "AddPortMapping", what)
        };
        // Another computer may have that port already: then the next one.
        for outside in [wanted, wanted.wrapping_add(1).max(1024), wanted.wrapping_add(101).max(1024)] {
            match open("TCP", outside).await {
                Ok(()) => {
                    // (Without this one only uTP doesn't come in.)
                    let _ = open("UDP", outside).await;
                    return Some(Opened::Upnp { control, service, port: outside });
                }
                // Taken by another. Anything else, such as a router that only opens ports for ever
                // (725), is a no: such a port would stay open after a crash.
                Err(718) => continue,
                Err(_) => break,
            }
        }
    }
    None
}

/// Calls out to routers over the network; gives where each describes itself.
async fn find(route: &Route, ssdp: SocketAddr) -> Vec<url::Url> {
    let Ok(socket) = crate::relay::udp_via(route, false).await else { return Vec::new() };
    for kind in ["urn:schemas-upnp-org:device:InternetGatewayDevice:1", SERVICES[0], SERVICES[2]] {
        let _ = socket.send_to(format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {kind}\r\n\r\n").as_bytes(), ssdp).await;
    }
    let mut found: Vec<url::Url> = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut packet = [0u8; 2048];
    while let Ok(Ok((read, from))) = tokio::time::timeout_at(until, socket.recv_from(&mut packet)).await {
        let text = String::from_utf8_lossy(&packet[..read]).into_owned();
        let place = text.lines().filter_map(|line| line.split_once(':')).find(|(name, _)| name.trim().eq_ignore_ascii_case("location")).and_then(|(_, at)| url::Url::parse(at.trim()).ok());
        // Whoever answers can only speak for itself, and only from inside the user's own network.
        let Some(place) = place.filter(|at| at.scheme() == "http" && at.host_str() == Some(&from.ip().to_string()) && !crate::net::on_the_internet(from.ip())) else { continue };
        if !found.contains(&place) && found.len() < 4 {
            found.push(place);
        }
    }
    found
}

/// Where the router takes orders for ports, and the service they go to.
async fn control_of(client: &reqwest::Client, description: &url::Url) -> Option<(String, String)> {
    let page = read(client.get(description.clone())).await.ok()?;
    let (control, service) = service_in(&page)?;
    let base = inner(&page, "URLBase").and_then(|base| url::Url::parse(base.trim()).ok()).unwrap_or_else(|| description.clone());
    let control = base.join(&control).ok()?;
    (control.scheme() == "http" && control.host() == description.host()).then(|| (control.to_string(), service))
}

fn service_in(page: &str) -> Option<(String, String)> {
    page.split("<service>").skip(1).find_map(|part| {
        let part = part.split("</service>").next()?;
        let service = SERVICES.into_iter().find(|service| inner(part, "serviceType").is_some_and(|it| it.trim() == *service))?;
        Some((inner(part, "controlURL")?.trim().to_string(), service.to_string()))
    })
}

fn inner<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{tag}>"))? + tag.len() + 2;
    Some(&text[from..from + text[from..].find(&format!("</{tag}>"))?])
}

/// Gives the router an order. The error is its number for what is wrong, or 0.
async fn order(client: &reqwest::Client, control: &str, service: &str, what: &str, with: String) -> Result<(), u16> {
    let body = format!("<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{what} xmlns:u=\"{service}\">{with}</u:{what}></s:Body></s:Envelope>\r\n");
    let request = client.post(control).header("Content-Type", "text/xml; charset=\"utf-8\"").header("SOAPAction", format!("\"{service}#{what}\"")).body(body);
    read(request).await.map(|_| ()).map_err(|said| inner(&said, "errorCode").and_then(|code| code.trim().parse().ok()).unwrap_or(0))
}

/// The answer's text, as an error when the router says no.
async fn read(request: reqwest::RequestBuilder) -> Result<String, String> {
    let mut response = request.timeout(Duration::from_secs(4)).send().await.map_err(|_| String::new())?;
    let fine = response.status().is_success();
    let mut text = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        text.extend_from_slice(&chunk);
        if text.len() > 256 * 1024 {
            return Err(String::new());
        }
    }
    let text = String::from_utf8_lossy(&text).into_owned();
    if fine { Ok(text) } else { Err(text) }
}

// ---- NAT-PMP (RFC 6886) ----

/// Asks for the port, for TCP and for UDP; gives the one the router chose. No `lease` closes it.
async fn pmp(route: &Route, at: SocketAddr, port: u16, wanted: u16, lease: Duration) -> Option<u16> {
    let socket = crate::relay::udp_via(route, false).await.ok()?;
    socket.connect(at).await.ok()?;
    let mut chosen = None;
    for kind in [2u8, 1] {
        let mut ask = vec![0, kind, 0, 0];
        ask.extend(port.to_be_bytes());
        ask.extend(chosen.unwrap_or(wanted).to_be_bytes());
        ask.extend((lease.as_secs() as u32).to_be_bytes());
        let answer = async {
            for wait in [250, 500, 1000] {
                socket.send(&ask).await.ok()?;
                let mut said = [0u8; 16];
                if let Ok(Ok(16)) = tokio::time::timeout(Duration::from_millis(wait), socket.recv(&mut said)).await {
                    let right = said[..2] == [0, 128 + kind] && said[2..4] == [0, 0] && said[8..10] == port.to_be_bytes();
                    return right.then(|| u16::from_be_bytes([said[10], said[11]]));
                }
            }
            None
        };
        match (kind, answer.await) {
            (2, None) => return None,
            (2, some) => chosen = some,
            _ => {}
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_where_a_router_takes_orders() {
        let page = "<root><device><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/no</controlURL></service><service>\n<serviceType> urn:schemas-upnp-org:service:WANIPConnection:1 </serviceType><controlURL>/ctl/IPConn</controlURL></service></device></root>";
        assert_eq!(service_in(page), Some(("/ctl/IPConn".to_string(), SERVICES[0].to_string())));
        assert_eq!(service_in("<service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1"), None);
        assert_eq!(service_in(""), None);
        assert_eq!(inner("<a><b>x</b>", "b"), Some("x"));
        assert_eq!(inner("</b><b>", "b"), None);
    }
}

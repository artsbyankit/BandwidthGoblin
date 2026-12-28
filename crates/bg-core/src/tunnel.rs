//! Ties the HTTP client's connections to a network where only a hook can do that (Android).
//!
//! The HTTP library opens its own sockets and lets nobody touch them before they connect. But it
//! can send everything through a SOCKS5 proxy, so this is one, inside the app: it opens the
//! socket, has the hook tie it to the network, and passes the bytes on as they are. (https:// stays
//! encrypted all the way through.) It answers this app only: other apps on the device don't know
//! the password, which is new each time.

use crate::relay::{asked, connect_via};
use futures_util::{stream::FuturesUnordered, StreamExt};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Its port and password.
static TUNNEL: OnceLock<(u16, String)> = OnceLock::new();

/// Has the client's connections leave through network `id`. `public`: only to the internet.
pub(crate) fn through(builder: reqwest::ClientBuilder, id: &str, public: bool) -> reqwest::Result<reqwest::ClientBuilder> {
    // Port 0 answers nobody: if it can't be started, connections fail, rather than leave through
    // a network they shouldn't.
    let (port, password) = TUNNEL.get_or_init(|| start().unwrap_or_else(|e| {
        eprintln!("tunnel: {e}");
        (0, String::new())
    }));
    let who = format!("{}{id}", if public { 'p' } else { 'a' });
    Ok(builder.proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}"))?.basic_auth(&who, password)))
}

/// Runs for as long as the app does, on a thread of its own: engines come and go.
fn start() -> std::io::Result<(u16, String)> {
    let mut secret = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut secret)?;
    let password: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let (port, expected) = (listener.local_addr()?.port(), password.clone());
    std::thread::Builder::new().name("tunnel".into()).spawn(move || {
        runtime.block_on(async move {
            let Ok(listener) = TcpListener::from_std(listener) else { return };
            loop {
                // Too many open files, for one: that passes.
                let Ok((client, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                };
                let expected = expected.clone();
                tokio::spawn(async move { serve(client, &expected).await });
            }
        })
    })?;
    Ok((port, password))
}

async fn serve(mut client: TcpStream, password: &str) -> std::io::Result<()> {
    let refused = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    client.set_nodelay(true)?;
    // Greeting: version 5 and the ways to sign in; only the one with a name and password will do.
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    let mut ways = vec![0u8; head[1] as usize];
    client.read_exact(&mut ways).await?;
    if head[0] != 5 || !ways.contains(&2) {
        client.write_all(&[5, 0xff]).await?;
        return Err(refused());
    }
    client.write_all(&[5, 2]).await?;
    client.read_exact(&mut head).await?;
    let mut who = vec![0u8; head[1] as usize];
    client.read_exact(&mut who).await?;
    let mut given = vec![0u8; client.read_u8().await? as usize];
    client.read_exact(&mut given).await?;
    let who = String::from_utf8(who).map_err(|_| refused())?;
    let (Some(kind @ ("a" | "p")), true) = (who.get(..1), given == password.as_bytes()) else {
        client.write_all(&[1, 1]).await?;
        return Err(refused());
    };
    client.write_all(&[1, 0]).await?;
    let (command, mut to) = asked(&mut client).await?;
    if kind == "p" {
        to.retain(|to| crate::net::on_the_internet(to.ip()));
    }
    let server = if command == 1 { connect(&who[1..], &to).await } else { Err(refused()) };
    let server = match server {
        Ok(server) => server,
        Err(e) => {
            use std::io::ErrorKind::*;
            // No such host; no way to it; it refused; or anything else.
            let why = match e.kind() {
                _ if to.is_empty() => 4,
                NetworkUnreachable | HostUnreachable | NetworkDown => 3,
                ConnectionRefused => 5,
                _ => 1,
            };
            return client.write_all(&[5, why, 0, 1, 0, 0, 0, 0, 0, 0]).await;
        }
    };
    server.set_nodelay(true)?;
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = server.into_split();
    let whole = tokio::select! {
        // The app is done with it, so the server is let go at once.
        _ = pass(&mut from_client, &mut to_server) => return Ok(()),
        whole = pass(&mut from_server, &mut to_client) => whole,
    };
    if whole.is_err() {
        // Broken off, not finished: the app has to see that too, or a part would pass for the whole.
        let _ = to_client.as_ref().set_zero_linger();
        // (Dropped, this half would end the connection properly first.)
        to_client.forget();
    }
    whole
}

async fn pass(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin)) -> std::io::Result<()> {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match from.read(&mut buffer).await? {
            0 => return to.shutdown().await,
            read => to.write_all(&buffer[..read]).await?,
        }
    }
}

/// Connects to whichever of a server's addresses answers first, each given a small head start:
/// the network may have only one kind of internet (IPv4 or IPv6).
async fn connect(id: &str, to: &[SocketAddr]) -> std::io::Result<TcpStream> {
    let mut tries: FuturesUnordered<_> = to
        .iter()
        .take(8)
        .enumerate()
        .map(|(i, to)| async move {
            tokio::time::sleep(Duration::from_millis(250) * i as u32).await;
            connect_via(id, None, *to).await
        })
        .collect();
    let mut why = std::io::Error::from(std::io::ErrorKind::NotFound);
    while let Some(tried) = tries.next().await {
        match tried {
            Ok(server) => return Ok(server),
            Err(e) => why = e,
        }
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(port: u16, who: &str, password: &str) -> reqwest::Client {
        reqwest::Client::builder().proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}")).unwrap().basic_auth(who, password)).build().unwrap()
    }

    /// Answers each connection with this, then ends it: properly, or by breaking it off.
    async fn server(answer: &'static [u8], cut: bool) -> String {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = format!("http://localhost:{}/", listener.local_addr().unwrap().port());
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let _ = client.read(&mut [0u8; 4096]).await;
                let _ = client.write_all(answer).await;
                tokio::time::sleep(Duration::from_millis(100)).await;
                if cut {
                    let _ = client.set_zero_linger();
                }
            }
        });
        address
    }

    // (Started inside a runtime, as the engine does.)
    #[tokio::test]
    async fn it_serves_this_app_only_and_says_what_went_wrong() {
        let (port, password) = start().unwrap();
        let ours = client(port, "adefault", &password);
        let whole = server(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\nhello", false).await;
        assert_eq!(ours.get(&whole).send().await.unwrap().text().await.unwrap(), "hello");
        // Broken off without a word of how long it is: not to be taken for the whole.
        let cut = server(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\nhel", true).await;
        assert!(ours.get(&cut).send().await.unwrap().text().await.is_err());
        // Another app that found the port, and a look at a link that leads to this computer.
        assert!(client(port, "adefault", "guess").get(&whole).send().await.is_err());
        assert!(reqwest::Client::builder().proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}")).unwrap()).build().unwrap().get(&whole).send().await.is_err());
        assert!(client(port, "pdefault", &password).get(&whole).send().await.is_err());
        let why = |error: reqwest::Error| crate::probe::describe(&error);
        assert!(crate::probe::offline(&why(ours.get("http://no-such-name.invalid/").send().await.unwrap_err())));
        assert_eq!(why(ours.get("http://127.0.0.1:1/").send().await.unwrap_err()), "it refused the connection");
    }
}

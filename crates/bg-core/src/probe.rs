//! What a link is before it is downloaded: its size, whether it can be fetched in ranges, and
//! its file name. Follows Plexo's `probe.ts` and `contentDisposition.ts` (MIT, Anmol Kapil).

use percent_encoding::percent_decode_str;
use reqwest::header::{HeaderMap, ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, ETAG, LAST_MODIFIED, RANGE};
use reqwest::StatusCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// Where the link ended up after redirects.
    pub final_url: String,
    /// `None` when the server doesn't say.
    pub total_bytes: Option<u64>,
    /// The server answers byte-range requests.
    pub splittable: bool,
    pub file_name: String,
    /// What identifies this version of the file, to tell if it changed before resuming.
    pub validator: Option<String>,
    /// The link is a web page, not a file.
    pub html: bool,
}

#[derive(Debug)]
pub enum ProbeError {
    /// The server answered with an error status.
    Status(StatusCode),
    Network(reqwest::Error),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(status) => write!(f, "The server answered {status}"),
            Self::Network(error) if REFUSED.contains(&describe(error).as_str()) => f.write_str(&describe(error)),
            Self::Network(error) => write!(f, "Couldn't reach the server: {}", describe(error)),
        }
    }
}

const NO_ADDRESS: &str = "there is no such address, or no internet connection";
const NO_WAY: &str = "there is no way to it from this network";

/// Whether a server that was reached before can't even be looked for now: the internet connection
/// is gone, not the server.
pub(crate) fn offline(why: &str) -> bool {
    why.contains(NO_ADDRESS) || why.contains(NO_WAY)
}

/// The server answered, but not in a way that can be trusted.
const BAD_CERTIFICATE: &str = "The server couldn't prove who it is (its security certificate isn't valid). On a guest Wi-Fi, open its sign-in page first";
const NO_SECURITY: &str = "The server doesn't offer a secure enough connection";
/// Turned down by this app. No reason to think that the internet is gone.
pub(crate) const REFUSED: [&str; 3] = [crate::net::NOT_SECURE, BAD_CERTIFICATE, NO_SECURITY];

/// What went wrong with a request, in plain words where it is a common thing; otherwise the
/// error with its causes, which carry the useful part.
pub fn describe(error: &reqwest::Error) -> String {
    let mut cause = std::error::Error::source(error);
    while let Some(inner) = cause {
        let text = inner.to_string();
        if text.contains(crate::net::NOT_SECURE) {
            return crate::net::NOT_SECURE.to_string();
        }
        if text.contains("invalid peer certificate") {
            return BAD_CERTIFICATE.to_string();
        }
        if text.contains("received fatal alert: HandshakeFailure") || text.contains("received fatal alert: ProtocolVersion") || text.contains("peer is incompatible") {
            return NO_SECURITY.to_string();
        }
        if text.contains("dns error") || text.contains("failed to lookup address") {
            return NO_ADDRESS.to_string();
        }
        // (What this app's own tunnel says.)
        for (said, meant) in [("SOCKS error: host unreachable", NO_ADDRESS), ("SOCKS error: network unreachable", NO_WAY), ("SOCKS error: connection refused", "it refused the connection")] {
            if text == said {
                return meant.to_string();
            }
        }
        if let Some(io) = inner.downcast_ref::<std::io::Error>() {
            use std::io::ErrorKind::*;
            match io.kind() {
                ConnectionRefused => return "it refused the connection".to_string(),
                ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => return "the connection was cut off".to_string(),
                NetworkUnreachable | HostUnreachable | NetworkDown => return NO_WAY.to_string(),
                _ => {}
            }
        }
        cause = inner.source();
    }
    if error.is_timeout() {
        return "it didn't answer in time".to_string();
    }
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

pub async fn probe(client: &reqwest::Client, url: &str) -> Result<Probe, ProbeError> {
    // One byte, to learn whether ranges work without downloading anything. Identity encoding:
    // a compressed body's length isn't the file's.
    let mut response = crate::net::file(client, url)
        .header(RANGE, "bytes=0-0")
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(ProbeError::Network)?;
    // An empty file has no first byte to give: ask again for the whole (empty) thing.
    if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        response = crate::net::file(client, url).header(ACCEPT_ENCODING, "identity").send().await.map_err(ProbeError::Network)?;
    }
    let status = response.status();
    if !status.is_success() {
        return Err(ProbeError::Status(status));
    }
    let headers = response.headers();
    let final_url = signed_in(response.url(), url);
    // Told not to pack the file, some servers send it packed all the same (that is how they have
    // it). What is saved is what comes, so the name says so.
    let packed = match header(headers, "content-encoding").unwrap_or_default().to_ascii_lowercase().as_str() {
        "gzip" | "x-gzip" => ".gz",
        "br" => ".br",
        "zstd" => ".zst",
        _ => "",
    };
    let mut name = file_name(headers, &final_url);
    let lower = name.to_ascii_lowercase();
    if !packed.is_empty() && !lower.ends_with(packed) && !(packed == ".gz" && lower.ends_with(".tgz")) {
        name.push_str(packed);
    }
    let (total_bytes, splittable) = if status == StatusCode::PARTIAL_CONTENT {
        (content_range_total(headers), true)
    } else {
        (header(headers, CONTENT_LENGTH.as_str()).and_then(|v| v.parse().ok()), false)
    };
    Ok(Probe {
        html: header(headers, "content-type").is_some_and(|kind| kind.to_ascii_lowercase().contains("html")),
        file_name: name,
        validator: header(headers, ETAG.as_str()).or_else(|| header(headers, LAST_MODIFIED.as_str())),
        splittable: splittable && total_bytes.is_some_and(|total| total > 0),
        total_bytes,
        final_url,
    })
}

/// Where a request ended up, with the name and password of the link it began with: the address
/// comes back without them. Only on that same server.
fn signed_in(landed: &url::Url, asked: &str) -> String {
    let mut landed = landed.clone();
    if let Ok(asked) = url::Url::parse(asked) {
        if landed.username().is_empty() && landed.password().is_none() && landed.origin() == asked.origin() {
            let _ = landed.set_username(asked.username());
            let _ = landed.set_password(asked.password());
        }
    }
    landed.to_string()
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_string)
}

/// The total from "bytes 0-0/12345".
fn content_range_total(headers: &HeaderMap) -> Option<u64> {
    header(headers, CONTENT_RANGE.as_str())?.rsplit_once('/')?.1.trim().parse().ok()
}

fn file_name(headers: &HeaderMap, url: &str) -> String {
    // Many servers write names with accents as they are, though headers are meant to be plain.
    let given = headers.get(CONTENT_DISPOSITION).map(|v| match std::str::from_utf8(v.as_bytes()) {
        Ok(text) => text.to_string(),
        Err(_) => v.as_bytes().iter().map(|b| *b as char).collect(),
    });
    let named = given.and_then(|v| disposition_file_name(&v));
    let from_url = || {
        let parsed = url::Url::parse(url).ok()?;
        let last = parsed.path_segments()?.filter(|s| !s.is_empty()).next_back()?.to_string();
        let name = percent_decode_str(&last).decode_utf8_lossy().into_owned();
        Some(as_picture(name, &header(headers, "content-type").unwrap_or_default()))
    };
    sanitize_file_name(&named.or_else(from_url).unwrap_or_default())
}

/// Sites that turn a picture into another kind leave the old ending in its address.
fn as_picture(name: String, kind: &str) -> String {
    const KINDS: [(&str, &str); 5] = [("image/jpeg", "jpg"), ("image/png", "png"), ("image/webp", "webp"), ("image/gif", "gif"), ("image/heic", "heic")];
    let kind = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let ending = |name: &str| name.rsplit_once('.').map(|(stem, ext)| (stem.to_string(), ext.to_ascii_lowercase().replace("jpeg", "jpg")));
    match (KINDS.iter().find(|(k, _)| *k == kind), ending(&name)) {
        (Some((_, right)), Some((stem, ext))) if ext != *right && KINDS.iter().any(|(_, e)| *e == ext) => format!("{stem}.{right}"),
        _ => name,
    }
}

/// The file name in a Content-Disposition header: `filename*=UTF-8''…` wins over `filename=`.
pub fn disposition_file_name(value: &str) -> Option<String> {
    let mut plain = None;
    // Split on the semicolons between parameters, not the ones inside a quoted name.
    let mut parts = Vec::new();
    let (mut start, mut quoted, mut escaped) = (0, false, false);
    for (at, c) in value.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&value[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&value[start..]);
    for part in parts.into_iter().map(str::trim) {
        let Some((key, raw)) = part.split_once('=') else { continue };
        let raw = raw.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let raw = raw.trim_matches('"');
                let encoded = raw.splitn(3, '\'').nth(2).unwrap_or(raw);
                let decoded = percent_decode_str(encoded).decode_utf8_lossy().into_owned();
                // Not UTF-8 after all: the plain name, if there is one, is the better guess.
                if !decoded.is_empty() && !decoded.contains('\u{FFFD}') {
                    return Some(decoded);
                }
            }
            "filename" => {
                let inner = raw.strip_prefix('"').map_or(raw, |r| r.strip_suffix('"').unwrap_or(r));
                plain = Some(inner.replace("\\\"", "\""));
            }
            _ => {}
        }
    }
    plain.filter(|name| !name.is_empty())
}

/// What to call something someone posted: who it is from, then what they called it. Either may
/// be missing; with neither it is empty. Both are other people's words, so they are kept short
/// and to what reads well in a file name ([`sanitize_file_name`] still has the last say).
pub fn post_name(who: &str, title: &str) -> String {
    // (Some sites give names as they are written inside a page: "A &amp; B".)
    let who = short(crate::social::unescape(who).trim_start_matches('@'), 40, 60);
    let title = short(&crate::social::unescape(title), 90, 120);
    // "Artist - Song" on Artist's own channel already begins with the name.
    let begins = title.to_lowercase().strip_prefix(&who.to_lowercase()).is_some_and(|rest| rest.is_empty() || rest.trim_start().starts_with(['-', '–', '—']));
    match (who.is_empty(), title.is_empty()) {
        (false, false) if !begins => format!("{who} - {title}"),
        (false, true) => who,
        _ => title,
    }
}

/// `text` on one line, without links or signs a file name can't have, cut between words.
fn short(text: &str, chars: usize, bytes: usize) -> String {
    // Of a long text the first line is mostly its title.
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).filter(|l| l.chars().count() >= 12).unwrap_or(text);
    let mut out = String::new();
    for word in line.split_whitespace().filter(|w| !w.starts_with("https://") && !w.starts_with("http://")) {
        let word: String = word
            .trim_end_matches(':')
            .chars()
            .filter(|c| !hidden(*c) && !"\"?*<>".contains(*c))
            .map(|c| if "/\\|:".contains(c) { '-' } else { c })
            .collect();
        if word.is_empty() {
            continue;
        }
        let space = usize::from(!out.is_empty());
        if out.chars().count() + space + word.chars().count() > chars || out.len() + space + word.len() > bytes {
            if out.is_empty() {
                // One endless word, or writing without spaces.
                out = word.chars().take(chars).scan(0, |sum, c| { *sum += c.len_utf8(); (*sum <= bytes).then_some(c) }).collect();
            }
            break;
        }
        if space == 1 {
            out.push(' ');
        }
        out.push_str(&word);
    }
    out.trim_matches(|c: char| c == '.' || c == '-' || c.is_whitespace()).to_string()
}

/// Control and direction-changing characters, and those that don't show.
fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// A name safe to create on any OS: no path separators, no reserved characters, never empty.
pub fn sanitize_file_name(name: &str) -> String {
    // Control and direction-changing characters go too: the second kind can make
    // an .exe read as a harmless .pdf.
    let cleaned: String = name.chars().map(|c| if hidden(c) || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if cleaned.is_empty() {
        return "download".to_string();
    }
    // Leave room under the usual 255-byte limit for " (12)" and the part-file suffix,
    // shortening the name rather than cutting off its extension.
    let (stem, extension) = match cleaned.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < cleaned.len() && cleaned.len() - dot <= 16 && cleaned[dot + 1..].chars().all(char::is_alphanumeric) => cleaned.split_at(dot),
        _ => (cleaned, ""),
    };
    let mut end = stem.len().min(200 - extension.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = stem[..end].trim_end_matches(['.', ' ']);
    format!("{}{stem}{extension}", if reserved(stem) || stem.is_empty() { "_" } else { "" })
}

/// Whether Windows keeps this name for a device, whatever the extension.
pub(crate) fn reserved(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (device.chars().count() == 4 && (device.starts_with("COM") || device.starts_with("LPT")) && device.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_links_password_stays_on_its_server() {
        let landed = |to: &str| signed_in(&url::Url::parse(to).unwrap(), "https://me:p%40ss@a.example/x");
        assert_eq!(landed("https://a.example/y"), "https://me:p%40ss@a.example/y");
        assert_eq!(landed("https://b.example/y"), "https://b.example/y");
        assert_eq!(landed("http://a.example/y"), "http://a.example/y");
    }

    #[test]
    fn reads_content_disposition() {
        assert_eq!(disposition_file_name("attachment; filename=\"a b.zip\"").as_deref(), Some("a b.zip"));
        assert_eq!(disposition_file_name("attachment; filename=plain.bin").as_deref(), Some("plain.bin"));
        assert_eq!(
            disposition_file_name("attachment; filename=\"fallback.txt\"; filename*=UTF-8''na%C3%AFve%20file.txt").as_deref(),
            Some("naïve file.txt")
        );
        assert_eq!(disposition_file_name("inline"), None);
        for (name, kind, right) in [("a.png", "image/jpeg", "a.jpg"), ("a.JPEG", "image/jpeg", "a.JPEG"), ("a.bin", "image/png", "a.bin"), ("a.webp", "text/html", "a.webp")] {
            assert_eq!(as_picture(name.into(), kind), right);
        }
    }

    #[test]
    fn posts_are_named_by_who_and_what() {
        assert_eq!(post_name("@nasa", "Liftoff!\n\nMore words"), "nasa - Liftoff! More words");
        assert_eq!(post_name("nasa", "Look: https://t.co/abc \"what\" a/b?"), "nasa - Look what a-b");
        assert_eq!(post_name("Rick Astley", "Rick Astley - Never Gonna"), "Rick Astley - Never Gonna");
        assert_eq!(post_name("Ann", "Ann sings"), "Ann - Ann sings");
        assert_eq!(post_name("Life &amp; Blog", "It&#39;s"), "Life & Blog - It's");
        assert_eq!((post_name("a", ""), post_name("", "b"), post_name("", " ")), ("a".into(), "b".into(), "".into()));
        assert_eq!(post_name("me", "The first line is the title\nand the rest is not"), "me - The first line is the title");
        // Long, without spaces, or meant to lead out of the folder or to hide what it is.
        assert!(post_name("x", &"word ".repeat(100)).ends_with("word"));
        assert!(post_name("猫".repeat(99).as_str(), &"猫".repeat(999)).len() <= 190);
        assert_eq!(sanitize_file_name(&format!("{}.mp4", post_name("../../etc", "..\\pass\u{202E}wd"))), "etc - passwd.mp4");
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(sanitize_file_name("con.txt"), "_con.txt");
        assert_eq!(sanitize_file_name("COM1"), "_COM1");
        assert_eq!(sanitize_file_name("lpt².log"), "_lpt².log");
        assert_eq!(sanitize_file_name("a title. . "), "a title");
        assert_eq!(sanitize_file_name(&format!("{}.zip", "a".repeat(300))), format!("{}.zip", "a".repeat(196)));
        assert_eq!(disposition_file_name("attachment; filename=\"Q3; final.pdf\""), Some("Q3; final.pdf".to_string()));
        assert_eq!(sanitize_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_file_name("a:b*c?.txt"), "a_b_c_.txt");
        assert_eq!(sanitize_file_name("  ..  "), "download");
        assert_eq!(sanitize_file_name(""), "download");
        assert!(sanitize_file_name(&"é".repeat(400)).len() <= 200);
    }

    #[test]
    fn falls_back_to_the_url() {
        let headers = HeaderMap::new();
        assert_eq!(file_name(&headers, "https://example.com/files/My%20File.iso?x=1"), "My File.iso");
        assert_eq!(file_name(&headers, "https://example.com/"), "download");
    }

    #[tokio::test]
    async fn common_failures_are_said_plainly() {
        let client = reqwest::Client::new();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let refused = client.get(format!("http://{closed}/a.zip")).send().await.unwrap_err();
        assert_eq!(describe(&refused), "it refused the connection");
        let unknown = client.get("http://no-such-host.invalid/a.zip").send().await.unwrap_err();
        assert_eq!(describe(&unknown), "there is no such address, or no internet connection");
    }
}

//! Telling a downloadable link from anything else on the clipboard, and naming it before the
//! engine has looked. Quick and offline: the engine checks properly when it starts.

use crate::model::Kind;

/// The first link in `text` (a share often comes as "Look at this https://…").
pub fn find(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.starts_with("magnet:?") {
        return Some(text.split_whitespace().next().unwrap_or(text));
    }
    // A link in brackets or quotes: "(https://…)".
    text.split_whitespace()
        .map(|w| w.trim_start_matches(['(', '"', '\'', '<']))
        .find(|w| {
            w.starts_with("https://") || w.starts_with("http://") || w.starts_with("magnet:?")
                // A .torrent file the user opened or picked (the engine reads only those).
                || w.starts_with("file://") && w.to_ascii_lowercase().ends_with(".torrent")
        })
        .map(trim_link)
}

/// What was typed or pasted, as the link to use: the link inside a sentence ("get this
/// https://…/a.zip. please"), or a bare web address with https:// put in front
/// ("youtube.com/watch?v=…", "www.example.com/a.zip"). Anything else comes back as it is.
pub fn normalize(text: &str) -> String {
    let t = text.trim();
    if let Some(found) = find(t) {
        return found.to_owned();
    }
    if t.is_empty() || t.contains(char::is_whitespace) || t.contains("://") || t.contains(':') && !t.contains('/') {
        return t.to_owned();
    }
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let tld = host.rsplit('.').next().unwrap_or("");
    let looks_like_web = host.contains('.')
        && !host.starts_with('.')
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if looks_like_web {
        format!("https://{t}")
    } else {
        t.to_owned()
    }
}

/// Social sites the engine has no reader for, by name: their posts are web pages, and saving
/// the page is not what anyone sharing a post wants.
pub fn unsupported_site(url: &str) -> Option<&'static str> {
    let host = crate::brand::host(url).trim_start_matches("www.").trim_start_matches("m.");
    let is = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    [
        ("threads.net", "Threads"),
        ("threads.com", "Threads"),
        ("bsky.app", "Bluesky"),
        ("tumblr.com", "Tumblr"),
        ("linkedin.com", "LinkedIn"),
        ("snapchat.com", "Snapchat"),
        ("t.me", "Telegram"),
        ("discord.com", "Discord"),
        ("discord.gg", "Discord"),
        ("whatsapp.com", "WhatsApp"),
        ("wa.me", "WhatsApp"),
        ("quora.com", "Quora"),
    ]
    .into_iter()
    .find(|(d, _)| is(d))
    .map(|(_, name)| name)
}

/// Whether text looks like it was meant as a link at all (for what the sheet says about it).
pub fn looks_like_link(text: &str) -> bool {
    let t = text.trim();
    t.contains("://") || t.starts_with("magnet:") || (!t.contains(char::is_whitespace) && t.contains('.'))
}

/// Drops what a sentence put after a link: a full stop, a comma, quotes, and a closing bracket
/// that has no opening one inside the link (".../wiki/Alien_(film)" keeps its own).
fn trim_link(w: &str) -> &str {
    let mut w = w.trim_end_matches(['.', ',', '"', '\'']);
    while w.ends_with(')') && w.matches(')').count() > w.matches('(').count() {
        w = w[..w.len() - 1].trim_end_matches(['.', ',', '"', '\'']);
    }
    w
}

/// Every link in `text`, each once, in order (several pasted at once).
pub fn find_all(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for w in text.split_whitespace() {
        if let Some(u) = find(w) {
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    out
}

/// What kind of link this is, if BandwidthGoblin can download it.
pub fn kind(url: &str) -> Option<Kind> {
    let url = url.trim();
    if url.starts_with("magnet:?") && url.contains("xt=urn:bt") {
        return Some(Kind::Torrent);
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = crate::brand::host(url);
    if host.is_empty() || !host.contains('.') || rest.contains(' ') {
        return None;
    }
    Some(match crate::brand::of(url) {
        Some(crate::brand::Brand::Torrent) => Kind::Torrent,
        Some(crate::brand::Brand::YouTube) => Kind::YouTube,
        Some(crate::brand::Brand::Instagram) => Kind::Social(if url.contains("/reel") {
            "Instagram reel"
        } else {
            "Instagram"
        }),
        Some(crate::brand::Brand::Facebook) => Kind::Social("Facebook"),
        Some(crate::brand::Brand::X) => Kind::Social("X"),
        Some(crate::brand::Brand::TikTok) => Kind::Social("TikTok"),
        Some(crate::brand::Brand::Reddit) => Kind::Social("Reddit"),
        Some(crate::brand::Brand::Pinterest) => Kind::Social("Pinterest"),
        None => Kind::Direct,
    })
}

/// A name to show until the engine knows the real one: the file name for a direct link,
/// otherwise the site.
/// The name of a file the user opened or picked (a file:// link), as its own app named it.
pub fn file_name(url: &str) -> Option<String> {
    let path = url.strip_prefix("file://")?;
    path.rsplit('/').next().filter(|n| !n.is_empty()).map(decode)
}

pub fn guess_name(url: &str) -> String {
    // An opened .torrent file: its name, without the ending.
    if let Some(name) = file_name(url) {
        let stem = name.strip_suffix(".torrent").or_else(|| name.strip_suffix(".TORRENT")).unwrap_or(&name);
        return stem.to_owned();
    }
    if let Some(dn) = url.split(['?', '&']).find_map(|p| p.strip_prefix("dn=")) {
        return decode(dn).replace('+', " ");
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next().unwrap_or("");
    if last.contains('.') && !last.ends_with(".html") && !path.ends_with(crate::brand::host(url)) {
        return decode(last);
    }
    format!("A link from {}", crate::brand::host(url))
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // On bytes: a "%" before a Chinese or Arabic letter must not cut that letter in two.
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Undoes percent-encoding (%2F → /), on bytes; a % not followed by two hex digits stays.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_what_people_type() {
        assert_eq!(normalize("  get this https://proof.ovh.net/files/1Mb.dat. please"), "https://proof.ovh.net/files/1Mb.dat");
        assert_eq!(normalize("www.google.com"), "https://www.google.com");
        assert_eq!(normalize("youtube.com/watch?v=aqz-KE-bpKQ"), "https://youtube.com/watch?v=aqz-KE-bpKQ");
        assert_eq!(normalize("youtu.be/aqz-KE-bpKQ"), "https://youtu.be/aqz-KE-bpKQ");
        assert_eq!(normalize("hello world"), "hello world");
        assert_eq!(normalize("javascript:alert(1)"), "javascript:alert(1)");
        assert_eq!(normalize("1.5"), "1.5");
        assert!(!looks_like_link("hello world"));
        assert_eq!(unsupported_site("https://www.threads.net/@nasa/post/x"), Some("Threads"));
        assert_eq!(unsupported_site("https://bsky.app/profile/nasa.gov"), Some("Bluesky"));
        assert_eq!(unsupported_site("https://nasa.tumblr.com/post/1"), Some("Tumblr"));
        assert_eq!(unsupported_site("https://www.youtube.com/watch?v=x"), None);
        assert!(looks_like_link("ftp://a.b/c"));
    }

    #[test]
    fn finds_links_people_copy() {
        assert_eq!(
            find("look https://youtu.be/abc."),
            Some("https://youtu.be/abc")
        );
        assert_eq!(find("hello there"), None);
        assert_eq!(
            kind("https://www.youtube.com/watch?v=x"),
            Some(Kind::YouTube)
        );
        assert_eq!(
            kind("magnet:?xt=urn:btih:abc&dn=Sintel"),
            Some(Kind::Torrent)
        );
        assert_eq!(
            kind("https://cdn.kernel.org/pub/linux.tar.xz"),
            Some(Kind::Direct)
        );
        assert_eq!(kind("not a link"), None);
        assert_eq!(kind("https://localhost/x"), None);
        assert_eq!(
            guess_name("https://cdn.kernel.org/pub/linux-6.9.tar.xz"),
            "linux-6.9.tar.xz"
        );
        assert_eq!(
            guess_name("magnet:?xt=urn:btih:abc&dn=Big%20Buck+Bunny"),
            "Big Buck Bunny"
        );
    }
}

#[cfg(test)]
mod decode_tests {
    #[test]
    fn percent_before_a_non_latin_letter_does_not_crash() {
        assert_eq!(super::decode("100%中.zip"), "100%中.zip");
        assert_eq!(super::decode("50%e文件.mp4"), "50%e文件.mp4");
        assert_eq!(super::decode("a%41"), "aA");
        assert_eq!(super::decode("%E4%B8%AD.zip"), "中.zip");
    }

    #[test]
    fn keeps_brackets_that_belong_to_the_link() {
        assert_eq!(super::find("see https://en.wikipedia.org/wiki/Alien_(film)."), Some("https://en.wikipedia.org/wiki/Alien_(film)"));
        assert_eq!(super::find("look (https://a.com/x), ok"), Some("https://a.com/x"));
    }

    #[test]
    fn finds_every_link_once() {
        let t = "a https://x.com/1 b https://x.com/2, https://x.com/1\nmagnet:?xt=urn:btih:abc";
        assert_eq!(super::find_all(t), ["https://x.com/1", "https://x.com/2", "magnet:?xt=urn:btih:abc"]);
    }

    #[test]
    fn opened_torrent_files_are_links() {
        assert_eq!(super::find("file:///data/user/0/x/cache/opened/sintel.torrent"), Some("file:///data/user/0/x/cache/opened/sintel.torrent"));
        assert_eq!(super::find("file:///sdcard/notes.txt"), None);
    }

    #[test]
    fn percent_decoding() {
        // A link the extension sends, ending in an escaped "/".
        assert_eq!(super::percent_decode("https%3A%2F%2Fexample.com%2F"), "https://example.com/");
        assert_eq!(super::percent_decode("a%2"), "a%2");
        assert_eq!(super::percent_decode("%+5x"), "%+5x");
        assert_eq!(super::percent_decode("%E0%A4%AB"), "फ");
    }
}

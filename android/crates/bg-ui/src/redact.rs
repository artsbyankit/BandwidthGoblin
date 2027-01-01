//! Takes private details out of a log line before the debug app writes it down: the values in a
//! link's query (signatures, tokens, session ids) except a few that only say which video, a
//! link's #part and user:password@, and the value after words like cookie, token or password.
//! What stays is enough to follow a link's path: the site, the page, the step, the answer.

/// Query keys whose values are kept: they name the video or the format, nothing about a person.
const KEEP: [&str; 7] = ["v", "id", "list", "t", "itag", "mime", "dur"];
/// Words whose value is never written down (a cookie, a token...).
const SECRET: [&str; 9] = ["cookie", "authorization", "token", "password", "passwd", "secret", "session", "sig", "signature"];

pub fn redact(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = find_url(rest) {
        out.push_str(&secrets(&rest[..at]));
        let end = rest[at..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | ',')).map_or(rest.len(), |n| at + n);
        out.push_str(&url(&rest[at..end]));
        rest = &rest[end..];
    }
    out.push_str(&secrets(rest));
    out
}

fn find_url(s: &str) -> Option<usize> {
    let lower = s.to_ascii_lowercase();
    ["https://", "http://", "magnet:?"].iter().filter_map(|p| lower.find(p)).min()
}

fn url(u: &str) -> String {
    let u = u.split('#').next().unwrap_or(u);
    let (base, query) = match u.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (u, None),
    };
    // user:password@host → host
    let base = match base.split_once("://") {
        Some((scheme, after)) => {
            let (host, path) = after.split_once('/').map_or((after, ""), |(h, p)| (h, p));
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            if path.is_empty() && !after.contains('/') { format!("{scheme}://{host}") } else { format!("{scheme}://{host}/{path}") }
        }
        None => base.to_owned(),
    };
    let Some(query) = query else { return base };
    let magnet = base.eq_ignore_ascii_case("magnet:");
    let parts: Vec<String> = query
        .split('&')
        .map(|kv| match kv.split_once('=') {
            // A magnet's xt (which torrent) and dn (its name) are what it is; trackers stay hidden.
            Some((k, v)) if KEEP.contains(&k) || (magnet && (k == "xt" || k == "dn")) => format!("{k}={v}"),
            Some((k, _)) => format!("{k}=…"),
            None => kv.to_owned(),
        })
        .collect();
    format!("{base}?{}", parts.join("&"))
}

fn secrets(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let hit = SECRET.iter().find(|w| lower[i..].starts_with(*w) && (i == 0 || !lower.as_bytes()[i - 1].is_ascii_alphanumeric()));
        if let Some(word) = hit {
            let after = i + word.len();
            // The word, then (maybe a few more letters, spaces and) ':' or '=', then the value.
            let tail = &s[after..];
            let sep = tail.char_indices().take(16).find(|(_, c)| *c == ':' || *c == '=').map(|(n, _)| n);
            if let Some(n) = sep.filter(|n| tail[..*n].chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ')) {
                let value_start = after + n + 1;
                let skip_space = s[value_start..].len() - s[value_start..].trim_start().len();
                let v = value_start + skip_space;
                let end = s[v..].find(|c: char| c.is_whitespace() || c == ';' || c == '&' || c == ',').map_or(s.len(), |e| v + e);
                out.push_str(&s[i..v]);
                out.push('…');
                i = end;
                continue;
            }
        }
        let c = s[i..].chars().next().unwrap_or(' ');
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn query_values_go_except_the_video() {
        assert_eq!(redact("got https://www.youtube.com/watch?v=abc123&si=SECRET#t=3"), "got https://www.youtube.com/watch?v=abc123&si=…");
        assert_eq!(redact("cdn https://v16.tiktokcdn.com/x/y.mp4?expire=1&signature=AbC&tk=tt"), "cdn https://v16.tiktokcdn.com/x/y.mp4?expire=…&signature=…&tk=…");
        assert_eq!(redact("https://user:pw@example.com/a"), "https://example.com/a");
        assert_eq!(redact("plain https://www.tiktok.com/@i/video/123 200"), "plain https://www.tiktok.com/@i/video/123 200");
    }

    #[test]
    fn secrets_after_words_go() {
        assert_eq!(redact("Cookie: sid=1; x=2"), "Cookie: …; x=2");
        assert_eq!(redact("token=abc next"), "token=… next");
        assert_eq!(redact("session id: 99"), "session id: …");
        // Not inside other words.
        assert_eq!(redact("designature: x"), "designature: x");
    }

    #[test]
    fn magnets_keep_what_they_are() {
        assert_eq!(redact("magnet:?xt=urn:btih:08ad&dn=Sintel&tr=udp%3A%2F%2Fx"), "magnet:?xt=urn:btih:08ad&dn=Sintel&tr=…");
    }

    #[test]
    fn text_without_links_stays() {
        assert_eq!(redact("Downloading 3 of 10 · mobile"), "Downloading 3 of 10 · mobile");
        assert_eq!(redact("é ✨ ünïcode"), "é ✨ ünïcode");
    }
}

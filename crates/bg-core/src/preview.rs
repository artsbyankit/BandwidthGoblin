//! What a link leads to, shown before it is downloaded: a file's name and size, or a page's
//! title, site and picture. YouTube is asked through its public oEmbed address; any other page is
//! read for the tags it carries for link previews. (After the Android app's own `preview.rs`.)

use futures_util::StreamExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How far the look at a link has got.
#[derive(Debug, Clone)]
pub enum Preview {
    Looking,
    /// There is nothing to show: no answer, a private address, or a link better left alone.
    Nothing,
    Found(Arc<Found>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// A file's name, or a page's title.
    pub title: String,
    /// The channel or the site.
    pub from: Option<String>,
    /// A file's size, when the server says it.
    pub size: Option<u64>,
    /// A web page that names no video, on a site the app has no reader for: downloading it saves
    /// the page itself, or says that the site can't be read.
    pub page: bool,
    pub picture: Option<Picture>,
}

/// A small picture: four bytes a dot (red, green, blue, opacity).
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

/// Looks at `link` through `network`; what that uses is added to `spent`.
pub(crate) async fn look(network: Option<&crate::net::Network>, link: &str, spent: &AtomicU64) -> Option<Found> {
    let url = url::Url::parse(link).ok()?;
    if !may_look(&url) {
        return None;
    }
    let client = crate::net::preview_client(network).ok()?;
    tokio::time::timeout(Duration::from_secs(12), look_at(&client, link, &url, spent)).await.ok()?
}

/// How long one network is given before the next one is asked too.
const NEXT_AFTER: Duration = Duration::from_secs(3);

/// The first of these looks that finds something. Each starts once the one before it has found
/// nothing, or has kept everyone waiting.
pub(crate) async fn first_found<F: std::future::Future<Output = Option<Found>>>(looks: impl Iterator<Item = F>) -> Option<Found> {
    let mut looks = looks.fuse();
    let mut running = futures_util::stream::FuturesUnordered::new();
    running.push(looks.next()?);
    let mut more = true;
    loop {
        let next = tokio::select! {
            done = running.next() => match done {
                Some(Some(found)) => return Some(found),
                Some(None) => looks.next(),
                None => return None,
            },
            _ = tokio::time::sleep(NEXT_AFTER), if more => looks.next(),
        };
        match next {
            Some(look) => running.push(look),
            None => more = false,
        }
    }
}

/// Not on the user's own network, not with a name and password in it, and not one that opening
/// can use up: a sign-in, reset or unsubscribe link, or one with a token in it.
fn may_look(url: &url::Url) -> bool {
    const WORDS: [&str; 12] = ["token", "code", "key", "sig", "auth", "otp", "session", "ticket", "nonce", "hash", "magic", "reset"];
    const PATHS: [&str; 9] = ["login", "signin", "sign-in", "reset", "verify", "confirm", "unsubscribe", "activate", "magic"];
    let path = url.path().to_ascii_lowercase();
    matches!(url.scheme(), "http" | "https")
        && !crate::net::inside(url)
        && url.username().is_empty()
        && url.password().is_none()
        && !PATHS.iter().any(|word| path.contains(word))
        && !url.query_pairs().any(|(name, _)| WORDS.iter().any(|word| name.to_ascii_lowercase().contains(word)))
}

async fn look_at(client: &reqwest::Client, link: &str, url: &url::Url, spent: &AtomicU64) -> Option<Found> {
    let video = crate::youtube::video_id(link);
    // Only the video or playlist goes to YouTube, not the rest of the link.
    let asked = match (&video, crate::youtube::playlist_id(link)) {
        (Some(id), _) => Some(format!("https://www.youtube.com/watch?v={id}")),
        (None, Some(id)) => Some(format!("https://www.youtube.com/playlist?list={id}")),
        _ => None,
    };
    if let Some(asked) = asked {
        let api = url::Url::parse_with_params("https://www.youtube.com/oembed", [("format", "json"), ("url", &asked)]).ok()?;
        let answer: serde_json::Value = serde_json::from_slice(&read(client, api.as_str(), 256 << 10, true, spent).await?).ok()?;
        let thumbnail = match video {
            // (This size has no black bars.)
            Some(id) => Some(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")),
            None => answer["thumbnail_url"].as_str().filter(|p| p.starts_with("https://")).map(str::to_owned),
        };
        return Some(Found {
            title: line(answer["title"].as_str()?)?,
            from: answer["author_name"].as_str().and_then(line),
            size: None,
            page: false,
            picture: picture(client, thumbnail, spent).await,
        });
    }
    let seen = crate::probe::probe(client, link).await.ok()?;
    // What a torrent file brings is of interest, not the size of the little file itself.
    if !seen.html && crate::engine::torrent_link(link) {
        let (title, size) = crate::trackers::name_and_size(&read(client, link, 8 << 20, true, spent).await?)?;
        return Some(Found { title: line(&title)?, from: url.host_str().map(str::to_owned), size: Some(size), page: false, picture: None });
    }
    if !seen.html {
        return Some(Found { title: line(&seen.file_name)?, from: url.host_str().map(str::to_owned), size: seen.total_bytes, page: false, picture: None });
    }
    // The tags are in the page's head: no more of it is read than that takes.
    let page = read(client, link, 512 << 10, false, spent).await?;
    let page = String::from_utf8_lossy(&page);
    let title = tag(&page, "og:title").or_else(|| tag(&page, "twitter:title"))?;
    let shown = tag(&page, "og:image").or_else(|| tag(&page, "twitter:image"));
    // (Its own place, after any redirects: a picture's address can be relative to that.)
    let shown = shown.and_then(|p| url::Url::parse(&seen.final_url).ok()?.join(&p).ok()).filter(|p| p.scheme() == "https" && !crate::net::inside(p));
    let plain = crate::social::site(link).is_none() && !crate::hls::reads(link) && crate::social::page_files(&page, &seen.final_url).is_empty();
    Some(Found { title, page: plain, from: tag(&page, "og:site_name").or_else(|| url.host_str().map(str::to_owned)), size: None, picture: picture(client, shown.map(String::from), spent).await })
}

/// Reads up to `most` bytes; `None` for an error, or for more than that when `whole` is wanted.
async fn read(client: &reqwest::Client, link: &str, most: usize, whole: bool, spent: &AtomicU64) -> Option<Vec<u8>> {
    let reply = client.get(link).send().await.ok()?.error_for_status().ok()?;
    let mut body = reply.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.ok()?;
        spent.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        out.extend_from_slice(&chunk);
        if out.len() > most {
            if whole {
                return None;
            }
            out.truncate(most);
            break;
        }
    }
    Some(out)
}

/// One line of text to show, not longer than anyone would read; `None` if nothing readable is left.
fn line(text: &str) -> Option<String> {
    let text: String = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(200).collect();
    (!text.is_empty() && !text.contains('\u{fffd}')).then_some(text)
}

/// The `content` of the page's `<meta>` tag called `name`.
fn tag(page: &str, name: &str) -> Option<String> {
    let lower = page.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta") {
        let start = from + at;
        let end = start + lower[start..].find('>')?;
        let (tag, small) = (&page[start..end], &lower[start..end]);
        if [format!("=\"{name}\""), format!("='{name}'")].iter().any(|n| small.contains(n.as_str())) {
            let value = small.find("content=").map(|at| &tag[at + 8..]).and_then(|rest| {
                let quote = rest.chars().next().filter(|q| matches!(q, '"' | '\''))?;
                rest[1..].split_once(quote).map(|(value, _)| value)
            });
            if let Some(value) = value.and_then(|v| line(&crate::social::unescape(v))) {
                return Some(value);
            }
        }
        from = end;
    }
    None
}

/// Fetches a picture and makes it small.
async fn picture(client: &reqwest::Client, link: Option<String>, spent: &AtomicU64) -> Option<Picture> {
    let bytes = read(client, &link?, 8 << 20, true, spent).await?;
    tokio::task::spawn_blocking(move || shrink(&bytes)).await.ok()?
}

fn shrink(bytes: &[u8]) -> Option<Picture> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    // A small file can claim to be a huge picture.
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(4096), Some(4096), Some(64 << 20));
    reader.limits(limits);
    let small = reader.decode().ok()?.thumbnail(480, 480).to_rgba8();
    let (width, height) = (small.width() as usize, small.height() as usize);
    Some(Picture { rgba: small.into_raw(), width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tags_pages_carry_for_previews() {
        let page = r#"<head><meta name="x"><META property="og:title" content="A &amp; B&#39;s
            day"><meta content='/pic.jpg?a=1' property='og:image'><meta property="og:site_name" content="">"#;
        assert_eq!(tag(page, "og:title").as_deref(), Some("A & B's day"));
        assert_eq!(tag(page, "og:image").as_deref(), Some("/pic.jpg?a=1"));
        assert_eq!(tag(page, "og:site_name"), None);
        // Cut off in the middle, and letters of several bytes.
        assert_eq!(tag("<meta property=\"og:title\" content=\"日本", "og:title"), None);
        assert_eq!(tag("<meta property=\"og:title\" content=\"日本\">", "og:title").as_deref(), Some("日本"));
    }

    #[test]
    fn links_better_left_alone_are_not_opened() {
        for link in ["https://a.com/auth?token=1", "https://a.com/unsubscribe/1", "https://a.com/p?reset_code=9", "https://me:secret@a.com/f.zip", "http://192.168.1.1/x", "http://localhost./x", "http://router/", "http://[::1]/", "http://100.64.0.1/", "ftp://a.com/x", "magnet:?xt=urn:btih:abc"] {
            assert!(!may_look(&url::Url::parse(link).unwrap()), "{link}");
        }
        for link in ["https://vimeo.com/76979871", "https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=3", "https://a.com/ubuntu.iso"] {
            assert!(may_look(&url::Url::parse(link).unwrap()), "{link}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_network_that_does_not_answer_is_not_the_end_of_it() {
        let found = |title: &str| Some(Found { title: title.into(), from: None, size: None, page: false, picture: None });
        let look = |secs: u64, answer: Option<Found>| async move {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            answer
        };
        let begun = tokio::time::Instant::now();
        assert_eq!(first_found([look(12, None), look(1, found("b"))].into_iter()).await, found("b"));
        assert_eq!(begun.elapsed().as_secs(), 4);
        // One that says at once that there is nothing holds nobody up; a slow answer still counts.
        assert_eq!(first_found([look(0, None), look(9, found("b")), look(12, None)].into_iter()).await, found("b"));
        assert_eq!(first_found([look(1, None), look(12, None)].into_iter()).await, None);
        assert_eq!(first_found(std::iter::empty::<std::future::Ready<Option<Found>>>()).await, None);
    }

    #[test]
    fn a_picture_is_made_small() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(960, 540, image::Rgba([1, 2, 3, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let small = shrink(&png).unwrap();
        assert_eq!((small.width, small.height, &small.rgba[..4]), (480, 270, &[1u8, 2, 3, 255][..]));
        assert!(shrink(b"not a picture").is_none());
    }
}

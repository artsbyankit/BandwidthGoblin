//! Reads a YouTube link: the video's title and the addresses of its video and audio streams.
//!
//! The method follows yt-dlp's YouTube extractor (<https://github.com/yt-dlp/yt-dlp>, Unlicense):
//! ask YouTube's own player service the way one of its apps does, with a client whose answers
//! carry plain addresses, so nothing has to be deciphered. No other program is run.
//! YouTube changes this service now and then; the client's details are kept together in
//! `CLIENT` so that an update is a change in one place.

use serde_json::{json, Value};
use std::time::Duration;

/// The app YouTube is asked as. From yt-dlp's client table (`visionos`).
struct Client {
    name: &'static str,
    version: &'static str,
    /// The number YouTube knows the client by.
    id: &'static str,
    user_agent: &'static str,
    make: &'static str,
    model: &'static str,
    os: &'static str,
    os_version: &'static str,
}

const CLIENT: Client = Client {
    name: "VISIONOS",
    version: "1.02",
    id: "101",
    user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
    make: "Apple",
    model: "RealityDevice17,1",
    os: "visionOS",
    os_version: "26.5.23O471",
};

const PATIENCE: Duration = Duration::from_secs(20);

/// The file a video's sound is saved as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoundFormat {
    /// The sound exactly as the site has it: nothing is lost, and the file is the smallest.
    #[default]
    M4a,
    /// Encoded again at 320 kbit/s, the most MP3 allows.
    Mp3,
    /// Decoded and not packed again: nothing more is lost, about 10 MB a minute.
    Wav,
}

impl SoundFormat {
    pub fn ext(self) -> &'static str {
        match self {
            SoundFormat::M4a => "m4a",
            SoundFormat::Mp3 => "mp3",
            SoundFormat::Wav => "wav",
        }
    }
}

/// What the user wants of a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VideoPrefs {
    /// No taller than this, in lines (1080, 720…); `None` is the best there is.
    pub max_height: Option<u32>,
    /// AV1 where offered: smaller files and the only way above 1080p, but older players
    /// can't show it. Off: H.264, which plays everywhere.
    pub av1: bool,
    /// Subtitles built into the video file, where the video has any.
    #[serde(default = "yes")]
    pub subtitles: bool,
    /// Only the sound, as an M4A file (AAC, as YouTube made it: nothing is re-encoded).
    #[serde(default)]
    pub audio_only: bool,
    /// With `audio_only`: the kind of file to make.
    #[serde(default)]
    pub sound: SoundFormat,
}

fn yes() -> bool {
    true
}

impl Default for VideoPrefs {
    fn default() -> Self {
        Self { max_height: None, av1: false, subtitles: true, audio_only: false, sound: SoundFormat::M4a }
    }
}

/// One subtitle track on offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    /// Where its lines can be fetched (YouTube's "json3" form).
    pub url: String,
    /// Its language, as YouTube writes it ("en", "pt-BR").
    pub lang: String,
    /// What a player should call it ("English", "German (auto-generated)").
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Stream {
    pub itag: u64,
    pub url: String,
    pub bytes: u64,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct Video {
    pub id: String,
    pub title: String,
    /// Whose channel it is on.
    pub channel: String,
    pub video: Stream,
    pub audio: Stream,
    /// The subtitle tracks worth having (see `captions`).
    pub captions: Vec<Caption>,
}

impl Video {
    /// Whether the other is the same video in the same streams, whatever their addresses: only
    /// then can two networks share the work.
    pub fn same_streams(&self, other: &Video, audio_only: bool) -> bool {
        let one = |a: &Stream, b: &Stream| (a.itag, a.bytes) == (b.itag, b.bytes);
        (audio_only || one(&self.video, &other.video)) && one(&self.audio, &other.audio)
    }

    /// Which streams these are, kept with a download so that it goes on with the same ones.
    pub fn mark(&self, prefs: VideoPrefs) -> String {
        if prefs.audio_only {
            format!("yt:{}:{}:{}", match prefs.sound { SoundFormat::M4a => "a", other => other.ext() }, self.audio.itag, self.audio.bytes)
        } else {
            format!("yt:{}:{}:{}", self.video.itag, self.audio.itag, self.video.bytes)
        }
    }
}

/// The video's id, if `url` is a link to one YouTube video.
pub fn video_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).or_else(|| host.strip_prefix("music.")).unwrap_or(&host);
    let mut parts = parsed.path_segments()?;
    let id = match host {
        "youtu.be" => parts.next()?.to_string(),
        "youtube.com" | "youtube-nocookie.com" => match parts.next()? {
            "watch" => parsed.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
            "shorts" | "live" | "embed" | "v" => parts.next()?.to_string(),
            _ => return None,
        },
        _ => return None,
    };
    // (Eleven letters too, but the names of a player for a list and for what is live.)
    (id.len() == 11 && !matches!(id.as_str(), "videoseries" | "live_stream") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(id)
}

/// The playlist's id, if `url` is a link to a playlist. A link to one video of a playlist is a
/// link to that video.
pub fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !matches!(parsed.scheme(), "http" | "https") || !matches!(host.as_str(), "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com") || !matches!(parsed.path(), "/playlist" | "/watch" | "/embed/videoseries") || video_id(url).is_some() {
        return None;
    }
    let id = parsed.query_pairs().find(|(k, _)| k == "list")?.1.into_owned();
    (id.len() >= 2 && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(id)
}

/// The most videos YouTube lets a playlist have.
const LONGEST_LIST: usize = 5000;

/// Every video of a playlist, in its order: (id, title).
pub async fn playlist(client: &reqwest::Client, id: &str) -> Result<Vec<(String, String)>, String> {
    if id.starts_with("RD") && !id.starts_with("RDCLAK") {
        return Err("YouTube makes a mix up anew for each viewer, so there is no list to download. Paste the links of the videos you want".to_string());
    }
    if matches!(id, "WL" | "LL" | "LM" | "HL") {
        return Err("Only you can see this playlist, when signed in to YouTube. Make a public or unlisted playlist of it first".to_string());
    }
    // Asked for the way YouTube's own playlist page does. A list comes a hundred at a time, each
    // part with a token for the next.
    let mut ask = json!({ "browseId": format!("VL{id}") });
    let mut videos = Vec::new();
    let mut known = std::collections::HashSet::new();
    loop {
        ask["context"] = json!({ "client": { "clientName": "WEB", "clientVersion": "2.20251201.01.00", "hl": "en" } });
        crate::net::pace("youtube", Duration::from_secs(1)).await;
        let response = answer(client.post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false").timeout(PATIENCE).json(&ask)).await;
        let part = match response {
            Ok(part) => part,
            // What YouTube says to an id it doesn't know.
            Err(why) if videos.is_empty() && why.ends_with("(400)") => return Err("YouTube doesn't know this playlist (private, deleted, or the link was cut short)".to_string()),
            Err(why) => return Err(why),
        };
        let (found, next) = playlist_part(&part);
        let before = videos.len();
        videos.extend(found.into_iter().filter(|(id, _)| known.insert(id.clone())));
        match next {
            // A part with nothing new in it would go round for ever.
            Some(token) if videos.len() > before && videos.len() < LONGEST_LIST => ask = json!({ "continuation": token }),
            _ => break,
        }
    }
    videos.truncate(LONGEST_LIST);
    if videos.is_empty() {
        return Err("YouTube doesn't show any videos in this playlist (private, deleted, or empty)".to_string());
    }
    Ok(videos)
}

/// The videos in one part of a playlist, and the token for the part after it. The token is only
/// taken from among the videos: one further out brings YouTube's suggestions instead.
pub fn playlist_part(answer: &Value) -> (Vec<(String, String)>, Option<String>) {
    fn video(item: &Value) -> Option<(String, String)> {
        let new = &item["lockupViewModel"];
        let old = &item["playlistVideoRenderer"];
        let (id, title) = if new["contentType"].as_str() == Some("LOCKUP_CONTENT_TYPE_VIDEO") {
            (new["contentId"].as_str()?, new["metadata"]["lockupMetadataViewModel"]["title"]["content"].as_str())
        } else {
            (old["videoId"].as_str()?, old["title"]["runs"][0]["text"].as_str())
        };
        let title = title.unwrap_or_default().trim();
        let link = format!("https://www.youtube.com/watch?v={id}");
        video_id(&link).map(|id| (id, title.to_string()))
    }
    fn list(value: &Value) -> Option<&Vec<Value>> {
        match value {
            Value::Array(items) if items.iter().any(|item| video(item).is_some()) => Some(items),
            Value::Array(items) => items.iter().find_map(list),
            Value::Object(fields) => fields.values().find_map(list),
            _ => None,
        }
    }
    let Some(items) = list(answer) else { return (Vec::new(), None) };
    let next = items.iter().find_map(|item| {
        let new = &item["continuationItemViewModel"]["continuationCommand"]["innertubeCommand"]["continuationCommand"]["token"];
        let old = &item["continuationItemRenderer"]["continuationEndpoint"]["continuationCommand"]["token"];
        new.as_str().or(old.as_str()).map(str::to_string)
    });
    (items.iter().filter_map(video).collect(), next)
}

/// A link to some other site's video page, which this app can't read yet.
pub fn other_video_site(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    // (BG_VIDEO_SITE, for tests: the address of a server that stands in for one.)
    if crate::net::dev_text("BG_VIDEO_SITE").is_some_and(|site| site == format!("{host}:{}", parsed.port().unwrap_or(0))) {
        return true;
    }
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    matches!(host, "youtube.com" | "youtu.be" | "music.youtube.com" | "vimeo.com" | "twitch.tv" | "tiktok.com" | "dailymotion.com")
}

fn request(client: &reqwest::Client, service: &str) -> reqwest::RequestBuilder {
    client
        .post(format!("https://www.youtube.com/youtubei/v1/{service}?prettyPrint=false"))
        .timeout(PATIENCE)
        .header(reqwest::header::USER_AGENT, CLIENT.user_agent)
        .header("X-YouTube-Client-Name", CLIENT.id)
        .header("X-YouTube-Client-Version", CLIENT.version)
        .header(reqwest::header::ORIGIN, "https://www.youtube.com")
}

async fn answer(request: reqwest::RequestBuilder) -> Result<Value, String> {
    use crate::net::Patiently;
    let response = request.patiently().await.map_err(|e| format!("YouTube couldn't be reached: {}", crate::probe::describe(&e)))?;
    log::debug!("{} answered {}", crate::net::bare(response.url().as_str()), response.status().as_u16());
    if crate::net::busy(response.status()) {
        return Err(crate::net::busy_message("YouTube"));
    }
    if !response.status().is_success() {
        return Err(format!("YouTube turned the request down ({})", response.status().as_u16()));
    }
    crate::net::json(response).await.ok_or_else(|| "YouTube's answer couldn't be read".to_string())
}

/// Asks YouTube, through `client` (so through that network), what `id` is and where its
/// streams are. The addresses are good for a few hours and for that network's address.
/// `begun` is the mark of the streams a download has begun with, if it has.
pub async fn resolve(client: &reqwest::Client, id: &str, prefs: VideoPrefs, begun: Option<&str>) -> Result<Video, String> {
    // YouTube answers only a visitor it has handed a token to.
    let context = |visitor: Option<&str>| {
        let mut c = json!({
            "clientName": CLIENT.name, "clientVersion": CLIENT.version, "deviceMake": CLIENT.make, "deviceModel": CLIENT.model,
            "osName": CLIENT.os, "osVersion": CLIENT.os_version, "userAgent": CLIENT.user_agent, "hl": "en",
        });
        if let Some(visitor) = visitor {
            c["visitorData"] = json!(visitor);
        }
        json!({ "client": c })
    };
    log::debug!("YouTube {id}: asking for a visitor's token");
    let hello = answer(request(client, "visitor_id").json(&json!({ "context": context(None) }))).await?;
    let visitor = hello["responseContext"]["visitorData"].as_str().ok_or("YouTube's answer couldn't be read")?.to_string();
    log::debug!("YouTube {id}: token read, asking the player service");
    let player = answer(request(client, "player").header("X-Goog-Visitor-Id", &visitor).json(&json!({
        "context": context(Some(&visitor)),
        "videoId": id,
        "playbackContext": { "contentPlaybackContext": { "html5Preference": "HTML5_PREF_WANTS" } },
        "contentCheckOk": true,
        "racyCheckOk": true,
    })))
    .await?;
    pick(&player, id, prefs, begun)
}

/// Chooses the streams out of the player service's answer: the ones `begun` names while they are
/// offered, whatever the settings have become since.
pub fn pick(player: &Value, id: &str, prefs: VideoPrefs, begun: Option<&str>) -> Result<Video, String> {
    let status = &player["playabilityStatus"];
    log::debug!("YouTube {id}: playable: {}, {} streams", status["status"].as_str().unwrap_or("not said"), player["streamingData"]["adaptiveFormats"].as_array().map_or(0, Vec::len));
    if status["status"].as_str() != Some("OK") {
        let reason = status["reason"].as_str().unwrap_or("this video can't be played");
        return Err(if reason.contains("Sign in") {
            "YouTube wants a sign-in for this video (age-restricted, private, or too many requests from this network)".to_string()
        } else {
            format!("YouTube: {reason}")
        });
    }
    let empty = Vec::new();
    let formats = player["streamingData"]["adaptiveFormats"].as_array().unwrap_or(&empty);
    // Only streams with a plain address and a known size, in a wrapping the joiner reads:
    // MP4, and for the picture also WebM with VP9. Opus sound (WebM) is left alone.
    let usable = |f: &&Value, kind: &str| {
        f["mimeType"].as_str().is_some_and(|m| m.starts_with(kind)) && f["url"].is_string() && bytes(f).is_some() && f["isDrc"].as_bool() != Some(true)
    };
    let codec = |f: &Value| f["mimeType"].as_str().and_then(|m| m.split("codecs=\"").nth(1)).unwrap_or("").to_string();
    let number = |f: &Value, key: &str| f[key].as_u64().unwrap_or(0);
    // "1080p" is the short side: an upright video is 1080 wide.
    // YouTube's own name for the size goes first: a wide film's "1080p" is only 800 lines high.
    let size = |f: &Value| {
        let named = f["qualityLabel"].as_str().and_then(|l| l.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
        named.unwrap_or_else(|| number(f, "height").min(f["width"].as_u64().unwrap_or(u64::MAX)))
    };
    // (video, sound, the video's bytes), or for sound only (its kind, sound, the sound's bytes).
    let begun: Vec<&str> = begun.and_then(|mark| mark.strip_prefix("yt:")).map(|mark| mark.split(':').collect()).unwrap_or_default();
    let only_sound = begun.first().is_some_and(|kind| !kind.starts_with(|c: char| c.is_ascii_digit()));
    let begun = if begun.len() == 3 && only_sound == prefs.audio_only { begun } else { Vec::new() };
    let named = |f: &Value, at: usize| begun.get(at).is_some_and(|itag| *itag == number(f, "itag").to_string());
    let as_long = |f: &Value| begun.get(2).is_some_and(|size| bytes(f).is_some_and(|b| *size == b.to_string()));

    let cap = prefs.max_height.unwrap_or(u32::MAX) as u64;
    // VP9 is how YouTube keeps sizes above 1080p of videos that have no AV1 copy; like AV1 it
    // needs a recent player, so it goes with the same choice.
    let vp9 = |f: &Value| codec(f).starts_with("vp9") || codec(f).starts_with("vp09");
    // HDR copies look washed out on ordinary screens: taken only when there is nothing else.
    let hdr = |f: &Value| f["qualityLabel"].as_str().is_some_and(|l| l.contains("HDR")) || codec(f).starts_with("vp9.2") || codec(f).starts_with("vp09.02");
    let mut pictures: Vec<&Value> = formats.iter().filter(|f| usable(f, "video/mp4") || (prefs.av1 && usable(f, "video/webm") && vp9(f))).collect();
    // Within the height asked for where there is one; otherwise the smallest on offer.
    if pictures.iter().any(|f| size(f) <= cap) {
        pictures.retain(|f| size(f) <= cap);
    } else if let Some(least) = pictures.iter().map(|f| size(f)).min() {
        pictures.retain(|f| size(f) == least);
    }
    // H.264 plays everywhere; without AV1 allowed, it is used whenever the video has it.
    if !prefs.av1 && pictures.iter().any(|f| codec(f).starts_with("avc1")) {
        pictures.retain(|f| codec(f).starts_with("avc1"));
    }
    let before = formats.iter().find(|f| !prefs.audio_only && (usable(f, "video/mp4") || usable(f, "video/webm") && vp9(f)) && named(f, 0) && as_long(f));
    let picture = before.or_else(|| pictures
        .into_iter()
        .max_by_key(|f| (size(f), !hdr(f), number(f, "fps"), prefs.av1 == codec(f).starts_with("av01"), vp9(f), number(f, "bitrate"))))
        .ok_or("YouTube offered no video stream this app can use")?;
    let sound = formats
        .iter()
        .filter(|f| usable(f, "audio/mp4"))
        // The original language before dubbed tracks; then ordinary stereo AAC, which plays
        // everywhere and can be made into an MP3, before surround sound; then the fullest.
        .max_by_key(|f| (named(f, 1) && (!prefs.audio_only || as_long(f)), f["audioTrack"]["displayName"].as_str().is_some_and(|n| n.to_lowercase().contains("original")), f["audioTrack"].is_null() || f["audioTrack"]["audioIsDefault"].as_bool() == Some(true), codec(f).starts_with("mp4a.40.2") && f["audioChannels"].as_u64().unwrap_or(2) <= 2, number(f, "bitrate")))
        .ok_or("YouTube offered no audio stream this app can use")?;
    let stream = |f: &Value| Stream {
        itag: number(f, "itag"),
        url: f["url"].as_str().unwrap_or_default().to_string(),
        bytes: bytes(f).unwrap_or(0),
        height: number(f, "height") as u32,
    };
    Ok(Video {
        id: id.to_string(),
        title: player["videoDetails"]["title"].as_str().unwrap_or("YouTube video").to_string(),
        channel: player["videoDetails"]["author"].as_str().unwrap_or_default().to_string(),
        video: stream(picture),
        audio: stream(sound),
        captions: if prefs.subtitles && !prefs.audio_only { captions(player) } else { Vec::new() },
    })
}

/// Every subtitle track the uploader made, plus YouTube's automatic captions in the video's own
/// language, plus English translated by YouTube when there is no English track. Not the 100+
/// languages YouTube can machine-translate into. (The Beta's rule.)
pub fn captions(player: &Value) -> Vec<Caption> {
    let empty = Vec::new();
    let offered = player["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array().unwrap_or(&empty);
    let base = |lang: &str| lang.split('-').next().unwrap_or(lang).to_ascii_lowercase();
    let label = |t: &Value| t["name"]["runs"][0]["text"].as_str().or_else(|| t["name"]["simpleText"].as_str()).unwrap_or("").to_string();
    let address = |t: &Value| t["baseUrl"].as_str().filter(|u| u.starts_with("https://")).map(|u| format!("{u}&fmt=json3"));
    let auto = |t: &&Value| t["kind"].as_str() == Some("asr");
    let mut tracks = Vec::new();
    for t in offered.iter().filter(|t| !auto(t)) {
        if let (Some(url), Some(lang)) = (address(t), t["languageCode"].as_str()) {
            let name = label(t);
            tracks.push(Caption { url, lang: lang.to_string(), name: if name.is_empty() { lang.to_string() } else { name } });
        }
    }
    let covered = |tracks: &[Caption], lang: &str| tracks.iter().any(|t| base(&t.lang) == lang);
    let spoken = offered.iter().find(auto);
    if let Some(t) = spoken {
        if let (Some(url), Some(lang)) = (address(t), t["languageCode"].as_str()) {
            if !covered(&tracks, &base(lang)) {
                let name = label(t);
                let plain = name.split(" (").next().unwrap_or(lang);
                tracks.push(Caption { url, lang: lang.to_string(), name: format!("{} (auto-generated)", if plain.is_empty() { lang } else { plain }) });
            }
        }
    }
    if !covered(&tracks, "en") {
        let source = spoken.or_else(|| offered.iter().find(|t| t["isTranslatable"].as_bool() == Some(true)));
        if let Some(url) = source.filter(|t| t["isTranslatable"].as_bool() == Some(true)).and_then(address) {
            tracks.push(Caption { url: format!("{url}&tlang=en"), lang: "en".to_string(), name: "English (auto-translated)".to_string() });
        }
    }
    // Players show the first one: the language that is spoken, else English.
    let spoken = spoken.and_then(|t| t["languageCode"].as_str()).map(base);
    tracks.sort_by_key(|t| if Some(base(&t.lang)) == spoken { 0 } else { 2 - (base(&t.lang) == "en") as u8 });
    tracks
}

/// The lines of YouTube's "json3" captions: (start, end, text), in thousandths of a second.
pub fn caption_lines(json3: &Value) -> Vec<(u64, u64, String)> {
    let empty = Vec::new();
    let mut lines: Vec<(u64, u64, String)> = Vec::new();
    for event in json3["events"].as_array().unwrap_or(&empty) {
        let Some(parts) = event["segs"].as_array() else { continue };
        let text: String = parts.iter().filter_map(|s| s["utf8"].as_str()).collect();
        let text = text.trim().to_string();
        let start = event["tStartMs"].as_u64().unwrap_or(0);
        let length = event["dDurationMs"].as_u64().unwrap_or(0);
        if text.is_empty() || length == 0 {
            continue;
        }
        lines.push((start, start + length, text));
    }
    lines.sort_by_key(|l| l.0);
    // Lines that come together (two people talking) are shown together.
    lines.dedup_by(|next, kept| {
        let together = next.0 == kept.0;
        if together {
            kept.1 = kept.1.max(next.1);
            kept.2 = format!("{}\n{}", kept.2, next.2);
        }
        together
    });
    // Automatic captions overlap (each line stays while the next arrives): one line at a time.
    for i in 1..lines.len() {
        let next = lines[i].0;
        if lines[i - 1].1 > next {
            lines[i - 1].1 = next;
        }
    }
    lines.retain(|l| l.1 > l.0);
    lines
}

/// Fetches what it can of the video's subtitle tracks; a track that won't come is left out.
pub async fn fetch_captions(client: &reqwest::Client, video: &Video) -> Vec<crate::mux::Text> {
    let mut texts = Vec::new();
    for caption in &video.captions {
        let Ok(response) = client.get(&caption.url).timeout(PATIENCE).header(reqwest::header::USER_AGENT, CLIENT.user_agent).send().await else { continue };
        let Some(body) = crate::net::json(response).await else { continue };
        let lines = caption_lines(&body);
        if !lines.is_empty() {
            texts.push(crate::mux::Text { lang: caption.lang.clone(), name: caption.name.clone(), lines });
        }
    }
    texts
}

fn bytes(format: &Value) -> Option<u64> {
    format["contentLength"].as_str().and_then(|v| v.parse().ok()).filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_id_in_every_kind_of_link() {
        for link in [
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
            "https://youtu.be/jNQXAC9IVRw?si=abc",
            "https://m.youtube.com/watch?t=3&v=jNQXAC9IVRw",
            "https://www.youtube.com/shorts/jNQXAC9IVRw",
            "https://music.youtube.com/watch?v=jNQXAC9IVRw&list=x",
            "https://www.youtube.com/embed/jNQXAC9IVRw",
        ] {
            assert_eq!(video_id(link).as_deref(), Some("jNQXAC9IVRw"), "{link}");
        }
        for link in ["https://www.youtube.com/@channel", "https://www.youtube.com/playlist?list=PL1", "https://example.com/watch?v=jNQXAC9IVRw", "https://youtu.be/short"] {
            assert_eq!(video_id(link), None, "{link}");
        }
    }

    #[test]
    fn tells_a_playlist_from_a_video_in_one() {
        assert_eq!(playlist_id("https://www.youtube.com/playlist?list=PLabc_-1&si=x").as_deref(), Some("PLabc_-1"));
        assert_eq!(playlist_id("https://music.youtube.com/playlist?list=OLAK5uy_x").as_deref(), Some("OLAK5uy_x"));
        for link in ["https://www.youtube.com/watch?v=jNQXAC9IVRw&list=PLabc", "https://www.youtube.com/playlist", "https://example.com/playlist?list=PLabc", "https://www.youtube.com/playlist?list=a%2Fb"] {
            assert_eq!(playlist_id(link), None, "{link}");
        }
    }

    #[test]
    fn reads_a_part_of_a_playlist_but_not_the_suggestions() {
        let video = |id: &str| json!({ "lockupViewModel": { "contentType": "LOCKUP_CONTENT_TYPE_VIDEO", "contentId": id, "metadata": { "lockupMetadataViewModel": { "title": { "content": format!("Title {id}") } } } } });
        let more = |token: &str| json!({ "continuationItemViewModel": { "continuationCommand": { "innertubeCommand": { "continuationCommand": { "token": token } } } } });
        let both = vec![("aaaaaaaaaaa".to_string(), "Title aaaaaaaaaaa".to_string()), ("bbbbbbbbbbb".to_string(), "Title bbbbbbbbbbb".to_string())];
        // The last part: the marker beside the section is for suggestions.
        let last = json!({ "contents": [{ "itemSectionRenderer": { "contents": [video("aaaaaaaaaaa"), video("bbbbbbbbbbb")] } }, more("suggestions")] });
        assert_eq!(playlist_part(&last), (both.clone(), None));
        let first = json!({ "contents": [{ "itemSectionRenderer": { "contents": [video("aaaaaaaaaaa"), video("bbbbbbbbbbb"), more("next")] } }, more("suggestions")] });
        assert_eq!(playlist_part(&first), (both, Some("next".to_string())));
        // The shape YouTube used before.
        let old = json!({ "x": [{ "playlistVideoRenderer": { "videoId": "ccccccccccc", "title": { "runs": [{ "text": "Old" }] } } }, { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "t" } } } }] });
        assert_eq!(playlist_part(&old), (vec![("ccccccccccc".to_string(), "Old".to_string())], Some("t".to_string())));
        assert_eq!(playlist_part(&json!({ "alerts": [] })), (Vec::new(), None));
    }

    fn answer() -> Value {
        let f = |itag: u64, mime: &str, height: u64, bitrate: u64| json!({"itag": itag, "mimeType": mime, "height": height, "fps": 30, "bitrate": bitrate, "contentLength": "1000", "url": format!("https://x/{itag}")});
        json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"title": "A / title", "author": "Someone"},
            "streamingData": {"adaptiveFormats": [
                f(401, "video/mp4; codecs=\"av01.0.13M.08\"", 2160, 9000),
                f(299, "video/mp4; codecs=\"avc1.64002A\"", 1080, 5000),
                f(399, "video/mp4; codecs=\"av01.0.09M.08\"", 1080, 3000),
                f(298, "video/mp4; codecs=\"avc1.4D4020\"", 720, 2500),
                f(248, "video/webm; codecs=\"vp9\"", 1080, 2800),
                f(139, "audio/mp4; codecs=\"mp4a.40.5\"", 0, 48),
                f(140, "audio/mp4; codecs=\"mp4a.40.2\"", 0, 128),
                f(251, "audio/webm; codecs=\"opus\"", 0, 160),
            ]}
        })
    }

    #[test]
    fn picks_by_what_was_asked() {
        let chosen = |max_height, av1| {
            let v = pick(&answer(), "x", VideoPrefs { max_height, av1, ..Default::default() }, None).unwrap();
            (v.video.itag, v.audio.itag)
        };
        assert_eq!(chosen(None, false), (299, 140));
        assert_eq!(chosen(None, true), (401, 140));
        assert_eq!(chosen(Some(1080), true), (399, 140));
        assert_eq!(chosen(Some(720), false), (298, 140));
        assert_eq!(chosen(Some(144), false), (298, 140));
    }

    #[test]
    fn goes_on_with_the_streams_it_began_with() {
        let prefs = |max_height, av1| VideoPrefs { max_height, av1, ..Default::default() };
        let first = pick(&answer(), "x", prefs(None, false), None).unwrap();
        let mark = first.mark(prefs(None, false));
        // The settings have changed since, and it is the same all the same.
        assert!(pick(&answer(), "x", prefs(Some(720), true), Some(&mark)).unwrap().same_streams(&first, false));
        // Not when they aren't offered any more, or only the sound is wanted now.
        assert_eq!(pick(&answer(), "x", prefs(Some(720), false), Some("yt:5:140:7")).unwrap().video.itag, 298);
        assert!(pick(&answer(), "x", VideoPrefs { audio_only: true, ..Default::default() }, Some(&mark)).is_ok());
    }

    #[test]
    fn the_original_sound_goes_before_a_dubbed_one() {
        let mut player = answer();
        let sound = |itag: u64, name: &str, usual: bool| json!({"itag": itag, "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": itag, "contentLength": "9", "url": "https://x/", "audioTrack": {"displayName": name, "audioIsDefault": usual}});
        player["streamingData"]["adaptiveFormats"].as_array_mut().unwrap().extend([sound(901, "German", true), sound(900, "English original", false)]);
        assert_eq!(pick(&player, "x", VideoPrefs::default(), None).unwrap().audio.itag, 900);
    }

    #[test]
    fn an_upright_video_is_1080p_by_its_short_side_and_sound_is_stereo() {
        let f = |itag: u64, mime: &str, wide: u64, high: u64| json!({"itag": itag, "mimeType": mime, "width": wide, "height": high, "bitrate": 100 + itag, "contentLength": "1000", "url": format!("https://x/{itag}")});
        let mut surround = f(256, "audio/mp4; codecs=\"mp4a.40.5\"", 0, 0);
        surround["audioChannels"] = json!(6);
        let player = json!({ "playabilityStatus": {"status": "OK"}, "streamingData": {"adaptiveFormats": [
            f(299, "video/mp4; codecs=\"avc1.64002A\"", 1080, 1920), f(298, "video/mp4; codecs=\"avc1.4D4020\"", 720, 1280),
            f(140, "audio/mp4; codecs=\"mp4a.40.2\"", 0, 0), surround, f(380, "audio/mp4; codecs=\"ac-3\"", 0, 0),
        ]}});
        let v = pick(&player, "x", VideoPrefs { max_height: Some(1080), ..Default::default() }, None).unwrap();
        assert_eq!((v.video.itag, v.audio.itag), (299, 140));
    }

    #[test]
    fn goes_above_1080p_with_vp9_when_that_is_all_there_is() {
        let f = |itag: u64, mime: &str, height: u64, label: &str| json!({"itag": itag, "mimeType": mime, "height": height, "fps": 60, "bitrate": 9000, "qualityLabel": label, "contentLength": "1000", "url": format!("https://x/{itag}")});
        let player = json!({ "playabilityStatus": {"status": "OK"}, "streamingData": {"adaptiveFormats": [
            f(315, "video/webm; codecs=\"vp9\"", 2160, "2160p60"),
            f(337, "video/webm; codecs=\"vp9.2\"", 2160, "2160p60 HDR"),
            f(701, "video/mp4; codecs=\"av01.0.13M.10.0.110.09.16.09.0\"", 2160, "2160p60 HDR"),
            f(299, "video/mp4; codecs=\"avc1.64002A\"", 1080, "1080p60"),
            f(303, "video/webm; codecs=\"vp9\"", 1080, "1080p60"),
            f(140, "audio/mp4; codecs=\"mp4a.40.2\"", 0, ""),
        ]}});
        let chosen = |max_height, av1| pick(&player, "x", VideoPrefs { max_height, av1, ..Default::default() }, None).unwrap().video.itag;
        // The ordinary-colour 4K copy, before the HDR ones.
        assert_eq!(chosen(None, true), 315);
        // H.264 stays the choice where nothing sharper was asked for.
        assert_eq!(chosen(None, false), 299);
        assert_eq!(chosen(Some(1080), true), 303);
    }

    #[test]
    fn keeps_the_subtitles_worth_having() {
        let track = |lang: &str, name: &str, kind: Option<&str>| json!({ "baseUrl": format!("https://y/tt?lang={lang}"), "languageCode": lang, "name": { "runs": [{ "text": name }] }, "kind": kind, "isTranslatable": true });
        // The uploader's German, and automatic captions for the spoken Spanish: English is added, translated.
        let player = json!({ "captions": { "playerCaptionsTracklistRenderer": { "captionTracks": [track("de", "German", None), track("es", "Spanish (auto-generated)", Some("asr"))] } } });
        let got = captions(&player);
        assert_eq!(got.iter().map(|c| (c.lang.as_str(), c.name.as_str())).collect::<Vec<_>>(), [("es", "Spanish (auto-generated)"), ("en", "English (auto-translated)"), ("de", "German")]);
        assert_eq!(got[1].url, "https://y/tt?lang=es&fmt=json3&tlang=en");
        // An uploader's English leaves the automatic English out.
        let player = json!({ "captions": { "playerCaptionsTracklistRenderer": { "captionTracks": [track("en", "English", None), track("en", "English (auto-generated)", Some("asr"))] } } });
        assert_eq!(captions(&player).len(), 1);
        assert!(captions(&json!({})).is_empty());
    }

    #[test]
    fn reads_caption_lines_one_at_a_time() {
        let body = json!({ "events": [
            { "tStartMs": 0, "dDurationMs": 500 },
            { "tStartMs": 1000, "dDurationMs": 3000, "segs": [{ "utf8": "Hello " }, { "utf8": "there" }] },
            { "tStartMs": 2000, "dDurationMs": 10, "segs": [{ "utf8": "\n" }] },
            { "tStartMs": 3000, "dDurationMs": 2000, "segs": [{ "utf8": "Again" }] },
        ] });
        assert_eq!(caption_lines(&body), vec![(1000, 3000, "Hello there".to_string()), (3000, 5000, "Again".to_string())]);
    }

    #[test]
    fn says_why_a_video_cannot_be_had() {
        let refused = json!({"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Sign in to confirm your age"}});
        assert!(pick(&refused, "x", VideoPrefs::default(), None).unwrap_err().contains("sign-in"));
    }
}

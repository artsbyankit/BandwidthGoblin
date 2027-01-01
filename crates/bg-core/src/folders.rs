//! Where a download goes: "BandwidthGoblin" in the Downloads folder or the one the user chose,
//! sorted. What is from a site goes into a folder with the site's name, everything else by
//! what it is. The folders are made when the first file needs them.

use std::path::{Path, PathBuf};

/// The folder everything is in.
pub const ROOT: &str = "BandwidthGoblin";

const VIDEOS: &str = "Videos";
const PHOTOS: &str = "Photos";
const MUSIC: &str = "Music";
const DOCUMENTS: &str = "Documents";
const APPS: &str = "Apps";
const ARCHIVES: &str = "Archives";
const OTHER: &str = "Other";
const KINDS: [&str; 7] = [VIDEOS, PHOTOS, MUSIC, DOCUMENTS, APPS, ARCHIVES, OTHER];
const SITES: [&str; 10] = ["YouTube", "Facebook", "Instagram", "X", "TikTok", "Reddit", "Pinterest", "Vimeo", "Dailymotion", "Twitch"];

/// The folder, inside `downloads`, for a file of this name that `link` brings.
pub fn for_file(downloads: &Path, link: &str, name: &str) -> PathBuf {
    downloads.join(ROOT).join(site(link).unwrap_or_else(|| kind(name)))
}

/// The same for a torrent, which stays in one piece: it goes by what most of it is.
pub fn for_torrent(downloads: &Path, files: &[(String, u64, u64)]) -> PathBuf {
    let size = |of: &str| files.iter().filter(|(name, ..)| kind(name) == of).fold(0u64, |all, (_, size, _)| all.saturating_add(*size));
    // (Of two the same size the first counts.)
    let main = KINDS.into_iter().rev().max_by_key(|of| size(of)).filter(|of| size(of) > 0);
    downloads.join(ROOT).join(main.unwrap_or(OTHER))
}

/// Takes away the folders made for this file, if nothing is in them any more.
pub(crate) fn tidy(file: &Path) {
    let ours = |folder: &Path| folder.file_name().and_then(|n| n.to_str()).is_some_and(|n| KINDS.contains(&n) || SITES.contains(&n)) && folder.parent().and_then(Path::file_name).is_some_and(|n| n == ROOT);
    if let Some((folder, root)) = file.ancestors().skip(1).find(|up| ours(up)).and_then(|folder| Some((folder, folder.parent()?))) {
        crate::engine::remove_empty_folders(&folder.join("gone"), root);
    }
}

/// The site a link is from: by the post or video it names, or by where that site keeps its files.
pub(crate) fn site(link: &str) -> Option<&'static str> {
    // The further files of a post carry the post they are from.
    let post = crate::engine::post_of(link);
    let link = post.as_deref().unwrap_or(link);
    if crate::youtube::video_id(link).is_some() || crate::youtube::playlist_id(link).is_some() {
        return Some("YouTube");
    }
    if let Some(site) = crate::social::site(link) {
        return Some(site.name());
    }
    let link = url::Url::parse(link).ok()?;
    let host = link.host_str()?.to_ascii_lowercase();
    const HOSTS: [(&str, &str); 18] = [
        ("vimeo.com", "Vimeo"),
        ("vimeocdn.com", "Vimeo"),
        ("dailymotion.com", "Dailymotion"),
        ("dai.ly", "Dailymotion"),
        ("dmcdn.net", "Dailymotion"),
        ("twitch.tv", "Twitch"),
        ("ttvnw.net", "Twitch"),
        ("googlevideo.com", "YouTube"),
        ("cdninstagram.com", "Instagram"),
        ("fbcdn.net", "Facebook"),
        ("twimg.com", "X"),
        ("redd.it", "Reddit"),
        ("redditmedia.com", "Reddit"),
        ("pinimg.com", "Pinterest"),
        ("tiktok.com", "TikTok"),
        ("tiktokcdn.com", "TikTok"),
        ("tiktokcdn-us.com", "TikTok"),
        ("tiktokv.com", "TikTok"),
    ];
    HOSTS.into_iter().find(|(end, _)| host.strip_suffix(end).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))).map(|(_, site)| site)
}

/// What a file is, by its ending.
fn kind(name: &str) -> &'static str {
    let Some((_, ending)) = name.rsplit(['/', '\\']).next().and_then(|name| name.rsplit_once('.')) else { return OTHER };
    match ending.to_ascii_lowercase().as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "f4v" | "mpg" | "mpeg" | "ts" | "m2ts" | "mts" | "3gp" | "ogv" | "vob" | "rmvb" | "divx" | "m3u8" | "srt" | "vtt" | "ass" | "sub" => VIDEOS,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "avif" | "jxl" | "bmp" | "tif" | "tiff" | "svg" | "raw" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "psd" | "ico" => PHOTOS,
        "mp3" | "m4a" | "m4b" | "flac" | "wav" | "aac" | "ogg" | "oga" | "opus" | "wma" | "aiff" | "aif" | "alac" | "ape" | "mid" | "midi" | "cue" => MUSIC,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt" | "ods" | "odp" | "csv" | "epub" | "mobi" | "azw3" | "djvu" | "cbz" | "cbr" | "md" | "pages" | "numbers" | "key" | "tex" | "html" | "htm" => DOCUMENTS,
        "exe" | "msi" | "msix" | "appx" | "dmg" | "pkg" | "deb" | "rpm" | "appimage" | "snap" | "flatpak" | "flatpakref" | "apk" | "xapk" | "aab" | "ipa" | "jar" => APPS,
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "tbz" | "xz" | "txz" | "zst" | "lz" | "lzma" | "cab" | "iso" | "img" => ARCHIVES,
        // The parts of a split archive: .r00, .001.
        part if part.len() == 3 && part.strip_prefix('r').unwrap_or(part).bytes().all(|b| b.is_ascii_digit()) => ARCHIVES,
        _ => OTHER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_where_one_would_look_for_them() {
        let of = |link: &str, name: &str| for_file(Path::new("/d"), link, name).strip_prefix("/d/BandwidthGoblin").unwrap().to_str().unwrap().to_string();
        for (link, folder) in [
            ("https://www.youtube.com/watch?v=jNQXAC9IVRw", "YouTube"),
            ("https://youtu.be/jNQXAC9IVRw", "YouTube"),
            ("https://www.facebook.com/reel/123", "Facebook"),
            ("https://www.instagram.com/p/abc/", "Instagram"),
            ("https://x.com/a/status/1", "X"),
            ("https://vimeo.com/76979871", "Vimeo"),
            ("https://video.twimg.com/a/b.mp4", "X"),
            // A further picture of a post, and one the browser extension sent.
            ("https://cdn.example/1.jpg#bg-name=a%2Ejpg&post=https%3A%2F%2Fwww%2Einstagram%2Ecom%2Fp%2Fabc%2F&item=2", "Instagram"),
            ("https://scontent-ams2-1.cdninstagram.com/v/1.jpg#bg-name=a%2Ejpg", "Instagram"),
            // Only looks like one.
            ("https://nottwimg.com/b.mp4", "Videos"),
            ("https://example.com/youtube.com/b.mp4", "Videos"),
        ] {
            assert_eq!(of(link, "b.mp4"), folder, "{link}");
        }
        for (name, folder) in [("A.MKV", "Videos"), ("a.b.jpeg", "Photos"), ("a.flac", "Music"), ("a.pdf", "Documents"), ("a.dmg", "Apps"), ("a.tar.gz", "Archives"), ("a.r07", "Archives"), ("a.001", "Archives"), ("a", "Other"), ("a.xyz", "Other"), (".mp4", "Videos"), ("a.mp4/b", "Other")] {
            assert_eq!(of("https://example.com/x", name), folder, "{name}");
        }
    }

    #[test]
    fn a_torrent_goes_by_what_most_of_it_is() {
        let of = |files: &[(&str, u64)]| for_torrent(Path::new("/d"), &files.iter().map(|(n, s)| (n.to_string(), *s, 0)).collect::<Vec<_>>()).file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(of(&[("film.mkv", 900), ("cover.jpg", 3), ("read me.txt", 1)]), "Videos");
        assert_eq!(of(&[("1.mp3", 5), ("2.mp3", 5), ("clip.mp4", 9)]), "Music");
        assert_eq!(of(&[("a.xyz", 5), ("b.jpg", 1)]), "Other");
        assert_eq!(of(&[("a.jpg", 5), ("b.mp4", 5)]), "Videos");
        assert_eq!(of(&[("empty.mp4", 0)]), "Other");
        assert_eq!(of(&[]), "Other");
    }

    #[test]
    fn only_empty_folders_of_our_own_are_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let videos = dir.path().join("BandwidthGoblin/Videos");
        std::fs::create_dir_all(&videos).unwrap();
        std::fs::write(videos.join("mine.mp4"), "x").unwrap();
        tidy(&videos.join("gone.mp4"));
        assert!(videos.exists());
        std::fs::remove_file(videos.join("mine.mp4")).unwrap();
        tidy(&videos.join("Film/gone.mp4"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        // A folder the user chose, whatever it is called.
        for own in ["Videos", "BandwidthGoblin", "BandwidthGoblin/Holiday"] {
            std::fs::create_dir_all(dir.path().join(own)).unwrap();
            tidy(&dir.path().join(own).join("gone.mp4"));
            assert!(dir.path().join(own).exists(), "{own}");
        }
    }
}

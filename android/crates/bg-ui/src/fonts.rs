//! Copied from the desktop app's `bg-desktop/src/fonts.rs`, with Android's font folders.
//!
//! Letters the app's own typeface doesn't have. Inter covers Latin, Greek and Cyrillic; a file's
//! name can be in any script. eframe first asks the system which font to use for a letter. When
//! the system names none, every font there is gets looked through here, Google's Noto fonts first.

use egui::{
    epaint::text::{FallbackRequest, FontInsert, FontPriority, InsertFontFamily},
    FontData, FontFamily,
};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

/// Looks for letters that are still missing, on a thread of its own: going through all the fonts
/// takes a moment. The letter shows once its font is found.
pub fn install(ctx: &egui::Context) {
    let (missing, asked) = mpsc::channel::<char>();
    let to = ctx.clone();
    std::thread::spawn(move || {
        let mut known = std::collections::HashSet::new();
        let mut files: Option<Vec<PathBuf>> = None;
        while let Ok(first) = asked.recv() {
            // A name brings several missing letters at once: gather them for a moment, then
            // go through the font files once for all of them (each file is read once a batch,
            // not once a letter). Each weight asks for itself; a font found serves them all.
            std::thread::sleep(std::time::Duration::from_millis(60));
            let mut want: Vec<char> = std::iter::once(first).chain(asked.try_iter()).collect();
            want.retain(|c| known.insert(*c));
            if want.is_empty() {
                continue;
            }
            let files = files.get_or_insert_with(|| files_in(&folders()));
            for (path, index, bytes) in find_all(files, &want) {
                let mut data = FontData::from_owned(bytes);
                data.index = index;
                let families = [FontFamily::Proportional].into_iter().chain(
                    ["thin", "light", "semi", "display"].map(|name| FontFamily::Name(name.into())),
                );
                let families = families
                    .map(|family| InsertFontFamily {
                        family,
                        priority: FontPriority::Lowest,
                    })
                    .collect();
                to.add_font(FontInsert::new(
                    &format!("{}#{index}", path.display()),
                    data,
                    families,
                ));
            }
            to.request_repaint();
        }
    });
    ctx.add_font_provider(Arc::new(
        move |request: &FallbackRequest<'_>| -> Option<FontInsert> {
            if let Some(c) = request.cluster.chars().next() {
                let _ = missing.send(c);
            }
            None
        },
    ));
}

/// Where this system keeps its fonts.
fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "HOME"
    })
    .map(PathBuf::from)
    .unwrap_or_default();
    if cfg!(target_os = "android") {
        // Android keeps the Noto fonts here (listed in /system/etc/fonts.xml).
        vec![
            "/system/fonts".into(),
            "/product/fonts".into(),
            "/system/product/fonts".into(),
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            "/System/Library/Fonts".into(),
            "/Library/Fonts".into(),
            home.join("Library/Fonts"),
        ]
    } else if cfg!(windows) {
        let system = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| "C:\\Windows".into());
        vec![system.join("Fonts"), home.join("Microsoft\\Windows\\Fonts")]
    } else {
        vec![
            "/usr/share/fonts".into(),
            "/usr/local/share/fonts".into(),
            home.join(".local/share/fonts"),
            home.join(".fonts"),
        ]
    }
}

/// The font files in these folders and the ones inside them, plain Noto fonts first.
fn files_in(folders: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(folder: &Path, deep: usize, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // (Links to folders aren't followed: they may go round in a circle.)
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if deep > 0 {
                    walk(&path, deep - 1, out);
                }
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["ttf", "otf", "ttc", "otc"].contains(&e.to_ascii_lowercase().as_str())
            }) {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for folder in folders {
        walk(folder, 5, &mut files);
    }
    // Font folders often link to each other (/product/fonts and /system/product/fonts):
    // each real file is read once.
    let mut seen = std::collections::HashSet::new();
    files.retain(|path| seen.insert(std::fs::canonicalize(path).unwrap_or_else(|_| path.clone())));
    let name = |path: &Path| {
        path.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    // It has a sign for every letter there is, saying only which script it is from.
    files.retain(|path| !name(path).contains("lastresort"));
    files.sort_by_cached_key(|path| {
        let name = name(path);
        (
            !name.starts_with("notosans"),
            !name.starts_with("noto"),
            name.contains("bold") || name.contains("italic"),
            name,
        )
    });
    files
}

/// The fonts that between them draw as many of `want` as there are fonts for, each file read
/// once, in order, stopping once every letter has one.
fn find_all(files: &[PathBuf], want: &[char]) -> Vec<(PathBuf, u32, Vec<u8>)> {
    let mut left: Vec<char> = want.to_vec();
    let mut out = Vec::new();
    for path in files {
        if left.is_empty() {
            break;
        }
        let Ok(bytes) = std::fs::read(path) else { continue };
        for index in 0..ttf_parser::fonts_in_collection(&bytes).unwrap_or(1) {
            let Ok(face) = ttf_parser::Face::parse(&bytes, index) else { continue };
            let draws = |c: &char| face.glyph_index(*c).is_some_and(|g| face.glyph_bounding_box(g).is_some());
            if left.iter().any(draws) {
                left.retain(|c| !draws(c));
                out.push((path.clone(), index, bytes.clone()));
            }
        }
    }
    out
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn finds_letters_among_the_fonts_there_are() {
        let files = files_in(&folders());
        // Sinhala, which the system's own answer leaves out; Hindi; Chinese.
        for c in ['ක', 'न', '東'] {
            assert!(!find_all(&files, &[c]).is_empty(), "{c}");
        }
        assert!(find_all(&files, &['\u{10ffff}']).is_empty());
        // One pass finds fonts for letters of several scripts together.
        let found = find_all(&files, &['ක', 'न', '東', '\u{10ffff}']);
        assert!(!found.is_empty() && found.len() <= 3);
    }
}

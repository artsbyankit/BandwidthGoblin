//! Letters the app's own typeface doesn't have. Inter covers Latin, Greek and Cyrillic; a file's
//! name can be in any script. eframe first asks the system which font to use for a letter. When
//! the system names none, every font there is gets looked through here, Google's Noto fonts first.

use eframe::egui::{
    self,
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
        let mut fonts: Option<Vec<Font>> = None;
        while let Ok(c) = asked.recv() {
            // (Each weight asks for itself; the font found is given to all of them.)
            if !known.insert(c) {
                continue;
            }
            let fonts = fonts.get_or_insert_with(|| fonts_in(&files_in(&folders())));
            let Some((path, index, bytes)) = find(fonts, c) else { continue };
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            let families = [FontFamily::Proportional].into_iter().chain(["thin", "light", "semi", "display"].map(|name| FontFamily::Name(name.into())));
            let families = families.map(|family| InsertFontFamily { family, priority: FontPriority::Lowest }).collect();
            to.add_font(FontInsert::new(&format!("{}#{index}", path.display()), data, families));
            to.request_repaint();
        }
    });
    ctx.add_font_provider(Arc::new(move |request: &FallbackRequest<'_>| -> Option<FontInsert> {
        if let Some(c) = request.cluster.chars().next() {
            let _ = missing.send(c);
        }
        None
    }));
}

/// Where this system keeps its fonts.
fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), home.join("Library/Fonts")]
    } else if cfg!(windows) {
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
        vec![system.join("Fonts"), home.join("Microsoft\\Windows\\Fonts")]
    } else {
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), home.join(".fonts")]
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
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["ttf", "otf", "ttc", "otc"].contains(&e.to_ascii_lowercase().as_str())) {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for folder in folders {
        walk(folder, 5, &mut files);
    }
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    // It has a sign for every letter there is, saying only which script it is from.
    files.retain(|path| !name(path).contains("lastresort"));
    files.sort_by_cached_key(|path| {
        let name = name(path);
        (!name.starts_with("notosans"), !name.starts_with("noto"), name.contains("bold") || name.contains("italic"), name)
    });
    files
}

/// A font: its file, which one in that file it is, and the letters it says it has, in order.
struct Font {
    path: PathBuf,
    index: u32,
    letters: Vec<u32>,
}

/// Reads each file once, for the letters its fonts have.
fn fonts_in(files: &[PathBuf]) -> Vec<Font> {
    let mut fonts = Vec::new();
    for path in files {
        let Ok(bytes) = std::fs::read(path) else { continue };
        for index in 0..ttf_parser::fonts_in_collection(&bytes).unwrap_or(1) {
            let Ok(face) = ttf_parser::Face::parse(&bytes, index) else { continue };
            let mut letters = Vec::new();
            for table in face.tables().cmap.iter().flat_map(|cmap| cmap.subtables).filter(|table| table.is_unicode()) {
                table.codepoints(|c| letters.push(c));
            }
            letters.sort_unstable();
            letters.dedup();
            letters.shrink_to_fit();
            fonts.push(Font { path: path.clone(), index, letters });
        }
    }
    fonts
}

/// The first of these fonts with a drawing for `c`: its file, which one in it, and what is in it.
fn find(fonts: &[Font], c: char) -> Option<(PathBuf, u32, Vec<u8>)> {
    fonts.iter().filter(|font| font.letters.binary_search(&(c as u32)).is_ok()).find_map(|font| {
        let bytes = std::fs::read(&font.path).ok()?;
        let face = ttf_parser::Face::parse(&bytes, font.index).ok()?;
        face.glyph_bounding_box(face.glyph_index(c)?)?;
        Some((font.path.clone(), font.index, bytes))
    })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn finds_letters_among_the_fonts_there_are() {
        let fonts = fonts_in(&files_in(&folders()));
        // Sinhala, which the system's own answer leaves out; Hindi; Chinese.
        for c in ['ක', 'न', '東'] {
            assert!(find(&fonts, c).is_some(), "{c}");
        }
        assert!(find(&fonts, '\u{10ffff}').is_none());
    }
}

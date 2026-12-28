//! What a torrent's files are called on the disk. While one isn't whole its name ends in .bgpart, as
//! with any other download, so nothing takes it for a finished film. And a torrent may name files as
//! no Windows disk can: there they get the nearest name that works. Inside it keeps its own names.

use librqbit::storage::{filesystem::{FilesystemStorage, FilesystemStorageFactory}, BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Whether the disks here have Windows' rules. (BG_WINDOWS_NAMES, for tests: as if.)
pub fn windows() -> bool {
    cfg!(windows) || crate::net::dev_var("BG_WINDOWS_NAMES").is_some()
}

/// One part of a path as Windows can have it: itself, where that is fine already.
fn part(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    // Windows drops these at the end of a name, and so would look for another file.
    out.truncate(out.trim_end_matches(['.', ' ']).len());
    // (255 units of UTF-16 are the most; the end, with what kind of file it is, stays.)
    while out.encode_utf16().count() > 240 {
        let dot = out.rfind('.').filter(|dot| *dot > 0 && out.len() - dot <= 16).unwrap_or(out.len());
        let last = out[..dot].char_indices().next_back().map_or(0, |(i, _)| i);
        out.remove(last);
    }
    if out.is_empty() || crate::probe::reserved(&out) {
        out.insert(0, '_');
    }
    out
}

/// The names of all files, each as the parts of its path. No two get the same one, also not when
/// only capitals tell them apart: Windows doesn't.
pub fn on_windows(files: impl Iterator<Item = Vec<String>>) -> Vec<String> {
    let mut taken = HashSet::new();
    files
        .map(|parts| {
            let path: PathBuf = parts.iter().map(|p| part(p)).collect();
            let (up, stem, ext) = (path.parent().unwrap_or(Path::new("")).to_path_buf(), path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), path.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())));
            (1..)
                .map(|n| if n == 1 { path.clone() } else { up.join(format!("{stem} ({n}){ext}")) })
                .map(|path| path.to_string_lossy().into_owned())
                .find(|name| taken.insert(name.to_lowercase()))
                .expect("there is always another number")
        })
        .collect()
}

/// What a torrent's file is called until it is whole. (Its own name, where a longer one would be
/// too long for a disk.)
pub fn unfinished(file: &Path) -> PathBuf {
    let part = crate::engine::part_path(file);
    if part.file_name().is_some_and(|name| name.len() > 255) { file.to_path_buf() } else { part }
}

/// Which of its two names a file has now, or is to get. What has the real name counts only when it is
/// as big as it should be; with `ours`, for downloads from before their place was noted, always.
fn current(file: &Path, size: u64, ours: bool) -> PathBuf {
    let part = unfinished(file);
    let real = !part.exists() && std::fs::metadata(file).is_ok_and(|m| ours || m.len() == size);
    if real { file.to_path_buf() } else { part }
}

/// Keeps a torrent's files as the library does, but under these names in this folder.
#[derive(Clone)]
pub struct Named {
    pub folder: PathBuf,
    pub names: Arc<Vec<String>>,
    pub ours: bool,
}

pub struct NamedStorage(FilesystemStorage, Named);

impl StorageFactory for Named {
    type Storage = NamedStorage;

    fn create(&self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<NamedStorage> {
        Ok(NamedStorage(FilesystemStorageFactory::default().create(shared, metadata)?, self.clone()))
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

impl TorrentStorage for NamedStorage {
    fn init(&mut self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<()> {
        let mut file_infos = metadata.file_infos.clone();
        anyhow::ensure!(file_infos.len() == self.1.names.len(), "the torrent has another number of files");
        for (file, name) in file_infos.iter_mut().zip(self.1.names.iter()) {
            // (Joined to the folder again, a whole path stays as it is.)
            file.relative_filename = current(&self.1.folder.join(name), file.len, self.1.ours);
        }
        let renamed = TorrentMetadata { info: metadata.info.clone(), torrent_bytes: metadata.torrent_bytes.clone(), info_bytes: metadata.info_bytes.clone(), file_infos };
        self.0.init(shared, &renamed)
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        self.0.pread_exact(file_id, offset, buf)
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        self.0.pwrite_all(file_id, offset, buf)
    }

    fn pwrite_all_vectored(&self, file_id: usize, offset: u64, bufs: [std::io::IoSlice<'_>; 2]) -> anyhow::Result<usize> {
        self.0.pwrite_all_vectored(file_id, offset, bufs)
    }

    fn remove_file(&self, file_id: usize, filename: &Path) -> anyhow::Result<()> {
        self.0.remove_file(file_id, &self.1.names.get(file_id).map_or(filename.to_path_buf(), |name| unfinished(&self.1.folder.join(name))))
    }

    fn remove_directory_if_empty(&self, path: &Path) -> anyhow::Result<()> {
        self.0.remove_directory_if_empty(path)
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        self.0.ensure_file_length(file_id, length)
    }

    // (What it gives has its files open already: names don't matter any more.)
    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        self.0.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_elses_file_is_never_taken_for_the_torrents() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("film.mkv");
        let part = dir.path().join("film.mkv.bgpart");
        assert_eq!(current(&film, 3, false), part);
        std::fs::write(&film, b"mine").unwrap();
        assert_eq!(current(&film, 3, false), part);
        // From before unfinished files had a name of their own, or finished already.
        assert_eq!((current(&film, 4, false), current(&film, 3, true)), (film.clone(), film.clone()));
        std::fs::write(&part, b"x").unwrap();
        assert_eq!((current(&film, 4, false), current(&film, 4, true)), (part.clone(), part));
        let long = dir.path().join("n".repeat(250));
        assert_eq!(unfinished(&long), long);
    }

    #[test]
    fn names_windows_cannot_have_are_changed_and_others_kept() {
        let names = |all: &[&str]| on_windows(all.iter().map(|n| n.split('/').map(String::from).collect())).into_iter().map(|n| n.replace('\\', "/")).collect::<Vec<_>>();
        assert_eq!(names(&["Season 1/Déjà vu, part 2.mkv", ".hidden", "你好.txt"]), ["Season 1/Déjà vu, part 2.mkv", ".hidden", "你好.txt"]);
        assert_eq!(names(&["Show: one/What? \"Yes\".mkv", "C:", "dots. . ", "aux.txt", "COM1", "a|b*<c>", "..", " "]), ["Show_ one/What_ _Yes_.mkv", "C_", "dots", "_aux.txt", "_COM1", "a_b__c_", "_", "_ (2)"]);
        // Two that would come out the same stay apart.
        assert_eq!(names(&["a:b.txt", "a?b.txt", "A_B.txt", "x/a:b.txt"]), ["a_b.txt", "a_b (2).txt", "A_B (3).txt", "x/a_b.txt"]);
        let long = names(&[&format!("{}.mkv", "é".repeat(300))]).remove(0);
        assert!(long.ends_with("é.mkv") && long.encode_utf16().count() == 240);
    }
}

//! Saving into a folder the user picked with Android's folder picker (Documents, Movies, a
//! memory card…). The app gets access to that folder only, as a content:// tree, not a path, so
//! the engine downloads into Download/BandwidthGoblin as always and the finished file is moved
//! over here, on a thread of its own, one download at a time. What is waiting and where each
//! moved file went is kept in a small file, so a move survives the app ending, and Open, Share
//! and Show in folder can find the file.
//!
//! The order keeps exactly one complete copy whatever happens: copy to "<name>.bgcopy", make sure
//! it is on the disk (fsync) and the folder reports its full size, give it its real name, write
//! down where it went, and only then delete the original (the files that were copied, then their
//! empty folders). An original left behind by an app that ended in between is deleted on the next
//! start; a half copy is deleted and made again.

use jni::objects::{JObject, JValue};
use jni::JNIEnv;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// A pref folder that is a picked folder (a tree uri) rather than a path.
pub fn is_tree(folder: &str) -> bool {
    folder.starts_with("content://")
}

/// One download's move.
#[derive(Clone)]
struct Move {
    id: u64,
    tree: String,
    /// The moved file's document uri, once moved.
    doc: Option<String>,
    /// Where the original was, and each file that was copied (path, size, modified time): to
    /// finish deleting them if the app ended right after the copy, and only if they are still
    /// exactly those files.
    original: Option<String>,
    copied: Vec<(String, u64, i64)>,
    /// The folders it went into inside the picked folder ("BandwidthGoblin/Videos"), for showing.
    sub: String,
    /// A copy under way (its temporary document).
    temp: Option<String>,
    /// The move failed and was told; the file stays in Download.
    failed: bool,
}

static MOVES: Mutex<Option<Vec<Move>>> = Mutex::new(None);
/// A copy is running on the mover's thread.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Left-over originals have been looked at once this run.
static TIDIED: AtomicBool = AtomicBool::new(false);
/// What to tell the user about moves, once.
static NOTICE: Mutex<Option<String>> = Mutex::new(None);

pub fn take_notice() -> Option<String> {
    NOTICE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn file() -> Option<PathBuf> {
    super::service::data_dir().map(|d| d.join("moves.txt"))
}

fn load(slot: &mut Option<Vec<Move>>) -> &mut Vec<Move> {
    slot.get_or_insert_with(|| {
        let text = file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        text.lines()
            .filter_map(|line| {
                let mut f = line.split('\t');
                let kind = f.next()?;
                let id = f.next()?.parse().ok()?;
                let tree = f.next()?.to_owned();
                let a = f.next().map(str::to_owned);
                let b = f.next().map(str::to_owned);
                let c = f.next().unwrap_or("");
                let sub = f.next().unwrap_or("").to_owned();
                let copied = c
                    .split('\u{1e}')
                    .filter_map(|e| {
                        let mut p = e.split('\u{1f}');
                        Some((p.next()?.to_owned(), p.next()?.parse().ok()?, p.next()?.parse().ok()?))
                    })
                    .collect();
                Some(Move {
                    id,
                    tree,
                    doc: if kind == "M" { a.clone() } else { None },
                    original: if kind == "M" { b.filter(|o| !o.is_empty()) } else { None },
                    copied,
                    sub,
                    temp: if kind == "C" { a } else { None },
                    failed: kind == "F",
                })
            })
            .collect()
    })
}

fn save(moves: &[Move]) {
    let Some(f) = file() else { return };
    let text: String = moves
        .iter()
        .map(|m| match (&m.doc, &m.temp) {
            (Some(doc), _) => {
                let files: Vec<String> = m.copied.iter().map(|(p, n, t)| format!("{p}\u{1f}{n}\u{1f}{t}")).collect();
                format!("M\t{}\t{}\t{doc}\t{}\t{}\t{}\n", m.id, m.tree, m.original.as_deref().unwrap_or(""), files.join("\u{1e}"), m.sub)
            }
            (None, Some(temp)) => format!("C\t{}\t{}\t{temp}\n", m.id, m.tree),
            _ if m.failed => format!("F\t{}\t{}\n", m.id, m.tree),
            _ => format!("P\t{}\t{}\n", m.id, m.tree),
        })
        .collect();
    let tmp = f.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(tmp, f);
    }
}

/// Runs `f` on the list, holding the lock only for that.
fn with_moves<T>(f: impl FnOnce(&mut Vec<Move>) -> T) -> T {
    let mut slot = MOVES.lock().unwrap_or_else(|e| e.into_inner());
    f(load(&mut slot))
}

/// A download was added while a picked folder is the place to save: it goes there when done.
pub fn expect(id: u64, tree: &str) {
    with_moves(|moves| {
        moves.retain(|m| m.id != id);
        moves.push(Move { id, tree: tree.to_owned(), doc: None, original: None, copied: Vec::new(), sub: String::new(), temp: None, failed: false });
        save(moves);
    });
}

/// A finished download still waits to be moved into this picked folder (its access must stay).
pub fn waiting_for(tree: &str) -> bool {
    with_moves(|moves| moves.iter().any(|m| m.tree == tree && m.doc.is_none() && !m.failed))
}

/// Where a moved download is, for showing: "Documents/BandwidthGoblin/Videos".
pub fn moved_place(id: u64) -> Option<String> {
    with_moves(|moves| moves.iter().find(|m| m.id == id && m.doc.is_some()).map(|m| if m.sub.is_empty() { tree_name(&m.tree) } else { format!("{}/{}", tree_name(&m.tree), m.sub) }))
}

/// Where a moved download is now: (its document uri, the folder's tree uri).
pub fn moved(id: u64) -> Option<(String, String)> {
    with_moves(|moves| moves.iter().find(|m| m.id == id).and_then(|m| Some((m.doc.clone()?, m.tree.clone()))))
}

/// Starts the mover's thread if something waits and it isn't running. Cheap; called now and
/// then from the screen and from the service before the app ends.
pub fn run(_env: &mut JNIEnv, _ctx: &JObject, _engine: &bg_engine::Engine) {
    kick();
}

pub fn kick() {
    let tidy = !TIDIED.load(Ordering::SeqCst);
    let waiting = with_moves(|moves| moves.iter().any(|m| (m.doc.is_none() && !m.failed) || tidy));
    if !waiting || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let started = std::thread::Builder::new().name("bg-mover".into()).spawn(|| {
        while let Some(job) = next_job() {
            // A panic in one move must not leave the mover marked busy for the rest of the run.
            let id = job.id;
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| do_job(job))).is_err() {
                set_failed(id, "Couldn't move a finished download · it's in Download".to_owned());
            }
        }
        BUSY.store(false, Ordering::SeqCst);
    });
    if started.is_err() {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// Whether a move is running now (the app shouldn't end in the middle of one).
pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

struct Job {
    id: u64,
    tree: String,
    path: PathBuf,
    name: String,
    temp: Option<String>,
}

/// Tidies the list and picks the next finished download to move.
fn next_job() -> Option<Job> {
    let engine = super::service::engine()?;
    let views = engine.downloads();
    // Once a run: originals of moves that finished just before the app ended. Deleted only when
    // the same download still has that path, nothing else does, and each copied file is still
    // exactly the one copied (size and time); otherwise left alone (a duplicate does no harm, a
    // deleted file does). The record is cleared either way.
    if !TIDIED.swap(true, Ordering::SeqCst) {
        let leftovers: Vec<(u64, String, Vec<(String, u64, i64)>)> = with_moves(|moves| moves.iter().filter_map(|m| Some((m.id, m.original.clone()?, m.copied.clone()))).collect());
        for (id, original, copied) in leftovers {
            let same = views.iter().any(|v| v.id == id && v.path == Path::new(&original)) && views.iter().filter(|v| v.path == Path::new(&original)).count() == 1;
            if same {
                let matching: Vec<PathBuf> = copied.iter().filter(|(p, n, t)| file_stamp(Path::new(p)) == Some((*n, *t))).map(|(p, _, _)| PathBuf::from(p)).collect();
                remove_copied(Path::new(&original), &matching);
            }
        }
        with_moves(|moves| {
            for m in moves.iter_mut() {
                m.original = None;
                m.copied.clear();
            }
            // Records of downloads no longer in the list: a new download that gets the same
            // number (a lost list starts again from 1) must not inherit them.
            let now = engine.downloads();
            moves.retain(|m| now.iter().any(|v| v.id == m.id));
            save(moves);
        });
    }
    with_moves(|moves| {
        let before = moves.len();
        // Downloads removed before they finished: nothing to move. (The list is read again
        // here, under the lock, so a download added a moment ago isn't dropped.)
        let now = engine.downloads();
        moves.retain(|m| m.doc.is_some() || now.iter().any(|v| v.id == m.id));
        let changed = moves.len() != before;
        if changed {
            save(moves);
        }
        moves.iter().filter(|m| m.doc.is_none() && !m.failed).find_map(|m| {
            let v = views.iter().find(|v| v.id == m.id)?;
            // Finished, its file there, and (a torrent) no longer shared from it.
            let ready = matches!(v.status, bg_engine::Status::Completed) && !v.seeding && v.path.exists();
            ready.then(|| Job { id: m.id, tree: m.tree.clone(), path: v.path.clone(), name: v.file_name.clone(), temp: m.temp.clone() })
        })
    })
}

fn set_failed(id: u64, why: String) {
    // (No names in the log: the reason, which names the file, is for the screen only.)
    log::warn!("move of download {id} failed");
    with_moves(|moves| {
        if let Some(m) = moves.iter_mut().find(|m| m.id == id) {
            m.failed = true;
            m.temp = None;
            save(moves);
        }
    });
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
}

fn do_job(job: Job) {
    let place = tree_name(&job.tree);
    let display = job.name.clone();
    let done = super::service::with_app(|env, ctx| Some(copy_job(env, ctx, &job, &place)));
    match done {
        Some(Ok((doc, copied, sub))) => {
            // Still wanted? (Removed from the list while it was copied: the copy goes too.)
            let engine = super::service::engine();
            let still = engine.is_some_and(|e| e.downloads().iter().any(|v| v.id == job.id && v.path == job.path));
            if !still {
                super::service::with_app(|env, ctx| {
                    delete_doc(env, ctx, &doc);
                    Some(())
                });
                with_moves(|moves| {
                    moves.retain(|m| m.id != job.id);
                    save(moves);
                });
                return;
            }
            // Where it went, and exactly what was copied, is written down before the original goes.
            let original = job.path.to_string_lossy().into_owned();
            let stamped: Vec<(String, u64, i64)> = copied.iter().filter_map(|p| file_stamp(p).map(|(n, t)| (p.to_string_lossy().into_owned(), n, t))).collect();
            with_moves(|moves| {
                if let Some(m) = moves.iter_mut().find(|m| m.id == job.id) {
                    m.temp = None;
                    m.doc = Some(doc);
                    m.original = Some(original);
                    m.copied = stamped;
                    m.sub = sub;
                }
                save(moves);
            });
            // Only what was copied (and unchanged since), then the folders left empty.
            let unchanged: Vec<PathBuf> = with_moves(|moves| moves.iter().find(|m| m.id == job.id).map(|m| m.copied.iter().filter(|(p, n, t)| file_stamp(Path::new(p)) == Some((*n, *t))).map(|(p, _, _)| PathBuf::from(p)).collect()).unwrap_or_default());
            remove_copied(&job.path, &unchanged);
            // Test builds only: end the app right here (between the delete and the last save),
            // to check that the next run leaves a later download of the same name alone.
            if option_env!("BG_MOVE_EXIT").is_some() {
                super::service::exit_now();
            }
            with_moves(|moves| {
                if let Some(m) = moves.iter_mut().find(|m| m.id == job.id) {
                    m.original = None;
                    m.copied.clear();
                }
                save(moves);
            });
            log::info!("moved download {} into the picked folder", job.id);
        }
        Some(Err(why)) => set_failed(job.id, why.replace("{name}", &display)),
        None => set_failed(job.id, format!("Couldn't save {display} to {place} · it's in Download")),
    }
}

/// A file's size and modified time (seconds), to know it is still the one that was copied.
fn file_stamp(p: &Path) -> Option<(u64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() {
        return None;
    }
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    Some((m.len(), t))
}

fn remove_copied(root: &Path, copied: &[PathBuf]) {
    for f in copied {
        let _ = std::fs::remove_file(f);
    }
    if root.is_dir() {
        remove_empty_dirs(root);
    }
}

fn remove_empty_dirs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                remove_empty_dirs(&e.path());
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Every file below a download's path, with its size; any read error fails the move (a file
/// that can't be listed must not be counted as copied and then deleted).
fn list_files(path: &Path, out: &mut Vec<(PathBuf, u64)>) -> std::io::Result<()> {
    let meta = std::fs::metadata(path)?;
    if meta.is_dir() {
        for e in std::fs::read_dir(path)? {
            list_files(&e?.path(), out)?;
        }
    } else {
        out.push((path.to_path_buf(), meta.len()));
    }
    Ok(())
}

/// Copies a job into the picked folder: the finished document's uri and the files copied.
/// Errors carry the plain words for the user ("{name}" stands for the download's name).
fn copy_job(env: &mut JNIEnv, ctx: &JObject, job: &Job, place: &str) -> Result<(String, Vec<PathBuf>, String), String> {
    let mut files = Vec::new();
    list_files(&job.path, &mut files).map_err(|_| format!("Couldn't read all of {{name}} to move it to {place} · it's in Download"))?;
    let size: u64 = files.iter().map(|(_, n)| n).sum();
    if let Some(temp) = &job.temp {
        delete_doc(env, ctx, temp);
    }
    // Room for a second copy first, when the folder is on the phone's own storage.
    if job.tree.contains("primary%3A") || job.tree.contains("primary:") {
        if free_space(env).is_some_and(|free| free < size + (64 << 20)) {
            return Err(format!("Not enough room to move {{name}} to {place} · it's in Download"));
        }
    }
    // The same folders as in Download: BandwidthGoblin/<site or type> (no second BandwidthGoblin
    // when the picked folder is already called that). The staging path below the engine's
    // sorted root is the path to rebuild; a torrent's own folder stays whole inside it.
    let mut sub: Vec<String> = Vec::new();
    if tree_name(&job.tree).rsplit('/').next() != Some("BandwidthGoblin") {
        sub.push("BandwidthGoblin".to_owned());
    }
    if let Some(root) = super::service::engine().map(|e| e.download_dir()) {
        if let Some(parent) = job.path.parent().and_then(|p| p.strip_prefix(&root).ok()) {
            sub.extend(parent.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).filter(|c| !c.is_empty()));
        }
    }
    if option_env!("BG_MOVE_FAIL") == Some("perm") {
        // Test builds only: as if the folder's access were gone.
        return Err(format!("Couldn't save {{name}} to {place} (was it removed?) · it's in Download"));
    }
    let (temp, final_name) = start_copy(env, ctx, &job.tree, &job.path, &sub).ok_or_else(|| format!("Couldn't save {{name}} to {place} (was it removed?) · it's in Download"))?;
    with_moves(|moves| {
        if let Some(m) = moves.iter_mut().find(|m| m.id == job.id) {
            m.temp = Some(temp.clone());
        }
        save(moves);
    });
    let filled = (|| {
        let r = resolver(env, ctx)?;
        let doc = parse(env, &temp)?;
        if job.path.is_dir() {
            fill_dir(env, &r, &doc, &job.path)?;
        } else {
            fill_file(env, &r, &doc, &job.path)?;
        }
        rename(env, &r, &doc, &temp, &final_name)
    })();
    cleared(env);
    match filled {
        Some(doc) => Ok((doc, files.into_iter().map(|(p, _)| p).collect(), sub.join("/"))),
        None => {
            delete_doc(env, ctx, &temp);
            Err(format!("Couldn't finish saving {{name}} to {place} · it's in Download"))
        }
    }
}

fn size_of_doc(env: &mut JNIEnv, r: &JObject, doc: &JObject) -> Option<u64> {
    let col = env.new_string("_size").ok()?;
    let cols = env.new_object_array(1, "java/lang/String", &col).ok()?;
    let null = JObject::null();
    let cursor = env
        .call_method(r, "query", "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &[JValue::Object(doc), JValue::Object(&cols), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)])
        .ok()?
        .l()
        .ok()?;
    if cursor.is_null() {
        return None;
    }
    let found = env.call_method(&cursor, "moveToFirst", "()Z", &[]).ok()?.z().ok()?;
    let size = if found { env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(0)]).ok()?.j().ok() } else { None };
    let _ = env.call_method(&cursor, "close", "()V", &[]);
    size.map(|n| n.max(0) as u64)
}

/// Free bytes on the phone's shared storage (StatFs).
fn free_space(env: &mut JNIEnv) -> Option<u64> {
    let out = (|| {
        let root = env.call_static_method("android/os/Environment", "getExternalStorageDirectory", "()Ljava/io/File;", &[]).ok()?.l().ok()?;
        let path = env.call_method(&root, "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        let stat = env.new_object("android/os/StatFs", "(Ljava/lang/String;)V", &[JValue::Object(&path)]).ok()?;
        let n = env.call_method(&stat, "getAvailableBytes", "()J", &[]).ok()?.j().ok()?;
        Some(n.max(0) as u64)
    })();
    cleared(env);
    out
}

fn cleared(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        if option_env!("BG_LOG").is_some() { let _ = env.exception_describe(); }
        let _ = env.exception_clear();
    }
}

fn parse<'a>(env: &mut JNIEnv<'a>, s: &str) -> Option<JObject<'a>> {
    let u = env.new_string(s).ok()?;
    env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)]).ok()?.l().ok()
}

fn uri_string(env: &mut JNIEnv, uri: &JObject) -> Option<String> {
    let s = env.call_method(uri, "toString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
    env.get_string(&s.into()).ok().map(String::from)
}

fn resolver<'a>(env: &mut JNIEnv<'a>, ctx: &JObject) -> Option<JObject<'a>> {
    env.call_method(ctx, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()
}

fn delete_doc(env: &mut JNIEnv, ctx: &JObject, doc: &str) {
    let _ = (|| {
        let r = resolver(env, ctx)?;
        let u = parse(env, doc)?;
        env.call_static_method("android/provider/DocumentsContract", "deleteDocument", "(Landroid/content/ContentResolver;Landroid/net/Uri;)Z", &[JValue::Object(&r), JValue::Object(&u)]).ok()
    })();
    cleared(env);
}

/// Makes the (empty) temporary document in the picked folder: "<name>.bgcopy", typed as plain
/// bytes so the folder's app adds no ending. Its uri, and the name it is to get when complete.
fn start_copy(env: &mut JNIEnv, ctx: &JObject, tree: &str, from: &Path, sub: &[String]) -> Option<(String, String)> {
    let out = (|| {
        let r = resolver(env, ctx)?;
        let tree_uri = parse(env, tree)?;
        let root = env.call_static_method("android/provider/DocumentsContract", "getTreeDocumentId", "(Landroid/net/Uri;)Ljava/lang/String;", &[JValue::Object(&tree_uri)]).ok()?.l().ok()?;
        let mut doc_id: String = env.get_string(&root.into()).ok()?.into();
        // Down the folders, each found by name or made once.
        for name in sub {
            doc_id = find_or_make_dir(env, &r, &tree_uri, &doc_id, name)?;
        }
        let id = env.new_string(&doc_id).ok()?;
        let parent = env
            .call_static_method("android/provider/DocumentsContract", "buildDocumentUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&tree_uri), JValue::Object(&id)])
            .ok()?
            .l()
            .ok()?;
        let name = from.file_name()?.to_string_lossy().into_owned();
        let mime = if from.is_dir() { "vnd.android.document/directory" } else { "application/octet-stream" };
        let doc = create(env, &r, &parent, mime, &format!("{name}.bgcopy"))?;
        Some((uri_string(env, &doc)?, name))
    })();
    cleared(env);
    out
}

/// A folder called `name` right inside the document `parent_id`: the one that's there (matched
/// by name, never a "name (1)"), or a new one. Its document id.
fn find_or_make_dir(env: &mut JNIEnv, r: &JObject, tree_uri: &JObject, parent_id: &str, name: &str) -> Option<String> {
    let pid = env.new_string(parent_id).ok()?;
    let children = env
        .call_static_method("android/provider/DocumentsContract", "buildChildDocumentsUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(tree_uri), JValue::Object(&pid)])
        .ok()?
        .l()
        .ok()?;
    let (c0, c1, c2) = (env.new_string("document_id").ok()?, env.new_string("_display_name").ok()?, env.new_string("mime_type").ok()?);
    let cols = env.new_object_array(3, "java/lang/String", &c0).ok()?;
    env.set_object_array_element(&cols, 1, &c1).ok()?;
    env.set_object_array_element(&cols, 2, &c2).ok()?;
    let null = JObject::null();
    let cursor = env
        .call_method(r, "query", "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &[JValue::Object(&children), JValue::Object(&cols), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)])
        .ok()?
        .l()
        .ok()?;
    if !cursor.is_null() {
        let mut found = None;
        while env.call_method(&cursor, "moveToNext", "()Z", &[]).ok()?.z().ok()? {
            let get = |env: &mut JNIEnv, i: i32| -> Option<String> {
                let v = env.call_method(&cursor, "getString", "(I)Ljava/lang/String;", &[JValue::Int(i)]).ok()?.l().ok()?;
                if v.is_null() { None } else { env.get_string(&v.into()).ok().map(String::from) }
            };
            let (id, n, m) = (get(env, 0), get(env, 1), get(env, 2));
            if n.as_deref() == Some(name) && m.as_deref() == Some("vnd.android.document/directory") {
                found = id;
                break;
            }
        }
        let _ = env.call_method(&cursor, "close", "()V", &[]);
        if found.is_some() {
            return found;
        }
    }
    let parent = env
        .call_static_method("android/provider/DocumentsContract", "buildDocumentUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(tree_uri), JValue::Object(&pid)])
        .ok()?
        .l()
        .ok()?;
    let made = create(env, r, &parent, "vnd.android.document/directory", name)?;
    let id = env.call_static_method("android/provider/DocumentsContract", "getDocumentId", "(Landroid/net/Uri;)Ljava/lang/String;", &[JValue::Object(&made)]).ok()?.l().ok()?;
    env.get_string(&id.into()).ok().map(String::from)
}

fn create<'a>(env: &mut JNIEnv<'a>, r: &JObject, parent: &JObject, mime: &str, name: &str) -> Option<JObject<'a>> {
    let m = env.new_string(mime).ok()?;
    let n = env.new_string(name).ok()?;
    let doc = env
        .call_static_method(
            "android/provider/DocumentsContract",
            "createDocument",
            "(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(r), JValue::Object(parent), JValue::Object(&m), JValue::Object(&n)],
        )
        .ok()?
        .l()
        .ok()?;
    (!doc.is_null()).then_some(doc)
}

/// Gives the complete copy its real name (the folder's app picks a free one, never overwriting).
fn rename(env: &mut JNIEnv, r: &JObject, doc: &JObject, temp: &str, name: &str) -> Option<String> {
    let n = env.new_string(name).ok()?;
    let renamed = env
        .call_static_method(
            "android/provider/DocumentsContract",
            "renameDocument",
            "(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(r), JValue::Object(doc), JValue::Object(&n)],
        )
        .ok()?
        .l()
        .ok()?;
    if renamed.is_null() { Some(temp.to_owned()) } else { uri_string(env, &renamed) }
}

fn fill_dir(env: &mut JNIEnv, r: &JObject, dir: &JObject, from: &Path) -> Option<()> {
    for entry in std::fs::read_dir(from).ok()? {
        let path = entry.ok()?.path();
        let name = path.file_name()?.to_string_lossy().into_owned();
        if path.is_dir() {
            let sub = create(env, r, dir, "vnd.android.document/directory", &name)?;
            fill_dir(env, r, &sub, &path)?;
        } else {
            let mime = mime_of(env, &path);
            let doc = create(env, r, dir, &mime, &name)?;
            fill_file(env, r, &doc, &path)?;
        }
    }
    Some(())
}

/// Writes a file into a document through its file descriptor, makes sure it is on the disk
/// (fsync), and checks the folder reports the full size.
fn fill_file(env: &mut JNIEnv, r: &JObject, doc: &JObject, from: &Path) -> Option<()> {
    let size = std::fs::metadata(from).ok()?.len();
    let mode = env.new_string("w").ok()?;
    let pfd = env.call_method(r, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[JValue::Object(doc), JValue::Object(&mode)]).ok()?.l().ok()?;
    if pfd.is_null() {
        return None;
    }
    let fd = env.call_method(&pfd, "getFd", "()I", &[]).ok()?.i().ok()?;
    let written = (|| {
        use std::io::Read;
        let mut input = std::fs::File::open(from).ok()?;
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            // Test builds only: as if the folder ran out of room half way through.
            if option_env!("BG_MOVE_FAIL") == Some("space") && total * 2 >= size && size > 0 {
                return None;
            }
            let n = input.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            let mut off = 0;
            while off < n {
                // SAFETY: fd is open (owned by pfd) and buf[off..n] is valid memory.
                let w = unsafe { libc::write(fd, buf[off..n].as_ptr().cast(), n - off) };
                if w <= 0 {
                    return None;
                }
                off += w as usize;
            }
            total += n as u64;
        }
        // SAFETY: fd is open.
        (unsafe { libc::fsync(fd) } == 0).then_some(total)
    })();
    let closed = env.call_method(&pfd, "close", "()V", &[]).is_ok();
    if written != Some(size) || !closed {
        return None;
    }
    (size_of_doc(env, r, doc)? == size).then_some(())
}

fn mime_of(env: &mut JNIEnv, file: &Path) -> String {
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let found = (|| {
        let map = env.call_static_method("android/webkit/MimeTypeMap", "getSingleton", "()Landroid/webkit/MimeTypeMap;", &[]).ok()?.l().ok()?;
        let e = env.new_string(&ext).ok()?;
        let m = env.call_method(&map, "getMimeTypeFromExtension", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&e)]).ok()?.l().ok()?;
        if m.is_null() {
            return None;
        }
        env.get_string(&m.into()).ok().map(String::from)
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    found.unwrap_or_else(|| "application/octet-stream".to_owned())
}

/// The folders picked before that the app still has access to: (name, tree uri).
pub fn picked_folders(env: &mut JNIEnv, ctx: &JObject) -> Vec<(String, String)> {
    let out = (|| {
        let resolver = env.call_method(ctx, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
        let list = env.call_method(&resolver, "getPersistedUriPermissions", "()Ljava/util/List;", &[]).ok()?.l().ok()?;
        let n = env.call_method(&list, "size", "()I", &[]).ok()?.i().ok()?;
        let mut out = Vec::new();
        for i in 0..n {
            let p = env.call_method(&list, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)]).ok()?.l().ok()?;
            let writes = env.call_method(&p, "isWritePermission", "()Z", &[]).ok()?.z().ok()?;
            let uri = env.call_method(&p, "getUri", "()Landroid/net/Uri;", &[]).ok()?.l().ok()?;
            let s = env.call_method(&uri, "toString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
            let s: String = env.get_string(&s.into()).ok()?.into();
            if writes && s.contains("/tree/") {
                out.push((tree_name(&s), s));
            }
        }
        Some(out)
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    out.unwrap_or_default()
}

/// A picked folder's name, from its tree uri ("…/tree/primary%3ADocuments%2FFilms" → "Documents/Films").
pub fn tree_name(tree: &str) -> String {
    let id = tree.rsplit("/tree/").next().unwrap_or(tree);
    let id = percent(id);
    let path = id.split_once(':').map_or(id.as_str(), |(_, p)| p).to_owned();
    if path.is_empty() { "Phone storage".to_owned() } else { path }
}

fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                let v = (h * 16 + l) as u8;
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

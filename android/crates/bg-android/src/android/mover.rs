//! Saving into a folder the user picked with Android's folder picker (Documents, Movies, a
//! memory card…). The app gets access to that folder only, as a content:// tree, not a path, so
//! the engine downloads into Download/BandwidthGoblin as always and the finished file is moved
//! over here. What is waiting and where each moved file went is kept in a small file, so a move
//! is not lost when the app ends, and Open, Share and Show in folder can find the file.

use jni::objects::{JObject, JValue};
use jni::JNIEnv;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A pref folder that is a picked folder (a tree uri) rather than a path.
pub fn is_tree(folder: &str) -> bool {
    folder.starts_with("content://")
}

/// One download's move: where it is to go, and where it went once moved.
#[derive(Clone)]
struct Move {
    id: u64,
    tree: String,
    /// The moved file's document uri, once moved.
    doc: Option<String>,
    /// A copy under way (its temporary document): left half-written if the app ended mid-copy.
    temp: Option<String>,
    /// The move failed and was told; the file stays in Download.
    failed: bool,
}

/// What to tell the user about moves, once.
static NOTICE: Mutex<Option<String>> = Mutex::new(None);

pub fn take_notice() -> Option<String> {
    NOTICE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

static MOVES: Mutex<Option<Vec<Move>>> = Mutex::new(None);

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
                let extra = f.next().map(str::to_owned);
                Some(Move {
                    id,
                    tree,
                    doc: if kind == "M" { extra.clone() } else { None },
                    temp: if kind == "C" { extra } else { None },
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
            (Some(doc), _) => format!("M\t{}\t{}\t{doc}\n", m.id, m.tree),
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

/// A download was added while a picked folder is the place to save: it goes there when done.
pub fn expect(id: u64, tree: &str) {
    let mut slot = MOVES.lock().unwrap_or_else(|e| e.into_inner());
    let moves = load(&mut slot);
    moves.retain(|m| m.id != id);
    moves.push(Move { id, tree: tree.to_owned(), doc: None, temp: None, failed: false });
    save(moves);
}

/// Where a moved download is now: (its document uri, the folder's tree uri).
pub fn moved(id: u64) -> Option<(String, String)> {
    let mut slot = MOVES.lock().unwrap_or_else(|e| e.into_inner());
    load(&mut slot).iter().find(|m| m.id == id).and_then(|m| Some((m.doc.clone()?, m.tree.clone())))
}

/// Moves every finished download that is waiting to go to a picked folder. Called now and then
/// from the screen and from the background service; cheap when nothing waits.
pub fn run(env: &mut JNIEnv, ctx: &JObject, engine: &bg_engine::Engine) {
    let mut slot = MOVES.lock().unwrap_or_else(|e| e.into_inner());
    let moves = load(&mut slot);
    if moves.iter().all(|m| m.doc.is_some() || m.failed) {
        return;
    }
    let views = engine.downloads();
    let before = moves.len();
    // Downloads removed from the list before they finished: nothing to move.
    moves.retain(|m| m.doc.is_some() || views.iter().any(|v| v.id == m.id));
    let mut changed = moves.len() != before;
    for i in 0..moves.len() {
        if moves[i].doc.is_some() || moves[i].failed {
            continue;
        }
        let Some(v) = views.iter().find(|v| v.id == moves[i].id) else { continue };
        if !matches!(v.status, bg_engine::Status::Completed) || !v.path.exists() {
            continue;
        }
        // A copy the app was making when it ended: thrown away, then made again.
        if let Some(temp) = moves[i].temp.take() {
            delete_doc(env, ctx, &temp);
        }
        let name = tree_name(&moves[i].tree);
        let size = size_of(&v.path);
        // The file is there twice for a moment: room for a second copy first (same storage).
        if free_space(env).is_some_and(|free| free < size + (64 << 20)) {
            fail(&mut moves[i], format!("Not enough room to move {} to {name} · it's in Download", v.file_name));
            changed = true;
            continue;
        }
        let tree = moves[i].tree.clone();
        // Say where the copy is before writing it, so a crash leaves a known half-copy.
        let started = start_copy(env, ctx, &tree, &v.path);
        let Some((temp, final_name)) = started else {
            fail(&mut moves[i], format!("Couldn't save {} to {name} (was it removed?) · it's in Download", v.file_name));
            changed = true;
            continue;
        };
        moves[i].temp = Some(temp.clone());
        save(moves);
        match finish_copy(env, ctx, &temp, &v.path, &final_name, size) {
            Some(doc) => {
                let _ = if v.path.is_dir() { std::fs::remove_dir_all(&v.path) } else { std::fs::remove_file(&v.path) };
                log::info!("moved download {} into the picked folder", moves[i].id);
                moves[i].temp = None;
                moves[i].doc = Some(doc);
            }
            None => {
                delete_doc(env, ctx, &temp);
                moves[i].temp = None;
                fail(&mut moves[i], format!("Couldn't finish saving {} to {name} · it's in Download", v.file_name));
            }
        }
        changed = true;
    }
    if changed {
        save(moves);
    }
}

fn fail(m: &mut Move, why: String) {
    log::warn!("move of download {} failed: {why}", m.id);
    m.failed = true;
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
}

fn size_of(path: &Path) -> u64 {
    if path.is_dir() {
        std::fs::read_dir(path).map(|d| d.flatten().map(|e| size_of(&e.path())).sum()).unwrap_or(0)
    } else {
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    }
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
        let _ = env.exception_describe();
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
fn start_copy(env: &mut JNIEnv, ctx: &JObject, tree: &str, from: &Path) -> Option<(String, String)> {
    let out = (|| {
        let r = resolver(env, ctx)?;
        let tree_uri = parse(env, tree)?;
        let doc_id = env.call_static_method("android/provider/DocumentsContract", "getTreeDocumentId", "(Landroid/net/Uri;)Ljava/lang/String;", &[JValue::Object(&tree_uri)]).ok()?.l().ok()?;
        let parent = env
            .call_static_method("android/provider/DocumentsContract", "buildDocumentUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&tree_uri), JValue::Object(&doc_id)])
            .ok()?
            .l()
            .ok()?;
        let name = from.file_name()?.to_string_lossy().into_owned();
        let dir = from.is_dir();
        let mime = if dir { "vnd.android.document/directory" } else { "application/octet-stream" };
        let temp_name = format!("{name}.bgcopy");
        let doc = create(env, &r, &parent, mime, &temp_name)?;
        Some((uri_string(env, &doc)?, name))
    })();
    cleared(env);
    out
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

/// Fills the temporary document (a file's bytes, or a folder's files below it), checks that all
/// of it arrived, and gives it its real name. Never over another file: the folder's app picks a
/// free name ("x (1).mp4") if one is taken. The finished document's uri.
fn finish_copy(env: &mut JNIEnv, ctx: &JObject, temp: &str, from: &Path, name: &str, size: u64) -> Option<String> {
    let out = (|| {
        let r = resolver(env, ctx)?;
        let doc = parse(env, temp)?;
        let written = if from.is_dir() { fill_dir(env, &r, &doc, from)? } else { fill_file(env, &r, &doc, from)? };
        if written != size {
            return None;
        }
        let n = env.new_string(name).ok()?;
        let renamed = env
            .call_static_method(
                "android/provider/DocumentsContract",
                "renameDocument",
                "(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&r), JValue::Object(&doc), JValue::Object(&n)],
            )
            .ok()?
            .l()
            .ok()?;
        // (A provider may keep the same uri, returning null.)
        if renamed.is_null() { Some(temp.to_owned()) } else { uri_string(env, &renamed) }
    })();
    cleared(env);
    out
}

fn fill_dir(env: &mut JNIEnv, r: &JObject, dir: &JObject, from: &Path) -> Option<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(from).ok()?.flatten() {
        let path = entry.path();
        let name = path.file_name()?.to_string_lossy().into_owned();
        if path.is_dir() {
            let sub = create(env, r, dir, "vnd.android.document/directory", &name)?;
            total += fill_dir(env, r, &sub, &path)?;
        } else {
            let mime = mime_of(env, &path);
            let doc = create(env, r, dir, &mime, &name)?;
            total += fill_file(env, r, &doc, &path)?;
        }
    }
    Some(total)
}

/// Writes a file's bytes into a document; how many were written.
fn fill_file(env: &mut JNIEnv, r: &JObject, doc: &JObject, from: &Path) -> Option<u64> {
    let stream = env.call_method(r, "openOutputStream", "(Landroid/net/Uri;)Ljava/io/OutputStream;", &[JValue::Object(doc)]).ok()?.l().ok()?;
    if stream.is_null() {
        return None;
    }
    use std::io::Read;
    let mut input = std::fs::File::open(from).ok()?;
    let mut buf = vec![0u8; 256 * 1024];
    let jbuf = env.new_byte_array(buf.len() as i32).ok()?;
    let mut total = 0u64;
    let ok = loop {
        let n = match input.read(&mut buf) {
            Ok(0) => break true,
            Ok(n) => n,
            Err(_) => break false,
        };
        // SAFETY: u8 and i8 have the same size and layout.
        let signed: &[i8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), n) };
        if env.set_byte_array_region(&jbuf, 0, signed).is_err() {
            break false;
        }
        if env.call_method(&stream, "write", "([BII)V", &[JValue::Object(&jbuf), JValue::Int(0), JValue::Int(n as i32)]).is_err() {
            break false;
        }
        total += n as u64;
    };
    let closed = env.call_method(&stream, "close", "()V", &[]).is_ok();
    (ok && closed).then_some(total)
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
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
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

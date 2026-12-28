//! Open, Share and Show in folder for a finished download. Android hands files to other apps as
//! content:// links: the phone's media index (MediaStore) has one for every file the app saved
//! in the shared folders, so no Java FileProvider is needed.

use jni::objects::{JObject, JString, JValue};
use jni::JNIEnv;
use std::path::Path;

/// FLAG_GRANT_READ_URI_PERMISSION | FLAG_ACTIVITY_NEW_TASK.
const FLAGS: i32 = 0x1 | 0x1000_0000;

/// True if a Java exception came (and is now cleared).
fn failed(env: &mut JNIEnv) -> bool {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return true;
    }
    false
}

fn string(env: &mut JNIEnv, o: JObject) -> Option<String> {
    if o.is_null() {
        return None;
    }
    env.get_string(&JString::from(o)).ok().map(String::from)
}

/// The folder as the phone's storage names it from its top ("Download/BandwidthGoblin").
fn relative(env: &mut JNIEnv, dir: &Path) -> Option<String> {
    let root = env.call_static_method("android/os/Environment", "getExternalStorageDirectory", "()Ljava/io/File;", &[]).ok()?.l().ok()?;
    let root = env.call_method(&root, "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
    let root = string(env, root)?;
    dir.strip_prefix(&root).ok().map(|p| p.to_string_lossy().trim_matches('/').to_owned())
}

/// The content:// link of a saved file, from MediaStore (by folder and name on Android 10+,
/// by path before).
fn content_uri<'a>(env: &mut JNIEnv<'a>, ctx: &JObject, file: &Path) -> Option<JObject<'a>> {
    let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
    let volume = env.new_string("external").ok()?;
    let base = env.call_static_method("android/provider/MediaStore$Files", "getContentUri", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&volume)]).ok()?.l().ok()?;
    let (selection, args): (&str, Vec<String>) = if sdk >= 29 {
        let rel = relative(env, file.parent()?)?;
        ("relative_path=? AND _display_name=?", vec![format!("{rel}/"), file.file_name()?.to_string_lossy().into_owned()])
    } else {
        ("_data=?", vec![file.to_string_lossy().into_owned()])
    };
    let sel = env.new_string(selection).ok()?;
    let first = env.new_string(&args[0]).ok()?;
    let arr = env.new_object_array(args.len() as i32, "java/lang/String", &first).ok()?;
    for (i, a) in args.iter().enumerate().skip(1) {
        let s = env.new_string(a).ok()?;
        env.set_object_array_element(&arr, i as i32, &s).ok()?;
    }
    let id_col = env.new_string("_id").ok()?;
    let cols = env.new_object_array(1, "java/lang/String", &id_col).ok()?;
    let resolver = env.call_method(ctx, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
    let cursor = env
        .call_method(&resolver, "query", "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &[JValue::Object(&base), JValue::Object(&cols), JValue::Object(&sel), JValue::Object(&arr), JValue::Object(&JObject::null())])
        .ok()?
        .l()
        .ok()?;
    if cursor.is_null() {
        return None;
    }
    let found = env.call_method(&cursor, "moveToFirst", "()Z", &[]).ok()?.z().ok()?;
    let id = if found { env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(0)]).ok()?.j().ok() } else { None };
    let _ = env.call_method(&cursor, "close", "()V", &[]);
    env.call_static_method("android/content/ContentUris", "withAppendedId", "(Landroid/net/Uri;J)Landroid/net/Uri;", &[JValue::Object(&base), JValue::Long(id?)]).ok()?.l().ok()
}

fn mime(env: &mut JNIEnv, file: &Path) -> String {
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let found = (|| {
        let map = env.call_static_method("android/webkit/MimeTypeMap", "getSingleton", "()Landroid/webkit/MimeTypeMap;", &[]).ok()?.l().ok()?;
        let e = env.new_string(&ext).ok()?;
        let m = env.call_method(&map, "getMimeTypeFromExtension", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&e)]).ok()?.l().ok()?;
        string(env, m)
    })();
    failed(env);
    found.unwrap_or_else(|| "application/octet-stream".to_owned())
}

/// Starts an activity; false if no app takes it.
fn start(env: &mut JNIEnv, ctx: &JObject, intent: &JObject) -> bool {
    let ok = env.call_method(ctx, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(intent)]).is_ok();
    !failed(env) && ok
}

fn ext_of(file: &Path) -> String {
    file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| "these".to_owned())
}

/// Opens a file in the app the phone picks. The answer is a message for the user, if any.
pub fn open(env: &mut JNIEnv, ctx: &JObject, file: &Path) -> Option<String> {
    if file.is_dir() {
        return show_folder(env, ctx, file);
    }
    if !file.exists() {
        return Some("The file was moved or deleted".to_owned());
    }
    let Some(uri) = content_uri(env, ctx, file) else {
        failed(env);
        return Some("Open it from the Files app: the phone hasn't listed it yet".to_owned());
    };
    let m = mime(env, file);
    let shown = (|| {
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string(&m).ok()?;
        env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&uri), JValue::Object(&m)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    match shown {
        Some(true) => None,
        _ => Some(format!("No app on this phone opens {} files", ext_of(file))),
    }
}

/// Saved files the engine wrote by path can stay "pending" in MediaStore after the rename from
/// .bgpart, hidden from the gallery and other apps. With nothing downloading, every pending file
/// of ours that isn't a .bgpart is finished: mark it ready. Only this app's own items match.
pub fn publish_finished(env: &mut JNIEnv, ctx: &JObject) {
    let done = (|| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
        if sdk < 29 {
            return Some(0);
        }
        let volume = env.new_string("external").ok()?;
        let base = env.call_static_method("android/provider/MediaStore$Files", "getContentUri", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&volume)]).ok()?.l().ok()?;
        let builder = env.call_method(&base, "buildUpon", "()Landroid/net/Uri$Builder;", &[]).ok()?.l().ok()?;
        let (k, v) = (env.new_string("includePending").ok()?, env.new_string("1").ok()?);
        env.call_method(&builder, "appendQueryParameter", "(Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri$Builder;", &[JValue::Object(&k), JValue::Object(&v)]).ok()?;
        let uri = env.call_method(&builder, "build", "()Landroid/net/Uri;", &[]).ok()?.l().ok()?;
        let values = env.new_object("android/content/ContentValues", "()V", &[]).ok()?;
        let key = env.new_string("is_pending").ok()?;
        let zero = env.new_object("java/lang/Integer", "(I)V", &[JValue::Int(0)]).ok()?;
        env.call_method(&values, "put", "(Ljava/lang/String;Ljava/lang/Integer;)V", &[JValue::Object(&key), JValue::Object(&zero)]).ok()?;
        let sel = env.new_string("is_pending=1 AND _display_name NOT LIKE ?").ok()?;
        let part = env.new_string("%.bgpart").ok()?;
        let args = env.new_object_array(1, "java/lang/String", &part).ok()?;
        let resolver = env.call_method(ctx, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
        if sdk >= 30 {
            // Android 11+: pending items match only when the query arguments ask for them, and
            // the generic Files table takes updates one item at a time.
            let bundle = env.new_object("android/os/Bundle", "()V", &[]).ok()?;
            let k = env.new_string("android:query-arg-sql-selection").ok()?;
            env.call_method(&bundle, "putString", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&sel)]).ok()?;
            let k = env.new_string("android:query-arg-sql-selection-args").ok()?;
            env.call_method(&bundle, "putStringArray", "(Ljava/lang/String;[Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&args)]).ok()?;
            let k = env.new_string("android:query-arg-match-pending").ok()?;
            env.call_method(&bundle, "putInt", "(Ljava/lang/String;I)V", &[JValue::Object(&k), JValue::Int(1)]).ok()?;
            let id_col = env.new_string("_id").ok()?;
            let cols = env.new_object_array(1, "java/lang/String", &id_col).ok()?;
            let cursor = env.call_method(&resolver, "query", "(Landroid/net/Uri;[Ljava/lang/String;Landroid/os/Bundle;Landroid/os/CancellationSignal;)Landroid/database/Cursor;", &[JValue::Object(&base), JValue::Object(&cols), JValue::Object(&bundle), JValue::Object(&JObject::null())]).ok()?.l().ok()?;
            if cursor.is_null() {
                return Some(0);
            }
            let mut ids = Vec::new();
            while env.call_method(&cursor, "moveToNext", "()Z", &[]).ok()?.z().ok()? {
                ids.push(env.call_method(&cursor, "getLong", "(I)J", &[JValue::Int(0)]).ok()?.j().ok()?);
            }
            let _ = env.call_method(&cursor, "close", "()V", &[]);
            let mut n = 0;
            for id in ids {
                let item = env.call_static_method("android/content/ContentUris", "withAppendedId", "(Landroid/net/Uri;J)Landroid/net/Uri;", &[JValue::Object(&base), JValue::Long(id)]).ok()?.l().ok()?;
                let done = env.call_method(&resolver, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I", &[JValue::Object(&item), JValue::Object(&values), JValue::Object(&JObject::null()), JValue::Object(&JObject::null())]);
                if env.exception_check().unwrap_or(false) {
                    if option_env!("BG_LOG").is_some() { let _ = env.exception_describe(); }
                    let _ = env.exception_clear();
                    continue;
                }
                n += done.ok().and_then(|v| v.i().ok()).unwrap_or(0);
            }
            return Some(n);
        }
        env.call_method(&resolver, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I", &[JValue::Object(&uri), JValue::Object(&values), JValue::Object(&sel), JValue::Object(&args)]).ok()?.i().ok()
    })();
    if env.exception_check().unwrap_or(false) {
        if option_env!("BG_LOG").is_some() { let _ = env.exception_describe(); }
    }
    failed(env);
    log::info!("publish_finished: {done:?} saved file(s) marked ready");
}

/// Firefox, by its packages (release first). Extensions install in any of them.
pub const FIREFOXES: [&str; 3] = ["org.mozilla.firefox", "org.mozilla.firefox_beta", "org.mozilla.fenix"];

/// Opens a link in one app (or the app the phone picks, with no package). False if nothing took it.
pub fn view_in(env: &mut JNIEnv, ctx: &JObject, url: &str, package: Option<&str>) -> bool {
    let shown = (|| {
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let u = env.new_string(url).ok()?;
        let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)]).ok()?.l().ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)]).ok()?;
        if let Some(package) = package {
            let pkg = env.new_string(package).ok()?;
            env.call_method(&intent, "setPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg)]).ok()?;
        }
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    shown == Some(true)
}

/// The biggest .torrent file taken in (real ones are a few hundred KB at most).
const TORRENT_MAX: usize = 32 << 20;

/// Copies a .torrent file another app opened (a content:// or file:// uri) into the app's cache,
/// keeping its name; the path of the copy. None if it can't be read, is empty or too big.
pub fn copy_torrent(env: &mut JNIEnv, ctx: &JObject, uri: &JObject) -> Option<std::path::PathBuf> {
    let out = (|| {
        let resolver = env.call_method(ctx, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
        // Its name, as the other app gives it (OpenableColumns.DISPLAY_NAME), else the uri's last part.
        let mut name = None;
        let col = env.new_string("_display_name").ok()?;
        let cols = env.new_object_array(1, "java/lang/String", &col).ok()?;
        let null = JObject::null();
        if let Ok(cursor) = env.call_method(&resolver, "query", "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &[JValue::Object(uri), JValue::Object(&cols), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)]).and_then(|c| c.l()) {
            if !cursor.is_null() {
                if env.call_method(&cursor, "moveToFirst", "()Z", &[]).ok().and_then(|v| v.z().ok()) == Some(true) {
                    if let Ok(s) = env.call_method(&cursor, "getString", "(I)Ljava/lang/String;", &[JValue::Int(0)]).and_then(|v| v.l()) {
                        name = string(env, s);
                    }
                }
                let _ = env.call_method(&cursor, "close", "()V", &[]);
            }
        }
        failed(env);
        if name.is_none() {
            let last = env.call_method(uri, "getLastPathSegment", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
            name = string(env, last);
        }
        let mut name: String = name.unwrap_or_default().chars().filter(|c| !matches!(c, '/' | '\\' | '\0')).collect();
        if name.trim().is_empty() || name.starts_with('.') {
            name = format!("opened{name}");
        }
        if !name.to_ascii_lowercase().ends_with(".torrent") {
            name.push_str(".torrent");
        }
        // The bytes, a piece at a time.
        let input = env.call_method(&resolver, "openInputStream", "(Landroid/net/Uri;)Ljava/io/InputStream;", &[JValue::Object(uri)]).ok()?.l().ok()?;
        if input.is_null() {
            return None;
        }
        let buf = env.new_byte_array(64 * 1024).ok()?;
        let mut bytes: Vec<u8> = Vec::new();
        let mut chunk = vec![0i8; 64 * 1024];
        loop {
            let n = env.call_method(&input, "read", "([B)I", &[JValue::Object(&buf)]).ok()?.i().ok()?;
            if n < 0 {
                break;
            }
            env.get_byte_array_region(&buf, 0, &mut chunk[..n as usize]).ok()?;
            bytes.extend(chunk[..n as usize].iter().map(|b| *b as u8));
            if bytes.len() > TORRENT_MAX {
                let _ = env.call_method(&input, "close", "()V", &[]);
                return None;
            }
        }
        let _ = env.call_method(&input, "close", "()V", &[]);
        // A torrent file is a bencoded dictionary: it starts with 'd'.
        if bytes.first() != Some(&b'd') {
            return None;
        }
        let dir = opened_dir(env, ctx)?;
        std::fs::create_dir_all(&dir).ok()?;
        let path = unique_copy(&dir, &name, &bytes);
        if path.exists() {
            // Reused: fresh again, so the tidy doesn't take it while the sheet is open.
            let _ = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        } else {
            std::fs::write(&path, &bytes).ok()?;
        }
        Some(path)
    })();
    failed(env);
    out
}

/// The place for a copy of an opened .torrent: its own name, unless a different file already has
/// it ("x (2).torrent", "x (3).torrent"…); the same bytes again reuse their copy. (Two sites'
/// "[site].torrent" must not overwrite each other while one waits to start.)
pub fn unique_copy(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let stem = name.strip_suffix(".torrent").unwrap_or(name);
    for n in 1.. {
        let candidate = if n == 1 { dir.join(name) } else { dir.join(format!("{stem} ({n}).torrent")) };
        match std::fs::read(&candidate) {
            Ok(there) if there == bytes => return candidate,
            Ok(_) => continue,
            Err(_) => return candidate,
        }
    }
    unreachable!()
}

/// Where copies of opened .torrent files are kept: the app's cache, "opened".
pub fn opened_dir(env: &mut JNIEnv, ctx: &JObject) -> Option<std::path::PathBuf> {
    let out = (|| {
        let cache = env.call_method(ctx, "getCacheDir", "()Ljava/io/File;", &[]).ok()?.l().ok()?;
        let cache = env.call_method(&cache, "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        Some(std::path::PathBuf::from(string(env, cache)?).join("opened"))
    })();
    failed(env);
    out
}

/// Removes the copies no unfinished download is added from (finished, removed, or never added).
/// A copy made in the last ten minutes stays: it may still be on its way into the add sheet.
pub fn tidy_opened(dir: &Path, wanted: &[String]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let fresh = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 600);
        let link = bg_engine::torrent_file_link(&path);
        let needed = link.is_some_and(|l| wanted.iter().any(|w| w.trim() == l));
        if !needed && !fresh {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn parse_uri<'a>(env: &mut JNIEnv<'a>, s: &str) -> Option<JObject<'a>> {
    let u = env.new_string(s).ok()?;
    env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)]).ok()?.l().ok()
}

/// Opens a file in a picked folder (by its document uri) in the app the phone picks.
pub fn open_doc(env: &mut JNIEnv, ctx: &JObject, doc: &str, name: &str) -> Option<String> {
    let guessed = mime(env, Path::new(name));
    let shown = (|| {
        let uri = parse_uri(env, doc)?;
        // The document's own type from its folder's app: a torrent's folder is a directory (it
        // opens in Files), a file has its real type; the name's guess only if it says nothing.
        let resolver = env.call_method(ctx, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
        let told = env.call_method(&resolver, "getType", "(Landroid/net/Uri;)Ljava/lang/String;", &[JValue::Object(&uri)]).ok().and_then(|v| v.l().ok()).filter(|o| !o.is_null());
        let m = told.and_then(|t| string(env, t)).filter(|t| !t.is_empty()).unwrap_or_else(|| guessed.clone());
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string(&m).ok()?;
        env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&uri), JValue::Object(&m)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    match shown {
        Some(true) => None,
        _ => Some("The file was moved or deleted, or no app opens it".to_owned()),
    }
}

/// The share sheet for a file in a picked folder.
pub fn share_doc(env: &mut JNIEnv, ctx: &JObject, doc: &str, name: &str) -> Option<String> {
    let m = mime(env, Path::new(name));
    let shown = (|| {
        let uri = parse_uri(env, doc)?;
        let action = env.new_string("android.intent.action.SEND").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string(&m).ok()?;
        env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&m)]).ok()?;
        let key = env.new_string("android.intent.extra.STREAM").ok()?;
        env.call_method(&intent, "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&uri)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1)]).ok()?;
        let title = env.new_string("Share").ok()?;
        let chooser = env.call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(&intent), JValue::Object(&title)]).ok()?.l().ok()?;
        env.call_method(&chooser, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
        Some(start(env, ctx, &chooser))
    })();
    failed(env);
    (shown != Some(true)).then(|| "Couldn't share it".to_owned())
}

/// Shows a picked folder in the phone's Files app.
pub fn show_tree(env: &mut JNIEnv, ctx: &JObject, tree: &str) -> Option<String> {
    let shown = (|| {
        let tree_uri = parse_uri(env, tree)?;
        let doc_id = env.call_static_method("android/provider/DocumentsContract", "getTreeDocumentId", "(Landroid/net/Uri;)Ljava/lang/String;", &[JValue::Object(&tree_uri)]).ok()?.l().ok()?;
        let dir = env.call_static_method("android/provider/DocumentsContract", "buildDocumentUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&tree_uri), JValue::Object(&doc_id)]).ok()?.l().ok()?;
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string("vnd.android.document/directory").ok()?;
        env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&dir), JValue::Object(&m)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    (shown != Some(true)).then(|| "Open the Files app to see that folder".to_owned())
}

/// KetChi, the movie app.
pub const KETCHI: &str = "app.ketchi";

/// An app is installed (and visible to this one: the manifest's <queries> names it).
pub fn installed(env: &mut JNIEnv, ctx: &JObject, package: &str) -> bool {
    let found = (|| {
        let pm = env.call_method(ctx, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[]).ok()?.l().ok()?;
        let name = env.new_string(package).ok()?;
        let intent = env.call_method(&pm, "getLaunchIntentForPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        Some(!intent.is_null())
    })();
    failed(env);
    found.unwrap_or(false)
}

/// Opens a saved video in KetChi, already chosen. Subtitles travel inside the file.
pub fn watch_in_ketchi(env: &mut JNIEnv, ctx: &JObject, file: &Path) -> Option<String> {
    if !file.exists() {
        return Some("The file was moved or deleted".to_owned());
    }
    let Some(uri) = content_uri(env, ctx, file) else {
        failed(env);
        return Some("KetChi can open it from the Files app: the phone hasn't listed it yet".to_owned());
    };
    let shown = (|| {
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string("video/*").ok()?;
        env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&uri), JValue::Object(&m)]).ok()?;
        let pkg = env.new_string(KETCHI).ok()?;
        env.call_method(&intent, "setPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    match shown {
        Some(true) => None,
        _ => Some("KetChi didn't open it".to_owned()),
    }
}

/// Opens a moved video (a document in a picked folder) in KetChi.
pub fn watch_doc_in_ketchi(env: &mut JNIEnv, ctx: &JObject, doc: &str) -> Option<String> {
    let shown = (|| {
        let uri = parse_uri(env, doc)?;
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string("video/*").ok()?;
        env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&uri), JValue::Object(&m)]).ok()?;
        let pkg = env.new_string(KETCHI).ok()?;
        env.call_method(&intent, "setPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    (shown != Some(true)).then(|| "KetChi didn't open it".to_owned())
}

/// The system share sheet for a saved file.
pub fn share_file(env: &mut JNIEnv, ctx: &JObject, file: &Path) -> Option<String> {
    if !file.exists() {
        return Some("The file was moved or deleted".to_owned());
    }
    let Some(uri) = content_uri(env, ctx, file) else {
        failed(env);
        return Some("Share it from the Files app: the phone hasn't listed it yet".to_owned());
    };
    let m = mime(env, file);
    let ok = (|| {
        let action = env.new_string("android.intent.action.SEND").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string(&m).ok()?;
        env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&m)]).ok()?;
        let key = env.new_string("android.intent.extra.STREAM").ok()?;
        env.call_method(&intent, "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&uri)]).ok()?;
        // The receiving app gets read access through the clip as well (Android 10+ share sheet).
        let label = env.new_string("").ok()?;
        let clip = env.call_static_method("android/content/ClipData", "newRawUri", "(Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;", &[JValue::Object(&label), JValue::Object(&uri)]).ok()?.l().ok()?;
        env.call_method(&intent, "setClipData", "(Landroid/content/ClipData;)V", &[JValue::Object(&clip)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1)]).ok()?;
        chooser(env, ctx, &intent)
    })();
    failed(env);
    if ok == Some(true) { None } else { Some("Couldn't open the share sheet".to_owned()) }
}

/// The system share sheet for text (a link).
pub fn share_text(env: &mut JNIEnv, ctx: &JObject, text: &str) -> Option<String> {
    let ok = (|| {
        let action = env.new_string("android.intent.action.SEND").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let m = env.new_string("text/plain").ok()?;
        env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&m)]).ok()?;
        let key = env.new_string("android.intent.extra.TEXT").ok()?;
        let t = env.new_string(text).ok()?;
        env.call_method(&intent, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&t)]).ok()?;
        chooser(env, ctx, &intent)
    })();
    failed(env);
    if ok == Some(true) { None } else { Some("Couldn't open the share sheet".to_owned()) }
}

fn chooser(env: &mut JNIEnv, ctx: &JObject, intent: &JObject) -> Option<bool> {
    let c = env.call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(intent), JValue::Object(&JObject::null())]).ok()?.l().ok()?;
    env.call_method(&c, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAGS)]).ok()?;
    Some(start(env, ctx, &c))
}

/// The phone's Files app at the download's folder (or its Downloads list).
pub fn show_folder(env: &mut JNIEnv, ctx: &JObject, dir: &Path) -> Option<String> {
    let at = (|| {
        let rel = relative(env, dir)?;
        let auth = env.new_string("com.android.externalstorage.documents").ok()?;
        let doc = env.new_string(format!("primary:{rel}")).ok()?;
        let uri = env.call_static_method("android/provider/DocumentsContract", "buildDocumentUri", "(Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&auth), JValue::Object(&doc)]).ok()?.l().ok()?;
        let action = env.new_string("android.intent.action.VIEW").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let t = env.new_string("vnd.android.document/directory").ok()?;
        env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&uri), JValue::Object(&t)]).ok()?;
        // Only a new task: granting read access to a folder the app doesn't own makes Android
        // refuse the whole request.
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    if at == Some(true) {
        return None;
    }
    let downloads = (|| {
        let action = env.new_string("android.intent.action.VIEW_DOWNLOADS").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)]).ok()?;
        Some(start(env, ctx, &intent))
    })();
    failed(env);
    if downloads == Some(true) { None } else { Some("Open the Files app to see it".to_owned()) }
}

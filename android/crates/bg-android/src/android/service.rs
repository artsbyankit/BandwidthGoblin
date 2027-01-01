//! Keeping downloads going with the screen off: a foreground service (the `Service` class in
//! classes.dex, made by bg-dex; its methods are native and land here), a partial wake lock and
//! a Wi-Fi lock. All three exist only while something downloads, and go a few seconds after.
//!
//! While the app is in front, the screens say every frame how many downloads move
//! (`running`). Once it is hidden no frames are drawn, so a small worker thread, alive only
//! while the service is, reads the engine's saved list (engine.json, written whenever a
//! download changes) every few seconds instead, and the app's traffic counter for the speed.
//!
//! When nothing is downloading any more: the service and both locks go, a "Download finished"
//! notification stays (if notifications are on), and if the app isn't on screen the whole
//! process ends, so nothing at all is left running overnight.

use jni::objects::{GlobalRef, JClass, JObject, JValue};
use jni::sys::{jint, jobject};
use jni::{JNIEnv, JavaVM, NativeMethod};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// The app id: the debug app has its own, so it sits beside the signed app.
pub const PKG: &str = match option_env!("BG_DEBUG_APP") {
    Some(_) => "io.github.artsbyankit.bandwidthgoblin.debug",
    None => "io.github.artsbyankit.bandwidthgoblin",
};
const SERVICE: &str = "io.github.artsbyankit.bandwidthgoblin.Service";
const MAIN: &str = "io.github.artsbyankit.bandwidthgoblin.Main";
const NOTIFICATION_ID: i32 = 1;
/// After the last download stops: how long the service stays (in front / hidden).
const LINGER: Duration = Duration::from_secs(5);
/// Hidden: how often the saved list is read, and, should it be unreadable, how long the
/// traffic must be quiet (below QUIET_RATE bytes a second) before the service stops.
const READ_EVERY: Duration = Duration::from_secs(5);
const QUIET_HIDDEN: Duration = Duration::from_secs(60);
const QUIET_RATE: f64 = 4.0 * 1024.0;
const FINISHED_ID: i32 = 2;

struct Jvm {
    vm: JavaVM,
    /// The application context: starts and stops the service, owns the locks.
    app: GlobalRef,
    /// The activity, to close it when the app ends itself.
    activity: GlobalRef,
    /// The engine's saved list.
    list: Option<std::path::PathBuf>,
}

static JVM: OnceLock<Jvm> = OnceLock::new();
/// The notification channels were made (Android 8+ needs them before a notification shows).
static CHANNELS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Default)]
struct State {
    active: usize,
    speed: f64,
    notify: bool,
    /// The service was asked to run.
    running: bool,
    /// "Keep downloading in the background" is on.
    background: bool,
    /// When Android last refused to start the service (after its time limit, or from the
    /// background): not asked again for a while, rather than on every frame.
    refused_at: Option<Instant>,
    /// The running Service object, between onCreate and onDestroy.
    service: Option<GlobalRef>,
    wake: Option<GlobalRef>,
    wifi: Option<GlobalRef>,
    /// The last frame the screens drew, and when downloads last moved.
    last_frame: Option<Instant>,
    idle_since: Option<Instant>,
    /// The notification text on screen.
    shown: String,
    /// Which start this is: a worker from an earlier one leaves.
    generation: u64,
    /// Finished downloads in the saved list when the service started.
    done_at_start: usize,
}

static STATE: Mutex<State> = Mutex::new(State {
    active: 0,
    speed: 0.0,
    notify: true,
    running: false,
    background: true,
    refused_at: None,
    service: None,
    wake: None,
    wifi: None,
    last_frame: None,
    idle_since: None,
    shown: String::new(),
    generation: 0,
    done_at_start: 0,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Clears a pending Java exception; true if there was one.
fn cleared(env: &mut JNIEnv) -> bool {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return true;
    }
    false
}

/// Runs `f` on this thread with the application context (the thread stays attached).
pub(crate) fn with_app<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> Option<T>) -> Option<T> {
    let jvm = JVM.get()?;
    let mut env = jvm.vm.attach_current_thread_permanently().ok()?;
    let out = env.with_local_frame(32, |env| Ok::<_, jni::errors::Error>(f(env, jvm.app.as_obj()))).ok().flatten();
    cleared(&mut env);
    out
}

/// Binds the Service's native methods. Called once at start, before anything can start it.
pub fn init(env: &mut JNIEnv, activity: &JObject, list: Option<std::path::PathBuf>) -> Option<()> {
    let app = env.call_method(activity, "getApplicationContext", "()Landroid/content/Context;", &[]).ok()?.l().ok()?;
    let app = env.new_global_ref(app).ok()?;
    let vm = env.get_java_vm().ok()?;
    // Classes of the APK are found through the activity's class loader (FindClass on this
    // thread would only see the system's).
    let loader = env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]).ok()?.l().ok()?;
    let name = env.new_string(SERVICE).ok()?;
    let class = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)]).ok()?.l().ok()?;
    let class = JClass::from(class);
    let methods = [
        NativeMethod { name: "onCreate".into(), sig: "()V".into(), fn_ptr: on_create as *mut _ },
        NativeMethod { name: "onStartCommand".into(), sig: "(Landroid/content/Intent;II)I".into(), fn_ptr: on_start_command as *mut _ },
        NativeMethod { name: "onBind".into(), sig: "(Landroid/content/Intent;)Landroid/os/IBinder;".into(), fn_ptr: on_bind as *mut _ },
        NativeMethod { name: "onDestroy".into(), sig: "()V".into(), fn_ptr: on_destroy as *mut _ },
        NativeMethod { name: "onTimeout".into(), sig: "(II)V".into(), fn_ptr: on_timeout as *mut _ },
    ];
    env.register_native_methods(&class, &methods).ok()?;
    // Main.newIntent: called after a share reaches the running app; asks for a frame.
    let name = env.new_string(MAIN).ok()?;
    let main = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)]).ok()?.l().ok()?;
    let main = JClass::from(main);
    env.register_native_methods(
        &main,
        &[
            NativeMethod { name: "newIntent".into(), sig: "()V".into(), fn_ptr: new_intent as *mut _ },
            NativeMethod { name: "activityResult".into(), sig: "(IILandroid/content/Intent;)V".into(), fn_ptr: activity_result as *mut _ },
            NativeMethod { name: "destroying".into(), sig: "()V".into(), fn_ptr: destroying as *mut _ },
        ],
    )
    .ok()?;
    let activity = env.new_global_ref(activity).ok()?;
    let _ = JVM.set(Jvm { vm, app, activity, list });
    Some(())
}

/// The engine, shared with the app, for pausing and resuming from here (Battery Saver).
static ENGINE: OnceLock<std::sync::Arc<bg_engine::Engine>> = OnceLock::new();
/// The "Pause while Battery Saver is on" setting, told every frame.
static SAVER_PREF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Downloads this paused for Battery Saver (resumed when it ends), when it last looked, and a
/// message for the screens. Its own lock, never taken with STATE held by its own code.
static SAVER: Mutex<Saver> = Mutex::new(Saver { ids: Vec::new(), checked: None, notice: None, user_won: Vec::new() });

struct Saver {
    ids: Vec<u64>,
    checked: Option<Instant>,
    notice: Option<String>,
    /// Downloads the user resumed while Battery Saver is on: left alone until it next turns on.
    user_won: Vec<u64>,
}

fn saver() -> MutexGuard<'static, Saver> {
    SAVER.lock().unwrap_or_else(|p| p.into_inner())
}

/// The engine, once the screen has made it (the service's thread uses it too).
pub fn engine() -> Option<std::sync::Arc<bg_engine::Engine>> {
    ENGINE.get().cloned()
}

/// The request that keeps mobile data usable next to Wi-Fi (its callback), while held.
static CELLULAR: Mutex<Option<GlobalRef>> = Mutex::new(None);

/// With Wi-Fi on, Android keeps mobile data up only as a background network, which apps can't
/// send on. ConnectivityManager.requestNetwork for a cellular internet network brings it to the
/// front for this app, so connections bound to it go out; unregistering gives it back. Called
/// often: does something only when the wish changes.
pub fn want_cellular(on: bool) {
    let mut held = CELLULAR.lock().unwrap_or_else(|e| e.into_inner());
    if on == held.is_some() {
        return;
    }
    let done = with_app(|env, ctx| {
        let name = env.new_string("connectivity").ok()?;
        let cm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        if on {
            let builder = env.new_object("android/net/NetworkRequest$Builder", "()V", &[]).ok()?;
            // TRANSPORT_CELLULAR = 0, NET_CAPABILITY_INTERNET = 12.
            env.call_method(&builder, "addTransportType", "(I)Landroid/net/NetworkRequest$Builder;", &[JValue::Int(0)]).ok()?;
            env.call_method(&builder, "addCapability", "(I)Landroid/net/NetworkRequest$Builder;", &[JValue::Int(12)]).ok()?;
            let request = env.call_method(&builder, "build", "()Landroid/net/NetworkRequest;", &[]).ok()?.l().ok()?;
            let callback = env.new_object("android/net/ConnectivityManager$NetworkCallback", "()V", &[]).ok()?;
            env.call_method(&cm, "requestNetwork", "(Landroid/net/NetworkRequest;Landroid/net/ConnectivityManager$NetworkCallback;)V", &[JValue::Object(&request), JValue::Object(&callback)]).ok()?;
            *held = Some(env.new_global_ref(callback).ok()?);
            log::info!("asked for mobile data next to Wi-Fi");
        } else if let Some(callback) = held.take() {
            // Tried once: a failure here isn't tried again on every frame (the request ends
            // with the process anyway).
            env.call_method(&cm, "unregisterNetworkCallback", "(Landroid/net/ConnectivityManager$NetworkCallback;)V", &[JValue::Object(callback.as_obj())]).ok()?;
            log::info!("gave mobile data back");
        }
        Some(())
    });
    if done.is_none() && on {
        log::warn!("couldn't ask for mobile data next to Wi-Fi");
    }
}

/// The app's own data folder (where the engine keeps its list).
pub fn data_dir() -> Option<std::path::PathBuf> {
    JVM.get()?.list.as_ref()?.parent().map(|p| p.to_path_buf())
}

pub fn set_engine(engine: std::sync::Arc<bg_engine::Engine>) {
    let _ = ENGINE.set(engine);
}

pub fn set_saver_pause(on: bool) {
    SAVER_PREF.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A message about Battery Saver for the screens, once.
pub fn take_notice() -> Option<String> {
    saver().notice.take().or_else(super::mover::take_notice)
}

/// Android's Battery Saver (PowerManager.isPowerSaveMode).
fn power_save() -> Option<bool> {
    with_app(|env, ctx| {
        let name = env.new_string("power").ok()?;
        let pm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        env.call_method(&pm, "isPowerSaveMode", "()Z", &[]).ok()?.z().ok()
    })
}

/// Every 20 s while something downloads (or is held): with Battery Saver on (and the setting
/// on), pauses what is downloading; once it is off, resumes exactly those. Nothing is asked of
/// the phone while nothing downloads. True while downloads are held for Battery Saver.
fn saver_tick() -> bool {
    use bg_engine::Status;
    let now = Instant::now();
    let mut sv = saver();
    if sv.checked.is_some_and(|t| now - t < Duration::from_secs(20)) {
        return !sv.ids.is_empty();
    }
    sv.checked = Some(now);
    let Some(engine) = ENGINE.get() else { return false };
    let moving: Vec<u64> = engine
        .downloads()
        .into_iter()
        .filter(|d| matches!(d.status, Status::Queued | Status::Starting | Status::Downloading))
        .map(|d| d.id)
        .collect();
    if moving.is_empty() && sv.ids.is_empty() {
        return false;
    }
    let on = SAVER_PREF.load(std::sync::atomic::Ordering::Relaxed) && power_save() == Some(true);
    if on && !moving.is_empty() {
        let mut paused = false;
        for id in moving {
            if let Some(at) = sv.ids.iter().position(|i| *i == id) {
                // One this pause held is moving again: the user resumed it. Theirs wins.
                sv.ids.remove(at);
                sv.user_won.push(id);
            } else if !sv.user_won.contains(&id) {
                // A download that started since (or was going when Battery Saver came on).
                engine.pause(id);
                sv.ids.push(id);
                paused = true;
            }
        }
        if paused {
            sv.notice = Some("Paused while Battery Saver is on".to_owned());
        }
    } else if !on && (!sv.ids.is_empty() || !sv.user_won.is_empty()) {
        sv.user_won.clear();
        let held: Vec<u64> = sv.ids.drain(..).collect();
        for id in &held {
            engine.resume(*id);
        }
        if !held.is_empty() {
            sv.notice = Some("Battery Saver is off: downloads carry on".to_owned());
        }
    }
    !sv.ids.is_empty()
}

/// Something to call when the screen should draw again (set once eframe is up).
pub static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// A new intent came in since the activity's intent was last read.
pub static NEW_INTENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "system" fn new_intent(_env: JNIEnv, _this: JObject) {
    NEW_INTENT.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

/// The screen is closing for good. Android then waits for the screen's loop to stop, which it
/// never does (eframe doesn't end on that), and calls the app frozen after a few seconds. With
/// nothing downloading the process simply ends now; with downloads going the service keeps it
/// alive and they carry on.
extern "system" fn destroying(_env: JNIEnv, _this: JObject) {
    // The service may have been refused (then not running) while downloads still go: the
    // engine's own list says.
    // With "Keep downloading in the background" off, closing the app ends it, as before.
    let (running, background) = {
        let s = state();
        (s.running, s.background)
    };
    let downloading = running
        || (background && ENGINE.get().is_some_and(|e| e.downloads().iter().any(|d| matches!(d.status, bg_engine::Status::Downloading | bg_engine::Status::Starting | bg_engine::Status::Queued))));
    // A move into a picked folder still going: the process stays for it (it ends by itself later).
    if !downloading && !super::mover::busy() {
        log::info!("screen closed with nothing downloading: ending");
        exit_now();
    }
}

/// The request code of the file picker the app opens for a .torrent file.
pub const PICK_TORRENT: i32 = 0x4247;
/// The file the picker came back with (a content:// uri), until the next frame takes it.
pub static PICKED: Mutex<Option<GlobalRef>> = Mutex::new(None);
/// A .torrent copied in by a worker thread (Some(None): it wasn't a torrent), until a frame takes it.
pub static OPENED: Mutex<Vec<Option<std::path::PathBuf>>> = Mutex::new(Vec::new());

/// Copies an opened or picked .torrent (a content:// or file:// uri) into the app's cache on a
/// thread of its own: a file from Drive or Gmail streams over the network, and the screen must
/// not wait for it. The result goes to OPENED and the screen is woken.
pub fn copy_torrent_later(uri: GlobalRef) {
    let _ = std::thread::Builder::new().name("bg-open".into()).spawn(move || {
        let path = with_app(|env, ctx| super::files::copy_torrent(env, ctx, uri.as_obj()));
        OPENED.lock().unwrap_or_else(|e| e.into_inner()).push(path);
        NEW_INTENT.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(wake) = WAKE.get() {
            wake();
        }
    });
}
/// The request code of the folder picker (a place to save).
pub const PICK_FOLDER: i32 = 0x4246;
/// The folder picked there (its tree uri, access kept), until the next frame takes it.
pub static PICKED_FOLDER: Mutex<Option<String>> = Mutex::new(None);

extern "system" fn activity_result(mut env: JNIEnv, _this: JObject, request: jint, result: jint, data: JObject) {
    // RESULT_OK = -1.
    if result != -1 || data.is_null() {
        return;
    }
    if request == PICK_FOLDER {
        // Keep the access after the app restarts (read and write = 3), then hand it on.
        let tree = (|| {
            let uri = env.call_method(&data, "getData", "()Landroid/net/Uri;", &[]).ok()?.l().ok()?;
            if uri.is_null() {
                return None;
            }
            let app = &JVM.get()?.app;
            let resolver = env.call_method(app.as_obj(), "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
            env.call_method(&resolver, "takePersistableUriPermission", "(Landroid/net/Uri;I)V", &[JValue::Object(&uri), JValue::Int(3)]).ok()?;
            let s = env.call_method(&uri, "toString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
            env.get_string(&s.into()).ok().map(String::from)
        })();
        cleared(&mut env);
        if let Some(tree) = tree {
            *PICKED_FOLDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(tree);
            NEW_INTENT.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(wake) = WAKE.get() {
                wake();
            }
        }
        return;
    }
    if request != PICK_TORRENT {
        return;
    }
    let uri = env.call_method(&data, "getData", "()Landroid/net/Uri;", &[]).ok().and_then(|v| v.l().ok()).filter(|u| !u.is_null());
    cleared(&mut env);
    if let Some(uri) = uri.and_then(|u| env.new_global_ref(u).ok()) {
        *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(uri);
        NEW_INTENT.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(wake) = WAKE.get() {
            wake();
        }
    }
}

extern "system" fn on_create(mut env: JNIEnv, this: JObject) {
    let Ok(me) = env.new_global_ref(&this) else { return };
    let (text, notify) = {
        let mut s = state();
        s.service = Some(me);
        let t = text(s.active, s.speed);
        s.shown = t.clone();
        (t, s.notify)
    };
    let _ = env.with_local_frame(16, |env| {
        if let Some(n) = notification(env, &this, &text, notify) {
            let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").and_then(|v| v.i()).unwrap_or(26);
            // FOREGROUND_SERVICE_TYPE_DATA_SYNC = 1 (Android 10+ takes the type here).
            let _ = if sdk >= 29 {
                env.call_method(&this, "startForeground", "(ILandroid/app/Notification;I)V", &[JValue::Int(NOTIFICATION_ID), JValue::Object(&n), JValue::Int(1)])
            } else {
                env.call_method(&this, "startForeground", "(ILandroid/app/Notification;)V", &[JValue::Int(NOTIFICATION_ID), JValue::Object(&n)])
            };
        }
        Ok::<_, jni::errors::Error>(())
    });
    if cleared(&mut env) {
        log::warn!("the download service could not start in front");
    }
}

extern "system" fn on_start_command(_env: JNIEnv, _this: JObject, _intent: JObject, _flags: jint, _id: jint) -> jint {
    // START_NOT_STICKY: if Android ends the app, it doesn't bring an empty service back.
    2
}

extern "system" fn on_bind(_env: JNIEnv, _this: JObject, _intent: JObject) -> jobject {
    std::ptr::null_mut()
}

extern "system" fn on_destroy(_env: JNIEnv, _this: JObject) {
    let mut s = state();
    s.service = None;
    s.running = false;
}

/// Android 15+ gives a data-sync service six hours a day; when they are up, it stops cleanly.
extern "system" fn on_timeout(mut env: JNIEnv, this: JObject, _a: jint, _b: jint) {
    let _ = env.call_method(&this, "stopSelf", "()V", &[]);
    cleared(&mut env);
    stop(&mut state());
}

/// "Downloading 2 files · 4.1 MB/s".
fn text(active: usize, speed: f64) -> String {
    let files = match active {
        0 => "Downloading".to_owned(),
        1 => "Downloading 1 file".to_owned(),
        n => format!("Downloading {n} files"),
    };
    if speed >= 1024.0 * 1024.0 {
        format!("{files} · {:.1} MB/s", speed / (1024.0 * 1024.0))
    } else if speed >= 1024.0 {
        format!("{files} · {:.0} KB/s", speed / 1024.0)
    } else {
        files
    }
}

/// An ongoing, silent notification that opens the app when tapped. `quiet` (notifications off
/// in Settings) puts it in the least visible channel: Android still needs one for the service.
fn notification<'a>(env: &mut JNIEnv<'a>, ctx: &JObject, text: &str, loud: bool) -> Option<JObject<'a>> {
    build(env, ctx, text, if loud { "downloads" } else { "quiet" }, true)
}

/// A notification on `channel`: ongoing (the service's) or one that goes when tapped.
fn build<'a>(env: &mut JNIEnv<'a>, ctx: &JObject, text: &str, channel: &str, ongoing: bool) -> Option<JObject<'a>> {
    let service = env.new_string("notification").ok()?;
    let nm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)]).ok()?.l().ok()?;
    // No lock here: callers may hold STATE already (finish does), and a std Mutex taken twice on
    // one thread waits for ever. The channels flag is its own atomic.
    if !CHANNELS.load(std::sync::atomic::Ordering::Relaxed) {
        // IMPORTANCE_LOW 2 (no sound), IMPORTANCE_MIN 1 (folded away).
        // "finished": IMPORTANCE_DEFAULT 3 (shows in the status bar), its sound taken away.
        for (id, name, importance) in [("downloads", "Downloads", 2), ("quiet", "Downloads (quiet)", 1), ("finished", "Finished downloads", 3)] {
            let silent = id == "finished";
            let id = env.new_string(id).ok()?;
            let name = env.new_string(name).ok()?;
            let ch = env.new_object("android/app/NotificationChannel", "(Ljava/lang/String;Ljava/lang/CharSequence;I)V", &[JValue::Object(&id), JValue::Object(&name), JValue::Int(importance)]).ok()?;
            let _ = env.call_method(&ch, "setShowBadge", "(Z)V", &[JValue::Bool(silent as u8)]);
            if silent {
                let _ = env.call_method(&ch, "setSound", "(Landroid/net/Uri;Landroid/media/AudioAttributes;)V", &[JValue::Object(&JObject::null()), JValue::Object(&JObject::null())]);
            }
            env.call_method(&nm, "createNotificationChannel", "(Landroid/app/NotificationChannel;)V", &[JValue::Object(&ch)]).ok()?;
        }
        CHANNELS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let channel = env.new_string(channel).ok()?;
    let b = env.new_object("android/app/Notification$Builder", "(Landroid/content/Context;Ljava/lang/String;)V", &[JValue::Object(ctx), JValue::Object(&channel)]).ok()?;
    // The app's own cat face in the status bar; the system's download arrow if it can't be found.
    let own = (|| {
        let res = env.call_method(ctx, "getResources", "()Landroid/content/res/Resources;", &[]).ok()?.l().ok()?;
        let pkg = env.call_method(ctx, "getPackageName", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        let (name, kind) = (env.new_string("ic_stat_goblin").ok()?, env.new_string("drawable").ok()?);
        let id = env.call_method(&res, "getIdentifier", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I", &[JValue::Object(&name), JValue::Object(&kind), JValue::Object(&pkg)]).ok()?.i().ok()?;
        (id != 0).then_some(id)
    })();
    cleared(env);
    let icon = match own {
        Some(id) => id,
        None => env.get_static_field("android/R$drawable", if ongoing { "stat_sys_download" } else { "stat_sys_download_done" }, "I").ok()?.i().ok()?,
    };
    env.call_method(&b, "setSmallIcon", "(I)Landroid/app/Notification$Builder;", &[JValue::Int(icon)]).ok()?;
    let title = env.new_string(text).ok()?;
    env.call_method(&b, "setContentTitle", "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;", &[JValue::Object(&title)]).ok()?;
    for (m, v) in [("setOngoing", ongoing), ("setAutoCancel", !ongoing), ("setOnlyAlertOnce", true), ("setShowWhen", !ongoing)] {
        env.call_method(&b, m, "(Z)Landroid/app/Notification$Builder;", &[JValue::Bool(v as u8)]).ok()?;
    }
    // Tapping it brings the app back.
    let pm = env.call_method(ctx, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[]).ok()?.l().ok()?;
    let pkg = env.new_string(PKG).ok()?;
    let launch = env.call_method(&pm, "getLaunchIntentForPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg)]).ok()?.l().ok()?;
    if !launch.is_null() {
        // FLAG_IMMUTABLE | FLAG_UPDATE_CURRENT.
        let pi = env
            .call_static_method("android/app/PendingIntent", "getActivity", "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;", &[JValue::Object(ctx), JValue::Int(0), JValue::Object(&launch), JValue::Int(0x0400_0000 | 0x0800_0000)])
            .ok()?
            .l()
            .ok()?;
        env.call_method(&b, "setContentIntent", "(Landroid/app/PendingIntent;)Landroid/app/Notification$Builder;", &[JValue::Object(&pi)]).ok()?;
    }
    env.call_method(&b, "build", "()Landroid/app/Notification;", &[]).ok()?.l().ok()
}

/// Shows new text on the notification (from any thread).
fn update(text: &str, loud: bool) {
    with_app(|env, ctx| {
        let n = notification(env, ctx, text, loud)?;
        let service = env.new_string("notification").ok()?;
        let nm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)]).ok()?.l().ok()?;
        env.call_method(&nm, "notify", "(ILandroid/app/Notification;)V", &[JValue::Int(NOTIFICATION_ID), JValue::Object(&n)]).ok().map(|_| ())
    });
}

fn service_intent<'a>(env: &mut JNIEnv<'a>) -> Option<JObject<'a>> {
    let intent = env.new_object("android/content/Intent", "()V", &[]).ok()?;
    let pkg = env.new_string(PKG).ok()?;
    let class = env.new_string(SERVICE).ok()?;
    env.call_method(&intent, "setClassName", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg), JValue::Object(&class)]).ok()?;
    Some(intent)
}

/// Starts the service and takes the locks.
fn start(s: &mut State) {
    if s.refused_at.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
        return;
    }
    let ok = with_app(|env, ctx| {
        let intent = service_intent(env)?;
        env.call_method(ctx, "startForegroundService", "(Landroid/content/Intent;)Landroid/content/ComponentName;", &[JValue::Object(&intent)]).ok()?;
        if cleared(env) {
            return None;
        }
        Some(())
    });
    if ok.is_none() {
        // Android 12+ refuses while the app is in the background, and 15 after the data-sync
        // time limit: tried again in 30 s, not on every frame.
        s.refused_at = Some(Instant::now());
        return;
    }
    s.refused_at = None;
    s.running = true;
    s.generation += 1;
    s.done_at_start = read_list().map_or(0, |l| l.done);
    take_locks(s);
    let generation = s.generation;
    std::thread::Builder::new().name("bg-service".into()).spawn(move || worker(generation)).ok();
}

/// Stops the service and lets go of the locks.
fn stop(s: &mut State) {
    if s.running {
        with_app(|env, ctx| {
            let intent = service_intent(env)?;
            env.call_method(ctx, "stopService", "(Landroid/content/Intent;)Z", &[JValue::Object(&intent)]).ok().map(|_| ())
        });
    }
    s.running = false;
    s.idle_since = None;
    release_locks(s);
}

/// Lets go of the wake and Wi-Fi locks.
fn release_locks(s: &mut State) {
    for lock in [s.wake.take(), s.wifi.take()].into_iter().flatten() {
        with_app(|env, _| {
            let held = env.call_method(lock.as_obj(), "isHeld", "()Z", &[]).ok()?.z().ok()?;
            if held {
                env.call_method(lock.as_obj(), "release", "()V", &[]).ok()?;
            }
            Some(())
        });
    }
}

fn take_locks(s: &mut State) {
    if s.wake.is_none() {
        s.wake = with_app(|env, ctx| {
            let name = env.new_string("power").ok()?;
            let pm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
            let tag = env.new_string("BandwidthGoblin:download").ok()?;
            // PARTIAL_WAKE_LOCK = 1: the processor stays on, the screen may go off.
            let lock = env.call_method(&pm, "newWakeLock", "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;", &[JValue::Int(1), JValue::Object(&tag)]).ok()?.l().ok()?;
            env.call_method(&lock, "setReferenceCounted", "(Z)V", &[JValue::Bool(0)]).ok()?;
            // A time limit, renewed by the worker, so a lost lock can never keep the phone awake.
            env.call_method(&lock, "acquire", "(J)V", &[JValue::Long(10 * 60 * 1000)]).ok()?;
            env.new_global_ref(lock).ok()
        });
    }
    if s.wifi.is_none() {
        s.wifi = with_app(|env, ctx| {
            let name = env.new_string("wifi").ok()?;
            let wm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
            if wm.is_null() {
                return None;
            }
            let tag = env.new_string("BandwidthGoblin:download").ok()?;
            // WIFI_MODE_FULL_HIGH_PERF = 3: Wi-Fi doesn't drop to power save with the screen off.
            let lock = env.call_method(&wm, "createWifiLock", "(ILjava/lang/String;)Landroid/net/wifi/WifiManager$WifiLock;", &[JValue::Int(3), JValue::Object(&tag)]).ok()?.l().ok()?;
            env.call_method(&lock, "setReferenceCounted", "(Z)V", &[JValue::Bool(0)]).ok()?;
            env.call_method(&lock, "acquire", "()V", &[]).ok()?;
            env.new_global_ref(lock).ok()
        });
    }
}

/// Told every frame the screens draw.
pub fn running(active: usize, speed: f64, notify: bool, background: bool) {
    let now = Instant::now();
    // Downloads held for Battery Saver keep the service (not its locks) until they carry on.
    let held = saver_tick();
    let active = if held { active.max(1) } else { active };
    let mut s = state();
    s.last_frame = Some(now);
    s.active = active;
    s.speed = speed;
    s.notify = notify;
    s.background = background;
    if active > 0 {
        s.idle_since = None;
        if !s.running && background {
            start(&mut s);
        }
    } else if s.running {
        let since = *s.idle_since.get_or_insert(now);
        if now - since >= LINGER {
            finish(&mut s, false);
        }
    }
    if s.running && !background {
        stop(&mut s);
    }
}

/// The app's own bytes in and out so far (TrafficStats counts per app, no permission needed).
fn own_bytes() -> Option<f64> {
    with_app(|env, _| {
        let uid = env.call_static_method("android/os/Process", "myUid", "()I", &[]).ok()?.i().ok()?;
        let rx = env.call_static_method("android/net/TrafficStats", "getUidRxBytes", "(I)J", &[JValue::Int(uid)]).ok()?.j().ok()?;
        // Bytes in only: a torrent's uploads are not download speed.
        (rx >= 0).then_some(rx as f64)
    })
}

/// What the engine's saved list says: downloads still going (queued, starting or
/// downloading; paused ones don't count) and finished ones.
struct List {
    active: usize,
    done: usize,
}

fn read_list() -> Option<List> {
    let text = std::fs::read_to_string(JVM.get()?.list.as_ref()?).ok()?;
    let count = |s: &str| text.matches(&format!("\"status\":\"{s}\"")).count();
    Some(List { active: count("Queued") + count("Starting") + count("Downloading"), done: count("Completed") })
}

/// The app is on screen (Android's importance for this process: foreground or visible). An idle
/// app draws no frames, so the frame clock alone can't tell.
fn in_front() -> bool {
    with_app(|env, _| {
        let info = env.new_object("android/app/ActivityManager$RunningAppProcessInfo", "()V", &[]).ok()?;
        env.call_static_method("android/app/ActivityManager", "getMyMemoryState", "(Landroid/app/ActivityManager$RunningAppProcessInfo;)V", &[JValue::Object(&info)]).ok()?;
        let importance = env.get_field(&info, "importance", "I").ok()?.i().ok()?;
        Some(importance == 100 || importance == 200)
    })
    .unwrap_or(false)
}

/// Nothing downloads any more: the service and locks go, a "finished" notification stays (with
/// notifications on), and with the app off screen the process ends.
fn finish(s: &mut State, hidden: bool) {
    let finished = read_list().map_or(0, |l| l.done.saturating_sub(s.done_at_start));
    let notify = s.notify;
    stop(s);
    with_app(|env, ctx| {
        // Finished downloads bound for a picked folder go there before the app may end.
        if let Some(engine) = ENGINE.get() {
            super::mover::run(env, ctx, engine);
        }
        super::files::publish_finished(env, ctx);
        Some(())
    });
    if notify && finished > 0 {
        let text = if finished == 1 { "Download finished".to_owned() } else { format!("{finished} downloads finished") };
        with_app(|env, ctx| {
            let n = build(env, ctx, &text, "finished", false)?;
            let service = env.new_string("notification").ok()?;
            let nm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service)]).ok()?.l().ok()?;
            env.call_method(&nm, "notify", "(ILandroid/app/Notification;)V", &[JValue::Int(FINISHED_ID), JValue::Object(&n)]).ok().map(|_| ())
        });
    }
    if hidden {
        // The settings were saved when the app went off screen; the engine saves each
        // download as it changes. Close the task and end the process: nothing stays running.
        log::info!("all downloads done with the app hidden: ending");
        if let Some(jvm) = JVM.get() {
            with_app(|env, _| env.call_method(jvm.activity.as_obj(), "finishAndRemoveTask", "()V", &[]).ok().map(|_| ()));
        }
        std::thread::sleep(Duration::from_millis(500));
        exit_now();
    }
}

/// Alive while the service runs: keeps the notification current (at most once a second, only
/// when its text changes) and, with the app hidden, reads the saved list every few seconds and
/// finishes (see `finish`) once nothing downloads.
fn worker(generation: u64) {
    let mut last_bytes = own_bytes();
    let mut last_at = Instant::now();
    let mut quiet_since: Option<Instant> = None;
    let mut idle_since: Option<Instant> = None;
    let mut read_at = Instant::now();
    let mut renewed = Instant::now();
    let mut held = false;
    loop {
        // Held for Battery Saver: nothing moves, so wake rarely.
        std::thread::sleep(Duration::from_secs(if held { 10 } else { 1 }));
        held = saver_tick();
        let bytes = own_bytes();
        let now = Instant::now();
        let rate = match (bytes, last_bytes) {
            (Some(b), Some(a)) => (b - a).max(0.0) / (now - last_at).as_secs_f64().max(0.1),
            _ => 0.0,
        };
        last_bytes = bytes;
        last_at = now;
        let mut s = state();
        if !s.running || s.generation != generation {
            return;
        }
        // Held for Battery Saver: no wake or Wi-Fi lock (nothing to do); back when it ends.
        if held {
            release_locks(&mut s);
        } else if s.wake.is_none() {
            take_locks(&mut s);
        }
        let shown = s.last_frame.is_some_and(|t| now - t < Duration::from_secs(2));
        let (active, speed) = if shown {
            quiet_since = None;
            idle_since = None;
            (s.active, s.speed)
        } else {
            if now - read_at >= READ_EVERY {
                read_at = now;
                match read_list() {
                    Some(list) => {
                        s.active = list.active;
                        // An idle screen draws no frames: ask Android whether the app is in
                        // front before ending it.
                        // A finished download may still be moving into a picked folder: the
                        // service (and the process) stay until that is done.
                        super::mover::kick();
                        if list.active == 0 && !held && !in_front() && !super::mover::busy() {
                            let since = *idle_since.get_or_insert(now);
                            if now - since >= LINGER {
                                finish(&mut s, true);
                                return;
                            }
                        } else {
                            idle_since = None;
                        }
                    }
                    // No saved list to go by: stop the service once the traffic has been quiet a
                    // while, but leave the process be (something may still be waiting).
                    None if rate < QUIET_RATE && !held => {
                        let since = *quiet_since.get_or_insert(now);
                        if now - since >= QUIET_HIDDEN {
                            stop(&mut s);
                            return;
                        }
                    }
                    None => quiet_since = None,
                }
            }
            (s.active, rate)
        };
        if now - renewed > Duration::from_secs(60) {
            renewed = now;
            if let Some(lock) = s.wake.clone() {
                with_app(|env, _| env.call_method(lock.as_obj(), "acquire", "(J)V", &[JValue::Long(10 * 60 * 1000)]).ok().map(|_| ()));
            }
        }
        let t = if held { "Paused while Battery Saver is on".to_owned() } else { text(active, speed) };
        if t != s.shown && s.service.is_some() {
            s.shown = t.clone();
            let loud = s.notify;
            drop(s);
            update(&t, loud);
        }
    }
}

/// Ends the process at once. `exit` runs the libraries' clean-up first, which can wait on the
/// main thread while that one waits for the closing screen: a freeze Android calls "not
/// responding". Everything worth keeping is saved by now (settings when the app went off
/// screen; the engine as each download changes).
pub fn exit_now() -> ! {
    // The engine writes its list every few seconds; a change from the last moment (a download
    // just removed or paused) is written now, as _exit skips the engine's own clean-up.
    if let Some(engine) = ENGINE.get() {
        engine.save();
    }
    extern "C" {
        fn _exit(code: i32) -> !;
    }
    // SAFETY: _exit only ends the process.
    unsafe { _exit(0) }
}

/// The app is back in front: a start Android refused (in the background) may be tried at once.
pub fn back_in_front() {
    state().refused_at = None;
}

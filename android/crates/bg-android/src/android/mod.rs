use bg_ui::demo::Demo;
use bg_ui::model::{Backend, Host};
use bg_ui::{App, Platform};
use winit::platform::android::activity::AndroidApp;

mod debuglog;
pub(crate) mod files;
mod mover;

/// Saving into a folder picked with Android's folder picker (mover.rs): "Choose a folder…" in the
/// folder lists. The download lands in Download/BandwidthGoblin first and is moved over when
/// finished (copy, check, then delete; see mover.rs). Turned on for 2.1.3 by the user's choice.
const FOLDER_PICKER: bool = true;
mod service;

#[no_mangle]
fn android_main(app: AndroidApp) {
    // Release builds log only warnings and errors, and nothing the app logs names a link or a file.
    // A test build can ask for more at build time (BG_LOG=info or debug); releases never set it.
    // The debug app ("BandwidthGoblin Debug") logs everything, also to a file (debuglog.rs).
    let level = match option_env!("BG_LOG") {
        _ if debuglog::ON => log::LevelFilter::Debug,
        Some("debug") => log::LevelFilter::Debug,
        Some("info") => log::LevelFilter::Info,
        _ if cfg!(debug_assertions) => log::LevelFilter::Info,
        _ => log::LevelFilter::Warn,
    };
    debuglog::init(level, app.external_data_path().or_else(|| app.internal_data_path()));
    log::info!("starting {} {}", service::PKG, env!("CARGO_PKG_VERSION"));
    if with_env(&app, |env, activity| publish_share_shortcut(env, activity)).is_none() {
        log::info!("share shortcut not published (Android 10+ only, or refused)");
    }
    debuglog::watch();
    // Test builds: can this app tie a socket to a network's interface (SO_BINDTODEVICE)?
    if option_env!("BG_LOG").is_some() {
        probe_binding();
    }
    // The download service's methods are bound before anything can start it.
    let list = app.internal_data_path().map(|d| d.join("engine").join("engine.json"));
    if with_env(&app, |env, activity| service::init(env, activity, list.clone())).is_none() {
        log::warn!("the download service is not available");
    }
    let options = eframe::NativeOptions { android_app: Some(app.clone()), ..Default::default() };
    let result = eframe::run_native("BandwidthGoblin", options, Box::new(move |_cc| {
        let host = AndroidHost::new(app.clone());
        let mut backend = engine(&app, &host);
        let ctx = _cc.egui_ctx.clone();
        let wake = ctx.clone();
        let _ = service::WAKE.set(Box::new(move || wake.request_repaint()));
        backend.set_waker(Box::new(move || ctx.request_repaint()));
        Ok(Box::new(Shell {
            host,
            app,
            ui: App::new(),
            backend,
            reduce_motion: None,
            font_scale: None,
            read_at: 0.0,
            cleaned_at: f64::NEG_INFINITY,
            probed: false,
            last_frame: 0.0,
            bars: None,
            bars_dark: None,
            keyboard: Keyboard::default(),
        }))
    }));
    if let Err(e) = result {
        log::error!("eframe stopped: {e}");
    }
    // Only one event loop can ever run in a process: once the window is gone for good
    // (Back), the process ends, so the next launch starts afresh instead of a blank screen.
    service::exit_now();
}

/// The real engine: its list and saved progress in the app's own storage, downloads in
/// the phone's Download/BandwidthGoblin. Should it fail to start, the stand-in keeps the
/// screens usable and the log says why.
fn engine(app: &AndroidApp, host: &AndroidHost) -> Box<dyn Backend> {
    // Every socket the engine opens for a network is tied to it the Android way (apps may not
    // bind to an interface). The handles are read first, so the very first connections find them.
    let _ = networks(app);
    bg_engine::set_socket_hook(tag_socket);
    let data = app.internal_data_path().unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp")).join("engine");
    let downloads = host
        .folders()
        .into_iter()
        .next()
        .map(|(_, path)| std::path::PathBuf::from(path))
        .unwrap_or_else(|| data.join("downloads"));
    let _ = std::fs::create_dir_all(&downloads);
    let mut backend: Box<dyn Backend> = match bg_engine::CoreBackend::new(data, downloads) {
        Ok(core) => {
            // The background worker pauses for Battery Saver with the app hidden.
            service::set_engine(core.engine());
            Box::new(core)
        }
        Err(e) => {
            log::error!("engine did not start: {e}");
            Box::new(Demo::new())
        }
    };
    // The phone's internet networks before anything can start, so a saved download never
    // goes out over the carrier's calling channel at launch.
    backend.set_platform_networks(networks(app));
    backend
}

/// The on-screen keyboard: whether it was wanted last frame, its overlap, and the window's
/// height without it (to tell how much Android already shrank the window for it).
#[derive(Default)]
struct Keyboard {
    wanted: bool,
    /// Pixels of the window the keyboard covers, and when that was last read.
    overlap: f32,
    read_at: f64,
    /// The window's size in pixels with the keyboard down.
    full: Option<(u32, u32)>,
}

struct Shell {
    app: AndroidApp,
    ui: App,
    backend: Box<dyn Backend>,
    host: AndroidHost,
    /// The phone's animation and text-size settings, and when they were last read.
    reduce_motion: Option<bool>,
    font_scale: Option<f32>,
    read_at: f64,
    /// When the copies of opened .torrent files were last tidied.
    cleaned_at: f64,
    /// The test build's network check has run.
    probed: bool,
    /// When the last frame was drawn: a long gap means the app was hidden and is back.
    last_frame: f64,
    /// The status bar, navigation bar and camera cutout, in pixels (left, top, right,
    /// bottom), and the screen size they were read for: read again when it turns.
    bars: Option<([i32; 4], (u32, u32))>,
    /// The theme the status and navigation bar icons were last set for.
    bars_dark: Option<bool>,
    keyboard: Keyboard,
}

impl eframe::App for Shell {
    /// egui grows its glyph atlas up to the GPU's largest texture (it reached 128 MB on the
    /// desktop); 4096 is plenty for a phone's text and keeps memory low.
    fn raw_input_hook(&mut self, _ctx: &eframe::egui::Context, raw_input: &mut eframe::egui::RawInput) {
        raw_input.max_texture_side = Some(raw_input.max_texture_side.unwrap_or(4096).min(4096));
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Hidden, the app draws nothing and asks the phone nothing: eframe drops the window and
        // no frames come. Back in front after a gap, everything is read again at once.
        let t = ctx.input(|i| i.time);
        let back = t - self.last_frame > 1.5;
        self.last_frame = t;
        if back {
            self.host.shared_at = None;
            service::back_in_front();
            // Permissions read fresh: the user may have changed them in Android's settings.
            self.host.notes_cache = None;
            self.host.battery_cache = None;
        }
        // Animation and text-size settings: read again every few seconds (a frame drawn after
        // a change in the phone's settings picks it up without a restart).
        if back || t - self.read_at > 3.0 || self.reduce_motion.is_none() {
            self.read_at = t;
            self.reduce_motion = Some(animations_off(&self.app).unwrap_or(false));
            self.font_scale = Some(font_scale(&self.app).unwrap_or(1.0));
            // Which networks reach the internet, as Android sees them (not the carrier's
            // calling channel), named as the phone names them.
            self.backend.set_platform_networks(networks(&self.app));
            // Test builds: once, try tying a socket to each network the Android way.
            if option_env!("BG_LOG").is_some() && !self.probed {
                self.probed = true;
                probe_tagging();
            }
        }
        // Copies of opened or picked .torrent files: kept while a download still needs one
        // (the engine reads it when the torrent starts), removed once none does.
        // Finished downloads bound for a picked folder: moved there (cheap when none wait).
        if t - self.read_at < 0.05 {
            if let Some(engine) = service::engine() {
                with_env(&self.app, |env, activity| {
                    mover::run(env, activity, &engine);
                    Some(())
                });
            }
        }
        if t - self.cleaned_at > 60.0 {
            self.cleaned_at = t;
            let wanted: Vec<String> = self.backend.items().into_iter().filter(|i| i.status != bg_ui::model::St::Done).map(|i| i.url).collect();
            if let Some(dir) = with_env(&self.app, |env, activity| files::opened_dir(env, activity)) {
                files::tidy_opened(&dir, &wanted);
            }
        }
        let reduce_motion = self.reduce_motion.unwrap_or(false);
        // The phone's text size: everything grows with it, but never below a 320-pt-wide
        // screen, the narrowest the layouts are made for.
        let scale = self.font_scale.unwrap_or(1.0);
        let width = ctx.content_rect().width() * ctx.zoom_factor();
        let zoom = scale.clamp(1.0, (width / 320.0).max(1.0));
        if (ctx.zoom_factor() - zoom).abs() > 0.01 {
            ctx.set_zoom_factor(zoom);
        }
        let dark = matches!(self.app.config().ui_mode_night(), ndk::configuration::UiModeNight::Yes);
        // The part of the window the system bars do not cover, in pixels; egui works in points.
        let ppp = ctx.pixels_per_point();
        // Android 15 draws every app edge to edge and NativeActivity then reports the whole
        // window as free, so the bars' own sizes are asked for as well; the larger wins.
        let content = self.app.content_rect();
        let screen = ctx.content_rect();
        let size = ((screen.width() * ppp) as u32, (screen.height() * ppp) as u32);
        if self.bars.is_none_or(|(_, at)| at != size) || t - self.read_at < 0.01 {
            if let Some(b) = system_bars(&self.app) {
                self.bars = Some((b, size));
            }
        }
        let [bl, bt, br, bb] = self.bars.map_or([0; 4], |(b, _)| b).map(|px| px.max(0) as f32 / ppp);
        let inset_top = (content.top as f32 / ppp).max(bt);
        let inset_bottom = if content.bottom > content.top { (screen.height() - content.bottom as f32 / ppp).max(bb) } else { bb };
        let inset_left = (content.left as f32 / ppp).max(bl);
        let inset_right = if content.right > content.left { (screen.width() - content.right as f32 / ppp).max(br) } else { br };
        let inset_keyboard = self.keyboard(&ctx, t, size, self.bars.map_or(0, |(b, _)| b[3]));
        self.ui.frame(ui, Platform { dark, reduce_motion, inset_top, inset_bottom, inset_left, inset_right, inset_keyboard: inset_keyboard / ppp }, self.backend.as_mut(), &mut self.host);
        // The clock, signal and battery icons (and the navigation bar's) follow the app's
        // theme, the in-app switch included: light icons on dark, dark icons on light.
        let shown = self.ui.is_dark();
        if self.bars_dark != Some(shown) {
            self.bars_dark = Some(shown);
            if bar_icons(&self.app, shown).is_none() {
                log::warn!("could not set the system bar icons");
            }
        }
    }
}

impl Shell {
    /// Raises the keyboard when a box wants typing and lowers it when none does, and says how
    /// much of the window it covers (pixels): the part over the navigation bar, and whatever
    /// Android already took off the window for it, don't count.
    fn keyboard(&mut self, ctx: &eframe::egui::Context, t: f64, size: (u32, u32), nav_px: i32) -> f32 {
        let wants = ctx.egui_wants_keyboard_input();
        if wants != self.keyboard.wanted {
            self.keyboard.wanted = wants;
            if wants {
                self.app.show_soft_input(false);
            } else {
                self.app.hide_soft_input(false);
            }
            self.keyboard.read_at = f64::MIN;
        }
        // Read every frame while it matters, otherwise twice a second.
        if wants || self.keyboard.overlap > 0.0 || t - self.keyboard.read_at > 0.5 {
            self.keyboard.read_at = t;
            let ime = ime_bottom(&self.app).unwrap_or(0);
            if ime <= 0 {
                self.keyboard.full = Some(size);
                self.keyboard.overlap = 0.0;
            } else {
                let shrunk = match self.keyboard.full {
                    Some((w, h)) if w == size.0 => h.saturating_sub(size.1) as i32,
                    _ => 0,
                };
                self.keyboard.overlap = (ime - nav_px.max(0) - shrunk).max(0) as f32;
                if self.keyboard.overlap > 0.0 {
                    ctx.request_repaint();
                }
            }
        }
        self.keyboard.overlap
    }
}

/// The phone itself: the clipboard (ClipboardManager), shared links, opening and sharing
/// files, and keeping downloads going in the background.
struct AndroidHost {
    app: AndroidApp,
    folders: std::sync::OnceLock<Vec<(String, String)>>,
    /// When the activity's intent was last read for a shared link (None: read it now).
    shared_at: Option<std::time::Instant>,
    /// A message for the user from the last Open, Share or Show in folder.
    notice: Option<String>,
    /// A link has come in from the Firefox extension (bandwidthgoblin://add?url=…).
    extension_seen: bool,
    /// Settings' Allow already put the system's notification question once this run.
    asked_from_settings: bool,
    /// Whether KetChi is installed, and when that was last looked up (looked up again every 5 s).
    ketchi: Option<(std::time::Instant, bool)>,
    /// The folders picked with the phone's picker that the app can still write to (None: ask again).
    picked: std::sync::Mutex<Option<Vec<(String, String)>>>,
    /// The last shared link came from a VIEW (web page, link): the sheet opens for it.
    must_ask: bool,
    /// Mobile data is switched on for downloads.
    mobile_wanted: bool,
    /// The last answers about notifications and battery use, and when they were read.
    notes_cache: Option<(std::time::Instant, Option<bool>)>,
    battery_cache: Option<(std::time::Instant, Option<bool>)>,
    /// Downloads going at the last frame (MAX before the first).
    last_active: usize,
}

impl AndroidHost {
    fn new(app: AndroidApp) -> Self {
        AndroidHost { app, folders: Default::default(), shared_at: None, notice: None, extension_seen: false, asked_from_settings: false, ketchi: None, last_active: usize::MAX, picked: Default::default(), must_ask: false, mobile_wanted: true, notes_cache: None, battery_cache: None }
    }

    /// The saved file (or a torrent's folder) of a download.
    fn file_of(item: &bg_ui::model::Item) -> std::path::PathBuf {
        std::path::Path::new(&item.folder).join(&item.name)
    }

}

impl Host for AndroidHost {
    fn read_clipboard(&mut self) -> Option<String> {
        clipboard(&self.app, None)
    }
    fn write_clipboard(&mut self, text: &str) {
        let _ = clipboard(&self.app, Some(text));
    }
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.app.internal_data_path()
    }
    /// A link shared to the app: when "Share" (or a magnet link) started it, and while it runs
    /// (Main's onNewIntent puts each new intent in place), read about once a second.
    fn take_shared(&mut self) -> Option<String> {
        let now = std::time::Instant::now();
        // Read at most once a second, but always right after a new intent (its wake may bring
        // only one frame, and an idle screen draws no more).
        let fresh = service::NEW_INTENT.swap(false, std::sync::atomic::Ordering::SeqCst);
        if !fresh && self.shared_at.is_some_and(|at| now - at < std::time::Duration::from_secs(1)) {
            return None;
        }
        self.shared_at = Some(now);
        // A .torrent file just picked in the phone's file picker: copied in on a worker thread.
        let picked = service::PICKED.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(uri) = picked {
            service::copy_torrent_later(uri);
        }
        // …and one that thread has finished copying.
        // (One at a time, oldest first; two opened quickly are both kept.)
        let opened = {
            let mut q = service::OPENED.lock().unwrap_or_else(|e| e.into_inner());
            (!q.is_empty()).then(|| q.remove(0))
        };
        if let Some(path) = opened {
            if !service::OPENED.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                service::NEW_INTENT.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            self.must_ask = true;
            let link = path.and_then(|p| bg_engine::torrent_file_link(&p));
            if link.is_none() {
                self.notice = Some("Couldn't open that file as a torrent".to_owned());
            }
            return link;
        }
        let (text, from_view) = shared_text(&self.app)?;
        log::info!("shared in ({}): {}", if from_view { "opened" } else { "shared" }, bg_ui::redact::redact(&text));
        // A link opened from a web page or another app (VIEW) always gets a look first; text
        // shared with the Share button follows the setting.
        self.must_ask = from_view;
        // From the Firefox extension: bandwidthgoblin://add?url=<link>. Only the link is taken,
        // and only a web or magnet link.
        if let Some(query) = text.strip_prefix("bandwidthgoblin://add?") {
            let link = query.split('&').find_map(|kv| kv.strip_prefix("url=")).map(percent_decode)?;
            let ok = link.starts_with("https://") || link.starts_with("http://") || link.starts_with("magnet:?");
            if !ok {
                return None;
            }
            self.extension_seen = true;
            return Some(link);
        }
        if text.starts_with("bandwidthgoblin:") {
            return None;
        }
        Some(text)
    }

    fn shared_must_ask(&mut self) -> bool {
        self.must_ask
    }

    fn set_mobile_wanted(&mut self, on: bool) {
        self.mobile_wanted = on;
    }

    fn extension_linked(&mut self) -> bool {
        self.extension_seen
    }

    fn has_logs(&self) -> bool {
        debuglog::ON
    }

    fn share_logs(&mut self) {
        use jni::objects::JValue;
        // The newest part: a Share carries at most about 1 MB, and text counts twice.
        let text = debuglog::tail(250_000);
        let text = if text.is_empty() { "No logs yet.".to_owned() } else { text };
        let shared = with_env(&self.app, |env, activity| {
            let action = env.new_string("android.intent.action.SEND").ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
            let mime = env.new_string("text/plain").ok()?;
            env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&mime)]).ok()?;
            for (k, v) in [("android.intent.extra.SUBJECT", format!("BandwidthGoblin Debug logs {}", env!("CARGO_PKG_VERSION"))), ("android.intent.extra.TEXT", text.clone())] {
                let (k, v) = (env.new_string(k).ok()?, env.new_string(v).ok()?);
                env.call_method(&intent, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&k), JValue::Object(&v)]).ok()?;
            }
            let title = env.new_string("Share logs").ok()?;
            let chooser = env.call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(&intent), JValue::Object(&title)]).ok()?.l().ok()?;
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&chooser)]).ok()?;
            Some(())
        });
        if shared.is_none() {
            self.notice = Some("Couldn't open Share · the logs are in Android/data/…debug/files/logs".to_owned());
        }
    }

    fn storage_allowed(&mut self) -> Option<bool> {
        // Only Android 8 and 9 need it to save in Download (later ones save the app's own files there).
        with_env(&self.app, |env, activity| {
            let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
            if sdk > 28 {
                return Some(None);
            }
            let perm = env.new_string("android.permission.WRITE_EXTERNAL_STORAGE").ok()?;
            let given = env.call_method(activity, "checkSelfPermission", "(Ljava/lang/String;)I", &[jni::objects::JValue::Object(&perm)]).ok()?.i().ok()? == 0;
            Some(Some(given))
        })
        .flatten()
    }

    fn ask_storage(&mut self) {
        use jni::objects::JValue;
        with_env(&self.app, |env, activity| {
            let perm = env.new_string("android.permission.WRITE_EXTERNAL_STORAGE").ok()?;
            let list = env.new_object_array(1, "java/lang/String", &perm).ok()?;
            env.call_method(activity, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::Object(&list), JValue::Int(3)]).ok()?;
            Some(())
        });
    }

    /// Android's own page where a permission can be changed or taken back.
    fn open_permission_settings(&mut self, which: &str) {
        use jni::objects::JValue;
        self.notes_cache = None;
        self.battery_cache = None;
        let opened = with_env(&self.app, |env, activity| {
            let (action, by_package) = match which {
                "notifications" => ("android.settings.APP_NOTIFICATION_SETTINGS", false),
                "battery" => ("android.settings.IGNORE_BATTERY_OPTIMIZATION_SETTINGS", false),
                _ => ("android.settings.APPLICATION_DETAILS_SETTINGS", true),
            };
            let a = env.new_string(action).ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&a)]).ok()?;
            if by_package {
                let u = env.new_string(format!("package:{}", service::PKG)).ok()?;
                let u = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)]).ok()?.l().ok()?;
                env.call_method(&intent, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&u)]).ok()?;
            } else {
                let key = env.new_string("android.provider.extra.APP_PACKAGE").ok()?;
                let pkg = env.new_string(service::PKG).ok()?;
                env.call_method(&intent, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&pkg)]).ok()?;
            }
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]).ok()?;
            Some(())
        });
        if opened.is_none() {
            // The app's own page in Settings has all of them.
            if which != "app" {
                self.open_permission_settings("app");
            }
        }
    }

    fn release_folder(&mut self, tree: &str) -> bool {
        use jni::objects::JValue;
        if mover::waiting_for(tree) {
            return false;
        }
        let done = with_env(&self.app, |env, activity| {
            let resolver = env.call_method(activity, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
            let u = env.new_string(tree).ok()?;
            let u = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)]).ok()?.l().ok()?;
            env.call_method(&resolver, "releasePersistableUriPermission", "(Landroid/net/Uri;I)V", &[JValue::Object(&u), JValue::Int(3)]).ok()?;
            Some(())
        })
        .is_some();
        // The folder lists don't offer it any more.
        *self.picked.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if done {
            self.notice = Some("Folder given back · downloads go to Download/BandwidthGoblin".to_owned());
        }
        done
    }

    fn folder_in_use(&mut self, tree: &str) -> bool {
        mover::waiting_for(tree)
    }

    fn pick_folder(&mut self) {
        use jni::objects::JValue;
        let shown = with_env(&self.app, |env, activity| {
            let action = env.new_string("android.intent.action.OPEN_DOCUMENT_TREE").ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
            // Read, write, keep the access, and let the picker offer any folder below the one chosen.
            env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1 | 0x2 | 0x40 | 0x80)]).ok()?;
            env.call_method(activity, "startActivityForResult", "(Landroid/content/Intent;I)V", &[JValue::Object(&intent), JValue::Int(service::PICK_FOLDER)]).ok()?;
            Some(())
        });
        if shown.is_none() {
            self.notice = Some("No folder picker on this phone".to_owned());
        }
    }

    fn take_picked_folder(&mut self) -> Option<String> {
        let picked = service::PICKED_FOLDER.lock().unwrap_or_else(|e| e.into_inner()).take();
        if picked.is_some() {
            // The folder list now has it.
            *self.picked.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        picked
    }

    fn download_added(&mut self, id: u64, folder: &str) {
        if mover::is_tree(folder) {
            mover::expect(id, folder);
        }
    }

    fn moved_to(&mut self, id: u64) -> Option<String> {
        mover::moved_place(id)
    }

    fn share_item(&mut self, item: &bg_ui::model::Item) {
        if let Some((doc, _)) = mover::moved(item.id) {
            self.notice = with_env(&self.app, |env, activity| Some(files::share_doc(env, activity, &doc, &item.name))).flatten();
            return;
        }
        if item.status == bg_ui::model::St::Done && !item.folder.is_empty() {
            self.share(&format!("{}/{}", item.folder.trim_end_matches('/'), item.name));
        } else {
            self.share(&item.url);
        }
    }

    fn can_pick_torrent(&self) -> bool {
        true
    }

    /// The phone's file picker, for one file; .torrent files first (some apps call them
    /// octet-stream, so those show too, and the file is checked when it comes back).
    fn pick_torrent(&mut self) {
        use jni::objects::JValue;
        let shown = with_env(&self.app, |env, activity| {
            let action = env.new_string("android.intent.action.OPEN_DOCUMENT").ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
            let cat = env.new_string("android.intent.category.OPENABLE").ok()?;
            env.call_method(&intent, "addCategory", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&cat)]).ok()?;
            let any = env.new_string("*/*").ok()?;
            env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&any)]).ok()?;
            let t1 = env.new_string("application/x-bittorrent").ok()?;
            let types = env.new_object_array(2, "java/lang/String", &t1).ok()?;
            let t2 = env.new_string("application/octet-stream").ok()?;
            env.set_object_array_element(&types, 1, &t2).ok()?;
            let key = env.new_string("android.intent.extra.MIME_TYPES").ok()?;
            env.call_method(&intent, "putExtra", "(Ljava/lang/String;[Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&types)]).ok()?;
            env.call_method(activity, "startActivityForResult", "(Landroid/content/Intent;I)V", &[JValue::Object(&intent), JValue::Int(service::PICK_TORRENT)]).ok()?;
            Some(())
        });
        if shown.is_none() {
            self.notice = Some("No file picker on this phone".to_owned());
        }
    }

    /// The page in Firefox (installed ones first: release, beta, nightly). With no Firefox, its
    /// page in the app store, so the extension is never a dead end.
    fn open_in_firefox(&mut self, url: &str) {
        if !url.starts_with("https://") {
            return;
        }
        let opened = with_env(&self.app, |env, activity| {
            let firefox = files::FIREFOXES.iter().copied().find(|p| files::installed(env, activity, p));
            Some(match firefox {
                Some(p) => files::view_in(env, activity, url, Some(p)),
                None => {
                    let store = files::view_in(env, activity, "market://details?id=org.mozilla.firefox", None)
                        || files::view_in(env, activity, "https://play.google.com/store/apps/details?id=org.mozilla.firefox", None);
                    self.notice = Some(if store { "The extension needs Firefox: get it first, then tap again".to_owned() } else { "The extension needs Firefox, which isn't on this phone".to_owned() });
                    store
                }
            })
        });
        if opened != Some(true) && self.notice.is_none() {
            self.notice = Some("Firefox didn't open the page".to_owned());
        }
    }

    /// A web page in the phone's browser (only https).
    fn open_url(&mut self, url: &str) {
        use jni::objects::JValue;
        if !url.starts_with("https://") {
            return;
        }
        with_env(&self.app, |env, activity| {
            let action = env.new_string("android.intent.action.VIEW").ok()?;
            let u = env.new_string(url).ok()?;
            let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)]).ok()?.l().ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)]).ok()?;
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]).ok()?;
            Some(())
        });
    }

    /// The phone's shared folders. Since Android 11 an app may create its own files in
    /// these by path (Download takes any file; Movies, Music and Documents their own kinds).
    fn folders(&self) -> Vec<(String, String)> {
        // Asked of the phone once (it is called while the sheet or Settings show); the picked
        // folders again after one is picked.
        let mut out = self.folders.get_or_init(|| shared_folders(&self.app)).clone();
        let mut picked = self.picked.lock().unwrap_or_else(|e| e.into_inner());
        if picked.is_none() {
            *picked = Some(with_env(&self.app, |env, activity| Some(mover::picked_folders(env, activity))).unwrap_or_default());
        }
        if FOLDER_PICKER {
            out.extend(picked.clone().unwrap_or_default());
            out.push(("Choose a folder…".to_owned(), bg_ui::model::PICK_FOLDER.to_owned()));
        }
        out
    }

    /// The share sheet: for the path of a saved file, the file itself; otherwise the text (a link).
    fn share(&mut self, text: &str) {
        let file = std::path::Path::new(text);
        self.notice = if text.starts_with('/') && file.is_file() {
            with_env(&self.app, |env, activity| Some(files::share_file(env, activity, file))).flatten()
        } else {
            with_env(&self.app, |env, activity| Some(files::share_text(env, activity, text))).flatten()
        };
    }

    fn open(&mut self, item: &bg_ui::model::Item) {
        if let Some((doc, _)) = mover::moved(item.id) {
            self.notice = with_env(&self.app, |env, activity| Some(files::open_doc(env, activity, &doc, &item.name))).flatten();
            return;
        }
        let file = Self::file_of(item);
        self.notice = with_env(&self.app, |env, activity| Some(files::open(env, activity, &file))).flatten();
    }

    fn ketchi_installed(&mut self) -> bool {
        if let Some((at, yes)) = self.ketchi {
            if at.elapsed().as_secs() < 5 {
                return yes;
            }
        }
        let yes = with_env(&self.app, |env, activity| Some(files::installed(env, activity, files::KETCHI))).unwrap_or(false);
        self.ketchi = Some((std::time::Instant::now(), yes));
        yes
    }

    fn watch_in_ketchi(&mut self, item: &bg_ui::model::Item) {
        if let Some((doc, _)) = mover::moved(item.id) {
            self.notice = with_env(&self.app, |env, activity| Some(files::watch_doc_in_ketchi(env, activity, &doc))).flatten();
            return;
        }
        let file = Self::file_of(item);
        self.notice = with_env(&self.app, |env, activity| Some(files::watch_in_ketchi(env, activity, &file))).flatten();
    }

    fn show_in_folder(&mut self, item: &bg_ui::model::Item) {
        if let Some((_, tree)) = mover::moved(item.id) {
            self.notice = with_env(&self.app, |env, activity| Some(files::show_tree(env, activity, &tree))).flatten();
            return;
        }
        let file = Self::file_of(item);
        let dir = if file.is_dir() { file } else { std::path::PathBuf::from(&item.folder) };
        self.notice = with_env(&self.app, |env, activity| Some(files::show_folder(env, activity, &dir))).flatten();
    }

    fn take_notice(&mut self) -> Option<String> {
        self.notice.take().or_else(service::take_notice)
    }

    fn set_saver_pause(&mut self, on: bool) {
        service::set_saver_pause(on);
    }

    /// NotificationManager.areNotificationsEnabled (the permission on 13+, the switch on all).
    fn notifications_allowed(&mut self) -> Option<bool> {
        // Asked of Android at most every 2 s (Settings draws every frame while it moves).
        if let Some((at, v)) = self.notes_cache {
            if at.elapsed() < std::time::Duration::from_secs(2) {
                return v;
            }
        }
        let v = (|| -> Option<bool> {
        use jni::objects::JValue;
        with_env(&self.app, |env, activity| {
            let name = env.new_string("notification").ok()?;
            let nm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
            env.call_method(&nm, "areNotificationsEnabled", "()Z", &[]).ok()?.z().ok()
        })
    })();
        self.notes_cache = Some((std::time::Instant::now(), v));
        v
    }

    /// The system's question the first time; after that (Android stops asking once it was
    /// turned down), the app's own notification settings page.
    fn ask_notifications(&mut self) {
        self.notes_cache = None;
        use jni::objects::JValue;
        if !self.asked_from_settings && ask_notifications(&self.app) {
            self.asked_from_settings = true;
            return;
        }
        with_env(&self.app, |env, activity| {
            let action = env.new_string("android.settings.APP_NOTIFICATION_SETTINGS").ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
            let key = env.new_string("android.provider.extra.APP_PACKAGE").ok()?;
            let pkg = env.new_string(service::PKG).ok()?;
            env.call_method(&intent, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&pkg)]).ok()?;
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]).ok()?;
            Some(())
        });
    }

    fn leave(&mut self) {
        with_env(&self.app, |env, activity| env.call_method(activity, "moveTaskToBack", "(Z)Z", &[jni::objects::JValue::Bool(1)]).ok().map(|_| ()));
    }

    fn running(&mut self, active: usize, speed: f64, notify: bool, background: bool) {
        service::running(active, speed, notify, background);
        // Mobile data next to Wi-Fi: asked for while something downloads and mobile data is on
        // for downloads, given back after.
        service::want_cellular(active > 0 && self.mobile_wanted);
        // The last download just ended (or the app just started with none going): let other apps see the files.
        if active == 0 && self.last_active != 0 {
            with_env(&self.app, |env, activity| {
                files::publish_finished(env, activity);
                Some(())
            });
        }
        self.last_active = active;
        // (No asking here any more: the "Before you begin" page asks, with the reasons.)
        let _ = notify;
    }

    fn battery_unrestricted(&mut self) -> Option<bool> {
        // Asked of Android at most every 2 s (Settings draws every frame while it moves).
        if let Some((at, v)) = self.battery_cache {
            if at.elapsed() < std::time::Duration::from_secs(2) {
                return v;
            }
        }
        let v = (|| -> Option<bool> {
        with_env(&self.app, |env, activity| {
            let name = env.new_string("power").ok()?;
            let pm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[jni::objects::JValue::Object(&name)]).ok()?.l().ok()?;
            let pkg = env.new_string(service::PKG).ok()?;
            env.call_method(&pm, "isIgnoringBatteryOptimizations", "(Ljava/lang/String;)Z", &[jni::objects::JValue::Object(&pkg)]).ok()?.z().ok()
        })
    })();
        self.battery_cache = Some((std::time::Instant::now(), v));
        v
    }

    fn ask_battery(&mut self) {
        self.battery_cache = None;
        use jni::objects::JValue;
        let asked = with_env(&self.app, |env, activity| {
            let action = env.new_string("android.settings.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS").ok()?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
            let uri = env.new_string(format!("package:{}", service::PKG)).ok()?;
            let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&uri)]).ok()?.l().ok()?;
            env.call_method(&intent, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&uri)]).ok()?;
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]).ok()?;
            Some(())
        });
        if asked.is_none() {
            // Some phones hide the direct question: the list of apps and their battery use instead.
            with_env(&self.app, |env, activity| {
                let action = env.new_string("android.settings.IGNORE_BATTERY_OPTIMIZATION_SETTINGS").ok()?;
                let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
                env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]).ok().map(|_| ())
            });
        }
    }
}

/// Asks for permission to show notifications (Android 13+), if not given yet; true if asked.
fn ask_notifications(app: &AndroidApp) -> bool {
    use jni::objects::JValue;
    with_env(app, |env, activity| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
        if sdk < 33 {
            return Some(false);
        }
        let perm = env.new_string("android.permission.POST_NOTIFICATIONS").ok()?;
        let granted = env.call_method(activity, "checkSelfPermission", "(Ljava/lang/String;)I", &[JValue::Object(&perm)]).ok()?.i().ok()? == 0;
        if granted {
            return Some(false);
        }
        let list = env.new_object_array(1, "java/lang/String", &perm).ok()?;
        env.call_method(activity, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::Object(&list), JValue::Int(2)]).ok()?;
        Some(true)
    })
    .unwrap_or(false)
}

/// How far up the on-screen keyboard reaches from the bottom of the window, in pixels (0 when
/// it is down).
fn ime_bottom(app: &AndroidApp) -> Option<i32> {
    use jni::objects::JValue;
    with_env(app, |env, activity| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
        let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[]).ok()?.l().ok()?;
        let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[]).ok()?.l().ok()?;
        let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[]).ok()?.l().ok()?;
        if insets.is_null() {
            return None;
        }
        if sdk >= 30 {
            let ime = env.call_static_method("android/view/WindowInsets$Type", "ime", "()I", &[]).ok()?.i().ok()?;
            let i = env.call_method(&insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(ime)]).ok()?.l().ok()?;
            env.get_field(&i, "bottom", "I").ok()?.i().ok()
        } else {
            // Before Android 11 the bottom inset is the keyboard or the navigation bar, whichever
            // is taller; the navigation bar is taken off by the caller.
            env.call_method(&insets, "getSystemWindowInsetBottom", "()I", &[]).ok()?.i().ok()
        }
    })
}

/// Runs `f` with the JNI environment and the activity. Whatever happens inside, no Java
/// exception is left pending for the next call; with one pending, the answer is None.
fn with_env<T>(app: &AndroidApp, f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Option<T>) -> Option<T> {
    // SAFETY: both pointers come from android-activity and stay valid while the app runs;
    // neither wrapper frees what it points to when dropped.
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let mut env = vm.attach_current_thread().ok()?;
    // The app's thread stays attached for good, so local references would never be freed:
    // each call gets its own frame of them.
    let out = env
        .with_local_frame(32, |env| Ok::<_, jni::errors::Error>(f(env, &activity)))
        .ok()
        .flatten();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return None;
    }
    out
}

/// The phone's own shared folders, each with a BandwidthGoblin folder in it, from
/// `Environment.getExternalStoragePublicDirectory` (so work profiles and other users get
/// theirs, not /storage/emulated/0). Android 10 lets an app write there only through
/// MediaStore, so on 10 the app's own folders are used; on 8 and 9 it asks to write to
/// storage first.
fn shared_folders(app: &AndroidApp) -> Vec<(String, String)> {
    use jni::objects::JValue;
    let names = [("Downloads", "Download"), ("Movies", "Movies"), ("Music", "Music"), ("Documents", "Documents")];
    with_env(app, |env, activity| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
        if sdk <= 28 {
            let perm = env.new_string("android.permission.WRITE_EXTERNAL_STORAGE").ok()?;
            let list = env.new_object_array(1, "java/lang/String", &perm).ok()?;
            let _ = env.call_method(activity, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::Object(&list), JValue::Int(1)]);
            // A refusal or a quirk must not leave an exception pending for the calls below.
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
        }
        let mut out = Vec::new();
        // Android 11 and later let the app write by path only in Download; other folders come
        // from the phone's folder picker ("Choose a folder…").
        let names: &[(&str, &str)] = if sdk >= 30 { &names[..1] } else { &names };
        for &(label, dir) in names {
            let d = env.new_string(dir).ok()?;
            let file = if sdk == 29 {
                env.call_method(activity, "getExternalFilesDir", "(Ljava/lang/String;)Ljava/io/File;", &[JValue::Object(&d)]).ok()?.l().ok()?
            } else {
                env.call_static_method("android/os/Environment", "getExternalStoragePublicDirectory", "(Ljava/lang/String;)Ljava/io/File;", &[JValue::Object(&d)]).ok()?.l().ok()?
            };
            if file.is_null() {
                continue;
            }
            let path = env.call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
            let path: String = env.get_string(&path.into()).ok()?.into();
            out.push((label.to_owned(), if sdk == 29 { path } else { format!("{path}/BandwidthGoblin") }));
        }
        Some(out)
    })
    .unwrap_or_default()
}

/// Reads the clipboard's text, or with `put`, puts text on it.
fn clipboard(app: &AndroidApp, put: Option<&str>) -> Option<String> {
    use jni::objects::JValue;
    with_env(app, |env, activity| {
        let name = env.new_string("clipboard").ok()?;
        let manager = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        if let Some(text) = put {
            let label = env.new_string("Link").ok()?;
            let text = env.new_string(text).ok()?;
            let clip = env.call_static_method("android/content/ClipData", "newPlainText", "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;", &[JValue::Object(&label), JValue::Object(&text)]).ok()?.l().ok()?;
            env.call_method(&manager, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[JValue::Object(&clip)]).ok()?;
            return None;
        }
        let clip = env.call_method(&manager, "getPrimaryClip", "()Landroid/content/ClipData;", &[]).ok()?.l().ok()?;
        if clip.is_null() {
            return None;
        }
        let item = env.call_method(&clip, "getItemAt", "(I)Landroid/content/ClipData$Item;", &[JValue::Int(0)]).ok()?.l().ok()?;
        let chars = env.call_method(&item, "coerceToText", "(Landroid/content/Context;)Ljava/lang/CharSequence;", &[JValue::Object(activity)]).ok()?.l().ok()?;
        if chars.is_null() {
            return None;
        }
        let text = env.call_method(&chars, "toString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        Some(env.get_string(&text.into()).ok()?.into())
    })
}

/// %XX escapes in a link handed over in a query string ("+" left as it is: links keep theirs).
fn percent_decode(s: &str) -> String {
    bg_ui::link::percent_decode(s)
}

/// The text of the intent that opened the activity: EXTRA_TEXT of a SEND, or the link of a
/// VIEW. The intent is then replaced by an empty one, so it isn't handled twice.
fn shared_text(app: &AndroidApp) -> Option<(String, bool)> {
    use jni::objects::{JString, JValue};
    with_env(app, |env, activity| {
        let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[]).ok()?.l().ok()?;
        if intent.is_null() {
            return None;
        }
        let action = env.call_method(&intent, "getAction", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        if action.is_null() {
            return None;
        }
        let action: String = env.get_string(&JString::from(action)).ok()?.into();
        let from_view = action == "android.intent.action.VIEW";
        let text = match action.as_str() {
            "android.intent.action.SEND" => {
                let key = env.new_string("android.intent.extra.TEXT").ok()?;
                // Some apps put the text in as a CharSequence, which getStringExtra won't give.
                let chars = env.call_method(&intent, "getCharSequenceExtra", "(Ljava/lang/String;)Ljava/lang/CharSequence;", &[JValue::Object(&key)]).ok()?.l().ok()?;
                if chars.is_null() {
                    // Nothing this app takes (a file sent as a stream, say): handled, not read again.
                    let empty = env.new_object("android/content/Intent", "()V", &[]).ok()?;
                    let _ = env.call_method(activity, "setIntent", "(Landroid/content/Intent;)V", &[JValue::Object(&empty)]);
                    return None;
                }
                env.call_method(&chars, "toString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?
            }
            "android.intent.action.VIEW" => {
                // A .torrent file another app opened: copied in, then added by its file link.
                let uri = env.call_method(&intent, "getData", "()Landroid/net/Uri;", &[]).ok()?.l().ok()?;
                if !uri.is_null() {
                    let scheme = env.call_method(&uri, "getScheme", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
                    let scheme = if scheme.is_null() { String::new() } else { env.get_string(&JString::from(scheme)).ok()?.into() };
                    if scheme == "content" || scheme == "file" {
                        // Never the app's own private files (another app could name them).
                        let own = scheme == "file" && private_path(env, activity, &uri);
                        let empty = env.new_object("android/content/Intent", "()V", &[]).ok()?;
                        let _ = env.call_method(activity, "setIntent", "(Landroid/content/Intent;)V", &[JValue::Object(&empty)]);
                        if !own {
                            if let Ok(global) = env.new_global_ref(&uri) {
                                service::copy_torrent_later(global);
                            }
                        }
                        return None;
                    }
                }
                env.call_method(&intent, "getDataString", "()Ljava/lang/String;", &[]).ok()?.l().ok()?
            }
            _ => return None,
        };
        let empty = env.new_object("android/content/Intent", "()V", &[]).ok()?;
        let _ = env.call_method(activity, "setIntent", "(Landroid/content/Intent;)V", &[JValue::Object(&empty)]);
        if text.is_null() {
            return None;
        }
        env.get_string(&JString::from(text)).ok().map(|t| (String::from(t), from_view))
    })
    // Any app can share to this one: a link or a few is all it takes, so a huge share
    // (64 KB and up) is turned away rather than parsed.
    .filter(|(t, _)| !t.trim().is_empty() && t.len() <= 64 * 1024)
}

/// Android's text size setting (1.0 normal, up to 2.0), from the activity's Configuration.
fn font_scale(app: &AndroidApp) -> Option<f32> {
    with_env(app, |env, activity| {
        let res = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[]).ok()?.l().ok()?;
        let config = env.call_method(&res, "getConfiguration", "()Landroid/content/res/Configuration;", &[]).ok()?.l().ok()?;
        env.get_field(&config, "fontScale", "F").ok()?.f().ok()
    })
    .filter(|s| s.is_finite() && *s > 0.0)
}

/// The space the status bar, navigation bar and camera cutout take, in pixels: left, top,
/// right, bottom. None until the window is on screen.
fn system_bars(app: &AndroidApp) -> Option<[i32; 4]> {
    use jni::objects::JValue;
    with_env(app, |env, activity| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
        let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[]).ok()?.l().ok()?;
        let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[]).ok()?.l().ok()?;
        let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[]).ok()?.l().ok()?;
        if insets.is_null() {
            return None;
        }
        if sdk >= 30 {
            let bars = env.call_static_method("android/view/WindowInsets$Type", "systemBars", "()I", &[]).ok()?.i().ok()?;
            let cutout = env.call_static_method("android/view/WindowInsets$Type", "displayCutout", "()I", &[]).ok()?.i().ok()?;
            let i = env.call_method(&insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(bars | cutout)]).ok()?.l().ok()?;
            let mut side = |name: &str| env.get_field(&i, name, "I").ok()?.i().ok();
            Some([side("left")?, side("top")?, side("right")?, side("bottom")?])
        } else {
            let mut side = |name: &str| env.call_method(&insets, name, "()I", &[]).ok()?.i().ok();
            Some([side("getSystemWindowInsetLeft")?, side("getSystemWindowInsetTop")?, side("getSystemWindowInsetRight")?, side("getSystemWindowInsetBottom")?])
        }
    })
}

/// The networks that reach the internet, from ConnectivityManager: their kind, a name for
/// people, and their interface (with the IPv4 one stacked on an IPv6-only mobile network).
fn networks(app: &AndroidApp) -> Option<Vec<bg_ui::model::PlatformNet>> {
    use bg_ui::model::{NetKind, PlatformNet};
    use jni::objects::{JObjectArray, JString, JValue};
    with_env(app, |env, activity| {
        let name = env.new_string("connectivity").ok()?;
        let cm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        let all: JObjectArray = env.call_method(&cm, "getAllNetworks", "()[Landroid/net/Network;", &[]).ok()?.l().ok()?.into();
        let mut out: Vec<PlatformNet> = Vec::new();
        let mut handles = Vec::new();
        for i in 0..env.get_array_length(&all).ok()? {
            // One network that can't be read is skipped, not the whole list.
            let Some(item) = read_network(env, &cm, &all, i) else {
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_clear();
                }
                continue;
            };
            let (net, caps, links) = item;
            if caps.is_null() || links.is_null() {
                continue;
            }
            let mut has = |method: &str, n: i32| env.call_method(&caps, method, "(I)Z", &[JValue::Int(n)]).ok().and_then(|v| v.z().ok()).unwrap_or(false);
            // NET_CAPABILITY_INTERNET = 12; TRANSPORT_CELLULAR 0, WIFI 1, BLUETOOTH 2,
            // ETHERNET 3, VPN 4, USB 8.
            if !has("hasCapability", 12) {
                continue;
            }
            let (kind, label) = if has("hasTransport", 4) {
                (NetKind::UsbEthernet, "VPN")
            } else if has("hasTransport", 0) {
                (NetKind::Mobile, "Mobile data")
            } else if has("hasTransport", 1) {
                (NetKind::Wifi, "Wi-Fi")
            } else if has("hasTransport", 2) {
                (NetKind::UsbEthernet, "Bluetooth")
            } else if has("hasTransport", 8) {
                (NetKind::UsbEthernet, "USB")
            } else {
                (NetKind::UsbEthernet, "Ethernet")
            };
            let Some(iface) = env.call_method(&links, "getInterfaceName", "()Ljava/lang/String;", &[]).ok().and_then(|v| v.l().ok()).filter(|o| !o.is_null()) else {
                continue;
            };
            let Some(iface) = env.get_string(&JString::from(iface)).ok().map(String::from) else {
                continue;
            };
            let base = iface.strip_prefix("v4-").unwrap_or(&iface).to_owned();
            // The network's handle, for tying a socket to it (android_setsocknetwork).
            if let Some(handle) = env.call_method(&net, "getNetworkHandle", "()J", &[]).ok().and_then(|v| v.j().ok()) {
                handles.push((base.clone(), handle as u64));
                handles.push((format!("v4-{base}"), handle as u64));
            }
            out.push(PlatformNet { label: label.to_owned(), kind, interfaces: vec![format!("v4-{base}"), base] });
        }
        // With a VPN on, it is the only way out, as on the computers: whoever turned it on wants
        // nothing to go around it (a site blocked on the plain connection is reached through it;
        // a connection tied straight to Wi-Fi or mobile data would go around it, or be refused).
        let out = bg_ui::model::vpn_only(out);
        let seen: String = out.iter().map(|n| format!("{}={}", n.label, n.interfaces.join("/"))).collect::<Vec<_>>().join(", ");
        let mut last = LAST_NETS.lock().unwrap_or_else(|e| e.into_inner());
        if *last != seen {
            log::info!("phone networks: {}", if seen.is_empty() { "none" } else { &seen });
            *last = seen;
        }
        *NET_HANDLES.lock().unwrap_or_else(|e| e.into_inner()) = handles;
        Some(out)
    })
}

/// Light or dark icons in the status and navigation bars. Android 11+ takes it from the
/// window's insets controller; 8 to 10 from the light-bar flags on the window's view.
fn bar_icons(app: &AndroidApp, dark: bool) -> Option<()> {
    use jni::objects::JValue;
    with_env(app, |env, activity| {
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
        let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[]).ok()?.l().ok()?;
        if sdk >= 30 {
            let bars = env.call_method(&window, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[]).ok()?.l().ok()?;
            if bars.is_null() {
                return None;
            }
            // APPEARANCE_LIGHT_STATUS_BARS 8 | APPEARANCE_LIGHT_NAVIGATION_BARS 16.
            let light = if dark { 0 } else { 8 | 16 };
            env.call_method(&bars, "setSystemBarsAppearance", "(II)V", &[JValue::Int(light), JValue::Int(8 | 16)]).ok()?;
        } else {
            let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[]).ok()?.l().ok()?;
            // SYSTEM_UI_FLAG_LIGHT_STATUS_BAR 0x2000 | SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR 0x10.
            let now = env.call_method(&decor, "getSystemUiVisibility", "()I", &[]).ok()?.i().ok()?;
            let flags = if dark { now & !(0x2000 | 0x10) } else { now | 0x2000 | 0x10 };
            env.call_method(&decor, "setSystemUiVisibility", "(I)V", &[JValue::Int(flags)]).ok()?;
        }
        Some(())
    })
}

/// The phone's "Remove animations" switch (Developer options / Accessibility), which sets
/// Settings.Global.ANIMATOR_DURATION_SCALE to 0.
fn animations_off(app: &AndroidApp) -> Option<bool> {
    use jni::objects::JValue;
    let scale = with_env(app, |env, activity| {
        let resolver = env.call_method(activity, "getContentResolver", "()Landroid/content/ContentResolver;", &[]).ok()?.l().ok()?;
        let key = env.new_string("animator_duration_scale").ok()?;
        env.call_static_method("android/provider/Settings$Global", "getFloat", "(Landroid/content/ContentResolver;Ljava/lang/String;F)F", &[JValue::Object(&resolver), JValue::Object(&key), JValue::Float(1.0)]).ok()?.f().ok()
    })?;
    Some(scale == 0.0)
}

/// Logs whether a socket may be tied to each interface (test builds only).
fn probe_binding() {
    use std::os::fd::AsRawFd;
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/net").map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    for n in ["wlan0", "rmnet0", "rmnet1", "rmnet2", "v4-rmnet1", "v4-rmnet2"] {
        if !names.iter().any(|x| x == n) {
            names.push(n.to_owned());
        }
    }
    for name in names {
        let Ok(socket) = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)) else { continue };
        // SAFETY: the socket is open and the name is name.len() bytes long.
        let done = unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_BINDTODEVICE, name.as_ptr().cast(), name.len() as libc::socklen_t) };
        let err = if done == 0 { "ok".to_owned() } else { std::io::Error::last_os_error().to_string() };
        log::warn!("bind-to-device {name}: {err}");
    }
}

/// The networks last logged (written down when they change).
static LAST_NETS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Each network's Android handle, by interface name (read with the networks every few seconds).
static NET_HANDLES: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());

/// Ties a socket to the network that owns `iface`, the way Android allows an app to
/// (SO_BINDTODEVICE is refused): android_setsocknetwork marks the socket with the network, so
/// Android's routing sends it out that way. For the engine's socket hook (bg-core), once it has one.
pub fn tag_socket(fd: std::os::fd::RawFd, iface: &str) -> std::io::Result<()> {
    #[link(name = "android")]
    extern "C" {
        fn android_setsocknetwork(network: u64, fd: std::os::raw::c_int) -> std::os::raw::c_int;
    }
    // The engine's list of networks is read again only while the app is on screen, so each
    // connection asks Android first: with a VPN on, nothing is tied around it (the connection
    // follows the VPN, Android's default for this app); with the VPN gone, nothing is tied to it.
    let tun = iface.trim_start_matches("v4-").starts_with("tun");
    match vpn_now() {
        Some(true) if !tun => {
            log::debug!("connection not tied to {iface}: a VPN is on, so it goes through the VPN");
            return Ok(());
        }
        Some(false) if tun => {
            log::debug!("connection not tied to {iface}: the VPN is off, so it goes the phone's usual way");
            return Ok(());
        }
        _ => {}
    }
    let handle = NET_HANDLES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(name, _)| name == iface).map(|(_, h)| *h);
    let Some(handle) = handle else {
        log::debug!("connection not tied: no Android network for {iface}");
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no Android network for {iface}")));
    };
    // SAFETY: plain call with a socket the caller owns.
    if unsafe { android_setsocknetwork(handle, fd) } == 0 {
        log::debug!("connection tied to {iface}");
        Ok(())
    } else {
        let e = std::io::Error::last_os_error();
        log::debug!("connection could not be tied to {iface}: {e}");
        Err(e)
    }
}

/// Test builds: ties a UDP socket to each network with android_setsocknetwork, "connects" it to a
/// public address (no packet is sent) and logs the source address Android picked: a mobile
/// address for the mobile network means the tag works.
fn probe_tagging() {
    use std::os::fd::AsRawFd;
    let nets = NET_HANDLES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (iface, _) in nets {
        for target in ["1.1.1.1:53", "[2606:4700:4700::1111]:53"] {
            let any = if target.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" };
            let Ok(socket) = std::net::UdpSocket::bind(any) else { continue };
            let tagged = tag_socket(socket.as_raw_fd(), &iface);
            let result = match tagged {
                Ok(()) => match socket.connect(target) {
                    Ok(()) => socket.local_addr().map(|a| a.ip().to_string()).unwrap_or_else(|e| e.to_string()),
                    Err(e) => format!("connect: {e}"),
                },
                Err(e) => format!("tag: {e}"),
            };
            log::warn!("tag {iface} -> {target}: {result}");
        }
    }
}

/// A file:// uri pointing into this app's own storage (its data or cache folders).
fn private_path(env: &mut jni::JNIEnv, activity: &jni::objects::JObject, uri: &jni::objects::JObject) -> bool {
    let out = (|| {
        let path = env.call_method(uri, "getPath", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
        if path.is_null() {
            return Some(true);
        }
        let path: String = env.get_string(&jni::objects::JString::from(path)).ok()?.into();
        let info = env.call_method(activity, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[]).ok()?.l().ok()?;
        let data = env.get_field(&info, "dataDir", "Ljava/lang/String;").ok()?.l().ok()?;
        let data: String = env.get_string(&jni::objects::JString::from(data)).ok()?.into();
        // Both sides canonical: /data/user/0/<pkg> and /data/data/<pkg> are the same place.
        let canonical = std::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(path);
        let data_real = std::fs::canonicalize(&data).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| data.clone());
        let pkg = std::path::Path::new(&data).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Some(canonical.starts_with(&data) || canonical.starts_with(&data_real) || (!pkg.is_empty() && canonical.contains(&format!("/{pkg}/"))) || canonical.contains(".."))
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    out.unwrap_or(true)
}

/// One of ConnectivityManager's networks with its capabilities and link properties (None if
/// any of them can't be read).
fn read_network<'a>(env: &mut jni::JNIEnv<'a>, cm: &jni::objects::JObject, all: &jni::objects::JObjectArray, i: i32) -> Option<(jni::objects::JObject<'a>, jni::objects::JObject<'a>, jni::objects::JObject<'a>)> {
    use jni::objects::JValue;
    let net = env.get_object_array_element(all, i).ok()?;
    let caps = env.call_method(cm, "getNetworkCapabilities", "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;", &[JValue::Object(&net)]).ok()?.l().ok()?;
    let links = env.call_method(cm, "getLinkProperties", "(Landroid/net/Network;)Landroid/net/LinkProperties;", &[JValue::Object(&net)]).ok()?.l().ok()?;
    (!caps.is_null() && !links.is_null()).then_some((net, caps, links))
}

/// Direct Share: a "Download" shortcut for the top row of Android's share menu (res/xml/shortcuts.xml
/// names its share target). Picking it sends the shared text to Main like the plain share entry.
fn publish_share_shortcut(env: &mut jni::JNIEnv, activity: &jni::objects::JObject) -> Option<()> {
    use jni::objects::JValue;
    let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I").ok()?.i().ok()?;
    if sdk < 29 {
        return None;
    }
    let out = (|| {
        let name = env.new_string("shortcut").ok()?;
        let sm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        let id = env.new_string("download").ok()?;
        let b = env.new_object("android/content/pm/ShortcutInfo$Builder", "(Landroid/content/Context;Ljava/lang/String;)V", &[JValue::Object(activity), JValue::Object(&id)]).ok()?;
        let short = env.new_string("Download").ok()?;
        let long = env.new_string("Download with BandwidthGoblin").ok()?;
        env.call_method(&b, "setShortLabel", "(Ljava/lang/CharSequence;)Landroid/content/pm/ShortcutInfo$Builder;", &[JValue::Object(&short)]).ok()?;
        env.call_method(&b, "setLongLabel", "(Ljava/lang/CharSequence;)Landroid/content/pm/ShortcutInfo$Builder;", &[JValue::Object(&long)]).ok()?;
        // The app's icon.
        let res = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[]).ok()?.l().ok()?;
        let (n, t, p) = (env.new_string("ic_launcher").ok()?, env.new_string("mipmap").ok()?, env.new_string(service::PKG).ok()?);
        let icon_id = env.call_method(&res, "getIdentifier", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I", &[JValue::Object(&n), JValue::Object(&t), JValue::Object(&p)]).ok()?.i().ok()?;
        if icon_id != 0 {
            let icon = env.call_static_method("android/graphics/drawable/Icon", "createWithResource", "(Landroid/content/Context;I)Landroid/graphics/drawable/Icon;", &[JValue::Object(activity), JValue::Int(icon_id)]).ok()?.l().ok()?;
            env.call_method(&b, "setIcon", "(Landroid/graphics/drawable/Icon;)Landroid/content/pm/ShortcutInfo$Builder;", &[JValue::Object(&icon)]).ok()?;
        }
        // Opened from the launcher's long-press list, it simply opens the app.
        let action = env.new_string("android.intent.action.MAIN").ok()?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)]).ok()?;
        let (pkg, class) = (env.new_string(service::PKG).ok()?, env.new_string("io.github.artsbyankit.bandwidthgoblin.Main").ok()?);
        env.call_method(&intent, "setClassName", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg), JValue::Object(&class)]).ok()?;
        env.call_method(&b, "setIntent", "(Landroid/content/Intent;)Landroid/content/pm/ShortcutInfo$Builder;", &[JValue::Object(&intent)]).ok()?;
        let set = env.new_object("java/util/HashSet", "()V", &[]).ok()?;
        let cat = env.new_string("io.github.artsbyankit.bandwidthgoblin.category.DOWNLOAD").ok()?;
        env.call_method(&set, "add", "(Ljava/lang/Object;)Z", &[JValue::Object(&cat)]).ok()?;
        env.call_method(&b, "setCategories", "(Ljava/util/Set;)Landroid/content/pm/ShortcutInfo$Builder;", &[JValue::Object(&set)]).ok()?;
        if sdk >= 30 {
            env.call_method(&b, "setLongLived", "(Z)Landroid/content/pm/ShortcutInfo$Builder;", &[JValue::Bool(1)]).ok()?;
        }
        let info = env.call_method(&b, "build", "()Landroid/content/pm/ShortcutInfo;", &[]).ok()?.l().ok()?;
        let list = env.new_object("java/util/ArrayList", "()V", &[]).ok()?;
        env.call_method(&list, "add", "(Ljava/lang/Object;)Z", &[JValue::Object(&info)]).ok()?;
        let done = env.call_method(&sm, "setDynamicShortcuts", "(Ljava/util/List;)Z", &[JValue::Object(&list)]).ok()?.z().ok()?;
        log::info!("share shortcut published: {done}");
        done.then_some(())
    })();
    if env.exception_check().unwrap_or(false) {
        if option_env!("BG_LOG").is_some() || debuglog::ON { let _ = env.exception_describe(); }
        let _ = env.exception_clear();
    }
    out
}

/// Whether Android's default network for this app is a VPN right now (asked at most every 2 s).
/// A VPN that leaves this app out isn't its default network, so it counts as none.
fn vpn_now() -> Option<bool> {
    static LAST: std::sync::Mutex<Option<(std::time::Instant, Option<bool>)>> = std::sync::Mutex::new(None);
    if let Some((at, v)) = *LAST.lock().unwrap_or_else(|e| e.into_inner()) {
        if at.elapsed() < std::time::Duration::from_secs(2) {
            return v;
        }
    }
    use jni::objects::JValue;
    let v = service::with_app(|env, ctx| {
        let name = env.new_string("connectivity").ok()?;
        let cm = env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)]).ok()?.l().ok()?;
        let net = env.call_method(&cm, "getActiveNetwork", "()Landroid/net/Network;", &[]).ok()?.l().ok()?;
        if net.is_null() {
            return Some(false);
        }
        let caps = env.call_method(&cm, "getNetworkCapabilities", "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;", &[JValue::Object(&net)]).ok()?.l().ok()?;
        if caps.is_null() {
            return Some(false);
        }
        // TRANSPORT_VPN = 4
        env.call_method(&caps, "hasTransport", "(I)Z", &[JValue::Int(4)]).ok()?.z().ok()
    });
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), v));
    v
}

//! The phone screens in a phone-sized window on the desktop.
//!
//! BG_ENGINE=real   the real engine (bg-core): real downloads into BG_DOWNLOADS (default a
//!                  folder in the system temp folder); otherwise the stand-in engine
//! BG_EXAMPLES=1    start the stand-in with a few downloads in different states
//! BG_ADD=url       add this link straight away
//! BG_LIMITS=1     with networks-open: both limits on
//! BG_SAVE=1       keep settings between runs (in $TMPDIR/bg-preview/ui)
//! BG_NAMES=1       add queued downloads named in many scripts (checks the font fallback)
//! BG_CLIP=text     pretend the clipboard holds this (otherwise the real clipboard is read)
//! BG_DARK=1        dark theme
//! BG_REDUCE=1      reduced motion
//! BG_INSETS=t,b    pretend status/gesture bars of t and b points (default 24,16)
//! BG_OPEN=x        after the splash open: sheet, detail (the newest download), networks,
//!                  networks-open (with the first card open), settings
//! BG_SHARED=text  as if that text was shared to the app from another (Settings decide)
//! BG_SIZE=w,h      window size in points (default 412,915; try 800,1280 or 1280,800 for tablets)
//! BG_SHOT=a.png    save a picture of the window BG_SHOT_AFTER seconds in (default 3), then quit

use bg_ui::model::{Backend, Host, Item};
use bg_ui::{App, Page, Platform};
use eframe::egui;

fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "1")
}

struct DesktopHost {
    clip: Option<arboard::Clipboard>,
    fake: Option<String>,
    /// BG_SHARED: text "shared" from another app at start.
    shared: Option<String>,
}

impl Host for DesktopHost {
    fn read_clipboard(&mut self) -> Option<String> {
        if let Some(f) = &self.fake {
            return Some(f.clone());
        }
        self.clip.as_mut()?.get_text().ok()
    }
    fn write_clipboard(&mut self, text: &str) {
        if let Some(c) = self.clip.as_mut() {
            let _ = c.set_text(text.to_owned());
        }
    }
    fn share(&mut self, text: &str) {
        println!("share: {text}");
    }
    fn take_shared(&mut self) -> Option<String> {
        self.shared.take()
    }
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        // Only with BG_SAVE=1, so screenshots always start from the defaults.
        flag("BG_SAVE").then(|| std::env::temp_dir().join("bg-preview").join("ui"))
    }
    fn folders(&self) -> Vec<(String, String)> {
        let home = std::env::var("HOME").unwrap_or_default();
        [("Downloads", "Downloads"), ("Movies", "Movies"), ("Music", "Music"), ("Documents", "Documents")].iter().map(|(n, d)| (n.to_string(), format!("{home}/{d}/BandwidthGoblin"))).collect()
    }
    fn show_in_folder(&mut self, item: &Item) {
        println!("show in folder: {}", item.folder);
    }
    fn open(&mut self, item: &Item) {
        println!("open: {}", item.name);
    }
}

fn main() -> eframe::Result {
    let shot = std::env::var("BG_SHOT").ok();
    // A common phone: 412 x 915 points (Pixel 7 / many mid-range phones). While taking a
    // picture the window stays on top: macOS stops drawing a window that is covered.
    let size = std::env::var("BG_SIZE").ok().and_then(|v| v.split_once(',').and_then(|(a, b)| Some([a.parse::<f32>().ok()?, b.parse::<f32>().ok()?]))).unwrap_or([412.0, 915.0]);
    let mut viewport = egui::ViewportBuilder::default().with_inner_size(size).with_resizable(true).with_title("BandwidthGoblin (phone preview)");
    if shot.is_some() {
        viewport = viewport.with_always_on_top();
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let after: f64 = std::env::var("BG_SHOT_AFTER").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0);
    let (top, bottom) = std::env::var("BG_INSETS").ok().and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((24.0, 16.0));
    let platform = Platform { dark: flag("BG_DARK"), reduce_motion: flag("BG_REDUCE"), inset_top: top, inset_bottom: bottom, ..Default::default() };
    eframe::run_native(
        "bg-preview",
        options,
        Box::new(move |cc| {
            let mut backend: Box<dyn Backend> = if std::env::var("BG_ENGINE").is_ok_and(|v| v == "real") {
                let base = std::env::temp_dir().join("bg-preview");
                let downloads = std::env::var("BG_DOWNLOADS").map(Into::into).unwrap_or_else(|_| base.join("downloads"));
                println!("real engine, saving to {}", std::path::Path::new(&downloads).display());
                Box::new(bg_engine::CoreBackend::new(base.join("state"), downloads).expect("start the engine"))
            } else if flag("BG_EXAMPLES") {
                Box::new(bg_ui::demo::Demo::with_examples())
            } else {
                Box::new(bg_ui::demo::Demo::new())
            };
            let ctx = cc.egui_ctx.clone();
            backend.set_waker(Box::new(move || ctx.request_repaint()));
            if flag("BG_NAMES") {
                // File names in many scripts, to check the font fallback.
                for name in ["中文文件名.mp4", "日本語のファイル.mkv", "한국어 파일.zip", "ملف عربي.pdf", "קובץ בעברית.txt", "हिंदी फ़ाइल.mp3", "বাংলা ফাইল.iso", "தமிழ் கோப்பு.mp4", "ไฟล์ภาษาไทย.zip", "የአማርኛ ፋይል.mp4", "ឯកសារខ្មែរ.pdf", "සිංහල ගොනුව.zip"] {
                    let _ = backend.add(&format!("magnet:?xt=urn:btih:{:040x}&dn={name}", name.len()), false);
                }
            }
            if let Ok(url) = std::env::var("BG_ADD") {
                if let Err(e) = backend.add(&url, true) {
                    eprintln!("could not add {url}: {e}");
                }
            }
            let host = DesktopHost { clip: arboard::Clipboard::new().ok(), fake: std::env::var("BG_CLIP").ok(), shared: std::env::var("BG_SHARED").ok() };
            Ok(Box::new(Preview { ui: App::new(), backend, host, platform, shot, after, asked: false, opened: false, done: Default::default() }))
        }),
    )
}

struct Preview {
    ui: App,
    backend: Box<dyn Backend>,
    host: DesktopHost,
    platform: Platform,
    shot: Option<String>,
    after: f64,
    asked: bool,
    opened: bool,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.opened && ctx.input(|i| i.time) > 1.8 {
            self.opened = true;
            match std::env::var("BG_OPEN").as_deref() {
                Ok("sheet") => self.ui.open_sheet(self.backend.as_ref(), &mut self.host, None),
                Ok("detail") => {
                    if let Some(it) = self.backend.items().first() {
                        self.ui.open_page(Page::Detail(it.id));
                    }
                }
                Ok("networks") => self.ui.open_page(Page::Networks),
                Ok("networks-open") => {
                    self.ui.networks_page.open = self.backend.networks().first().map(|n| n.id.clone());
                    if flag("BG_LIMITS") {
                        // Both limits on, to check the steppers fit.
                        if let Some(id) = self.ui.networks_page.open.clone() {
                            self.ui.prefs.nets.speed_limits.insert(id.clone(), 5);
                            self.ui.prefs.nets.data_caps.insert(id, 10);
                        }
                    }
                    self.ui.open_page(Page::Networks);
                }
                Ok("settings") => self.ui.open_page(Page::Settings),
                _ => {}
            }
        }
        self.ui.frame(ui, self.platform, self.backend.as_mut(), &mut self.host);
        let Some(path) = self.shot.clone() else { return };
        ctx.request_repaint();
        if !self.asked && ctx.input(|i| i.time) >= self.after {
            self.asked = true;
            let done = self.done.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |shot| {
                let [w, h] = shot.resolution();
                match image::save_buffer(&path, shot.as_raw(), w as u32, h as u32, image::ColorType::Rgba8) {
                    Ok(()) => println!("saved {path}"),
                    Err(e) => eprintln!("could not save {path}: {e}"),
                }
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            })));
        }
        if self.done.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

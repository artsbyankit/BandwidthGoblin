//! BandwidthGoblin desktop app. Based on Plexo by Anmol Kapil (MIT); see the
//! About screen and the README for full credits.

// No console window behind the app on Windows (debug builds keep it, for the messages).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod app;
mod brand;
mod draw;
mod fmt;
mod fonts;
mod hero;
mod opens;
mod page;
mod pet;
mod side;
mod theme;

use eframe::egui;

/// BG_LOG=file writes down what the engine says it does (see its `log` lines), for test builds.
#[cfg(debug_assertions)]
struct LogFile(std::sync::Mutex<std::fs::File>);

#[cfg(debug_assertions)]
impl log::Log for LogFile {
    fn enabled(&self, about: &log::Metadata) -> bool {
        about.target().starts_with("bandwidthgoblin")
    }
    fn log(&self, record: &log::Record) {
        use std::io::Write;
        if self.enabled(record.metadata()) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let (secs, ms) = (now / 1000 % 86400, now % 1000);
            let mut file = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(file, "{:02}:{:02}:{:02}.{ms:03} UTC {:5} {} {}", secs / 3600, secs / 60 % 60, secs % 60, record.level(), record.target().trim_start_matches("bandwidthgoblin_core::"), record.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> eframe::Result {
    #[cfg(debug_assertions)]
    if let Some(file) = dev_text("BG_LOG").and_then(|to| std::fs::File::options().create(true).append(true).open(to).ok()) {
        if log::set_boxed_logger(Box::new(LogFile(std::sync::Mutex::new(file)))).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
            log::info!("BandwidthGoblin {} starts", env!("CARGO_PKG_VERSION"));
        }
    }
    // BG_SIZE=1280x720 opens the window at that size (for checking layouts).
    let size = dev_text("BG_SIZE")
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])))
        .unwrap_or([1100.0, 720.0]);
    // BG_TORRENTS=claim or release does what the button in Settings does, says who opens torrent
    // files before and after, and ends.
    if let Some(what) = dev_text("BG_TORRENTS") {
        println!("before: {:?}", opens::opener());
        println!("{what}: {:?}", if what == "claim" { opens::claim() } else { opens::release() });
        std::thread::sleep(std::time::Duration::from_secs(1));
        println!("after: {:?}", opens::opener());
        return Ok(());
    }
    // One copy at a time: two would both run the same downloads and overwrite each other's list.
    // A second one hands its links to the first and leaves.
    let dir = app::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    // Opened for reading as well: Windows won't lock a file that is open only for appending.
    if let Ok(lock) = std::fs::File::options().create(true).read(true).append(true).open(dir.join("app.lock")) {
        if matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
            use std::io::Write;
            let links: Vec<String> = std::env::args_os().skip(1).filter_map(|a| opens::link_of(&a.to_string_lossy())).collect();
            if let Ok(mut inbox) = std::fs::File::options().create(true).append(true).open(dir.join("inbox.txt")) {
                let _ = writeln!(inbox, "{}", links.join("\n"));
            }
            // Taken in within half a second by a running copy. One that is just closing doesn't look
            // any more, but lets go of the lock within a few seconds: then this one carries on.
            let mut ours = false;
            for _ in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if !dir.join("inbox.txt").exists() {
                    break;
                }
                ours = lock.try_lock().is_ok();
                if ours {
                    break;
                }
            }
            if !ours {
                return Ok(());
            }
        }
        // Held for as long as the app runs.
        std::mem::forget(lock);
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("BandwidthGoblin")
        // Ties the window to its .desktop file on Linux, which is where Wayland takes the icon from.
        .with_app_id("bandwidthgoblin")
        .with_inner_size(size)
        .with_min_inner_size([520.0, 404.0]);
    if cfg!(target_os = "macos") {
        // The window's own red/yellow/green buttons sit on top of the hero panel, as in the design.
        viewport = viewport.with_fullsize_content_view(true).with_title_shown(false).with_titlebar_shown(false);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let start = |options| eframe::run_native("BandwidthGoblin", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)?))));
    #[cfg(target_os = "macos")]
    opens::handed::listen();
    if cfg!(target_os = "macos") {
        return start(eframe::NativeOptions { viewport, ..Default::default() });
    }
    // The best graphics card, through DirectX 12 or Vulkan (or OpenGL, or the processor, where
    // there is neither). If its driver fails to start, once more with OpenGL alone. On Windows a
    // card with DirectX 12 comes before all that: loading the others as well costs memory.
    use eframe::wgpu::Backends;
    let mut result = Err(eframe::Error::Wgpu(eframe::egui_wgpu::WgpuError::CustomNativeAdapterSelectionError(String::new())));
    for only in [Some(Backends::DX12), None, Some(Backends::GL)] {
        if only == Some(Backends::DX12) && (!cfg!(windows) || std::env::var_os("WGPU_BACKEND").is_some()) {
            continue;
        }
        if matches!(result, Err(eframe::Error::Wgpu(_))) {
            result = start(graphics(viewport.clone(), only));
        }
    }
    if let Err(why) = &result {
        // Without a console, nothing else would say why no window came up.
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("BandwidthGoblin").set_description(format!("BandwidthGoblin couldn't start: {why}")).show();
    }
    result
}

/// Asks a graphics card for no more than it has: egui's own request is turned down whole by an
/// old card that falls short in one figure the app never comes near.
fn graphics(viewport: egui::ViewportBuilder, only: Option<eframe::wgpu::Backends>) -> eframe::NativeOptions {
    use eframe::egui_wgpu::WgpuSetup;
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    if cfg!(windows) {
        // Windows moves and resizes the window on the thread that draws: waiting for the screen
        // there makes it trail behind the mouse. (The app keeps to its own number of frames.)
        options.wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    }
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        if cfg!(windows) {
            setup.native_adapter_selector = Some(std::sync::Arc::new(move |all, surface| {
                all.iter()
                    .filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface)))
                    // (Windows' stand-in for a card comes only after real ones by any other way.)
                    .filter(|adapter| only != Some(eframe::wgpu::Backends::DX12) || adapter.get_info().device_type != eframe::wgpu::DeviceType::Cpu)
                    .min_by_key(|adapter| card_rank(&adapter.get_info()))
                    .cloned()
                    .ok_or_else(|| "no graphics card can draw here".to_owned())
            }));
        }
        if let Some(backends) = only {
            setup.instance_descriptor.backends = backends;
        }
        let usual = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut wanted = usual(adapter);
            wanted.required_limits = wanted.required_limits.or_worse_values_from(&adapter.limits());
            wanted
        });
    }
    options
}

/// The fastest card first, and on it DirectX 12: with Vulkan, each step of resizing a window took
/// several times as long.
fn card_rank(card: &eframe::wgpu::AdapterInfo) -> (u8, u8) {
    use eframe::wgpu::{Backend, DeviceType};
    let kind = match card.device_type {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        DeviceType::Other => 2,
        DeviceType::VirtualGpu => 3,
        DeviceType::Cpu => 4,
    };
    let route = match card.backend {
        Backend::Dx12 => 0,
        Backend::Vulkan => 1,
        _ => 2,
    };
    (kind, route)
}

/// A developer's test switch, set as an environment variable. Only builds made for testing look
/// at them: the released app has none.
pub(crate) fn dev_var(name: &str) -> Option<std::ffi::OsString> {
    if cfg!(any(debug_assertions, test)) { std::env::var_os(name) } else { None }
}

/// The same, as text.
pub(crate) fn dev_text(name: &str) -> Option<String> {
    dev_var(name)?.into_string().ok()
}

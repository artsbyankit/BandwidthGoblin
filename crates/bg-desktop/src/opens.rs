//! Opening .torrent files from outside the app: which app the system gives them to, and taking
//! them on, when nobody else has them and the user asks for it.

use std::path::Path;

/// Which app opens .torrent files on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opener {
    Nobody,
    Us,
    /// Another one, by its name.
    Other(String),
    /// The system doesn't say, or can't be told.
    Unknown,
}

/// The link for something the app was started with or handed: a web or magnet link as it is, a
/// torrent file as its file link; `None` for anything else.
pub fn link_of(given: &str) -> Option<String> {
    let given = given.trim();
    if given.starts_with("http") || given.starts_with("magnet:") {
        return Some(given.to_owned());
    }
    if given.starts_with("file://") {
        return bandwidthgoblin_core::torrent_link(given).then(|| {
            bandwidthgoblin_core::trust_torrent_file(given);
            given.to_owned()
        });
    }
    bandwidthgoblin_core::torrent_file_link(&std::path::absolute(Path::new(given)).ok()?)
}

pub use system::{claim, forget, opener, release};

#[cfg(target_os = "linux")]
mod system {
    use super::Opener;
    use std::path::PathBuf;
    use std::process::Command;

    const TYPE: &str = "application/x-bittorrent";
    /// A menu entry of its own, not shown in menus. The packaged one doesn't mention torrents:
    /// a system without a torrent app would hand them over without anyone having asked.
    const ENTRY: &str = "bandwidthgoblin-torrent.desktop";

    fn home(var: &str, usual: &str) -> Option<PathBuf> {
        let set = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
        set.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(usual)))
    }

    fn folders() -> Vec<PathBuf> {
        let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        home("XDG_DATA_HOME", ".local/share").into_iter().chain(shared.split(':').map(PathBuf::from)).map(|dir| dir.join("applications")).collect()
    }

    pub fn opener() -> Opener {
        let Ok(out) = Command::new("xdg-mime").args(["query", "default", TYPE]).output() else { return Opener::Unknown };
        let entry = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if entry.is_empty() || entry.contains('/') {
            return Opener::Nobody;
        }
        // An app that was removed leaves its claim behind.
        let Some(text) = folders().iter().find_map(|dir| std::fs::read_to_string(dir.join(&entry)).ok()) else { return Opener::Nobody };
        // An app that is gone but left its menu entry says so here (an older copy of this one too).
        if text.lines().find_map(|l| l.strip_prefix("TryExec=")).map(str::trim).is_some_and(|app| app.starts_with('/') && !std::path::Path::new(app).exists()) {
            return Opener::Nobody;
        }
        if entry == ENTRY {
            return Opener::Us;
        }
        let name = text.lines().find_map(|l| l.strip_prefix("Name=")).unwrap_or(entry.trim_end_matches(".desktop"));
        Opener::Other(name.trim().to_string())
    }

    /// A path as the Exec line of a menu entry wants it.
    pub(super) fn quoted(path: &str) -> String {
        let mut out = String::from("\"");
        for c in path.chars() {
            match c {
                // Escaped once for the quotes, and the backslash itself once more for the file.
                '"' | '`' | '$' => out.extend(['\\', '\\', c]),
                '\\' => out.push_str("\\\\\\\\"),
                '%' => out.push_str("%%"),
                c => out.push(c),
            }
        }
        out + "\""
    }

    pub fn claim() -> Result<(), String> {
        let failed = |why: std::io::Error| why.to_string();
        let dir = home("XDG_DATA_HOME", ".local/share").ok_or("no home folder")?.join("applications");
        let app = std::env::current_exe().map_err(failed)?;
        // (The system adds this to its path once the app was replaced by an update.)
        let app = app.to_str().filter(|p| !p.contains('\n')).ok_or("the app's folder has an unusual name")?.trim_end_matches(" (deleted)");
        std::fs::create_dir_all(&dir).map_err(failed)?;
        // TryExec: with the app gone, the entry counts for nothing.
        let entry = format!("[Desktop Entry]\nType=Application\nName=BandwidthGoblin\nTryExec={}\nExec={} %f\nIcon=bandwidthgoblin\nTerminal=false\nNoDisplay=true\nMimeType={TYPE};\nStartupWMClass=bandwidthgoblin\n", app.replace('\\', "\\\\"), quoted(app));
        std::fs::write(dir.join(ENTRY), entry).map_err(failed)?;
        // Some desktops only look in the list this makes; those without the tool don't need it.
        let _ = Command::new("update-desktop-database").arg(&dir).output();
        let done = Command::new("xdg-mime").args(["default", ENTRY, TYPE]).output().map_err(failed)?;
        if done.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_string()) }
    }

    /// Takes away whatever was set up, also when another app has been chosen since.
    pub fn forget() {
        let _ = release();
    }

    pub fn release() -> Result<(), String> {
        let dir = home("XDG_DATA_HOME", ".local/share").ok_or("no home folder")?.join("applications");
        std::fs::remove_file(dir.join(ENTRY)).map_err(|why| why.to_string())?;
        let _ = Command::new("update-desktop-database").arg(&dir).output();
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use super::Opener;
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, SHChangeNotify, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    const KIND: &str = "Software\\Classes\\BandwidthGoblin.torrent";
    const ENDING: &str = "Software\\Classes\\.torrent";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn ask(what: ASSOCSTR) -> Option<String> {
        let mut text = [0u16; 1024];
        let mut len = text.len() as u32;
        // Safety: the buffer and its length belong together, and both strings end in a zero.
        let answer = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, what, wide(".torrent").as_ptr(), wide("open").as_ptr(), text.as_mut_ptr(), &mut len) };
        let end = text.iter().position(|c| *c == 0)?;
        (answer == 0 && end > 0).then(|| String::from_utf16_lossy(&text[..end]))
    }

    pub fn opener() -> Opener {
        let Some(app) = ask(ASSOCSTR_EXECUTABLE) else {
            // Apps from the Store have a name but no program file.
            return ask(ASSOCSTR_FRIENDLYAPPNAME).map_or(Opener::Nobody, Opener::Other);
        };
        let path = std::path::Path::new(&app);
        let ours = std::env::current_exe().and_then(std::fs::canonicalize).ok();
        if ours.is_some() && std::fs::canonicalize(path).ok() == ours {
            return Opener::Us;
        }
        // Another copy of this app, an older one say: this one may take over from it.
        if ours.as_ref().is_some_and(|ours| ours.file_name() == path.file_name()) {
            return Opener::Nobody;
        }
        // "How do you want to open this?" is no app, and a removed app leaves its claim behind.
        if !path.exists() || path.file_name().is_some_and(|f| f.eq_ignore_ascii_case("OpenWith.exe")) {
            return Opener::Nobody;
        }
        let name = ask(ASSOCSTR_FRIENDLYAPPNAME).or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()));
        name.map_or(Opener::Unknown, Opener::Other)
    }

    fn set(key: &str, value: &str) -> Result<(), String> {
        let value = wide(value);
        // Safety: every string ends in a zero, and the size is the value's own, in bytes.
        let done = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), std::ptr::null(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
        if done == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(done as i32).to_string()) }
    }

    fn tell_windows() {
        // Safety: this notice takes no items.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    }

    /// For this user alone, so it needs no administrator.
    pub fn claim() -> Result<(), String> {
        let app = std::env::current_exe().map_err(|why| why.to_string())?;
        let app = app.to_str().ok_or("the app's folder has an unusual name")?;
        set(KIND, "Torrent")?;
        set(&format!("{KIND}\\DefaultIcon"), &format!("\"{app}\",0"))?;
        set(&format!("{KIND}\\shell\\open\\command"), &format!("\"{app}\" \"%1\""))?;
        set(ENDING, "BandwidthGoblin.torrent")?;
        tell_windows();
        Ok(())
    }

    /// Takes away whatever was set up, but not another app's claim made since.
    pub fn forget() {
        if opener() == Opener::Us {
            let _ = release();
        } else {
            // Safety: the string ends in a zero.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(KIND).as_ptr()) };
        }
    }

    pub fn release() -> Result<(), String> {
        // Safety: every string ends in a zero.
        let done = unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(ENDING).as_ptr(), std::ptr::null());
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(KIND).as_ptr())
        };
        tell_windows();
        if done == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(done as i32).to_string()) }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Opener;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, sel};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSObjectProtocol, NSString, NSURL};

    #[link(name = "UniformTypeIdentifiers", kind = "framework")]
    unsafe extern "C" {}

    /// The system's own idea of a torrent file. Needs macOS 12, as does asking who opens it.
    fn kind(workspace: &NSWorkspace) -> Option<Retained<AnyObject>> {
        if !workspace.respondsToSelector(sel!(URLForApplicationToOpenContentType:)) {
            return None;
        }
        let ending = crate::dev_text("BG_OPENS").unwrap_or_else(|| "torrent".into());
        // Safety: UTType is there from macOS 11, and takes a string.
        unsafe { msg_send![class!(UTType), typeWithFilenameExtension: &*NSString::from_str(&ending)] }
    }

    /// This app, when it runs as one (and not as a bare program).
    fn us() -> Option<Retained<NSURL>> {
        let bundle = NSBundle::mainBundle();
        bundle.bundleIdentifier()?;
        Some(bundle.bundleURL())
    }

    pub fn opener() -> Opener {
        let workspace = NSWorkspace::sharedWorkspace();
        let (Some(kind), Some(us)) = (kind(&workspace), us()) else { return Opener::Unknown };
        // Safety: checked above to be there; it takes a UTType and gives a URL or nothing.
        let app: Option<Retained<NSURL>> = unsafe { msg_send![&workspace, URLForApplicationToOpenContentType: &*kind] };
        let Some(path) = app.and_then(|url| url.path()).map(|p| p.to_string()) else { return Opener::Nobody };
        // Another copy of this app counts as this one.
        let id = NSBundle::bundleWithPath(&NSString::from_str(&path)).and_then(|b| b.bundleIdentifier());
        if us.path().is_some_and(|p| p.to_string() == path) || (id.is_some() && id == NSBundle::mainBundle().bundleIdentifier()) {
            return Opener::Us;
        }
        let name = std::path::Path::new(&path).file_stem().map(|n| n.to_string_lossy().into_owned());
        name.map_or(Opener::Unknown, Opener::Other)
    }

    pub fn claim() -> Result<(), String> {
        let workspace = NSWorkspace::sharedWorkspace();
        let (Some(kind), Some(us)) = (kind(&workspace), us()) else { return Err("this needs macOS 12".into()) };
        let nothing: Option<&AnyObject> = None;
        // Safety: there since macOS 12, checked above; the last argument, a block to call when it
        // is done, may be left out.
        unsafe {
            let _: () = msg_send![&workspace, setDefaultApplicationAtURL: &*us, toOpenContentType: &*kind, completionHandler: nothing.map_or(std::ptr::null::<AnyObject>(), |n| n).cast::<block2::Block<dyn Fn(*mut AnyObject)>>()];
        }
        Ok(())
    }

    pub fn forget() {}

    /// macOS has no way to give a kind of file back to nobody: Finder's Get Info changes it.
    pub fn release() -> Result<(), String> {
        Err("Change it in Finder: Get Info on a torrent file, Open with".into())
    }
}

/// macOS doesn't start an app with the file's name, it tells the running one. The window library
/// has no ear for that, so its go-between with the system is given one.
#[cfg(target_os = "macos")]
pub mod handed {
    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
    use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSURL};
    use std::ptr::NonNull;
    use std::sync::{Mutex, OnceLock};

    static FILES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static WINDOW: OnceLock<eframe::egui::Context> = OnceLock::new();

    extern "C-unwind" fn open(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *mut NSArray<NSURL>) {
        // Safety: the system calls this with a list of URLs.
        let Some(urls) = (unsafe { urls.as_ref() }) else { return };
        let links = urls.iter().filter_map(|url| super::link_of(&url.absoluteString()?.to_string()));
        FILES.lock().unwrap_or_else(|e| e.into_inner()).extend(links);
        if let Some(ctx) = WINDOW.get() {
            ctx.request_repaint();
        }
    }

    /// To be called before the window is made: a file the app is started with comes in early.
    pub fn listen() {
        let ready = block2::RcBlock::new(|_: NonNull<NSNotification>| {
            let Some(app) = MainThreadMarker::new().map(NSApplication::sharedApplication) else { return };
            let Some(delegate) = app.delegate() else { return };
            let object: &AnyObject = (*delegate).as_ref();
            // Safety: the method's shape is the one of application:openURLs:, two objects in and
            // nothing out. Set again so that AppKit looks anew at what its delegate can do.
            unsafe {
                let method: Imp = std::mem::transmute(open as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>));
                class_addMethod(std::ptr::from_ref(object.class()).cast_mut(), sel!(application:openURLs:), method, c"v@:@@".as_ptr());
            }
            app.setDelegate(None);
            app.setDelegate(Some(&delegate));
        });
        // Safety: a notification of AppKit's own; the block takes what it sends.
        unsafe {
            std::mem::forget(NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &ready));
        }
    }

    /// The torrent files handed over since the last time.
    pub fn take(ctx: &eframe::egui::Context) -> Vec<String> {
        let _ = WINDOW.set(ctx.clone());
        std::mem::take(&mut FILES.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_and_torrent_files_are_taken() {
        assert_eq!(link_of("https://a.example/x").as_deref(), Some("https://a.example/x"));
        assert_eq!(link_of("file:///home/me/a%20b.torrent").as_deref(), Some("file:///home/me/a%20b.torrent"));
        assert_eq!(link_of("file:///etc/passwd"), None);
        assert_eq!(link_of("--help"), None);
        assert!(link_of("some film.torrent").is_some_and(|l| l.starts_with("file://") && l.ends_with("some%20film.torrent")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_odd_folder_name_survives_the_menu_entry() {
        assert_eq!(system::quoted("/opt/My Apps/100%/b$g"), r#""/opt/My Apps/100%%/b\\$g""#);
    }
}

//! BandwidthGoblin's phone screens. Pure egui: the Android app (`bg-android`) and the desktop
//! preview (`bg-preview`) both hand it a `Context` every frame plus what the platform knows
//! (dark mode, "remove animations", the status bar's height), the download engine
//! (`model::Backend`) and the phone (`model::Host`).

pub mod anim;
pub mod brand;
pub mod chart;
pub mod demo;
pub mod detail;
pub mod draw;
pub mod fmt;
pub mod fonts;
pub mod home;
pub mod link;
pub mod model;
pub mod pages;
pub mod perms;
pub mod redact;
pub mod pet;
pub mod prefs;
pub mod sheet;
pub mod splash;
pub mod theme;
pub mod threads;
pub mod ui;

use egui::{pos2, FontFamily, FontId, Rect};
use model::{Backend, Host, Id, Item, NetInfo};
use std::sync::Arc;
use theme::Pal;

/// What the platform tells the screens; re-read every frame, so a theme switch shows at once.
#[derive(Clone, Copy, Debug, Default)]
pub struct Platform {
    pub dark: bool,
    /// The system's "Remove animations" (Android) or "Reduce motion" setting.
    pub reduce_motion: bool,
    /// Space the system draws over at the top and bottom (status bar, gesture bar), in points.
    pub inset_top: f32,
    pub inset_bottom: f32,
    /// Side bars and cutouts (a landscape phone with three-button navigation).
    pub inset_left: f32,
    pub inset_right: f32,
    /// The on-screen keyboard's height when it is up (0 when down), in points: the screens keep
    /// the box being typed in, and the sheet's buttons, above it.
    pub inset_keyboard: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    /// The big speed figure.
    Thin,
    Light,
    Medium,
    Semi,
    /// Headlines: the same face, bold.
    Display,
}

pub fn font(size: f32, weight: Weight) -> FontId {
    let family = match weight {
        Weight::Medium => FontFamily::Proportional,
        Weight::Thin => FontFamily::Name("thin".into()),
        Weight::Light => FontFamily::Name("light".into()),
        Weight::Semi => FontFamily::Name("semi".into()),
        Weight::Display => FontFamily::Name("display".into()),
    };
    // Small print is set a point larger than the design's figures, as on the desktop.
    FontId::new(if size <= 14.0 { size + 1.0 } else { size }, family)
}

/// All text is Inter, as on the desktop: one variable font set in a few weights.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let bytes: &'static [u8] = include_bytes!("../../../assets/fonts/Inter.ttf");
    for (name, weight) in [
        ("medium", 500.0),
        ("thin", 200.0),
        ("light", 300.0),
        ("semi", 600.0),
        ("display", 700.0),
    ] {
        let key = format!("inter-{name}");
        let tweak = egui::FontTweak {
            coords: egui::epaint::text::VariationCoords::new([(b"wght", weight)]),
            ..Default::default()
        };
        fonts.font_data.insert(
            key.clone(),
            Arc::new(egui::FontData::from_static(bytes).tweak(tweak)),
        );
        let mut list = fallback.clone();
        list.insert(0, key);
        let family = if name == "medium" {
            FontFamily::Proportional
        } else {
            FontFamily::Name(name.into())
        };
        fonts.families.insert(family, list);
    }
    ctx.set_fonts(fonts);
}

/// What one frame knows, handed to every screen.
pub struct Cx {
    pub pal: Pal,
    pub motion: bool,
    pub now: f64,
    pub dt: f32,
    /// The whole screen, and the part the system bars leave free.
    pub full: Rect,
    pub area: Rect,
    pub items: Vec<Item>,
    pub nets: Vec<NetInfo>,
    pub speed: f64,
    /// Asks the next frame to be drawn (something is moving).
    pub busy: bool,
    /// Download cards show sizes and time left (Detailed) or only the bar (Simple).
    pub detailed: bool,
    /// A tap on Cancel cancels, without the hold.
    pub quick_cancel: bool,
    /// Networks switched on (true) or off by a tap this frame, to be saved.
    pub toggled: Vec<(String, bool)>,
    /// The logo was double-tapped: open the repo page.
    pub open_repo: bool,
}

/// A full screen that slides in from the right over the list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Detail(Id),
    Networks,
    Settings,
    /// "Before you begin" at the start, "Permissions" from Settings.
    Permissions,
}

/// Light, dark, or whatever the phone says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Device,
    Light,
    Dark,
}

pub struct App {
    started: Option<f64>,
    last: Option<f64>,
    fonts_ready: bool,
    icon: Option<egui::TextureHandle>,
    /// Everything the user set (theme, folder, video choices, per-network names and limits),
    /// saved to the app's data folder whenever it changes.
    pub prefs: prefs::Prefs,
    /// What was last read or written, so it is only saved when something changed.
    saved: Option<prefs::Prefs>,
    /// What the engine was last given.
    applied: Option<prefs::Prefs>,
    /// A short note at the foot of the screen, and when it appeared.
    notice: Option<(String, f64)>,
    /// Changes not written yet, and since when they have stood still.
    pending: Option<prefs::Prefs>,
    pending_at: f64,
    pub settings_page: pages::SettingsPage,
    /// Downloads the countdown just started: the note undoes them when tapped.
    undo: Option<Vec<model::Id>>,
    pub perms_page: perms::PermsPage,
    /// The start's permissions check has run this launch.
    perms_checked: bool,
    /// 0 = light, 1 = dark, moving between them over 0.28 s.
    shade: Option<f32>,
    pub home: home::Home,
    pub sheet: Option<sheet::Sheet>,
    pub networks_page: pages::NetworksPage,
    /// The open page and how far it has slid in, plus one on its way out.
    page: Option<Page>,
    leaving: Option<Page>,
    /// Speeds as shown: eased over about a second, so a limiter's bursts read as one steady figure.
    speed_shown: f64,
    net_speed_shown: std::collections::HashMap<String, f64>,
    /// Settings was open last frame (each fresh visit is counted).
    settings_was_open: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// Whether the screen is dark now (past the middle of the cross-fade), for the system
    /// bars' icons to match.
    pub fn is_dark(&self) -> bool {
        self.shade.is_some_and(|s| s > 0.5)
    }

    pub fn new() -> Self {
        Self {
            started: None,
            last: None,
            fonts_ready: false,
            icon: None,
            prefs: prefs::Prefs::default(),
            saved: None,
            applied: None,
            pending: None,
            notice: None,
            pending_at: 0.0,
            settings_page: pages::SettingsPage::default(),
            undo: None,
            perms_page: perms::PermsPage::default(),
            perms_checked: false,
            shade: None,
            home: home::Home::default(),
            sheet: None,
            networks_page: pages::NetworksPage::default(),
            page: None,
            leaving: None,
            speed_shown: 0.0,
            net_speed_shown: Default::default(),
            settings_was_open: false,
        }
    }

    /// The New download sheet, as when a link is shared to the app from elsewhere.
    pub fn open_sheet(&mut self, backend: &dyn Backend, host: &mut dyn Host, shared: Option<&str>) {
        self.sheet = Some(sheet::Sheet::open(backend, host, shared, &self.prefs));
    }

    fn take_shared(&mut self, text: &str, backend: &mut dyn Backend, host: &mut dyn Host, now: f64) {
        use prefs::Shared;
        // Opened from a web page or another app (not shared by the user): the sheet asks, and never
        // starts it by itself.
        let must_ask = host.shared_must_ask();
        if self.prefs.shared == Shared::Ask || must_ask {
            self.sheet = Some(sheet::Sheet::open_as(backend, host, Some(text), &self.prefs, !must_ask));
            return;
        }
        let links: Vec<String> = link::find_all(text)
            .into_iter()
            .filter(|u| backend.check(u).is_some())
            .map(str::to_owned)
            .collect();
        let mut added = 0;
        for u in &links {
            if let Ok(id) = backend.add(u, true) {
                host.download_added(id, &self.prefs.folder);
                added += 1;
            }
        }
        if added == 0 {
            // Nothing that could be added: the sheet says why.
            self.open_sheet(backend, host, Some(text));
        } else if self.prefs.shared == Shared::AddAndTell {
            let what = if added == 1 { "1 download".to_owned() } else { format!("{added} downloads") };
            self.notice = Some((format!("Added {what} from another app"), now));
        }
    }

    pub fn open_page(&mut self, page: Page) {
        self.page = Some(page);
    }

    /// Draw one frame into the window's root `Ui` (the whole screen).
    pub fn frame(
        &mut self,
        ui: &mut egui::Ui,
        platform: Platform,
        backend: &mut dyn Backend,
        host: &mut dyn Host,
    ) {
        let ctx = ui.ctx().clone();
        if !self.fonts_ready {
            setup_fonts(&ctx);
            // Names in other scripts: the system's fonts, found when a letter is missing.
            fonts::install(&ctx);
            self.fonts_ready = true;
        }
        if self.icon.is_none() {
            let px = (176.0 * ctx.pixels_per_point()).round().clamp(64.0, 1024.0) as u32;
            self.icon = ui::icon_texture(&ctx, px);
        }
        let now = ctx.input(|i| i.time);
        let dt = (now - self.last.unwrap_or(now)).clamp(0.0, 0.1) as f32;
        self.last = Some(now);
        let t = (now - *self.started.get_or_insert(now)) as f32;
        // Settings: read once, saved after any change, handed to the engine when they change.
        // (Not before the folder is known: defaults saved over the real file would wipe it.)
        if self.saved.is_none() {
            if let Some(dir) = host.data_dir() {
                self.prefs = prefs::Prefs::load(&dir);
                // The beta (the app with logs) tries new things first: "Start links by
                // themselves" on, once; the user can turn it off in Settings.
                if host.has_logs() && !self.prefs.beta_set {
                    self.prefs.beta_set = true;
                    self.prefs.auto_start = 2;
                }
                self.saved = Some(self.prefs.clone());
            }
        }
        // Going to the background stops frames, so what is waiting is written now.
        let leaving = ctx.input(|i| i.viewport().focused == Some(false));
        // Written once changes have paused for half a second (typing a name doesn't write
        // the file on every letter); handed to the engine at once, below.
        if self.saved.is_some() && self.saved.as_ref() != Some(&self.prefs) {
            if self.pending != Some(self.prefs.clone()) {
                self.pending = Some(self.prefs.clone());
                self.pending_at = now;
            }
            if now - self.pending_at >= 0.5 || leaving {
                if let Some(dir) = host.data_dir() {
                    let _ = self.prefs.save(&dir);
                }
                self.saved = Some(self.prefs.clone());
                self.pending = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(520));
            }
        }
        if self.applied.as_ref() != Some(&self.prefs) {
            backend.apply_prefs(&self.prefs);
            self.applied = Some(self.prefs.clone());
        }
        // "Before you begin": once settings are read, at a start while something worth asking for
        // is missing and this version of the page hasn't been answered (so also once after an
        // update). A link shared at the same time still opens its sheet over it.
        if self.saved.is_some() && !self.perms_checked {
            self.perms_checked = true;
            if self.prefs.perm_answered < perms::VERSION && perms::missing(host) {
                self.perms_page.first = true;
                self.page = Some(Page::Permissions);
            }
        }
        // After a Skip: once more, when the first long download (over 100 MB) starts.
        if self.prefs.perm_answered >= perms::VERSION && !self.prefs.perm_reasked && self.page.is_none() && self.sheet.is_none() {
            let long = backend.items().iter().any(|i| i.status.active() && i.total.is_some_and(|t| t > 100 * 1024 * 1024));
            if long && perms::missing(host) {
                self.prefs.perm_reasked = true;
                self.perms_page.first = true;
                self.page = Some(Page::Permissions);
            }
        }
        // A link shared from another app, handled as Settings says (once settings are read and with the engine).
        // (Not while a sheet is open: a second link or file waits until it closes.)
        if self.saved.is_some() && self.sheet.is_none() {
            if let Some(text) = host.take_shared() {
                self.take_shared(&text, backend, host, now);
            }
        }
        // Performance mode turns the animations off, as the phone's own setting does.
        let motion = !platform.reduce_motion && !self.prefs.performance;
        backend.step(now, dt as f64);

        // The theme cross-fades, as on the desktop (0.28 s).
        let dark = match self.prefs.theme {
            Theme::Device => platform.dark,
            Theme::Light => false,
            Theme::Dark => true,
        };
        let goal = dark as u8 as f32;
        let shade = self.shade.get_or_insert(goal);
        if motion && *shade != goal {
            let step = dt / 0.28;
            *shade = if goal > *shade {
                (*shade + step).min(goal)
            } else {
                (*shade - step).max(goal)
            };
        } else {
            *shade = goal;
        }
        let shade = *shade;
        let pal = Pal::between(anim::ease_in_out(shade));

        // The on-screen keyboard takes its height off the bottom of everything, so the box being
        // typed in and the sheet's buttons stay above it; eased up and down (at once without motion).
        let keyboard = anim::motion(&ctx, "keyboard", platform.inset_keyboard.max(0.0), anim::Motion::CalmSpatial, motion).max(0.0);
        let mut full = ctx.content_rect();
        if keyboard > 0.5 {
            full.max.y = (full.max.y - keyboard).max(full.min.y + 120.0);
        }
        let bottom_bar = if keyboard > 0.5 { 0.0 } else { platform.inset_bottom };
        let area = Rect::from_min_max(
            pos2(full.left() + platform.inset_left, full.top() + platform.inset_top),
            pos2(full.right() - platform.inset_right, full.bottom() - bottom_bar),
        );
        // Newest first, whichever engine is behind the screens.
        let mut items = backend.items();
        items.sort_by(|a, b| b.id.cmp(&a.id));
        let mut nets = backend.networks();
        self.prefs.nets.apply(&mut nets);
        // Nothing moving: every speed is 0 at once (a paused download must not read "2 KB/s").
        // Otherwise eased over about a second.
        let moving = items.iter().any(|i| i.status.active() && !i.waiting);
        let k = 1.0 - (-(dt as f64) / 1.0).exp();
        let raw = backend.total_speed();
        self.speed_shown = if moving { self.speed_shown + (raw - self.speed_shown) * k } else { 0.0 };
        if self.speed_shown < 512.0 && raw == 0.0 {
            self.speed_shown = 0.0;
        }
        for n in &mut nets {
            let shown = self.net_speed_shown.entry(n.id.clone()).or_insert(0.0);
            *shown = if moving { *shown + (n.speed - *shown) * k } else { 0.0 };
            if *shown < 512.0 && n.speed == 0.0 {
                *shown = 0.0;
            }
            n.speed = *shown;
        }
        let speed = self.speed_shown;
        let mut cx = Cx {
            pal,
            motion,
            now,
            dt,
            full,
            area,
            items,
            nets,
            speed,
            // Still easing toward the real speed: draw again.
            busy: shade != goal || (moving && (raw - speed).abs() > 1024.0),
            detailed: self.prefs.detailed,
            quick_cancel: self.prefs.cancel_without_asking,
            toggled: Vec::new(),
            open_repo: false,
        };
        let look = splash::at(t, platform.reduce_motion);
        // Note which downloads have just finished, for every item, drawn or not: a card that
        // was on another tab, or under a page, when it finished must not pop later when the tab changes.
        for it in &cx.items {
            let done_now = it.status == model::St::Done;
            let was_done = ui.ctx().data_mut(|d| {
                std::mem::replace(d.get_temp_mut_or(egui::Id::unique(("was-done", it.id)), done_now), done_now)
            });
            if done_now && !was_done && cx.motion {
                anim::spring_set(ui.ctx(), ("done-pop", it.id), 1.22);
            }
        }


        ui.painter().rect_filled(full, 0.0, pal.bg);

        // Pages slide in from the right; the list underneath drifts a little left and dims.
        let target = self.page.is_some() as u8 as f32;
        let slide = anim::motion(
            &ctx,
            "page-slide",
            target,
            anim::Motion::CalmSpatial,
            motion,
        )
        .clamp(0.0, 1.0);
        if let Some(p) = self.page {
            self.leaving = Some(p);
        } else if slide <= 0.001 {
            self.leaving = None;
        }
        let shown = self.leaving;
        let mut ask = home::Ask::None;
        // Sideways tablets show details beside the list (380 points) instead of over it.
        // Only where the list still has a usable width beside the side panel and the pane.
        let beside = home::layout(egui::vec2(full.width(), area.height())) == home::Layout::Expanded
            && full.width() - home::PANEL - 380.0 >= 420.0
            && matches!(shown, Some(Page::Detail(_)));
        if beside {
            let pane = 380.0 * slide;
            self.home.reserve_right = pane;
            let sheet_open = self.sheet.is_some();
            ask = self.home.frame(
                ui,
                &mut cx,
                backend,
                self.icon.as_ref(),
                look.downloads,
                !sheet_open,
            );
            let (old_full, old_area) = (cx.full, cx.area);
            cx.full = Rect::from_min_max(pos2(full.right() - 380.0, full.top()), full.max);
            cx.area = Rect::from_min_max(pos2(cx.full.left(), old_area.top()), old_area.max);
            let start = ui::mark(ui);
            ui.painter().rect_filled(cx.full, 0.0, pal.bg);
            let out = match shown {
                Some(Page::Detail(id)) => detail::frame(
                    ui,
                    &mut cx,
                    backend,
                    host,
                    id,
                    self.sheet.is_none() && self.page.is_some(),
                ),
                _ => false,
            };
            ui.painter().line_segment(
                [cx.full.left_top(), cx.full.left_bottom()],
                egui::Stroke::new(1.0, pal.line),
            );
            ui::transform_since(
                ui,
                start,
                egui::emath::TSTransform::from_translation(egui::vec2(380.0 * (1.0 - slide), 0.0)),
            );
            (cx.full, cx.area) = (old_full, old_area);
            let back = self.sheet.is_none()
                && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::BrowserBack));
            if out || back {
                self.page = None;
            }
            // A tap on another download swaps the pane over to it.
            if let home::Ask::Open(Page::Detail(id)) = ask {
                self.page = Some(Page::Detail(id));
                self.leaving = self.page;
                ask = home::Ask::None;
            }
        } else {
            self.home.reserve_right = 0.0;
        }
        if !beside && (shown.is_none() || slide < 0.999) {
            let start = ui::mark(ui);
            let sheet_open = self.sheet.is_some();
            ask = self.home.frame(
                ui,
                &mut cx,
                backend,
                self.icon.as_ref(),
                look.downloads,
                !sheet_open && self.page.is_none(),
            );
            if slide > 0.0 {
                ui::transform_since(
                    ui,
                    start,
                    egui::emath::TSTransform::from_translation(egui::vec2(
                        -full.width() * 0.25 * slide,
                        0.0,
                    )),
                );
                ui.painter().rect_filled(
                    full,
                    0.0,
                    egui::Color32::BLACK.gamma_multiply(0.12 * slide),
                );
            }
        }
        let mut open_next = None;
        if let Some(page) = shown.filter(|_| !beside) {
            let start = ui::mark(ui);
            ui.painter().rect_filled(full, 0.0, pal.bg);
            let out = match page {
                Page::Detail(id) => detail::frame(
                    ui,
                    &mut cx,
                    backend,
                    host,
                    id,
                    self.sheet.is_none() && self.page.is_some(),
                ),
                // A page sliding out (or under the sheet) is drawn but takes no taps: its
                // tap areas stay put while its drawing moves.
                Page::Networks | Page::Settings | Page::Permissions => {
                    let live = self.sheet.is_none() && self.page.is_some();
                    let drawn_at = full.translate(egui::vec2(full.width() * (1.0 - slide), 0.0));
                    let out = ui.scope(|ui| {
                        if !live {
                            ui.style_mut().visuals.disabled_alpha = 1.0;
                            ui.disable();
                        }
                        if page == Page::Networks {
                            self.networks_page.frame(ui, &mut cx, backend, &mut self.prefs.nets)
                        } else if page == Page::Permissions {
                            match self.perms_page.frame(ui, &mut cx, host, &mut self.prefs) {
                                pages::Leave::Back => {
                                    // From Settings, back to Settings; from the start, to the list.
                                    if !self.perms_page.first {
                                        open_next = Some(Page::Settings);
                                    }
                                    true
                                }
                                _ => false,
                            }
                        } else {
                            match self.settings_page.frame(ui, &mut cx, backend, host, &mut self.prefs) {
                                pages::Leave::Stay => false,
                                pages::Leave::Back => true,
                                pages::Leave::Open(p) => {
                                    open_next = Some(p);
                                    false
                                }
                            }
                        }
                    })
                    .inner;
                    // Its own taps are off, but home's would land through where it still shows.
                    if !live {
                        ui.interact(drawn_at, egui::Id::unique("page-shield"), egui::Sense::click());
                    }
                    out
                }
            };
            ui::transform_since(
                ui,
                start,
                egui::emath::TSTransform::from_translation(egui::vec2(
                    full.width() * (1.0 - slide),
                    0.0,
                )),
            );
            let back = self.sheet.is_none()
                && ctx.input(|i| {
                    i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::BrowserBack)
                });
            if out || back {
                self.page = None;
            }
        }
        if let Some(p) = open_next {
            if p == Page::Permissions {
                self.perms_page.first = false;
            }
            self.page = Some(p);
            self.leaving = Some(p);
        }
        match ask {
            home::Ask::None => {}
            home::Ask::NewDownload => self.open_sheet(backend, host, None),
            home::Ask::Open(page) => {
                // From details beside the list to a page that covers it: that page slides in
                // from the start, rather than showing at once.
                if beside && !matches!(page, Page::Detail(_)) {
                    anim::spring_set(&ctx, "page-slide", 0.0);
                }
                self.page = Some(page);
            }
            home::Ask::ToggleTheme => {
                self.prefs.theme = if dark { Theme::Light } else { Theme::Dark }
            }
        }
        if let Some(s) = &mut self.sheet {
            match s.frame(ui, &mut cx, backend, host, &mut self.prefs) {
                sheet::Out::Stay => {}
                sheet::Out::Closed => {
                    // Started by the countdown: a note that undoes it when tapped.
                    if !s.auto_added.is_empty() {
                        self.undo = Some(std::mem::take(&mut s.auto_added));
                        self.notice = Some(("Started · Undo".to_owned(), now));
                    }
                    self.sheet = None;
                }
            }
        }

        if look.splash > 0.0 {
            splash::paint(ui.painter(), full, &pal, look, self.icon.as_ref());
        }
        // The note at the foot: in, three seconds, out.
        if let Some((text, at)) = &mut self.notice {
            // Its three seconds start once the splash has gone.
            if !look.done {
                *at = now;
            }
            let age = (now - *at) as f32;
            if age > 3.3 {
                self.notice = None;
                self.undo = None;
            } else {
                let k = if cx.motion { (age / 0.2).min(1.0).min((3.3 - age) / 0.3) } else { 1.0 };
                let p = ui.painter();
                // A long message wraps inside the pill (it grows taller) instead of running off.
                let max_w = area.width() - 32.0;
                let w = (draw::measure(p, text, 14.0, Weight::Medium, 0.0).x + 40.0).min(max_w);
                let mut job = egui::text::LayoutJob::simple(text.clone(), crate::font(14.0, Weight::Medium), pal.bg.gamma_multiply(k), w - 40.0);
                job.halign = egui::Align::Center;
                job.wrap.max_rows = 3;
                job.wrap.overflow_character = Some('…');
                let g = p.layout_job(job);
                let h = (g.rect.height() + 24.0).max(44.0);
                let pill = egui::Rect::from_center_size(
                    egui::pos2(area.center().x, area.bottom() - 100.0 + 8.0 * (1.0 - k)),
                    egui::vec2(w, h),
                );
                p.rect_filled(pill, 22.0, pal.ink.gamma_multiply(k));
                p.galley(egui::pos2(pill.center().x, pill.center().y - g.rect.height() / 2.0), g, pal.bg.gamma_multiply(k));
                cx.busy = true;
                if self.undo.is_some() {
                    let resp = ui.interact(pill, ui.make_persistent_id("notice-undo"), egui::Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Undo"));
                    if resp.clicked() {
                        for id in self.undo.take().unwrap_or_default() {
                            backend.remove(id, true);
                        }
                        self.notice = Some(("Removed".to_owned(), now));
                    }
                }
            }
        }
        // Something the phone has to say (a file that is gone, no app to open it).
        if let Some(text) = host.take_notice() {
            self.notice = Some((text, now));
            cx.busy = true;
        }
        // Each fresh visit to Settings counts (the Firefox card leads it for the first ten).
        let settings_open = self.page == Some(Page::Settings);
        if settings_open && !self.settings_was_open {
            self.prefs.settings_opens = self.prefs.settings_opens.saturating_add(1);
        }
        self.settings_was_open = settings_open;
        // A link came in from the Firefox extension: it is set up, so it is no longer offered.
        if !self.prefs.extension_linked && host.extension_linked() {
            self.prefs.extension_linked = true;
        }
        // The phone keeps the app working in the background only while something downloads or
        // waits its turn.
        let active = cx.items.iter().filter(|i| i.status.active() || i.status == model::St::Queued).count();
        host.set_saver_pause(self.prefs.saver_pause);
        // From the settings, not the list: with Wi-Fi up, some phones list mobile data only once
        // it is asked for.
        host.set_mobile_wanted(self.prefs.mobile_data && !self.prefs.nets.off.contains("mobile"));
        host.running(active, cx.speed, self.prefs.notifications, self.prefs.background);
        // Back with nothing open on top: leave the app, as Android apps do (downloads carry on).
        if self.page.is_none()
            && self.sheet.is_none()
            && self.leaving.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::BrowserBack))
        {
            host.leave();
        }
        // Switches tapped on home, saved with the settings.
        // A folder picked with the phone's picker: the place to save from now on.
        if let Some(folder) = host.take_picked_folder() {
            // Picked from the add sheet: for that download (it becomes the default once the add
            // works, as any folder chosen there). Picked from Settings: the default at once.
            match &mut self.sheet {
                Some(sheet) => sheet.set_folder(folder),
                None => self.prefs.folder = folder,
            }
        }
        if std::mem::take(&mut cx.open_repo) {
            host.open_url(ui::REPO_URL);
        }
        for (id, on) in std::mem::take(&mut cx.toggled) {
            if on {
                self.prefs.nets.off.remove(&id);
            } else {
                self.prefs.nets.off.insert(id);
            }
        }
        if !look.done || cx.busy {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the whole app headless for a few seconds of frames: splash, list, a download added
    /// through the sheet, its details page, and back. Nothing should panic.
    #[test]
    fn frames_run_headless() {
        let ctx = egui::Context::default();
        let mut app = App::new();
        let mut backend = demo::Demo::new();
        let mut host = model::NoHost;
        let mut run = |app: &mut App, backend: &mut demo::Demo, t: f64| {
            let input = egui::RawInput {
                time: Some(t),
                screen_rect: Some(Rect::from_min_size(
                    pos2(0.0, 0.0),
                    egui::vec2(412.0, 915.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                app.frame(
                    ui,
                    Platform {
                        dark: false,
                        reduce_motion: false,
                        inset_top: 24.0,
                        inset_bottom: 16.0,
                        ..Default::default()
                    },
                    backend,
                    &mut host,
                )
            });
            out.textures_delta.clear();
        };
        let mut t = 0.0;
        for _ in 0..60 {
            t += 1.0 / 30.0;
            run(&mut app, &mut backend, t);
        }
        backend.add("https://example.com/file.bin", true).unwrap();
        for _ in 0..120 {
            t += 1.0 / 30.0;
            run(&mut app, &mut backend, t);
        }
        app.open_page(Page::Detail(1));
        for _ in 0..30 {
            t += 1.0 / 30.0;
            run(&mut app, &mut backend, t);
        }
        app.page = None;
        app.prefs.theme = Theme::Dark;
        app.open_page(Page::Settings);
        for _ in 0..30 {
            t += 1.0 / 30.0;
            run(&mut app, &mut backend, t);
        }
    }

    /// A finger held still on "Hold to cancel" for a second cancels the download. (Once a freeze:
    /// input read inside data_mut; then never finishing: a long press counted as a drag.)
    #[test]
    fn holding_cancel_cancels() {
        let ctx = egui::Context::default();
        let mut app = App::new();
        let mut backend = demo::Demo::new();
        let mut host = model::NoHost;
        let id = backend.add("https://example.com/big.bin", true).unwrap();
        app.open_page(Page::Detail(id));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(412.0, 915.0));
        let mut t = 0.0;
        let mut frame = |app: &mut App, backend: &mut demo::Demo, t: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput { time: Some(t), screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                app.frame(ui, Platform { inset_top: 24.0, inset_bottom: 16.0, ..Default::default() }, backend, &mut host)
            });
            out.textures_delta.clear();
        };
        // Past the splash, the page slid in.
        for _ in 0..120 {
            t += 1.0 / 30.0;
            frame(&mut app, &mut backend, t, vec![]);
        }
        let cancel: Rect = ctx.data(|d| d.get_temp(egui::Id::unique("detail-cancel-rect"))).expect("details drew Cancel");
        let at = cancel.center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        t += 1.0 / 30.0;
        frame(&mut app, &mut backend, t, vec![egui::Event::PointerMoved(at), press(true)]);
        for _ in 0..45 {
            t += 1.0 / 30.0;
            frame(&mut app, &mut backend, t, vec![]);
        }
        assert!(backend.items().iter().all(|i| i.id != id), "still in the list after a 1.5 s hold");
        t += 1.0 / 30.0;
        frame(&mut app, &mut backend, t, vec![press(false)]);
    }

    /// A host that remembers the pages it was asked to open.
    #[derive(Default)]
    struct UrlHost(Vec<String>);
    impl model::Host for UrlHost {
        fn read_clipboard(&mut self) -> Option<String> {
            None
        }
        fn write_clipboard(&mut self, _text: &str) {}
        fn open_url(&mut self, url: &str) {
            self.0.push(url.to_owned());
        }
    }

    /// A double tap on the logo (header and empty list) opens the repo; a single tap doesn't.
    #[test]
    fn double_tap_logo_opens_repo() {
        logo_test(egui::vec2(412.0, 915.0), &["header", "empty"]);
        // A sideways tablet: the logo is in the side panel.
        logo_test(egui::vec2(1280.0, 800.0), &["panel"]);
    }

    fn logo_test(size: egui::Vec2, keys: &[&str]) {
        let ctx = egui::Context::default();
        let mut app = App::new();
        let mut backend = demo::Demo::new();
        for it in backend.items() {
            backend.remove(it.id, false);
        }
        let mut host = UrlHost::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut t = 0.0;
        let mut frame = |app: &mut App, backend: &mut demo::Demo, host: &mut UrlHost, t: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput { time: Some(t), screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.frame(ui, Platform { inset_top: 24.0, inset_bottom: 16.0, ..Default::default() }, backend, host));
            out.textures_delta.clear();
        };
        for _ in 0..120 {
            t += 1.0 / 30.0;
            frame(&mut app, &mut backend, &mut host, t, vec![]);
        }
        for &key in keys {
            let rect: Rect = ctx.data(|d| d.get_temp(egui::Id::unique(("logo-rect", key)))).unwrap_or_else(|| panic!("{key} logo drawn"));
            let at = rect.center();
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let mut tap = |app: &mut App, backend: &mut demo::Demo, host: &mut UrlHost, t: &mut f64| {
                *t += 0.03;
                frame(app, backend, host, *t, vec![egui::Event::PointerMoved(at), press(true)]);
                *t += 0.05;
                frame(app, backend, host, *t, vec![press(false), egui::Event::PointerGone]);
            };
            // One tap, then a long pause: nothing opens.
            tap(&mut app, &mut backend, &mut host, &mut t);
            for _ in 0..30 {
                t += 1.0 / 30.0;
                frame(&mut app, &mut backend, &mut host, t, vec![]);
            }
            assert!(host.0.is_empty(), "a single tap on the {key} logo opened something");
            tap(&mut app, &mut backend, &mut host, &mut t);
            tap(&mut app, &mut backend, &mut host, &mut t);
            t += 0.03;
            frame(&mut app, &mut backend, &mut host, t, vec![]);
            assert_eq!(host.0, vec![ui::REPO_URL.to_owned()], "double tap on the {key} logo");
            host.0.clear();
            for _ in 0..30 {
                t += 1.0 / 30.0;
                frame(&mut app, &mut backend, &mut host, t, vec![]);
            }
        }
    }

    /// Every screen at phone, folded, sideways and tablet sizes, light and dark, with awkward
    /// names (long, Hindi, emoji, no extension): nothing may panic (text cut inside a character,
    /// a rect turned inside out, a division by zero on a tiny screen).
    #[test]
    fn every_screen_every_size() {
        let sizes = [(320.0, 568.0), (412.0, 915.0), (915.0, 412.0), (673.0, 841.0), (800.0, 1280.0), (1280.0, 800.0), (280.0, 653.0)];
        let links = [
            "https://example.com/%E0%A4%AB%E0%A4%BC%E0%A4%BF%E0%A4%B2%E0%A5%8D%E0%A4%AE-%F0%9F%98%80-a-very-long-name-that-goes-on-and-on-and-on-and-on-and-on-and-on.mp4",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://www.youtube.com/shorts/abcdefghijk",
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Some%20Torrent%20%F0%9F%8E%AC",
            "https://example.com/noext",
        ];
        for (w, h) in sizes {
            for dark in [false, true] {
                let ctx = egui::Context::default();
                let mut app = App::new();
                app.prefs.theme = if dark { Theme::Dark } else { Theme::Light };
                let mut backend = demo::Demo::new();
                let mut host = model::NoHost;
                for l in links {
                    let _ = backend.add(l, true);
                }
                let mut t = 0.0;
                let mut run = |app: &mut App, backend: &mut demo::Demo, t: &mut f64, n: usize| {
                    for _ in 0..n {
                        *t += 1.0 / 30.0;
                        let input = egui::RawInput { time: Some(*t), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(w, h))), ..Default::default() };
                        let mut out = ctx.run_ui(input, |ui| app.frame(ui, Platform { dark, inset_top: 24.0, inset_bottom: 16.0, ..Default::default() }, backend, &mut host));
                        out.textures_delta.clear();
                    }
                };
                run(&mut app, &mut backend, &mut t, 90);
                for it in backend.items() {
                    app.open_page(Page::Detail(it.id));
                    run(&mut app, &mut backend, &mut t, 20);
                    app.page = None;
                }
                for page in [Page::Networks, Page::Settings] {
                    app.open_page(page);
                    run(&mut app, &mut backend, &mut t, 25);
                    app.page = None;
                }
                for l in links {
                    app.open_sheet(&backend, &mut model::NoHost, Some(l));
                    run(&mut app, &mut backend, &mut t, 25);
                    app.sheet = None;
                }
                run(&mut app, &mut backend, &mut t, 10);
            }
        }
    }

    /// A phone that hasn't allowed notifications or background use yet.
    #[derive(Default)]
    struct NoPermsHost;
    impl model::Host for NoPermsHost {
        fn read_clipboard(&mut self) -> Option<String> {
            None
        }
        fn write_clipboard(&mut self, _text: &str) {}
        fn notifications_allowed(&mut self) -> Option<bool> {
            Some(false)
        }
        fn battery_unrestricted(&mut self) -> Option<bool> {
            Some(false)
        }
        fn data_dir(&self) -> Option<std::path::PathBuf> {
            // A fresh folder per test run: settings start empty, as on a new phone.
            let dir = std::env::temp_dir().join(format!("bg-perms-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).ok()?;
            Some(dir)
        }
    }

    /// "Before you begin" shows at the start while something is missing; Skip always works and
    /// is remembered (not shown again at the next start); it draws at every size.
    #[test]
    fn before_you_begin_shows_and_skip_works() {
        for size in [egui::vec2(412.0, 915.0), egui::vec2(320.0, 568.0), egui::vec2(915.0, 412.0), egui::vec2(1280.0, 800.0)] {
            let _ = std::fs::remove_dir_all(NoPermsHost.data_dir().unwrap());
            let ctx = egui::Context::default();
            let mut app = App::new();
            let mut backend = demo::Demo::new();
            let mut host = NoPermsHost;
            let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
            let mut t = 0.0;
            let mut frame = |app: &mut App, backend: &mut demo::Demo, host: &mut NoPermsHost, t: f64, events: Vec<egui::Event>| {
                let input = egui::RawInput { time: Some(t), screen_rect: Some(screen), events, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| app.frame(ui, Platform { inset_top: 24.0, inset_bottom: 16.0, ..Default::default() }, backend, host));
                out.textures_delta.clear();
            };
            for _ in 0..120 {
                t += 1.0 / 30.0;
                frame(&mut app, &mut backend, &mut host, t, vec![]);
            }
            assert_eq!(app.page, Some(Page::Permissions), "shown at the start ({size:?})");
            assert!(app.perms_page.first);
            // Skip: the button across the foot.
            let at = pos2(size.x / 2.0, size.y - 16.0 - 38.0);
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            t += 0.03;
            frame(&mut app, &mut backend, &mut host, t, vec![egui::Event::PointerMoved(at), press(true)]);
            t += 0.05;
            frame(&mut app, &mut backend, &mut host, t, vec![press(false)]);
            for _ in 0..30 {
                t += 1.0 / 30.0;
                frame(&mut app, &mut backend, &mut host, t, vec![]);
            }
            assert_eq!(app.prefs.perm_answered, perms::VERSION, "Skip remembered ({size:?})");
            assert_ne!(app.page, Some(Page::Permissions), "Skip closes the page ({size:?})");
            // From Settings, any time.
            app.open_page(Page::Settings);
            app.perms_page.first = false;
            app.page = Some(Page::Permissions);
            for _ in 0..20 {
                t += 1.0 / 30.0;
                frame(&mut app, &mut backend, &mut host, t, vec![]);
            }
        }
    }

    /// Runs the app for `secs` at 30 frames a second; `touch_at` presses the screen centre once.
    fn run_for(ctx: &egui::Context, app: &mut App, backend: &mut demo::Demo, t: &mut f64, secs: f64, touch_at: Option<f64>, size: egui::Vec2) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
        let end = *t + secs;
        let mut touched = false;
        while *t < end {
            *t += 1.0 / 30.0;
            let mut events = vec![];
            if let Some(at) = touch_at.filter(|a| !touched && *t >= *a) {
                let _ = at;
                touched = true;
                let pos = pos2(size.x / 2.0, size.y * 0.55);
                events = vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }];
            }
            let input = egui::RawInput { time: Some(*t), screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.frame(ui, Platform { inset_top: 24.0, inset_bottom: 16.0, ..Default::default() }, backend, &mut model::NoHost));
            out.textures_delta.clear();
        }
    }

    /// "Start links by themselves": a shared link starts after the countdown and the note undoes
    /// it; a touch stops the countdown; links opened from elsewhere and torrents wait for a tap.
    #[test]
    fn links_start_by_themselves_after_the_countdown() {
        let link = "https://example.com/files/countdown-test.mp4";
        for size in [egui::vec2(412.0, 915.0), egui::vec2(1280.0, 800.0)] {
            // Starts by itself.
            let ctx = egui::Context::default();
            let mut app = App::new();
            app.prefs.auto_start = 2;
            let mut backend = demo::Demo::new();
            let before = backend.items().len();
            let mut t = 0.0;
            run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
            app.open_sheet(&backend, &mut model::NoHost, Some(link));
            run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
            assert!(app.sheet.is_some(), "still counting after 1 s ({size:?})");
            run_for(&ctx, &mut app, &mut backend, &mut t, 2.0, None, size);
            assert!(app.sheet.is_none(), "closed after the countdown ({size:?})");
            assert_eq!(backend.items().len(), before + 1, "added ({size:?})");
            assert!(app.notice.as_ref().is_some_and(|(n, _)| n.contains("Undo")));
            // The note undoes it.
            let pill = pos2(size.x / 2.0, size.y - 16.0 - 100.0);
            let press = |pressed| egui::Event::PointerButton { pos: pill, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for (dt, ev) in [(0.03, vec![egui::Event::PointerMoved(pill), press(true)]), (0.05, vec![press(false)])] {
                t += dt;
                let input = egui::RawInput { time: Some(t), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), events: ev, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| app.frame(ui, Platform { inset_top: 24.0, inset_bottom: 16.0, ..Default::default() }, &mut backend, &mut model::NoHost));
                out.textures_delta.clear();
            }
            assert_eq!(backend.items().len(), before, "undone ({size:?})");

            // A touch stops it.
            let ctx = egui::Context::default();
            let mut app = App::new();
            app.prefs.auto_start = 2;
            let mut backend = demo::Demo::new();
            let mut t = 0.0;
            run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
            app.open_sheet(&backend, &mut model::NoHost, Some(link));
            let at = t + 0.6;
            run_for(&ctx, &mut app, &mut backend, &mut t, 4.0, Some(at), size);
            assert!(app.sheet.is_some(), "a touch keeps it waiting ({size:?})");
            assert_eq!(backend.items().len(), before, "nothing added ({size:?})");

            // Opened from a web page or another app: never by itself.
            let ctx = egui::Context::default();
            let mut app = App::new();
            app.prefs.auto_start = 2;
            let mut backend = demo::Demo::new();
            let mut t = 0.0;
            run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
            app.sheet = Some(sheet::Sheet::open_as(&backend, &mut model::NoHost, Some(link), &app.prefs, false));
            run_for(&ctx, &mut app, &mut backend, &mut t, 4.0, None, size);
            assert!(app.sheet.is_some() && backend.items().len() == before, "opened from elsewhere waits ({size:?})");

            // Off: waits.
            let ctx = egui::Context::default();
            let mut app = App::new();
            let mut backend = demo::Demo::new();
            let mut t = 0.0;
            run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
            app.open_sheet(&backend, &mut model::NoHost, Some(link));
            run_for(&ctx, &mut app, &mut backend, &mut t, 6.0, None, size);
            assert!(app.sheet.is_some(), "off by default ({size:?})");
        }
    }

    /// Torrents and several links at once wait for a tap even with the countdown on.
    #[test]
    fn torrents_and_several_links_ask() {
        let size = egui::vec2(412.0, 915.0);
        for text in ["magnet:?xt=urn:btih:08ada5a7a6183aae1e09d831df6748d566095a10&dn=Sintel", "https://example.com/a.mp4 https://example.com/b.mp4"] {
            let ctx = egui::Context::default();
            let mut app = App::new();
            app.prefs.auto_start = 2;
            let mut backend = demo::Demo::new();
            let before = backend.items().len();
            let mut t = 0.0;
            run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
            app.open_sheet(&backend, &mut model::NoHost, Some(text));
            run_for(&ctx, &mut app, &mut backend, &mut t, 5.0, None, size);
            assert!(app.sheet.is_some(), "waits for a tap: {text}");
            assert_eq!(backend.items().len(), before, "nothing added: {text}");
        }
    }

    /// A link the clipboard filled in by itself (the user opened New download) never counts down:
    /// only one shared or pasted does.
    #[test]
    fn a_link_from_the_clipboard_alone_waits() {
        struct Clip;
        impl model::Host for Clip {
            fn read_clipboard(&mut self) -> Option<String> {
                Some("https://example.com/files/clip.mp4".to_owned())
            }
            fn write_clipboard(&mut self, _text: &str) {}
        }
        let size = egui::vec2(412.0, 915.0);
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.prefs.auto_start = 2;
        let mut backend = demo::Demo::new();
        let before = backend.items().len();
        let mut t = 0.0;
        run_for(&ctx, &mut app, &mut backend, &mut t, 1.0, None, size);
        app.open_sheet(&backend, &mut Clip, None);
        assert_eq!(app.sheet.as_ref().map(|s| s.url.as_str()), Some("https://example.com/files/clip.mp4"), "filled in");
        run_for(&ctx, &mut app, &mut backend, &mut t, 5.0, None, size);
        assert!(app.sheet.is_some(), "still waiting for a tap");
        assert_eq!(backend.items().len(), before);
    }
}

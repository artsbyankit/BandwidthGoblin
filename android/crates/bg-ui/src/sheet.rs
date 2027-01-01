//! The New download sheet. It slides up over a stepped blur of the screen, opens with the
//! link already in when the clipboard holds one BandwidthGoblin can download, and follows the
//! finger when its handle is dragged down.

use crate::anim::{self, Motion};
use crate::draw::{self, Icon};
use crate::model::{Backend, Choices, Host, Kind, Preview};
use crate::prefs::Prefs;
use crate::ui::{self, PillStyle};
use crate::{link, Cx, Weight};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind};

pub enum Out {
    Stay,
    Closed,
}

pub struct Sheet {
    pub url: String,
    from_clipboard: bool,
    quality: usize,
    sound_only: bool,
    /// Further links pasted along with the first; added with it.
    more: Vec<String>,
    /// Network ids turned off for this download (all on to begin with).
    off: Vec<String>,
    open: bool,
    fresh: bool,
    drag: f32,
    error: Option<String>,
    title: &'static str,
    /// The link's title, channel and picture, once looked up.
    preview: Preview,
    /// The picture as a texture, with the link it belongs to and its width over height.
    picture: Option<(String, egui::TextureHandle, f32)>,
    /// The same picture shrunk to a few pixels: stretched over the frame, it is a smooth blur.
    soft: Option<egui::TextureHandle>,
    /// The folder choices under Save to are showing.
    folders_open: bool,
    /// The quality options' height last frame (taller when they stack on a narrow screen).
    quality_h: f32,
    /// Rows of network chips and of folder chips last frame (they wrap on narrow screens).
    net_rows: usize,
    folder_rows: usize,
    /// A folder picked for this download; it becomes the default only once the add works.
    folder: Option<String>,
    /// The link as typed and since when, so a link is only looked up once typing pauses.
    typed: (String, f64),
    /// Networks a setting keeps off: shown greyed, not tappable.
    locked: Vec<String>,
    /// The link that was found already in the list, and the user was told: a second tap adds it again.
    told_twice: Option<String>,
    /// A short screen (a phone on its side): a smaller picture, so more of the sheet shows.
    short: bool,
    /// Short and wide: two columns, the picture and title on the left, the choices on the right.
    two_col: bool,
    /// May start by itself (a link shared, pasted or typed by the user; never one opened from a
    /// web page or another app).
    may_auto: bool,
    /// The countdown: since when, for which link.
    auto_from: Option<(f64, String)>,
    /// The user touched the sheet: no countdown any more, Download waits for a tap.
    auto_stopped: bool,
    /// The countdown's note line, and how far the button has filled (0 to 1).
    auto_note: Option<(String, bool)>,
    auto_fill: f32,
    /// Downloads the countdown started, for the "Started · tap to undo" note.
    pub auto_added: Vec<crate::model::Id>,
    opened_at: f64,
    /// The link was shared to the app or pasted with Paste: only such a link may count down
    /// (one the clipboard filled in by itself, or typed by hand, never).
    pasted: bool,
    /// The engine's answer (may it start by itself?), for which link and choices, and when asked.
    start_check: Option<(String, crate::model::StartCheck, f64)>,
}

const QUALITIES: [&str; 4] = ["Best", "1080p", "720p", "480p"];

/// The last two parts of a path, which is all that fits and all that tells folders apart.

impl Sheet {
    /// The folder this download goes to (one just picked with the phone's picker).
    pub fn set_folder(&mut self, folder: String) {
        self.folder = Some(folder);
    }

    /// Reads the clipboard once, now, while the app is in front (Android allows nothing else).
    pub fn open(
        backend: &dyn Backend,
        host: &mut dyn Host,
        shared: Option<&str>,
        prefs: &Prefs,
    ) -> Self {
        Self::open_as(backend, host, shared, prefs, true)
    }

    /// `may_auto`: the countdown may run (false for a link opened from a web page or another app).
    pub fn open_as(
        backend: &dyn Backend,
        host: &mut dyn Host,
        shared: Option<&str>,
        prefs: &Prefs,
        may_auto: bool,
    ) -> Self {
        let (text, title) = match shared {
            Some(s) => (Some(s.to_owned()), "Download with BandwidthGoblin"),
            None => (host.read_clipboard(), "New download"),
        };
        let mut links = links_in(backend, text.as_deref());
        let found = (!links.is_empty()).then(|| links.remove(0));
        Self {
            more: links,
            from_clipboard: found.is_some() && shared.is_none(),
            url: found.unwrap_or_default(),
            quality: prefs.quality.min(3),
            sound_only: prefs.sound_only,
            off: Vec::new(),
            open: true,
            fresh: true,
            drag: 0.0,
            error: None,
            title,
            preview: Preview::Nothing,
            picture: None,
            soft: None,
            folders_open: false,
            quality_h: 46.0,
            net_rows: 1,
            folder_rows: 1,
            folder: None,
            typed: (String::new(), 0.0),
            locked: Vec::new(),
            told_twice: None,
            may_auto,
            auto_from: None,
            auto_stopped: false,
            auto_note: None,
            auto_fill: 0.0,
            auto_added: Vec::new(),
            opened_at: f64::NAN,
            pasted: shared.is_some(),
            start_check: None,
            short: false,
            two_col: false,
        }
    }

    /// The link to use, from what is in the box (a link inside a sentence, or a bare address).
    fn link(&self) -> String {
        link::normalize(&self.url)
    }

    fn kind(&self, backend: &dyn Backend) -> Option<Kind> {
        let link = self.link();
        let u = link.as_str();
        if u.is_empty() || link::unsupported_site(u).is_some() {
            None
        } else {
            backend.check(u)
        }
    }

    /// The scrolling body's height (the buttons are pinned outside it).
    fn content_height(&self, video: bool, valid: bool) -> f32 {
        let top = 56.0 + 52.0 + 26.0;
        // A tall clip's picture sits beside its name and details; a wide one above them.
        let preview = if !valid { 0.0 } else if self.tall() { self.thumb_height() + 12.0 } else { self.thumb_height() + 114.0 };
        let mut choices = 0.0;
        if video {
            choices += 34.0 + self.quality_h + 48.0;
        }
        if self.folders_open {
            choices += 8.0 + 44.0 * self.folder_rows as f32;
        }
        choices += 30.0 + 48.0 * self.net_rows as f32 + 52.0;
        if self.two_col && valid {
            top + preview.max(choices)
        } else {
            top + preview + choices
        }
    }

    /// Tall clips (Shorts, reels, TikToks) get a tall picture; everything else a wide one.
    fn tall(&self) -> bool {
        // The real picture's shape wins once it is in.
        if let Some((_, _, aspect)) = self
            .picture
            .as_ref()
            .filter(|(u, _, _)| *u == self.link())
        {
            return *aspect < 0.9;
        }
        let u = self.link().to_ascii_lowercase();
        u.contains("/shorts/") || u.contains("/reel") || u.contains("tiktok.com")
    }

    fn thumb_height(&self) -> f32 {
        if self.short {
            return 84.0;
        }
        // Kept small: a glance at what it is, not a player.
        if self.tall() {
            156.0
        } else {
            108.0
        }
    }

    pub fn frame(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        host: &mut dyn Host,
        prefs: &mut Prefs,
    ) -> Out {
        // Look the link up (in the background) and turn its picture into a texture once.
        let url_now = self.link();
        // Kept off by a setting, or switched off for all downloads: greyed, not offered.
        self.locked = backend.locked_networks();
        self.locked.extend(cx.nets.iter().filter(|n| !n.selected).map(|n| n.id.clone()));
        // Extra pasted links the engine won't take are dropped, so the note counts true.
        self.more.retain(|u| backend.check(u).is_some());
        // Looked up once the link has stayed the same for 0.6 s, not on every keystroke.
        if self.typed.0 != url_now {
            self.typed = (url_now.clone(), cx.now);
        }
        let settled = cx.now - self.typed.1 >= 0.6 || self.fresh;
        self.preview = if url_now.is_empty() || backend.check(&url_now).is_none() {
            Preview::Nothing
        } else if settled {
            backend.preview(&url_now)
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((0.62 - (cx.now - self.typed.1)).max(0.0)));
            Preview::Looking
        };
        // The mark breathes while looking; with motion off nothing moves, and the answer
        // wakes the screen by itself.
        if matches!(self.preview, Preview::Looking) && cx.motion {
            cx.busy = true;
        }
        if let Preview::Found(f) = &self.preview {
            if let Some(px) = f
                .picture
                .as_ref()
                .filter(|_| self.picture.as_ref().is_none_or(|(u, _, _)| *u != url_now))
            {
                let (rgba, w, h) = (&px.0, px.1, px.2);
                if w > 0 && h > 0 && rgba.len() == w * h * 4 {
                    let image = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba);
                    let tex =
                        ui.ctx()
                            .load_texture("sheet-picture", image, egui::TextureOptions::LINEAR);
                    self.picture = Some((url_now.clone(), tex, w as f32 / h as f32));
                    self.soft = Some(ui.ctx().load_texture(
                        "sheet-picture-soft",
                        shrink(rgba, w, h, 12),
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        let ctx = ui.ctx().clone();
        let pal = cx.pal;
        if self.fresh {
            anim::spring_set(&ctx, "sheet-open", 0.0);
            // The chips start as the networks are: one already off shows off.
            self.off = cx.nets.iter().filter(|n| !n.selected).map(|n| n.id.clone()).collect();
            self.fresh = false;
        }
        let t = anim::motion(
            &ctx,
            "sheet-open",
            self.open as u8 as f32,
            Motion::CalmSpatial,
            cx.motion,
        );
        if !self.open && t <= 0.01 {
            return Out::Closed;
        }
        let shown = t.clamp(0.0, 1.0);
        let full = cx.full;
        let kind = self.kind(backend);
        let valid = kind.is_some();
        let video = kind.as_ref().is_some_and(|k| k.video());
        // Phones: a sheet from the bottom, at most 85% of the screen. Tablets: a centred
        // 520-point dialog, at most 82%, that scales and fades in.
        let dialog = full.width() >= 600.0;
        // A phone on its side: little height, so the picture shrinks and the dialog takes the room.
        self.short = full.height() < 480.0;
        self.two_col = dialog && self.short && full.width() >= 700.0;
        let w = if self.two_col { (full.width() - 48.0).min(820.0) } else if dialog { 520.0 } else { full.width() };
        let below = if dialog {
            0.0
        } else {
            full.bottom() - cx.area.bottom()
        };
        let pinned = 52.0 + 16.0 + below;
        let body_h = self.content_height(video, valid);
        let want = 22.0 + body_h + 72.0 + pinned;
        let sheet_h = want.min(full.height() * if self.short { 0.94 } else if dialog { 0.82 } else { 0.85 });
        let frame = if dialog {
            let k = 0.94 + 0.06 * shown;
            Rect::from_center_size(
                full.center() + vec2(0.0, self.drag.max(0.0)),
                vec2(w, sheet_h) * k,
            )
        } else {
            let top = full.bottom() - sheet_h * t + self.drag.max(0.0);
            Rect::from_min_size(pos2(full.left(), top), vec2(w, sheet_h))
        };

        // Behind it: a plain dim, coming in with the sheet (no blur on the phone).
        ui.painter().rect_filled(
            full,
            0.0,
            Color32::BLACK.gamma_multiply((if pal.dark { 0.45 } else { 0.18 }) * shown),
        );
        let backdrop = ui.interact(
            full,
            ui.make_persistent_id("sheet-backdrop"),
            Sense::click(),
        );
        if backdrop.clicked() {
            self.open = false;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::BrowserBack))
        {
            self.open = false;
        }

        // The frame: square, never clipped round, so the blur over its foot keeps its soft
        // edge. The rounded look comes from the background alone.
        let p = ui.painter().clone();
        let fade = if dialog { shown } else { 1.0 };
        let start_all = ui::mark(ui);
        let corners = if dialog {
            egui::CornerRadius::same(22)
        } else {
            egui::CornerRadius {
                nw: 22,
                ne: 22,
                sw: 0,
                se: 0,
            }
        };
        let bg_rect = if dialog {
            frame
        } else {
            Rect::from_min_max(frame.min, pos2(frame.right(), full.bottom() + 40.0))
        };
        p.rect(
            bg_rect,
            corners,
            pal.sheet,
            Stroke::new(
                1.0,
                if pal.dark {
                    pal.line
                } else {
                    Color32::TRANSPARENT
                },
            ),
            StrokeKind::Inside,
        );
        ui.interact(frame, ui.make_persistent_id("sheet-body"), Sense::click());

        // The body scrolls inside the square frame, with room at its foot to scroll clear of
        // the pinned buttons.
        let body_rect = Rect::from_min_max(pos2(frame.left(), frame.top() + 22.0), frame.max);
        let start_body = ui::mark(ui);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(body_rect);
        egui::ScrollArea::vertical()
            .id_salt("sheet-scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(w, body_h + 72.0 + pinned), Sense::hover());
                let folder = self.folder.clone().unwrap_or_else(|| {
                    if prefs.folder.is_empty() {
                        backend.folder()
                    } else {
                        prefs.folder.clone()
                    }
                });
                self.body(
                    ui,
                    cx,
                    host,
                    Rect::from_min_size(rect.min - vec2(0.0, 22.0), vec2(w, body_h)),
                    kind.clone(),
                    &folder,
                );
            });

        // The pinned buttons sit on a progressive blur that starts 72 points above them, with
        // the sheet colour fading in behind: 25%, 70%, then solid just above the buttons.
        let row_top = frame.bottom() - pinned;
        // One point in from each side, so the frame's hairline stays visible.
        let blur_area = Rect::from_min_max(
            pos2(frame.left() + 1.0, row_top - 72.0),
            pos2(frame.right() - 1.0, row_top),
        );
        ui::progressive(ui, start_body, blur_area, pal.sheet, 11.0, true, 1.0);
        let y = |k: f32| blur_area.top() + blur_area.height() * k;
        ui::fade_stops(
            &p.with_clip_rect(frame),
            frame.left(),
            frame.right(),
            &[(y(0.0), 0.0), (y(0.35), 0.25), (y(0.7), 0.7), (y(1.0), 1.0)],
            pal.sheet,
        );
        // Rows scrolled under the buttons can't be tapped between or beside them.
        ui.interact(
            Rect::from_min_max(pos2(frame.left(), row_top), frame.max),
            egui::Id::unique("foot-shield"),
            Sense::click(),
        );
        // Solid under the buttons down to the frame's foot (rounded there on a dialog), so
        // nothing that scrolls shows through.
        let foot = Rect::from_min_max(
            pos2(frame.left() + 1.0, row_top),
            pos2(frame.right() - 1.0, frame.bottom() - 1.0),
        );
        let round = if dialog {
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: 21,
                se: 21,
            }
        } else {
            egui::CornerRadius::ZERO
        };
        p.rect_filled(
            if dialog {
                foot
            } else {
                Rect::from_min_max(foot.min, pos2(foot.right(), full.bottom() + 40.0))
            },
            round,
            pal.sheet,
        );
        let half = (frame.width() - 32.0 - 10.0) / 2.0;
        let queue = Rect::from_min_size(pos2(frame.left() + 16.0, row_top), vec2(half, 52.0));
        let now = Rect::from_min_size(
            pos2(frame.left() + 16.0 + half + 10.0, row_top),
            vec2(half, 52.0),
        );
        let mut close_with = None;
        let counting = self.countdown(&ctx, cx, backend, prefs, kind.as_ref(), &mut close_with);
        let now_label = match counting {
            Some(left) => format!("Starting in {} s", left.ceil().max(1.0) as u32),
            None => "Download now".to_owned(),
        };
        if ui::pill(
            ui,
            &pal,
            queue,
            "Add to queue",
            15.0,
            PillStyle::Outline,
            valid,
            "add-queue",
            cx.motion,
        )
        .clicked()
        {
            close_with = Some(false);
        }
        if ui::pill(
            ui,
            &pal,
            now,
            &now_label,
            15.0,
            PillStyle::Main,
            valid,
            "download-now",
            cx.motion,
        )
        .clicked()
        {
            close_with = Some(true);
        }
        // The button fills up as the countdown runs.
        if counting.is_some() && self.auto_fill > 0.0 {
            let fill = Rect::from_min_size(now.min, vec2(now.width() * self.auto_fill, now.height()));
            ui.painter().with_clip_rect(fill).rect_filled(now, 26.0, pal.bg.gamma_multiply(0.22));
        }

        // The grab handle; dragging it down follows the finger, far enough closes.
        let handle = Rect::from_min_size(frame.min, vec2(w, 30.0));
        let grab = ui.interact(handle, ui.make_persistent_id("sheet-handle"), Sense::drag());
        p.rect_filled(
            Rect::from_center_size(pos2(frame.center().x, frame.top() + 10.0), vec2(36.0, 4.0)),
            2.0,
            pal.faint,
        );
        if fade < 1.0 {
            ui::fade_since(ui, start_all, fade);
        }
        if grab.dragged() {
            self.drag = (self.drag + grab.drag_delta().y).max(0.0);
            cx.busy = true;
        } else if self.drag > 0.0 {
            if grab.drag_stopped() && self.drag > 110.0 {
                self.open = false;
                // Hand the drag over to the spring so it carries on down from where it is.
                if !dialog {
                    anim::spring_set(
                        &ctx,
                        "sheet-open",
                        ((full.bottom() - frame.top()) / sheet_h).clamp(0.0, 1.0),
                    );
                }
                self.drag = 0.0;
            } else {
                self.drag = if cx.motion {
                    self.drag * (1.0 - (cx.dt * 14.0).min(1.0))
                } else {
                    0.0
                };
                if self.drag < 0.5 {
                    self.drag = 0.0;
                }
                cx.busy = true;
            }
        }

        // Once only: the sheet stays tappable while it slides away.
        if let Some(start_now) = close_with.filter(|_| self.open) {
            let url = self.link();
            // Already in the list: say so once; a second tap gets another copy.
            let twice = cx.items.iter().any(|i| i.url.trim() == url);
            if twice && self.told_twice.as_deref() != Some(url.as_str()) {
                self.told_twice = Some(url.clone());
                self.error = Some("Already in your list · tap again to get another copy".to_owned());
                return Out::Stay;
            }
            // Networks and video are this download's own; the folder is still for all (the
            // engine has one), kept as the new default if the add works.
            let choices = self.choices(cx, prefs);
            let mut trial = prefs.clone();
            if let Some(f) = &self.folder {
                trial.folder = f.clone();
            }
            {
                if trial != *prefs {
                    backend.apply_prefs(&trial);
                }
                match backend.add_with(&url, start_now, &choices) {
                    Ok(id) => {
                        host.download_added(id, &trial.folder);
                        if self.auto_fill >= 1.0 {
                            self.auto_added.push(id);
                        }
                        // The rest of a multi-link paste goes in with the same choices; one the
                        // engine refuses (already there, say) is skipped.
                        for more in std::mem::take(&mut self.more) {
                            if more != url {
                                if let Ok(id) = backend.add_with(&more, start_now, &choices) {
                                    host.download_added(id, &trial.folder);
                                }
                            }
                        }
                        *prefs = trial;
                        self.open = false;
                    }
                    Err(e) => {
                        backend.apply_prefs(prefs);
                        self.error = Some(e);
                    }
                }
            }
        }
        if t < 0.999 || !self.open {
            cx.busy = true;
        }
        Out::Stay
    }

    /// This download's own networks and video choices, as they are set in the sheet.
    fn choices(&self, cx: &Cx, prefs: &Prefs) -> Choices {
        let usable: Vec<&str> = cx.nets.iter().filter(|n| !self.locked.contains(&n.id)).map(|n| n.id.as_str()).collect();
        let on: Vec<String> = usable.iter().filter(|id| !self.off.iter().any(|o| o == *id)).map(|id| id.to_string()).collect();
        // Every network switched off for it: it is added and waits, using no data, until it
        // is given one (Use every network on its details page). The engine reads an empty list
        // as "any network", so a placeholder that matches none stands for "none".
        let networks = if on.is_empty() && !usable.is_empty() {
            Some(vec![crate::model::NO_NETWORK.to_owned()])
        } else {
            (on.len() < usable.len()).then(|| on.clone())
        };
        Choices {
            networks,
            video: ((self.quality, self.sound_only) != (prefs.quality, prefs.sound_only)).then_some((self.quality, self.sound_only)),
        }
    }

    /// Runs the countdown: Some(seconds left) while it runs. At the end it sets `close_with` (start
    /// now). Any touch, scroll or key stops it for good (a paste starts it again).
    fn countdown(&mut self, ctx: &egui::Context, cx: &mut Cx, backend: &mut dyn Backend, prefs: &Prefs, kind: Option<&Kind>, close_with: &mut Option<bool>) -> Option<f64> {
        self.auto_note = None;
        if prefs.auto_start == 0 || !self.may_auto || !self.open || !self.pasted {
            return None;
        }
        if self.opened_at.is_nan() {
            self.opened_at = cx.now;
        }
        let url = self.link();
        kind?;
        if !self.more.is_empty() {
            self.auto_note = Some(("Several links · press Download to add them all".to_owned(), false));
            self.auto_from = None;
            return None;
        }
        // The engine's rules (shared with the computers), asked again when the link or the choices
        // change, and every 0.4 s while it still looks the link up.
        let key = format!("{url}|{}|{}|{:?}|{:?}", self.quality, self.sound_only, self.off, self.folder);
        let stale = match &self.start_check {
            Some((k, check, at)) => *k != key || (*check == crate::model::StartCheck::Looking && cx.now - at > 0.4),
            None => true,
        };
        if stale {
            let choices = self.choices(cx, prefs);
            self.start_check = Some((key, backend.may_start(&url, &choices), cx.now));
        }
        match self.start_check.as_ref().map(|(_, c, _)| c.clone()) {
            Some(crate::model::StartCheck::Yes) => {}
            Some(crate::model::StartCheck::Ask(why)) => {
                self.auto_note = Some((why, false));
                self.auto_from = None;
                return None;
            }
            _ => {
                // Still looking: no countdown before what it is (and how big) is known.
                self.auto_from = None;
                ctx.request_repaint_after(std::time::Duration::from_millis(420));
                return None;
            }
        }
        if self.auto_stopped {
            self.auto_note = Some(("Waiting for you".to_owned(), false));
            return None;
        }
        // Touched after it opened (the tap that opened it doesn't count): it waits for the user.
        let touched = cx.now - self.opened_at > 0.15
            && ctx.input(|i| {
                i.pointer.any_pressed()
                    || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::MouseWheel { .. }))
            });
        if touched {
            self.auto_stopped = true;
            self.auto_from = None;
            self.auto_fill = 0.0;
            self.auto_note = Some(("Waiting for you".to_owned(), false));
            return None;
        }
        if backend.check(&url).is_none() {
            return None;
        }
        // Twice as long with motion turned down (the phone's setting or Performance mode).
        let secs = prefs.auto_start as f64 * if cx.motion { 1.0 } else { 2.0 };
        let from = match &self.auto_from {
            Some((t, u)) if *u == url => *t,
            _ => {
                self.auto_from = Some((cx.now, url.clone()));
                cx.now
            }
        };
        let left = secs - (cx.now - from);
        if left <= 0.0 {
            self.auto_fill = 1.0;
            *close_with = Some(true);
            return Some(0.0);
        }
        self.auto_fill = (1.0 - left / secs) as f32;
        self.auto_note = Some((format!("Starting in {} s · touch to wait", left.ceil() as u32), true));
        // Smooth fill with motion; once a second without.
        if cx.motion {
            cx.busy = true;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.fract().max(0.05)));
        }
        Some(left)
    }

    /// Everything inside the sheet; returns Some(start now?) when a button adds the download.
    fn body(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        host: &mut dyn Host,
        rect: Rect,
        kind: Option<Kind>,
        folder: &str,
    ) {
        let pal = cx.pal;
        let p = ui.painter().clone();
        let (l0, r0) = (rect.left() + 16.0, rect.right() - 16.0);
        let (mut l, mut r) = (l0, r0);
        let mid = (l0 + r0) / 2.0;
        let mut y = rect.top();
        draw::text(
            &p,
            pos2(l, y + 40.0),
            Align2::LEFT_CENTER,
            self.title,
            20.0,
            Weight::Semi,
            pal.ink,
        );
        y += 56.0;

        // The link field, with Clear when it has something and Paste when it does not.
        let field = Rect::from_min_max(pos2(l, y), pos2(r, y + 52.0));
        p.rect_filled(field, 14.0, pal.sheet_field);
        let has = !self.url.is_empty();
        let bw = if has { 72.0 } else { 78.0 };
        let button = Rect::from_min_size(
            pos2(field.right() - bw - 8.0, field.center().y - 18.0),
            vec2(bw, 36.0),
        );
        // Beside Paste, a .torrent file from the phone (where the phone has a file picker).
        let file_button = (!has && host.can_pick_torrent()).then(|| button.translate(vec2(-(64.0 + 6.0), 0.0)).with_max_x(button.left() - 6.0));
        let text_end = file_button.map_or(button.left(), |b| b.left());
        let picked_name = link::file_name(&self.url);
        let edit = egui::TextEdit::singleline(&mut self.url)
            .frame(egui::Frame::NONE)
            .hint_text("Paste a link")
            .font(crate::font(15.0, Weight::Medium))
            .text_color(pal.ink)
            .desired_width(text_end - field.left() - 24.0);
        // An opened or picked .torrent file shows as its name (the path is the app's own copy).
        let text_rect = Rect::from_min_max(pos2(field.left() + 14.0, field.top() + 8.0), pos2(text_end - 8.0, field.bottom() - 8.0));
        let response = if let Some(name) = &picked_name {
            draw::text_ex(&p, pos2(text_rect.left() + 2.0, field.center().y), Align2::LEFT_CENTER, name, 15.0, Weight::Medium, pal.ink, 0.0, text_rect.width());
            ui.allocate_rect(text_rect, Sense::hover())
        } else {
            ui.put(text_rect, edit)
        };
        // Kept in sight above the keyboard while typing.
        if response.has_focus() && (response.gained_focus() || response.changed()) {
            response.scroll_to_me(Some(egui::Align::Center));
        }
        if response.changed() {
            // Typed over: the other pasted links went with what was there.
            self.more.clear();
            self.from_clipboard = false;
            self.error = None;
            // A link typed by hand never starts by itself.
            self.pasted = false;
        }
        if has {
            if ui::pill(
                ui,
                &pal,
                button,
                "Clear",
                13.0,
                PillStyle::Ghost,
                true,
                "sheet-clear",
                cx.motion,
            )
            .clicked()
            {
                self.url.clear();
                self.more.clear();
                self.from_clipboard = false;
                self.error = None;
                self.pasted = false;
            }
        } else if ui::pill(
            ui,
            &pal,
            button,
            "Paste",
            13.0,
            PillStyle::Main,
            true,
            "sheet-paste",
            cx.motion,
        )
        .clicked()
        {
            // (Checked offline here; the engine checks each again as it adds it.)
            let mut links: Vec<String> = host
                .read_clipboard()
                .as_deref()
                .map(link::find_all)
                .unwrap_or_default()
                .into_iter()
                .filter(|u| link::kind(u).is_some())
                .map(str::to_owned)
                .collect();
            if !links.is_empty() {
                self.url = links.remove(0);
                self.more = links;
                // Pasting is the go-ahead: the countdown starts again for the new link.
                self.pasted = true;
                self.auto_stopped = false;
                self.auto_from = None;
                self.opened_at = cx.now;
            }
        }
        if let Some(b) = file_button {
            if ui::pill(ui, &pal, b, "File", 13.0, PillStyle::Outline, true, "sheet-file", cx.motion).clicked() {
                host.pick_torrent();
            }
        }
        y += 52.0;
        let note_y = y + 14.0;
        let valid = kind.is_some();
        if let Some(e) = &self.error {
            draw::text_ex(
                &p,
                pos2(l + 4.0, note_y),
                Align2::LEFT_CENTER,
                e,
                12.0,
                Weight::Medium,
                pal.bad,
                0.0,
                r - l,
            );
        } else if let Some((note, live)) = self.auto_note.as_ref().filter(|_| valid) {
            draw::text_ex(&p, pos2(l + 4.0, note_y), Align2::LEFT_CENTER, note, 12.0, Weight::Medium, if *live { pal.ink } else { pal.muted }, 0.0, r - l);
        } else if valid && (self.from_clipboard || !self.more.is_empty()) {
            let note = match self.more.len() {
                0 => "From your clipboard · ready to download".to_owned(),
                1 => "And 1 more link · both will be added".to_owned(),
                n => format!("And {n} more links · all will be added"),
            };
            draw::text(
                &p,
                pos2(l + 4.0, note_y),
                Align2::LEFT_CENTER,
                &note,
                12.0,
                Weight::Medium,
                pal.muted,
            );
        } else if !valid && !self.url.trim().is_empty() {
            draw::text(
                &p,
                pos2(l + 4.0, note_y),
                Align2::LEFT_CENTER,
                &match link::unsupported_site(&self.link()) {
                    Some(site) => format!("BandwidthGoblin can't get videos from {site} yet"),
                    None if link::looks_like_link(&self.url) => "BandwidthGoblin can't download this link".to_owned(),
                    None => "That isn't a link. Paste one that starts with https://".to_owned(),
                },
                12.0,
                Weight::Medium,
                pal.bad,
            );
        }
        y += 26.0;

        // Two columns: the preview on the left, the choices from the same height on the right.
        let preview_top = y;
        if self.two_col && kind.is_some() {
            r = mid - 10.0;
        }
        if let Some(kind) = &kind {
            // The preview: a big 16:9 picture, the title on two lines, where it is from, and
            // one quiet line about quality and size.
            // The picture follows the clip's shape (wide 16:9 or tall 9:16), centred over a soft,
            // lighter copy of itself instead of black bars.
            let h = self.thumb_height();
            let tall = self.tall();
            // Tall (reels, Shorts, TikToks): a portrait picture on the left, the name and details
            // beside it. Wide: a small 16:9 picture above them.
            let thumb = if tall { Rect::from_min_size(pos2(l, y), vec2(h * 9.0 / 16.0, h)) } else { Rect::from_min_size(pos2(l, y), vec2(r - l, h)) };
            let aspect = if tall { 9.0 / 16.0 } else { 16.0 / 9.0 };
            let inner = Rect::from_center_size(thumb.center(), vec2((h * aspect).min(r - l), h));
            let color = kind.color(pal.dark);
            let picture = self
                .picture
                .as_ref()
                .filter(|(u, _, _)| *u == self.link())
                .map(|(_, t, a)| (t.id(), *a));
            // The picture fades in over the placeholder once it arrives.
            let shown = anim::motion(
                ui.ctx(),
                ("sheet-picture", self.link()),
                picture.is_some() as u8 as f32,
                Motion::Effects,
                cx.motion,
            );
            p.rect_filled(
                thumb,
                14.0,
                color.gamma_multiply(if pal.dark { 0.12 } else { 0.07 }),
            );
            p.rect_filled(
                inner,
                12.0,
                color.gamma_multiply(if pal.dark { 0.28 } else { 0.16 }),
            );
            if let Some((tex, aspect)) = picture {
                // The picture itself on the plain tinted frame (no blurred copy behind it).
                let inner =
                    Rect::from_center_size(thumb.center(), vec2((h * aspect).min(r - l), h));
                p.add(
                    egui::epaint::RectShape::filled(
                        inner,
                        12.0,
                        Color32::WHITE.gamma_multiply(shown),
                    )
                    .with_texture(tex, cover_uv(aspect, inner.width() / inner.height())),
                );
            }
            if shown < 0.99 {
                let mark = match kind {
                    Kind::Torrent => Icon::Folder,
                    Kind::Direct => Icon::Globe,
                    _ => Icon::Play,
                };
                // While it is looked up the mark breathes, slowly.
                let breathe = if matches!(self.preview, Preview::Looking) && cx.motion {
                    1.0 + 0.06 * (cx.now as f32 * 3.0).sin()
                } else {
                    1.0
                };
                p.circle_filled(
                    thumb.center(),
                    24.0 * breathe,
                    color.gamma_multiply(0.9 * (1.0 - shown)),
                );
                draw::icon(
                    &p,
                    thumb.center(),
                    20.0,
                    Color32::WHITE.gamma_multiply(1.0 - shown),
                    2.0,
                    mark,
                );
            }
            let (tl, tr) = if tall { (thumb.right() + 14.0, r) } else { (l, r) };
            y = if tall { thumb.top() + 2.0 } else { thumb.bottom() + 12.0 };
            let (name, channel) = match &self.preview {
                Preview::Found(f) if !f.title.trim().is_empty() => {
                    (f.title.clone(), f.channel.clone())
                }
                _ => (link::guess_name(&self.link()), None),
            };
            let mut job = egui::text::LayoutJob::simple(
                name,
                crate::font(16.0, Weight::Semi),
                pal.ink,
                tr - tl,
            );
            // Beside a tall picture there is room for more of the name.
            job.wrap.max_rows = if tall { 4 } else { 2 };
            job.wrap.overflow_character = Some('…');
            let g = p.layout_job(job);
            let name_h = g.rect.height();
            p.galley(pos2(tl, y), g, pal.ink);
            // Room for two lines whatever the title, so nothing below shifts as it is typed.
            y += if tall { name_h.max(22.0) + 6.0 } else { 50.0 };
            let page = matches!(&self.preview, Preview::Found(f) if f.page);
            let label = if page { "Web page" } else { kind.label() };
            let link_now = self.link();
            let host = crate::brand::host(&link_now).to_owned();
            // A channel that only repeats the site's name ("Instagram · Instagram") says nothing.
            let site = if link::file_name(&link_now).is_some() { format!("{label} · file on this phone") } else { match channel.filter(|c| !c.eq_ignore_ascii_case(label) && !c.eq_ignore_ascii_case(&host) && !label.to_ascii_lowercase().starts_with(&c.to_ascii_lowercase())) {
                Some(c) => format!("{label} · {c}"),
                None => format!("{label} · {host}"),
            } };
            draw::text_ex(
                &p,
                pos2(tl, y + 8.0),
                Align2::LEFT_CENTER,
                &site,
                13.0,
                Weight::Medium,
                pal.muted,
                0.0,
                tr - tl,
            );
            let quiet = if kind.video() {
                format!(
                    "{} · size shows once it starts",
                    if self.sound_only {
                        "Sound only"
                    } else {
                        QUALITIES[self.quality]
                    }
                )
            } else if let Preview::Found(crate::model::Found { size: Some(n), .. }) = &self.preview {
                crate::fmt::size(*n)
            } else {
                "Size shows once it starts".to_owned()
            };
            draw::text_ex(
                &p,
                pos2(tl, y + 30.0),
                Align2::LEFT_CENTER,
                &quiet,
                13.0,
                Weight::Medium,
                pal.muted,
                0.0,
                tr - tl,
            );
            y = if tall { (y + 52.0).max(thumb.bottom() + 12.0) } else { y + 52.0 };
            if self.two_col {
                l = mid + 10.0;
                r = r0;
                y = preview_top;
            }

            if kind.video() {
                draw::text(
                    &p,
                    pos2(l, y + 10.0),
                    Align2::LEFT_CENTER,
                    "Video quality",
                    13.0,
                    Weight::Medium,
                    pal.muted,
                );
                // With Sound only on there is no picture to choose for: faded, and not tappable.
                let sound_only = self.sound_only;
                let (picked, qh) = ui
                    .scope(|ui| {
                        if sound_only {
                            ui.set_opacity(0.35);
                            ui.disable();
                        }
                        ui::choice(ui, &pal, pos2(l, y + 24.0), &QUALITIES, self.quality, r - l, "quality", cx.motion)
                    })
                    .inner;
                let picked = picked.filter(|_| !sound_only);
                if let Some(q) = picked {
                    self.quality = q;
                }
                if self.quality_h != qh {
                    // The sheet was sized with last frame's height: draw again.
                    ui.ctx().request_repaint();
                }
                self.quality_h = qh;
                y += 34.0 + qh;
                let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 44.0));
                draw::text(
                    &p,
                    pos2(l, row.center().y),
                    Align2::LEFT_CENTER,
                    "Sound only",
                    15.0,
                    Weight::Medium,
                    pal.ink,
                );
                let sw =
                    Rect::from_min_size(pos2(r - 46.0, row.center().y - 14.0), vec2(46.0, 28.0));
                let resp = ui.interact(row, ui.make_persistent_id("sound-only"), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, self.sound_only, "Sound only"));
                if resp.clicked() {
                    self.sound_only = !self.sound_only;
                }
                ui::switch(ui, &pal, sw, self.sound_only, "sound-only", cx.motion);
                y += 48.0;
            }
        }

        // Networks: only the ones that are there.
        draw::text(
            &p,
            pos2(l, y + 10.0),
            Align2::LEFT_CENTER,
            "Networks for this download",
            13.0,
            Weight::Medium,
            pal.muted,
        );
        // Chips wrap onto another row where they don't fit.
        let (mut x, mut cy, mut rows) = (l, y + 24.0, 1);
        for n in cx.nets.clone() {
            let on = !self.off.contains(&n.id);
            let tw = draw::measure(&p, &n.name, 14.0, Weight::Medium, 0.0).x;
            let cw = (tw + 52.0).min(r - l);
            if x > l && x + cw > r {
                x = l;
                cy += 48.0;
                rows += 1;
            }
            let chip = Rect::from_min_size(pos2(x, cy), vec2(cw, 40.0));
            let resp = ui.interact(chip.expand2(vec2(0.0, 2.0)), ui.make_persistent_id(("chip", &n.id)), Sense::click());
            let start = ui::mark(ui);
            let k = anim::motion(
                ui.ctx(),
                ("chip", &n.id),
                on as u8 as f32,
                Motion::Effects,
                cx.motion,
            );
            p.rect(
                chip,
                20.0,
                pal.seg_on.gamma_multiply(k),
                Stroke::new(1.0, pal.line.gamma_multiply(1.0 - k)),
                StrokeKind::Inside,
            );
            draw::icon(
                &p,
                pos2(chip.left() + 22.0, chip.center().y),
                16.0,
                anim::mix(pal.muted, n.kind.color(), k),
                1.7,
                n.glyph(),
            );
            draw::text(
                &p,
                pos2(chip.left() + 38.0, chip.center().y),
                Align2::LEFT_CENTER,
                &n.name,
                14.0,
                Weight::Medium,
                anim::mix(pal.muted, pal.ink, k),
            );
            ui::shrink_since(ui, start, chip.center(), ui::press(ui, &resp, cx.motion));
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &n.name)
            });
            if self.locked.contains(&n.id) {
                // Kept off by a setting or for all downloads: greyed, and the tap does nothing.
                ui::fade_since(ui, start, 0.4);
            } else if resp.clicked() {
                if on {
                    self.off.push(n.id.clone());
                } else {
                    self.off.retain(|i| *i != n.id);
                }
            }
            x = chip.right() + 8.0;
        }
        if self.net_rows != rows {
            ui.ctx().request_repaint();
        }
        self.net_rows = rows;
        y += 30.0 + 48.0 * rows as f32;

        // Save to.
        let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 44.0));
        draw::text(
            &p,
            pos2(l, row.center().y - 9.0),
            Align2::LEFT_CENTER,
            "Save to",
            12.0,
            Weight::Medium,
            pal.muted,
        );
        // The button as wide as its word needs (large text makes it wider); the folder stops short of it.
        let bw = draw::measure(&p, "Change", 13.0, Weight::Medium, 0.0).x.max(draw::measure(&p, "Done", 13.0, Weight::Medium, 0.0).x) + 30.0;
        let bw = bw.max(84.0);
        draw::text_ex(
            &p,
            pos2(l, row.center().y + 9.0),
            Align2::LEFT_CENTER,
            &crate::fmt::folder(folder),
            15.0,
            Weight::Medium,
            pal.ink,
            0.0,
            r - l - bw - 12.0,
        );
        let folders = host.folders();
        if !folders.is_empty() {
            let change =
                Rect::from_min_size(pos2(r - bw, row.center().y - 18.0), vec2(bw, 36.0));
            if ui::pill(
                ui,
                &pal,
                change,
                if self.folders_open { "Done" } else { "Change" },
                13.0,
                PillStyle::Ghost,
                true,
                "sheet-folder",
                cx.motion,
            )
            .clicked()
            {
                self.folders_open = !self.folders_open;
            }
        }
        if self.folders_open {
            // The places a download can go, as chips; the current one is filled.
            let (mut x, mut cy, mut rows) = (l, row.bottom() + 8.0, 1);
            for (label, path) in folders {
                let on = folder == path;
                let tw = draw::measure(&p, &label, 13.0, Weight::Medium, 0.0).x;
                let cw = (tw + 28.0).min(r - l);
                if x > l && x + cw > r {
                    x = l;
                    cy += 44.0;
                    rows += 1;
                }
                let chip = Rect::from_min_size(pos2(x, cy), vec2(cw, 36.0));
                let resp = ui.interact(
                    chip,
                    ui.make_persistent_id(("folder", &path)),
                    Sense::click(),
                );
                let start = ui::mark(ui);
                let k = anim::motion(
                    ui.ctx(),
                    ("folder", &path),
                    on as u8 as f32,
                    Motion::Effects,
                    cx.motion,
                );
                p.rect(
                    chip,
                    18.0,
                    pal.seg_on.gamma_multiply(k),
                    Stroke::new(1.0, pal.line.gamma_multiply(1.0 - k)),
                    StrokeKind::Inside,
                );
                draw::text(
                    &p,
                    chip.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    13.0,
                    Weight::Medium,
                    anim::mix(pal.muted, pal.ink, k),
                );
                ui::shrink_since(ui, start, chip.center(), ui::press(ui, &resp, cx.motion));
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &label)
                });
                if resp.clicked() {
                    if path == crate::model::PICK_FOLDER {
                        host.pick_folder();
                    } else {
                        self.folder = Some(path.clone());
                    }
                }
                x = chip.right() + 8.0;
            }
            if self.folder_rows != rows {
                ui.ctx().request_repaint();
            }
            self.folder_rows = rows;
        }
    }
}

/// Averages a picture down to `across` pixels wide (box filter), keeping its shape.
fn shrink(rgba: &[u8], w: usize, h: usize, across: usize) -> egui::ColorImage {
    let (nw, nh) = (
        across.min(w).max(1),
        (across * h / w.max(1)).clamp(1, h.max(1)),
    );
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            let (x0, x1, y0, y1) = (
                x * w / nw,
                ((x + 1) * w / nw).max(x * w / nw + 1),
                y * h / nh,
                ((y + 1) * h / nh).max(y * h / nh + 1),
            );
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * w + sx) * 4;
                    for c in 0..4 {
                        sum[c] += rgba[i + c] as u32;
                    }
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            for c in 0..4 {
                out[(y * nw + x) * 4 + c] = (sum[c] / n) as u8;
            }
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([nw, nh], &out)
}

/// The part of a picture that fills a frame of another shape without stretching it.
fn cover_uv(picture: f32, frame: f32) -> Rect {
    if picture > frame {
        let w = frame / picture;
        Rect::from_min_max(pos2(0.5 - w / 2.0, 0.0), pos2(0.5 + w / 2.0, 1.0))
    } else {
        let h = picture / frame;
        Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
    }
}

/// The links in some text that this engine can download, each once.
fn links_in(backend: &dyn Backend, text: Option<&str>) -> Vec<String> {
    text.map(link::find_all)
        .unwrap_or_default()
        .into_iter()
        .filter(|u| backend.check(u).is_some())
        .map(str::to_owned)
        .collect()
}


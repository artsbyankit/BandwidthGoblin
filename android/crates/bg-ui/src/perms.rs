//! "Before you begin" (at the start) and "Permissions" (in Settings): one page that lists what
//! the phone can be asked for, says plainly why, and lets the user allow it, change it later, or
//! skip it. The app works without any of them (saving on Android 8 and 9 aside, which it says).
//! Same names as on the computers: "Allow", "Change", "Skip".

use crate::draw::{self, Icon};
use crate::model::Host;
use crate::pages::{back_button, title, Leave};
use crate::prefs::Prefs;
use crate::ui::{self, PillStyle};
use crate::{Cx, Weight};
use egui::{pos2, vec2, Align2, Rect, Sense};

/// Bumped when the page gains something worth showing again once to people who update.
pub const VERSION: u32 = 1;

/// One thing the page can ask for, as the phone has it now.
struct Row {
    key: &'static str,
    title: &'static str,
    why: &'static str,
    /// Some(true) allowed, Some(false) not, None: not asked of this phone.
    allowed: Option<bool>,
    optional: bool,
}

fn rows(host: &mut dyn Host) -> Vec<Row> {
    let mut out = Vec::new();
    if let Some(a) = host.notifications_allowed() {
        out.push(Row {
            key: "notifications",
            title: "Notifications",
            why: "Shows how a download is going, and lets you pause it, while you use other apps.",
            allowed: Some(a),
            optional: false,
        });
    }
    if let Some(a) = host.battery_unrestricted() {
        out.push(Row {
            key: "battery",
            title: "Run in the background",
            why: "Keeps long downloads going with the screen off. Without it Android may stop them. It uses some battery while a download runs, none when nothing does.",
            allowed: Some(a),
            optional: false,
        });
    }
    if let Some(a) = host.storage_allowed() {
        out.push(Row {
            key: "storage",
            title: "Storage",
            why: "Saves your downloads in the Download folder. Without it nothing can be saved on this phone.",
            allowed: Some(a),
            optional: false,
        });
    }
    out
}

/// Something worth asking for is missing on this phone.
pub fn missing(host: &mut dyn Host) -> bool {
    rows(host).iter().any(|r| r.allowed == Some(false) && !r.optional)
}

#[derive(Default)]
pub struct PermsPage {
    /// Shown at the start ("Before you begin", with Skip / Continue) rather than from Settings.
    pub first: bool,
}

impl PermsPage {
    pub fn frame(&mut self, ui: &mut egui::Ui, cx: &mut Cx, host: &mut dyn Host, prefs: &mut Prefs) -> Leave {
        let pal = cx.pal;
        let area = cx.area;
        let motion = cx.motion;
        let mut leave = Leave::Stay;
        if !self.first {
            if back_button(ui, &pal, area, motion) {
                leave = Leave::Back;
            }
            title(ui, &pal, area, "Permissions");
        }
        let top = if self.first { area.top() + 8.0 } else { area.top() + 56.0 };
        // Room at the foot for Skip / Continue (at the start) or Done (from Settings).
        let foot = 76.0;
        let body = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), area.bottom() - foot));
        let rows = rows(host);
        // Read again every 2 s while the page is open, nobody touching it: Android's answer can
        // change from outside (its own settings, or just after an update, when it is briefly wrong).
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(2100));
        let picked = crate::model::is_picked_folder(&prefs.folder);
        let in_use = picked && host.folder_in_use(&prefs.folder);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(body);
        egui::ScrollArea::vertical()
            .id_salt("perms")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                let w = body.width().min(640.0);
                let l = body.center().x - w / 2.0 + 20.0;
                let r = body.center().x + w / 2.0 - 20.0;
                let drawn: Option<f32> = ui.ctx().data(|d| d.get_temp(egui::Id::unique("perms-h")));
                let (rect, _) = ui.allocate_exact_size(vec2(body.width(), drawn.unwrap_or(900.0) + 24.0), Sense::hover());
                let p = ui.painter().clone();
                let mut y = rect.top() + 8.0;
                if self.first {
                    draw::text(&p, pos2(l, y + 22.0), Align2::LEFT_CENTER, "Before you begin", 22.0, Weight::Semi, pal.ink);
                    y += 46.0;
                }
                // (The same words as on the computers.)
                y += draw::paragraph(&p, l, y, egui::Align::LEFT, "Allow what you like. Change it any time in Settings.", 13.5, Weight::Medium, pal.muted, r - l) + 16.0;
                // A card per permission: what it is, whether it's given, why, and its button.
                for row in &rows {
                    let allowed = row.allowed == Some(true);
                    let bw = 96.0;
                    let text_w = r - l - 32.0 - bw - 12.0;
                    let why_h = draw::measure_paragraph(&p, row.why, 12.5, Weight::Medium, text_w);
                    let h = 16.0 + 22.0 + 20.0 + why_h + 16.0;
                    let card = Rect::from_min_max(pos2(l, y), pos2(r, y + h));
                    p.rect_filled(card, 14.0, pal.panel);
                    let (cl, cr) = (card.left() + 16.0, card.right() - 16.0);
                    draw::text(&p, pos2(cl, card.top() + 27.0), Align2::LEFT_CENTER, row.title, 15.0, Weight::Semi, pal.ink);
                    let state_y = card.top() + 48.0;
                    if allowed {
                        draw::icon(&p, pos2(cl + 7.0, state_y), 12.0, pal.ink, 2.0, Icon::Check);
                        draw::text(&p, pos2(cl + 20.0, state_y), Align2::LEFT_CENTER, "Allowed", 12.5, Weight::Medium, pal.ink);
                    } else {
                        draw::text(&p, pos2(cl, state_y), Align2::LEFT_CENTER, "Not allowed", 12.5, Weight::Medium, pal.bad);
                    }
                    draw::paragraph(&p, cl, card.top() + 60.0, egui::Align::LEFT, row.why, 12.5, Weight::Medium, pal.muted, text_w);
                    let b = Rect::from_min_size(pos2(cr - bw, card.top() + 16.0), vec2(bw, 36.0));
                    let (label, style) = if allowed { ("Change", PillStyle::Ghost) } else { ("Allow", PillStyle::Main) };
                    if ui::pill(ui, &pal, b, label, 13.0, style, true, ("perm", row.key), motion).clicked() {
                        match (row.key, allowed) {
                            ("notifications", false) => host.ask_notifications(),
                            ("battery", false) => host.ask_battery(),
                            ("storage", false) => host.ask_storage(),
                            // Given: Android's own page for it (an app can't take most back itself).
                            (key, true) => host.open_permission_settings(key),
                            _ => {}
                        }
                    }
                    y += h + 10.0;
                }
                // The save folder: optional, by Android's folder picker; a picked one can be given back.
                {
                    let why = "Downloads go to Download/BandwidthGoblin. You can pick another folder; the app only sees the one you pick.";
                    let bw = 96.0;
                    let text_w = r - l - 32.0 - bw - 12.0;
                    let why_h = draw::measure_paragraph(&p, why, 12.5, Weight::Medium, text_w);
                    let extra = if picked { 46.0 } else { 0.0 };
                    let h = 16.0 + 22.0 + 20.0 + why_h + 16.0 + extra;
                    let card = Rect::from_min_max(pos2(l, y), pos2(r, y + h));
                    p.rect_filled(card, 14.0, pal.panel);
                    let (cl, cr) = (card.left() + 16.0, card.right() - 16.0);
                    draw::text(&p, pos2(cl, card.top() + 27.0), Align2::LEFT_CENTER, "Save folder (optional)", 15.0, Weight::Semi, pal.ink);
                    let now = if picked { crate::fmt::folder(&prefs.folder) } else { "Download/BandwidthGoblin".to_owned() };
                    draw::text_ex(&p, pos2(cl, card.top() + 48.0), Align2::LEFT_CENTER, &now, 12.5, Weight::Medium, pal.ink, 0.0, text_w);
                    draw::paragraph(&p, cl, card.top() + 60.0, egui::Align::LEFT, why, 12.5, Weight::Medium, pal.muted, text_w);
                    let b = Rect::from_min_size(pos2(cr - bw, card.top() + 16.0), vec2(bw, 36.0));
                    if ui::pill(ui, &pal, b, "Change", 13.0, PillStyle::Ghost, true, "perm-folder", motion).clicked() {
                        host.pick_folder();
                    }
                    if picked {
                        // Given back in the app itself; then downloads go to Download/BandwidthGoblin.
                        // Not while a finished download still waits to be moved there.
                        let gb = Rect::from_min_size(pos2(cl, card.bottom() - 16.0 - 36.0), vec2(150.0_f32.min(cr - cl), 36.0));
                        let label = if in_use { "In use" } else { "Give it back" };
                        if ui::pill(ui, &pal, gb, label, 13.0, PillStyle::Outline, !in_use, "perm-folder-release", motion).clicked() && !in_use {
                            let tree = prefs.folder.clone();
                            if host.release_folder(&tree) {
                                prefs.folder.clear();
                            }
                        }
                    }
                    y += h + 14.0;
                }
                y += draw::paragraph(&p, l + 4.0, y, egui::Align::LEFT, "Internet and network access come with installing the app: they are how it downloads over Wi-Fi and mobile data together.", 12.0, Weight::Medium, pal.muted, r - l - 8.0) + 8.0;
                y += draw::paragraph(&p, l + 4.0, y, egui::Align::LEFT, "No account, no ads, no tracking.", 12.0, Weight::Medium, pal.muted, r - l - 8.0) + 8.0;
                let end = y - rect.top();
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("perms-h"), end));
            });
        // Always works: the app does without any of them. At the start "Skip" while nothing is
        // allowed, "Continue" once something is; from Settings "Done".
        let any = rows.iter().any(|r| r.allowed == Some(true));
        let w = area.width().min(640.0) - 40.0;
        let b = Rect::from_min_size(pos2(area.center().x - w / 2.0, area.bottom() - 64.0), vec2(w, 52.0));
        let (label, style) = match (self.first, any) {
            (false, _) => ("Done", PillStyle::Main),
            (true, true) => ("Continue", PillStyle::Main),
            (true, false) => ("Skip", PillStyle::Ghost),
        };
        if ui::pill(ui, &pal, b, label, 15.0, style, true, "perms-done", motion).clicked() {
            prefs.perm_answered = VERSION;
            leave = Leave::Back;
        }
        leave
    }
}

//! The plain full-screen pages: Networks and Settings (with About and credits).

use crate::anim::{self, Motion};
use crate::draw::{self, Icon};
use crate::model::{Backend, Host, NetInfo, NetKind, NetPrefs, NET_ICONS};
use crate::prefs::{Prefs, Shared};
use crate::theme::Pal;
use crate::ui::{self};
use crate::{fmt, Cx, Theme, Weight};
use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, StrokeKind};

/// The back arrow at the top left; true when tapped.
pub fn back_button(ui: &mut egui::Ui, pal: &Pal, area: Rect, motion: bool) -> bool {
    let c = pos2(area.left() + 30.0, area.top() + 28.0);
    let rect = Rect::from_center_size(c, vec2(44.0, 44.0));
    let response = ui.interact(rect, ui.make_persistent_id("back"), Sense::click());
    let start = ui::mark(ui);
    let pressed = ui::press(ui, &response, motion);
    let p = ui.painter();
    if pressed > 0.01 {
        p.circle_filled(c, 22.0, pal.seg_on.gamma_multiply(pressed.clamp(0.0, 1.0)));
    }
    let s = Stroke::new(2.0, pal.ink);
    p.line_segment([c + vec2(7.0, 0.0), c + vec2(-7.0, 0.0)], s);
    p.line_segment([c + vec2(-7.0, 0.0), c + vec2(-1.0, -6.0)], s);
    p.line_segment([c + vec2(-7.0, 0.0), c + vec2(-1.0, 6.0)], s);
    ui::shrink_since(ui, start, c, pressed);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Back"));
    response.clicked()
}

pub fn title(ui: &egui::Ui, pal: &Pal, area: Rect, text: &str) {
    draw::text(
        ui.painter(),
        pos2(area.left() + 60.0, area.top() + 28.0),
        Align2::LEFT_CENTER,
        text,
        17.0,
        Weight::Semi,
        pal.ink,
    );
}

/// Networks and limits: the total speed and a folding card per network that is there, editable
/// as on the desktop (name, speed limit, data limit, icon). Only one card is open at a time.
#[derive(Default)]
pub struct NetworksPage {
    /// The id of the open card.
    pub open: Option<String>,
}

/// Fine steps while small, coarser as it grows (the desktop's steps).
fn step_value(v: u64, up: bool) -> u64 {
    if up {
        v + if v < 10 {
            1
        } else if v < 50 {
            5
        } else {
            10
        }
    } else {
        v.saturating_sub(if v <= 10 {
            1
        } else if v <= 50 {
            5
        } else {
            10
        })
    }
}

/// One line of quiet text cut to `max_w` with "…".
fn one_line(
    p: &egui::Painter,
    pos: egui::Pos2,
    text: &str,
    color: egui::Color32,
    max_w: f32,
) -> Rect {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        crate::font(12.0, Weight::Medium),
        color,
        max_w.max(20.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('…');
    let g = p.layout_job(job);
    let rect = Rect::from_min_size(pos2(pos.x, pos.y - g.size().y / 2.0), g.size());
    p.galley(rect.min, g, color);
    rect
}

/// A −/+ stepper ending at `right`, centred on `cy`; returns -1, 0 or 1.
fn stepper(
    ui: &mut egui::Ui,
    pal: &Pal,
    right: f32,
    cy: f32,
    id: &str,
    value: &str,
    motion: bool,
) -> i32 {
    stepper_w(ui, pal, right, cy, id, value, motion, 128.0)
}

/// The stepper at a given width (narrower where the row is short of room).
#[allow(clippy::too_many_arguments)]
fn stepper_w(
    ui: &mut egui::Ui,
    pal: &Pal,
    right: f32,
    cy: f32,
    id: &str,
    value: &str,
    motion: bool,
    width: f32,
) -> i32 {
    let rect = Rect::from_min_max(pos2(right - width, cy - 18.0), pos2(right, cy + 18.0));
    let p = ui.painter().clone();
    p.rect(rect, 18.0, pal.seg, Stroke::NONE, StrokeKind::Inside);
    draw::text(
        &p,
        rect.center(),
        Align2::CENTER_CENTER,
        value,
        14.0,
        Weight::Medium,
        pal.ink,
    );
    let mut out = 0;
    for (k, (label, sign)) in [("−", -1), ("+", 1)].into_iter().enumerate() {
        let c = if k == 0 {
            pos2(rect.left() + 18.0, cy)
        } else {
            pos2(rect.right() - 18.0, cy)
        };
        let r = ui.interact(
            Rect::from_center_size(c, vec2(44.0, 44.0)),
            ui.make_persistent_id((id, label)),
            Sense::click(),
        );
        let start = ui::mark(ui);
        draw::text(
            &p,
            c,
            Align2::CENTER_CENTER,
            label,
            18.0,
            Weight::Medium,
            pal.ink,
        );
        ui::shrink_since(ui, start, c, ui::press(ui, &r, motion) * 4.0);
        r.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                if sign < 0 { "Less" } else { "More" },
            )
        });
        if r.clicked() {
            out = sign;
        }
    }
    out
}

const CLOSED: f32 = 76.0;
const OPEN_EXTRA: f32 = 300.0;
/// The open card grows by this while its data limit is on (the used line and the bar).
const CAP_EXTRA: f32 = 40.0;

/// A data limit for people: "500 MB", "2 GB", "1.5 GB".
fn cap_text(mb: u64) -> String {
    if mb < 1024 {
        format!("{mb} MB")
    } else if mb % 1024 == 0 {
        format!("{} GB", mb / 1024)
    } else {
        format!("{:.1} GB", mb as f64 / 1024.0)
    }
}

/// The data limit's next step: 100, 250, 500, 750 MB, then whole GB (1, 2 … 10, 15 … 50, 60 …).
fn cap_step(mb: u64, up: bool) -> u64 {
    const SMALL: [u64; 4] = [100, 250, 500, 750];
    if mb < 1024 {
        // (Below the smallest step, from an older settings file: up goes to it, down stays.)
        let Some(at) = SMALL.iter().rposition(|s| *s <= mb) else {
            return if up { SMALL[0] } else { mb };
        };
        return if up { SMALL.get(at + 1).copied().unwrap_or(1024) } else { SMALL[at.saturating_sub(1)] };
    }
    let gb = mb / 1024;
    if !up && gb <= 1 {
        return 750;
    }
    step_value(gb, up).clamp(1, 500) * 1024
}

impl NetworksPage {
    pub fn frame(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        prefs: &mut NetPrefs,
    ) -> bool {
        let pal = cx.pal;
        let area = cx.area;
        let full = cx.full;
        let body = Rect::from_min_max(pos2(area.left(), area.top() + 56.0), pos2(area.right(), full.bottom()));
        let start_list = ui::mark(ui);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(body);
        let out = egui::ScrollArea::vertical()
            .id_salt("networks")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                let nets = cx.nets.clone();
                let folds: Vec<f32> = nets
                    .iter()
                    .map(|n| {
                        anim::motion(
                            ui.ctx(),
                            ("net-fold", &n.id),
                            (self.open.as_deref() == Some(n.id.as_str())) as u8 as f32,
                            Motion::Spatial,
                            cx.motion,
                        )
                        .clamp(0.0, 1.05)
                    })
                    .collect();
                let extras: Vec<f32> = nets.iter().map(|n| OPEN_EXTRA + if prefs.data_caps.contains_key(&n.id) { CAP_EXTRA } else { 0.0 }).collect();
                let cards: f32 = folds.iter().zip(&extras).map(|(f, e)| CLOSED + e * f + 12.0).sum();
                let (rect, _) = ui.allocate_exact_size(
                    vec2(
                        body.width(),
                        100.0 + cards + 80.0 + 120.0 + (full.bottom() - area.bottom()),
                    ),
                    Sense::hover(),
                );
                let p = ui.painter().clone();
                // On tablets the cards keep to a readable 640-point column.
                let col = (rect.width() - 32.0).min(640.0);
                let l = rect.center().x - col / 2.0;
                let r = l + col;
                let mut y = rect.top() + 8.0;
                let (num, unit) = fmt::speed_parts(cx.speed);
                let nw = draw::text(
                    &p,
                    pos2(l + 4.0, y + 24.0),
                    Align2::LEFT_CENTER,
                    &num,
                    44.0,
                    Weight::Light,
                    pal.ink,
                )
                .width();
                draw::text(
                    &p,
                    pos2(l + 4.0 + nw + 6.0, y + 32.0),
                    Align2::LEFT_CENTER,
                    unit,
                    16.0,
                    Weight::Medium,
                    pal.muted,
                );
                draw::text(
                    &p,
                    pos2(l + 4.0, y + 62.0),
                    Align2::LEFT_CENTER,
                    "All networks together",
                    13.0,
                    Weight::Medium,
                    pal.muted,
                );
                y += 92.0;
                for ((n, fold), extra) in nets.iter().zip(folds).zip(extras) {
                    let h = CLOSED + extra * fold;
                    let card = Rect::from_min_size(pos2(l, y), vec2(r - l, h));
                    self.card(ui, cx, backend, prefs, n, card, fold);
                    y += h + 12.0;
                }
                y += 4.0;
                if nets.iter().any(|n| n.kind == NetKind::Mobile) {
                    draw::text(
                        &p,
                        pos2(l + 4.0, y),
                        Align2::LEFT_CENTER,
                        "Mobile data may cost money.",
                        13.0,
                        Weight::Medium,
                        pal.muted,
                    );
                    y += 24.0;
                }
                if !nets.iter().any(|n| n.kind == NetKind::UsbEthernet) {
                    draw::icon(
                        &p,
                        pos2(l + 12.0, y + 2.0),
                        16.0,
                        pal.muted,
                        1.6,
                        Icon::Ethernet,
                    );
                    // Wrapped, so large text sizes keep it on screen.
                    let h = draw::paragraph(&p, l + 28.0, y - 7.0, egui::Align::LEFT, "Plug in a USB Ethernet adapter and it shows up here.", 13.0, Weight::Medium, pal.muted, r - l - 32.0);
                    y += (h - 18.0).max(0.0);
                }
                y += 28.0;
                draw::paragraph(&p, l + 4.0, y - 9.0, egui::Align::LEFT, "With a VPN on, every download goes through it.", 13.0, Weight::Medium, pal.muted, r - l - 8.0);
            });
        // The bottom edge, as on the list: a progressive blur that eases off at the end.
        let offset = out.state.clamped_offset().y;
        let left = (out.content_size.y - out.inner_rect.height() - offset).max(0.0);
        let strength = (left / 140.0).clamp(0.0, 1.0);
        if strength > 0.01 {
            let bottom = Rect::from_min_max(pos2(full.left(), full.bottom() - 96.0), full.max);
            ui::progressive(ui, start_list, bottom, pal.bg, 10.0, true, strength);
            let y = |k: f32| bottom.top() + bottom.height() * k;
            ui::fade_stops(
                ui.painter(),
                full.left(),
                full.right(),
                &[
                    (y(0.0), 0.0),
                    (y(0.4), 0.25 * strength),
                    (y(1.0), 0.92 * strength),
                ],
                pal.bg,
            );
        }
        // The header stays sharp over what scrolls under it.
        let head = Rect::from_min_max(full.min, pos2(full.right(), area.top() + 56.0));
        ui.painter().rect_filled(head, 0.0, pal.bg);
        let back = back_button(ui, &pal, area, cx.motion);
        title(ui, &pal, area, "Networks and limits");
        back
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        prefs: &mut NetPrefs,
        n: &NetInfo,
        card: Rect,
        fold: f32,
    ) {
        let pal = cx.pal;
        let p = ui.painter().clone();
        p.rect(
            card,
            14.0,
            pal.card,
            Stroke::new(1.0, pal.line),
            StrokeKind::Inside,
        );
        let on = anim::motion(
            ui.ctx(),
            ("net-page", &n.id),
            n.selected as u8 as f32,
            Motion::Effects,
            cx.motion,
        );
        let color = n.kind.color();

        // Closed: icon in its tinted square, name, a one-line summary, chevron, Use switch.
        let head = Rect::from_min_size(card.min, vec2(card.width(), CLOSED));
        let sw = Rect::from_min_size(
            pos2(card.right() - 62.0, head.center().y - 14.0),
            vec2(46.0, 28.0),
        );
        let tap = ui.interact(
            Rect::from_min_max(head.min, pos2(sw.left() - 4.0, head.bottom())),
            ui.make_persistent_id(("net-head", &n.id)),
            Sense::click(),
        );
        let start = ui::mark(ui);
        let sq =
            Rect::from_center_size(pos2(card.left() + 36.0, head.center().y), vec2(40.0, 40.0));
        p.rect_filled(sq, 12.0, anim::mix(pal.seg, color, 0.14 * on));
        let ic = sq.center();
        draw::icon(
            &p,
            ic,
            20.0,
            anim::mix(pal.muted, color, on),
            1.8,
            n.glyph(),
        );
        if on < 0.99 {
            let k = 1.0 - on;
            p.line_segment(
                [
                    ic + vec2(-9.0, -9.0),
                    ic + vec2(-9.0 + 18.0 * k, -9.0 + 18.0 * k),
                ],
                Stroke::new(2.0, pal.muted),
            );
        }
        draw::text_ex(
            &p,
            pos2(card.left() + 66.0, head.center().y - 10.0),
            Align2::LEFT_CENTER,
            &n.name,
            15.0,
            Weight::Medium,
            pal.ink,
            0.0,
            sw.left() - card.left() - 100.0,
        );
        let gb = prefs.data_caps.get(&n.id).copied();
        let mbps = prefs.speed_limits.get(&n.id).copied();
        let limits = match (mbps, gb) {
            (None, None) => "No limits".to_owned(),
            (Some(s), None) => format!("Up to {s} MB/s"),
            (None, Some(g)) => format!("{} a month", cap_text(g)),
            (Some(s), Some(g)) => format!("{s} MB/s · {}", cap_text(g)),
        };
        let summary = if n.selected {
            format!("{} · {limits}", fmt::speed(n.speed))
        } else {
            "Not used".to_owned()
        };
        draw::text_ex(
            &p,
            pos2(card.left() + 66.0, head.center().y + 11.0),
            Align2::LEFT_CENTER,
            &summary,
            12.0,
            Weight::Medium,
            pal.muted,
            0.0,
            sw.left() - card.left() - 100.0,
        );
        // The chevron turns as the card opens.
        let cv = pos2(sw.left() - 18.0, head.center().y);
        let a = std::f32::consts::FRAC_PI_2 * fold.min(1.0);
        let rot =
            |v: egui::Vec2| vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos());
        let st = Stroke::new(1.7, pal.muted);
        p.line_segment([cv + rot(vec2(-2.5, -5.0)), cv + rot(vec2(2.5, 0.0))], st);
        p.line_segment([cv + rot(vec2(2.5, 0.0)), cv + rot(vec2(-2.5, 5.0))], st);
        ui::shrink_since(
            ui,
            start,
            head.center(),
            ui::press(ui, &tap, cx.motion) * 0.5,
        );
        tap.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} settings", n.name))
        });
        if tap.clicked() {
            self.open = if self.open.as_deref() == Some(n.id.as_str()) {
                None
            } else {
                Some(n.id.clone())
            };
        }
        let use_hit = ui.interact(
            sw.expand(8.0),
            ui.make_persistent_id(("net-use", &n.id)),
            Sense::click(),
        );
        ui::switch(
            ui,
            &pal,
            sw,
            n.selected,
            &format!("net-{}", n.id),
            cx.motion,
        );
        use_hit.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, n.selected, "Use this network")
        });
        if use_hit.clicked() {
            backend.set_network(&n.id, !n.selected);
            if n.selected {
                prefs.off.insert(n.id.clone());
            } else {
                prefs.off.remove(&n.id);
            }
        }
        if fold < 0.02 {
            return;
        }

        // Open: the settings, clipped to the card as it unfolds.
        let inner = Rect::from_min_max(pos2(card.left(), head.bottom()), card.max);
        let start = ui::mark(ui);
        let p = p.with_clip_rect(inner.intersect(ui.clip_rect()));
        let (l, r) = (card.left() + 16.0, card.right() - 16.0);
        let mut y = head.bottom();
        p.line_segment([pos2(l, y), pos2(r, y)], Stroke::new(1.0, pal.line));

        // Name: a pill field, 24 characters at most.
        draw::text(
            &p,
            pos2(l, y + 28.0),
            Align2::LEFT_CENTER,
            "Name",
            14.0,
            Weight::Medium,
            pal.ink,
        );
        // The field takes what is left beside the word, up to 190 points.
        let field =
            Rect::from_min_max(pos2((r - 190.0).max(l + 56.0), y + 10.0), pos2(r, y + 46.0));
        p.rect_filled(field, 18.0, pal.sheet_field);
        // Edited as a copy: only a name with something in it is kept.
        let mut name = prefs.names.get(&n.id).cloned().unwrap_or_default();
        let hint = n.name.clone();
        let edit = egui::TextEdit::singleline(&mut name)
            .id(egui::Id::unique(("net-name", &n.id)))
            .frame(egui::Frame::NONE)
            .hint_text(hint)
            .font(crate::font(14.0, Weight::Medium))
            .text_color(pal.ink)
            .char_limit(24)
            .desired_width(f32::INFINITY);
        if fold > 0.9 {
            let resp = ui.put(
                Rect::from_min_max(
                    pos2(field.left() + 14.0, field.top() + 7.0),
                    pos2(field.right() - 12.0, field.bottom() - 7.0),
                ),
                edit,
            );
            // Kept in sight above the keyboard while typing.
            if resp.has_focus() && (resp.gained_focus() || resp.changed()) {
                resp.scroll_to_me(Some(egui::Align::Center));
            }
        }
        if name.trim().is_empty() {
            prefs.names.remove(&n.id);
        } else if prefs.names.get(&n.id) != Some(&name) {
            prefs.names.insert(n.id.clone(), name);
        }
        y += 56.0;

        // Speed limit: a switch, and a MB/s stepper when on.
        p.line_segment([pos2(l, y), pos2(r, y)], Stroke::new(1.0, pal.line));
        let cy = y + 30.0;
        let speed_label_y = cy - 8.0;
        let sw2 = Rect::from_min_size(pos2(r - 46.0, cy - 14.0), vec2(46.0, 28.0));
        // The stepper takes the room left beside the words, 84 to 128 points.
        let room = sw2.left()
            - 12.0
            - (l + draw::measure(&p, "Speed limit", 14.0, Weight::Medium, 0.0).x + 10.0);
        // Where even a small stepper doesn't fit beside "Speed limit", the word is shortened.
        let (speed_word, room) = if mbps.is_some() && room < 84.0 {
            (
                "Speed",
                room + draw::measure(&p, " limit", 14.0, Weight::Medium, 0.0).x,
            )
        } else {
            ("Speed limit", room)
        };
        let step_w = room.clamp(84.0, 128.0);
        let note_w = if mbps.is_some() {
            sw2.left() - 12.0 - step_w - 8.0 - l
        } else {
            sw2.left() - 12.0 - l
        };
        draw::text(
            &p,
            pos2(l, speed_label_y),
            Align2::LEFT_CENTER,
            speed_word,
            14.0,
            Weight::Medium,
            pal.ink,
        );
        if note_w >= 70.0 {
            one_line(
                &p,
                pos2(l, cy + 10.0),
                if mbps.is_some() {
                    "At most this fast"
                } else {
                    "As fast as it goes"
                },
                pal.muted,
                note_w,
            );
        }
        let resp = ui.interact(sw2.expand(8.0), ui.make_persistent_id(("net-speed", &n.id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, mbps.is_some(), "Speed limit"));
        if resp.clicked() {
            let next = if mbps.is_some() { None } else { Some(5) };
            match next {
                Some(v) => prefs.speed_limits.insert(n.id.clone(), v),
                None => prefs.speed_limits.remove(&n.id),
            };
            backend.set_speed_limit(&n.id, next);
        }
        ui::switch(
            ui,
            &pal,
            sw2,
            mbps.is_some(),
            &format!("net-speed-{}", n.id),
            cx.motion,
        );
        if let Some(v) = mbps {
            let s = stepper_w(
                ui,
                &pal,
                sw2.left() - 12.0,
                cy,
                &format!("speed-{}", n.id),
                &format!("{v} MB/s"),
                cx.motion,
                step_w,
            );
            if s != 0 {
                let next = (step_value(v as u64, s > 0) as u32).clamp(1, 500);
                prefs.speed_limits.insert(n.id.clone(), next);
                backend.set_speed_limit(&n.id, Some(next));
            }
        }
        y += 60.0;

        // Data limit: the label, a stepper and a switch on one line; when it is on, a line with
        // what was used and a small Start again button, and under it a thin bar that turns
        // amber when the limit is used up. Nothing sits on top of anything.
        p.line_segment([pos2(l, y), pos2(r, y)], Stroke::new(1.0, pal.line));
        let cy = y + 30.0;
        let sw3 = Rect::from_min_size(pos2(r - 46.0, cy - 14.0), vec2(46.0, 28.0));
        let room = sw3.left()
            - 12.0
            - (l + draw::measure(&p, "Data limit", 14.0, Weight::Medium, 0.0).x + 10.0);
        let (data_word, room) = if gb.is_some() && room < 84.0 {
            (
                "Data",
                room + draw::measure(&p, " limit", 14.0, Weight::Medium, 0.0).x,
            )
        } else {
            ("Data limit", room)
        };
        let step_w = room.clamp(84.0, 128.0);
        draw::text(
            &p,
            pos2(l, if gb.is_some() { cy } else { cy - 8.0 }),
            Align2::LEFT_CENTER,
            data_word,
            14.0,
            Weight::Medium,
            pal.ink,
        );
        if gb.is_none() {
            one_line(&p, pos2(l, cy + 10.0), "Stop after so much data", pal.muted, sw3.left() - 12.0 - l);
        }
        let resp = ui.interact(sw3.expand(8.0), ui.make_persistent_id(("net-cap", &n.id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, gb.is_some(), "Data limit"));
        if resp.clicked() {
            let next = if gb.is_some() { None } else { Some(2048) };
            match next {
                Some(v) => prefs.data_caps.insert(n.id.clone(), v),
                None => prefs.data_caps.remove(&n.id),
            };
            backend.set_data_cap(&n.id, next);
        }
        ui::switch(
            ui,
            &pal,
            sw3,
            gb.is_some(),
            &format!("net-cap-{}", n.id),
            cx.motion,
        );
        if let Some(g) = gb {
            let s = stepper_w(
                ui,
                &pal,
                sw3.left() - 12.0,
                cy,
                &format!("cap-{}", n.id),
                &cap_text(g),
                cx.motion,
                step_w,
            );
            if s != 0 {
                let next = cap_step(g, s > 0);
                prefs.data_caps.insert(n.id.clone(), next);
                backend.set_data_cap(&n.id, Some(next));
            }
            // Second line: what was used, and Start again at its right.
            let line_y = y + 76.0;
            let again_w = 104.0;
            let show_again = n.used > 0;
            let note = if n.over_limit {
                format!("{} used up", cap_text(g))
            } else {
                format!("{} of {} used this month", fmt::size(n.used), cap_text(g))
            };
            one_line(&p, pos2(l, line_y), &note, pal.muted, r - l - if show_again { again_w + 12.0 } else { 0.0 });
            if show_again {
                let again = Rect::from_min_size(pos2(r - again_w, line_y - 15.0), vec2(again_w, 30.0));
                if ui::pill(ui, &pal, again, "Start again", 12.0, ui::PillStyle::Ghost, true, ("cap-again", &n.id), cx.motion).clicked() {
                    backend.reset_data_used(&n.id);
                }
            }
            // Third line: the bar, the whole width.
            let far = (n.used as f64 / (g as f64 * 1_048_576.0)).min(1.0) as f32;
            let bar = Rect::from_min_size(pos2(l, y + 102.0), vec2(r - l, 4.0));
            p.rect_filled(bar, 2.0, pal.track);
            p.rect_filled(
                Rect::from_min_size(bar.min, vec2(bar.width() * far, 4.0)),
                2.0,
                if far >= 1.0 {
                    crate::theme::hex(0xd97706)
                } else {
                    pal.ink.gamma_multiply(0.7)
                },
            );
            y += CAP_EXTRA;
        }
        y += 76.0;

        // Icon: one of a set, worn wherever the network is shown; a ring glides to the pick.
        p.line_segment([pos2(l, y), pos2(r, y)], Stroke::new(1.0, pal.line));
        draw::text(
            &p,
            pos2(l, y + 22.0),
            Align2::LEFT_CENTER,
            "Icon",
            14.0,
            Weight::Medium,
            pal.ink,
        );
        let current = n.glyph();
        let chosen = NET_ICONS
            .iter()
            .find(|(i, _)| *i == current)
            .map_or("", |(_, label)| *label);
        draw::text(
            &p,
            pos2(r, y + 22.0),
            Align2::RIGHT_CENTER,
            chosen,
            12.0,
            Weight::Medium,
            pal.muted,
        );
        let step = (r - l - 36.0) / (NET_ICONS.len() - 1) as f32;
        if let Some(at) = NET_ICONS.iter().position(|(i, _)| *i == current) {
            let slot = anim::motion(
                ui.ctx(),
                ("icon-ring", &n.id),
                at as f32,
                Motion::FastSpatial,
                cx.motion,
            );
            let c = pos2(l + 18.0 + step * slot, y + 62.0);
            p.circle_filled(c, 18.0, pal.seg_on);
        }
        for (i, (icon, label)) in NET_ICONS.iter().enumerate() {
            let c = pos2(l + 18.0 + step * i as f32, y + 62.0);
            let resp = ui.interact(
                Rect::from_center_size(c, vec2(step.min(40.0), 40.0)),
                ui.make_persistent_id(("net-icon", &n.id, i)),
                Sense::click(),
            );
            draw::icon(
                &p,
                c,
                18.0,
                if *icon == current { pal.ink } else { pal.muted },
                1.5,
                *icon,
            );
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, *icon == current, *label)
            });
            if resp.clicked() && fold > 0.9 {
                prefs.icons.insert(n.id.clone(), *icon);
            }
        }
        ui::fade_since(ui, start, fold.clamp(0.0, 1.0));
    }
}

/// Settings: Appearance for now, then About and credits. Returns true to go back.
/// What a page asks of the app when it is done with a frame.
pub enum Leave {
    Stay,
    Back,
    Open(crate::Page),
}

/// Where the Firefox extension can be installed from. None until it is published: the card then
/// says it is on its way instead of offering a link.
pub const FIREFOX_EXTENSION_URL: Option<&str> = None;
/// Settings opens during which the Firefox card leads the page; after that it waits at the foot.
const FIREFOX_CARD_LEADS: u32 = 10;
const FIREFOX_CARD_H: f32 = 156.0;

/// The card that offers the Firefox extension. Returns the y below it.
fn firefox_card(ui: &mut egui::Ui, cx: &Cx, host: &mut dyn Host, l: f32, r: f32, y: f32) -> f32 {
    let pal = cx.pal;
    let p = ui.painter().clone();
    let card = Rect::from_min_max(pos2(l, y), pos2(r, y + FIREFOX_CARD_H - 12.0));
    p.rect_filled(card, 14.0, pal.panel);
    let (cl, cr) = (card.left() + 16.0, card.right() - 16.0);
    draw::text(&p, pos2(cl, card.top() + 24.0), Align2::LEFT_CENTER, "Catch downloads from Firefox", 15.0, Weight::Semi, pal.ink);
    draw::paragraph(
        &p,
        cl,
        card.top() + 38.0,
        egui::Align::LEFT,
        "With the BandwidthGoblin extension, a download you start in Firefox comes straight here. It sees nothing else, keeps nothing and sends nothing anywhere.",
        12.5,
        Weight::Medium,
        pal.muted,
        cr - cl,
    );
    let b = Rect::from_min_max(pos2(cl, card.bottom() - 50.0), pos2(cl + 180.0_f32.min(cr - cl), card.bottom() - 14.0));
    match FIREFOX_EXTENSION_URL {
        Some(url) => {
            if ui::pill(ui, &pal, b, "Get the extension", 13.0, ui::PillStyle::Main, true, "firefox-get", cx.motion).clicked() {
                host.open_in_firefox(url);
            }
        }
        None => {
            ui::pill(ui, &pal, b, "Coming soon", 13.0, ui::PillStyle::Ghost, false, "firefox-get", cx.motion);
        }
    }
    y + FIREFOX_CARD_H
}

const SECTIONS: [&str; 7] = [
    "General",
    "Appearance",
    "Networks and limits",
    "Video and sound",
    "Torrents",
    "Android",
    "About and credits",
];

/// Settings. On a phone every section is on one scrolling page; on a tablet the sections are a
/// list on the left and the one picked shows on the right.
#[derive(Default)]
pub struct SettingsPage {
    /// The section shown on tablets.
    pub section: usize,
    /// Each section's height from the last frame, so the scroll area knows its size.
    heights: [f32; 7],
    /// When the page was last drawn and which section showed, so the sections rise in again
    /// when it opens or the section changes.
    last_drawn: u64,
    last_section: usize,
    /// The debug app: logs can be shared (Host::share_logs).
    has_logs: bool,
    share_logs: bool,
}

impl SettingsPage {
    pub fn frame(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        host: &mut dyn Host,
        prefs: &mut Prefs,
    ) -> Leave {
        let pal = cx.pal;
        let (area, full) = (cx.area, cx.full);
        let wide = full.width() >= 600.0;
        // Freshly opened, or another section picked: the sections rise in from a little below.
        // (Counted in frames, not time: an idle page draws only when touched.)
        let frame = ui.ctx().cumulative_frame_nr();
        if cx.motion && (frame > self.last_drawn + 2 || self.section != self.last_section) {
            for i in 0..SECTIONS.len() {
                anim::spring_set(ui.ctx(), ("settings-rise", i, wide), 0.0);
            }
        }
        self.last_drawn = frame;
        self.last_section = self.section;
        let list_w = if wide {
            (full.width() * 0.3).clamp(220.0, 300.0)
        } else {
            0.0
        };
        let body = Rect::from_min_max(pos2(area.left() + list_w, area.top() + 56.0), pos2(area.right(), full.bottom()));
        let mut leave = Leave::Stay;
        let folder = if prefs.folder.is_empty() {
            backend.folder()
        } else {
            prefs.folder.clone()
        };
        let folders = host.folders();
        let folder_before = prefs.folder.clone();
        // Whether the phone lets the app run without battery limits (Android); None elsewhere.
        let battery = host.battery_unrestricted();
        let mut ask_battery = false;
        let notes_allowed = host.notifications_allowed();
        let mut ask_notes = false;
        self.has_logs = host.has_logs();

        if wide {
            // The section list, with a soft pill gliding to the one picked.
            let p = ui.painter().clone();
            let top = area.top() + 72.0;
            p.line_segment(
                [
                    pos2(body.left(), body.top()),
                    pos2(body.left(), full.bottom()),
                ],
                Stroke::new(1.0, pal.line),
            );
            let y = anim::motion(
                ui.ctx(),
                "settings-pick",
                self.section as f32 * 48.0,
                Motion::FastSpatial,
                cx.motion,
            );
            p.rect_filled(
                Rect::from_min_size(pos2(area.left() + 12.0, top + y), vec2(list_w - 24.0, 44.0)),
                22.0,
                pal.seg_on,
            );
            for (i, name) in SECTIONS.iter().enumerate() {
                let row = Rect::from_min_size(
                    pos2(area.left() + 12.0, top + i as f32 * 48.0),
                    vec2(list_w - 24.0, 44.0),
                );
                let r = ui.interact(
                    row,
                    ui.make_persistent_id(("settings-section", i)),
                    Sense::click(),
                );
                let start = ui::mark(ui);
                let on = anim::motion(
                    ui.ctx(),
                    ("settings-on", i),
                    (i == self.section) as u8 as f32,
                    Motion::Effects,
                    cx.motion,
                );
                draw::text_ex(
                    &p,
                    pos2(row.left() + 16.0, row.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    14.0,
                    Weight::Medium,
                    anim::mix(pal.muted, pal.ink, on),
                    0.0,
                    row.width() - 24.0,
                );
                ui::shrink_since(ui, start, row.center(), ui::press(ui, &r, cx.motion));
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Tab, true, i == self.section, *name)
                });
                if r.clicked() {
                    self.section = i;
                }
            }
        }

        let start_list = ui::mark(ui);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(body);
        let shown: Vec<usize> = if wide {
            vec![self.section]
        } else {
            (0..SECTIONS.len()).collect()
        };
        let total: f32 = shown
            .iter()
            .map(|i| self.heights[*i].max(60.0))
            .sum::<f32>()
            + 140.0
            + if prefs.extension_linked { 0.0 } else { FIREFOX_CARD_H }
            + (full.bottom() - area.bottom());
        let out = egui::ScrollArea::vertical()
            .id_salt(("settings", wide, self.section))
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(body.width(), total), Sense::hover());
                let col = (rect.width() - 32.0).min(620.0);
                let l = rect.center().x - col / 2.0;
                let r = l + col;
                let mut y = rect.top() + 8.0;
                // The Firefox extension, offered first for the first ten visits, then at the foot;
                // gone once a link has come in from it.
                let firefox_top = !prefs.extension_linked && prefs.settings_opens <= FIREFOX_CARD_LEADS;
                if firefox_top {
                    y = firefox_card(ui, cx, host, l, r, y);
                }
                for i in shown.iter().copied() {
                    let start = y;
                    // Each section rises in a little as it first shows.
                    let mark = ui::mark(ui);
                    let rise = anim::motion(
                        ui.ctx(),
                        ("settings-rise", i, wide),
                        1.0,
                        Motion::Spatial,
                        cx.motion,
                    );
                    if !wide && i > 0 {
                        ui.painter()
                            .line_segment([pos2(l, y), pos2(r, y)], Stroke::new(1.0, pal.line));
                        y += 20.0;
                    }
                    draw::text(
                        ui.painter(),
                        pos2(l + 4.0, y + 10.0),
                        Align2::LEFT_CENTER,
                        SECTIONS[i],
                        if wide { 20.0 } else { 13.0 },
                        if wide { Weight::Semi } else { Weight::Medium },
                        if wide { pal.ink } else { pal.muted },
                    );
                    y += if wide { 40.0 } else { 28.0 };
                    y = self.section_body(ui, cx, i, l, r, y, prefs, &folder, &folders, &mut leave, battery, &mut ask_battery, notes_allowed, &mut ask_notes);
                    ui::transform_since(
                        ui,
                        mark,
                        egui::emath::TSTransform::from_translation(vec2(0.0, 14.0 * (1.0 - rise))),
                    );
                    ui::fade_since(ui, mark, rise.clamp(0.0, 1.0));
                    let h = y - start + 12.0;
                    if (self.heights[i] - h).abs() > 0.5 {
                        // The scroll area was sized from last frame's heights: draw again.
                        ui.ctx().request_discard("settings height");
                    }
                    self.heights[i] = h;
                    y += 12.0;
                }
                // Reset to defaults: everything but what was set per network.
                // After its first ten visits, the Firefox card waits here at the foot.
                if !prefs.extension_linked && !firefox_top {
                    y = firefox_card(ui, cx, host, l, r, y + 8.0);
                }
                let reset = Rect::from_min_size(pos2(l, y + 12.0), vec2(r - l, 48.0));
                if ui::pill(
                    ui,
                    &pal,
                    reset,
                    "Reset to defaults",
                    14.0,
                    ui::PillStyle::Outline,
                    {
                        // Enabled only when a reset would change something.
                        let mut d = prefs.clone();
                        d.reset();
                        *prefs != d
                    },
                    "settings-reset",
                    cx.motion,
                )
                .clicked()
                {
                    prefs.reset();
                }
                draw::paragraph(
                    ui.painter(),
                    reset.center().x,
                    reset.bottom() + 10.0,
                    egui::Align::Center,
                    "Changes are saved as you make them. Network names and data limits stay.",
                    12.0,
                    Weight::Medium,
                    pal.muted,
                    reset.width(),
                );
            });
        // The foot blurs what scrolls under it, easing off at the end.
        let left =
            (out.content_size.y - out.inner_rect.height() - out.state.clamped_offset().y).max(0.0);
        let strength = (left / 140.0).clamp(0.0, 1.0);
        if strength > 0.01 {
            let foot = Rect::from_min_max(pos2(body.left(), full.bottom() - 96.0), full.max);
            ui::progressive(ui, start_list, foot, pal.bg, 10.0, true, strength);
            let y = |k: f32| foot.top() + foot.height() * k;
            ui::fade_stops(
                ui.painter(),
                foot.left(),
                foot.right(),
                &[
                    (y(0.0), 0.0),
                    (y(0.4), 0.25 * strength),
                    (y(1.0), 0.92 * strength),
                ],
                pal.bg,
            );
        }
        let head = Rect::from_min_max(full.min, pos2(full.right(), area.top() + 56.0));
        ui.painter().rect_filled(head, 0.0, pal.bg);
        if back_button(ui, &pal, area, cx.motion) {
            leave = Leave::Back;
        }
        title(ui, &pal, area, "Settings");
        // "Choose a folder…" opens the phone's picker; the setting stays until one is picked.
        if prefs.folder == crate::model::PICK_FOLDER {
            prefs.folder = folder_before;
            host.pick_folder();
        }
        if ask_battery {
            host.ask_battery();
        }
        if ask_notes {
            host.ask_notifications();
        }
        if std::mem::take(&mut self.share_logs) {
            host.share_logs();
        }
        leave
    }

    /// One section's rows from `y`; returns where it ends.
    #[allow(clippy::too_many_arguments)]
    fn section_body(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        which: usize,
        l: f32,
        r: f32,
        mut y: f32,
        prefs: &mut Prefs,
        folder: &str,
        folders: &[(String, String)],
        leave: &mut Leave,
        battery: Option<bool>,
        ask_battery: &mut bool,
        notes_allowed: Option<bool>,
        ask_notes: &mut bool,
    ) -> f32 {
        let pal = cx.pal;
        let motion = cx.motion;
        let p = ui.painter().clone();
        let w = r - l;
        // A switch row with a quiet second line; the whole row toggles.
        let toggle = |ui: &mut egui::Ui, y: &mut f32, label: &str, sub: &str, value: &mut bool| {
            // Label and second line wrap rather than cut off (large text sizes); the row grows.
            let tw = w - 70.0;
            let lg = p.layout(label.to_owned(), crate::font(15.0, Weight::Medium), pal.ink, tw);
            let sg = p.layout(sub.to_owned(), crate::font(12.0, Weight::Medium), pal.muted, tw);
            let (lh, sh) = (lg.size().y, sg.size().y);
            let h = (lh + 3.0 + sh + 18.0).max(56.0);
            let row = Rect::from_min_max(pos2(l, *y), pos2(r, *y + h));
            let resp = ui.interact(
                row,
                ui.make_persistent_id(("set-row", label)),
                Sense::click(),
            );
            let top = row.center().y - (lh + 3.0 + sh) / 2.0;
            p.galley(pos2(l + 4.0, top), lg, pal.ink);
            p.galley(pos2(l + 4.0, top + lh + 3.0), sg, pal.muted);
            if resp.clicked() {
                *value = !*value;
            }
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, *value, label)
            });
            ui::switch(
                ui,
                &pal,
                Rect::from_min_size(pos2(r - 46.0, row.center().y - 14.0), vec2(46.0, 28.0)),
                *value,
                label,
                motion,
            );
            *y += h;
        };
        let label = |y: f32, text: &str| {
            draw::text(
                &p,
                pos2(l + 4.0, y + 10.0),
                Align2::LEFT_CENTER,
                text,
                13.0,
                Weight::Medium,
                pal.muted,
            );
        };
        match which {
            0 => {
                // Download folder.
                draw::text(
                    &p,
                    pos2(l + 4.0, y + 10.0),
                    Align2::LEFT_CENTER,
                    "Download folder",
                    15.0,
                    Weight::Medium,
                    pal.ink,
                );
                draw::text_ex(
                    &p,
                    pos2(l + 4.0, y + 30.0),
                    Align2::LEFT_CENTER,
                    &crate::fmt::folder(folder),
                    12.0,
                    Weight::Medium,
                    pal.muted,
                    0.0,
                    w - 8.0,
                );
                y += 48.0;
                if !folders.is_empty() {
                    // A folder that isn't one of the choices shows as the first option itself.
                    let mut choices: Vec<(String, String)> = folders.to_vec();
                    if !choices.iter().any(|(_, path)| path == folder) {
                        let name = folder
                            .rsplit(['/', '\\'])
                            .find(|p| !p.is_empty())
                            .unwrap_or(folder)
                            .to_owned();
                        choices.insert(0, (name, folder.to_owned()));
                    }
                    let names: Vec<&str> = choices.iter().map(|(n, _)| n.as_str()).collect();
                    let current = choices
                        .iter()
                        .position(|(_, path)| path == folder)
                        .unwrap_or(0);
                    let (picked, h) =
                        ui::choice(ui, &pal, pos2(l, y), &names, current, w, "folder", motion);
                    if let Some(i) = picked {
                        prefs.folder = choices[i].1.clone();
                    }
                    y += h + 12.0;
                }
                // Downloads at once.
                // On a narrow screen the stepper goes under its words instead of beside them.
                let narrow = w < 340.0;
                let cy = y + 28.0;
                draw::text(
                    &p,
                    pos2(l + 4.0, cy - 9.0),
                    Align2::LEFT_CENTER,
                    "Downloads at once",
                    15.0,
                    Weight::Medium,
                    pal.ink,
                );
                draw::text(
                    &p,
                    pos2(l + 4.0, cy + 10.0),
                    Align2::LEFT_CENTER,
                    "The rest wait their turn",
                    12.0,
                    Weight::Medium,
                    pal.muted,
                );
                let (right, sy) = if narrow {
                    (l + 128.0, cy + 46.0)
                } else {
                    (r, cy)
                };
                let step = stepper(
                    ui,
                    &pal,
                    right,
                    sy,
                    "at-once",
                    &prefs.at_once.to_string(),
                    motion,
                );
                prefs.at_once = (prefs.at_once as i32 + step).clamp(1, 5) as u32;
                y += if narrow { 104.0 } else { 64.0 };
                label(y, "Links shared from other apps");
                let current = match prefs.shared {
                    Shared::Ask => 0,
                    Shared::JustAdd => 1,
                    Shared::AddAndTell => 2,
                };
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &["Ask me", "Just add", "Add and tell me"],
                    current,
                    w,
                    "shared",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.shared = [Shared::Ask, Shared::JustAdd, Shared::AddAndTell][i];
                }
                y += 24.0 + h + 12.0;
                // Joined with the choice above: that one says whether a shared link opens the
                // sheet; this one, whether the sheet then starts it by itself.
                label(y, "Start links by themselves");
                let secs = [0u8, 2, 3, 5];
                let current = secs.iter().position(|s| *s == prefs.auto_start).unwrap_or(0);
                let (picked, h) = ui::choice(ui, &pal, pos2(l, y + 24.0), &["Off", "2 s", "3 s", "5 s"], current, w, "auto-start", motion);
                if let Some(i) = picked {
                    prefs.auto_start = secs[i];
                }
                y += 24.0 + h + 6.0;
                y += draw::paragraph(&p, l + 4.0, y, egui::Align::LEFT, "A link you paste or share starts after a short countdown in the download sheet. Touch anything to stop it. Big files, torrents and links opened from web pages always wait for a tap.", 12.0, Weight::Medium, pal.muted, w - 8.0) + 14.0;
                toggle(
                    ui,
                    &mut y,
                    "Cancel without asking",
                    "Hold to cancel stops it straight away",
                    &mut prefs.cancel_without_asking,
                );
            }
            1 => {
                label(y, "Theme");
                let current = match prefs.theme {
                    Theme::Light => 0,
                    Theme::Dark => 1,
                    Theme::Device => 2,
                };
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &["Light", "Dark", "Follow device"],
                    current,
                    w,
                    "theme",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.theme = [Theme::Light, Theme::Dark, Theme::Device][i];
                }
                y += 24.0 + h + 16.0;
                label(y, "Download cards");
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &["Simple", "Detailed"],
                    prefs.detailed as usize,
                    w,
                    "cards",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.detailed = i == 1;
                }
                y += 24.0 + h + 12.0;
                toggle(
                    ui,
                    &mut y,
                    "Performance mode",
                    "Fewer, shorter animations for older phones",
                    &mut prefs.performance,
                );
            }
            2 => {
                let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 56.0));
                let resp = ui.interact(row, ui.make_persistent_id("open-networks"), Sense::click());
                let start = ui::mark(ui);
                draw::text(
                    &p,
                    pos2(l + 4.0, row.center().y - 9.0),
                    Align2::LEFT_CENTER,
                    "Names, speed and data limits",
                    15.0,
                    Weight::Medium,
                    pal.ink,
                );
                let using = cx.nets.iter().filter(|n| n.selected).count();
                draw::text(
                    &p,
                    pos2(l + 4.0, row.center().y + 10.0),
                    Align2::LEFT_CENTER,
                    &format!("{} of {} networks in use", using, cx.nets.len()),
                    12.0,
                    Weight::Medium,
                    pal.muted,
                );
                draw::text(
                    &p,
                    pos2(r - 8.0, row.center().y),
                    Align2::RIGHT_CENTER,
                    "›",
                    22.0,
                    Weight::Medium,
                    pal.muted,
                );
                ui::shrink_since(ui, start, row.center(), ui::press(ui, &resp, motion));
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, "Networks and limits")
                });
                if resp.clicked() {
                    *leave = Leave::Open(crate::Page::Networks);
                }
                y += 56.0;
            }
            3 => {
                label(y, "Video quality");
                let names: Vec<&str> = crate::prefs::QUALITIES.iter().map(|(n, _)| *n).collect();
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &names,
                    prefs.quality.min(3),
                    w,
                    "set-quality",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.quality = i;
                }
                y += 24.0 + h + 16.0;
                label(y, "Video format");
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &["H.264", "AV1 / VP9"],
                    prefs.av1 as usize,
                    w,
                    "codec",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.av1 = i == 1;
                }
                y += 24.0 + h + 4.0;
                let note = if prefs.av1 { "Smaller files and above 1080p; older players may not play them" } else { "Plays everywhere; up to 1080p" };
                y += draw::paragraph(&p, l + 4.0, y, egui::Align::LEFT, note, 12.0, Weight::Medium, pal.muted, w - 8.0) + 8.0;
                toggle(
                    ui,
                    &mut y,
                    "Subtitles",
                    "Built into the video where it has any",
                    &mut prefs.subtitles,
                );
                toggle(
                    ui,
                    &mut y,
                    "Sound only",
                    "Save just the sound of videos",
                    &mut prefs.sound_only,
                );
                label(y, "Sound file");
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &["M4A", "MP3 320", "WAV"],
                    prefs.sound.min(2),
                    w,
                    "sound",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.sound = i;
                }
                y += 24.0 + h + 8.0;
            }
            4 => {
                toggle(
                    ui,
                    &mut y,
                    "Share finished torrents",
                    "Keep sending pieces to others after it is done",
                    &mut prefs.seeding,
                );
                label(y, "Torrent files");
                let (picked, h) = ui::choice(
                    ui,
                    &pal,
                    pos2(l, y + 24.0),
                    &["Ask me", "Open them here"],
                    prefs.open_torrents as usize,
                    w,
                    "torrents",
                    motion,
                );
                if let Some(i) = picked {
                    prefs.open_torrents = i == 1;
                }
                y += 24.0 + h + 8.0;
            }
            5 => {
                // Permissions: what the phone has given, why each one, and Allow / Change.
                {
                    let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 56.0));
                    let resp = ui.interact(row, ui.make_persistent_id("open-perms"), Sense::click());
                    let start = ui::mark(ui);
                    draw::text(&p, pos2(l + 4.0, row.center().y - 9.0), Align2::LEFT_CENTER, "Permissions", 15.0, Weight::Medium, pal.ink);
                    draw::text(&p, pos2(l + 4.0, row.center().y + 10.0), Align2::LEFT_CENTER, "What the app may do, and why · change any time", 12.0, Weight::Medium, pal.muted);
                    draw::text(&p, pos2(r - 8.0, row.center().y), Align2::RIGHT_CENTER, "›", 22.0, Weight::Medium, pal.muted);
                    ui::shrink_since(ui, start, row.center(), ui::press(ui, &resp, motion));
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Permissions"));
                    if resp.clicked() {
                        *leave = Leave::Open(crate::Page::Permissions);
                    }
                    y += 56.0;
                }
                // The debug app: its logs, to send for a link that doesn't work.
                if self.has_logs {
                    let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 56.0));
                    let resp = ui.interact(row, ui.make_persistent_id("share-logs"), Sense::click());
                    let start = ui::mark(ui);
                    draw::text(&p, pos2(l + 4.0, row.center().y - 9.0), Align2::LEFT_CENTER, "Share logs", 15.0, Weight::Medium, pal.ink);
                    draw::text(&p, pos2(l + 4.0, row.center().y + 10.0), Align2::LEFT_CENTER, "Beta · links shortened, no cookies or tokens", 12.0, Weight::Medium, pal.muted);
                    draw::text(&p, pos2(r - 8.0, row.center().y), Align2::RIGHT_CENTER, "›", 22.0, Weight::Medium, pal.muted);
                    ui::shrink_since(ui, start, row.center(), ui::press(ui, &resp, motion));
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Share logs"));
                    if resp.clicked() {
                        self.share_logs = true;
                    }
                    y += 56.0;
                }
                toggle(
                    ui,
                    &mut y,
                    "Use mobile data too",
                    "Alongside Wi-Fi; it may cost money",
                    &mut prefs.mobile_data,
                );
                toggle(
                    ui,
                    &mut y,
                    "Notifications",
                    "Progress and finished downloads",
                    &mut prefs.notifications,
                );
                // Wanted, but the phone doesn't allow them: say so, with a way to allow them.
                if prefs.notifications && notes_allowed == Some(false) {
                    let bw = 92.0;
                    let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 44.0));
                    let h = draw::paragraph(&p, l + 4.0, row.top() + 6.0, egui::Align::LEFT, "Not allowed on this phone yet", 12.0, Weight::Medium, pal.bad, w - bw - 20.0);
                    let b = Rect::from_min_size(pos2(r - bw, row.top() + 2.0), vec2(bw, 36.0));
                    if ui::pill(ui, &pal, b, "Allow", 13.0, ui::PillStyle::Main, true, "notes-allow", motion).clicked() {
                        *ask_notes = true;
                    }
                    y += (h + 16.0).max(44.0);
                }
                toggle(
                    ui,
                    &mut y,
                    "Keep downloading in the background",
                    "A small notification stays while it works",
                    &mut prefs.background,
                );
                toggle(
                    ui,
                    &mut y,
                    "Pause while Battery Saver is on",
                    "Carries on by itself when Battery Saver is off",
                    &mut prefs.saver_pause,
                );
                // Battery: Android may hold back apps it thinks use too much; downloads then stop
                // with the screen off. Unrestricted keeps them going.
                if let Some(free) = battery {
                    let row = Rect::from_min_max(pos2(l, y), pos2(r, y + 56.0));
                    draw::text(&p, pos2(l + 4.0, row.top() + 18.0), Align2::LEFT_CENTER, "Battery use", 15.0, Weight::Medium, pal.ink);
                    let sub = if free { "Unrestricted · downloads keep going with the screen off" } else { "Restricted · downloads may stop with the screen off" };
                    let bw = 92.0;
                    let sub_h = draw::paragraph(&p, l + 4.0, row.top() + 30.0, egui::Align::LEFT, sub, 12.0, Weight::Medium, pal.muted, if free { w - 8.0 } else { w - bw - 20.0 });
                    if !free {
                        let b = Rect::from_min_size(pos2(r - bw, row.center().y - 18.0), vec2(bw, 36.0));
                        if ui::pill(ui, &pal, b, "Allow", 13.0, ui::PillStyle::Main, true, "battery-allow", motion).clicked() {
                            *ask_battery = true;
                        }
                    }
                    y += (30.0 + sub_h + 10.0).max(60.0);
                }
                y += 4.0 + draw::paragraph(&p, l + 4.0, y, egui::Align::LEFT, "With a VPN on, every download goes through it, and the other networks wait until it is off.", 12.0, Weight::Medium, pal.muted, w - 8.0) + 10.0;
            }
            _ => {
                draw::text(
                    &p,
                    pos2(l + 4.0, y + 10.0),
                    Align2::LEFT_CENTER,
                    "BandwidthGoblin",
                    17.0,
                    Weight::Semi,
                    pal.ink,
                );
                y += 32.0;
                y += draw::paragraph(&p, l + 4.0, y - 9.0, egui::Align::LEFT, "Free and open source · no account, no tracking", 13.0, Weight::Medium, pal.muted, w - 8.0) + 2.0;
                let credits = "BandwidthGoblin is not original work. It is built on Plexo by Anmol Kapil (MIT), with methods from yt-dlp and FFmpeg, librqbit, Symphonia, the Inter typeface, Google's Noto fonts and many Rust crates.";
                let g = p.layout(
                    credits.to_owned(),
                    crate::font(13.0, Weight::Medium),
                    pal.ink,
                    w - 8.0,
                );
                let gh = g.size().y;
                p.galley(pos2(l + 4.0, y), g, pal.ink);
                y += gh + 14.0;
                let g = p.layout(
                    "Only download what you have the right to download.".to_owned(),
                    crate::font(13.0, Weight::Medium),
                    pal.muted,
                    w - 8.0,
                );
                let gh = g.size().y;
                p.galley(pos2(l + 4.0, y), g, pal.muted);
                y += gh + 8.0;
            }
        }
        y
    }
}

#[cfg(test)]
mod cap_step_tests {
    #[test]
    fn small_caps_step_the_right_way() {
        assert_eq!(super::cap_step(50, true), 100);
        assert_eq!(super::cap_step(50, false), 50);
        assert_eq!(super::cap_step(100, true), 250);
        assert_eq!(super::cap_step(250, false), 100);
        assert_eq!(super::cap_step(750, true), 1024);
    }
}

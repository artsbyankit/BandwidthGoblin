//! A download's details, full screen, sliding in from the right.

use crate::anim::{self, Motion};
use crate::model::{Backend, Host, St};
use crate::pages::{back_button, title};
use crate::ui::{self, PillStyle};
use crate::{draw, fmt, Cx, Weight};
use egui::{pos2, vec2, Align2, Rect, Sense};

/// Returns true to go back.
pub fn frame(
    ui: &mut egui::Ui,
    cx: &mut Cx,
    backend: &mut dyn Backend,
    host: &mut dyn Host,
    id: crate::model::Id,
    live: bool,
) -> bool {
    let pal = cx.pal;
    let area = cx.area;
    let mut back = back_button(ui, &pal, area, cx.motion) && live;
    let Some(it) = cx.items.iter().find(|i| i.id == id).cloned() else {
        // Removed: there is nothing to show, so go back.
        return true;
    };
    title(ui, &pal, area, "Details");

    let body = Rect::from_min_max(pos2(area.left(), area.top() + 56.0), pos2(area.right(), cx.full.bottom()));
    let start_body = ui::mark(ui);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(body);
    // Each time the page opens it starts at the top (not where it was last left).
    let frame = ui.ctx().cumulative_frame_nr();
    let seen = egui::Id::unique(("detail-seen", id));
    let opened = ui.ctx().data_mut(|d| {
        let last: Option<u64> = d.get_temp(seen);
        d.insert_temp(seen, frame);
        last.is_none_or(|last| last + 1 < frame)
    });
    let mut scroll = egui::ScrollArea::vertical().id_salt(("detail", id));
    if opened {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    let out = scroll
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            let nets = cx.nets.clone();
            let rows = it.by_network.iter().filter(|(_, b)| *b > 0).count() as f32;
            // A finished video can go straight to KetChi (the movie app), when it is on the phone.
            let ketchi = it.status == St::Done && crate::model::is_video(&it.name) && host.ketchi_installed();
            let ketchi_h = if ketchi { 54.0 } else { 0.0 };
            // As tall as what was drawn last frame (a first guess before that), plus room above
            // the navigation bar: no empty scrolling past the end.
            let drawn: Option<f32> = ui.ctx().data(|d| d.get_temp(egui::Id::unique(("detail-h", id))));
            let content = drawn.unwrap_or(620.0 + 96.0 + 60.0 + ketchi_h + rows * 40.0);
            let (rect, _) = ui.allocate_exact_size(
                vec2(body.width(), content + 24.0 + (cx.full.bottom() - area.bottom())),
                Sense::hover(),
            );
            let p = ui.painter().clone();
            // Sideways (or any screen this wide): the progress and actions on the left, the
            // details on the right, rather than one very long line of buttons.
            let two_col = rect.width() >= 700.0;
            let (mut l, mut r) = (rect.left() + 20.0, rect.right() - 20.0);
            if two_col {
                r = rect.center().x - 12.0;
            }
            let mut y = rect.top() + 12.0;

            let mut job = egui::text::LayoutJob::simple(
                it.name.clone(),
                crate::font(20.0, Weight::Semi),
                pal.ink,
                r - l,
            );
            job.wrap.max_rows = 3;
            job.wrap.overflow_character = Some('…');
            let g = p.layout_job(job);
            let gh = g.size().y;
            p.galley(pos2(l, y), g, pal.ink);
            y += gh + 12.0;
            let color = it.kind.color(pal.dark);
            let kw = draw::text(
                &p,
                pos2(l, y + 8.0),
                Align2::LEFT_CENTER,
                it.kind.label(),
                13.0,
                Weight::Medium,
                color,
            )
            .width();
            draw::text_ex(
                &p,
                pos2(l + kw, y + 8.0),
                Align2::LEFT_CENTER,
                &format!(" · {}", it.status_word()),
                13.0,
                Weight::Medium,
                if matches!(it.status, St::Failed(_)) {
                    pal.bad
                } else {
                    pal.muted
                },
                0.0,
                r - l - kw,
            );
            y += 30.0;
            // Why it stopped, in full: the reason is what tells people what to do next.
            if let St::Failed(why) = &it.status {
                let mut why = why.trim().to_owned();
                if let Some(c) = why.get(..1) {
                    why.replace_range(..1, &c.to_uppercase());
                }
                y += draw::paragraph(&p, l, y - 6.0, egui::Align::Min, &why, 13.0, Weight::Medium, pal.bad, r - l) + 6.0;
            }

            // Given only some networks when it was added: which, and a way to let it use all
            // (one tied to a network that is gone would otherwise wait for good).
            if let Some(only) = it.networks.as_ref().filter(|n| !n.is_empty() && it.status != St::Done) {
                let names: Vec<String> = only
                    .iter()
                    .filter(|id| id.as_str() != crate::model::NO_NETWORK)
                    .map(|id| cx.nets.iter().find(|n| &n.id == id).map_or_else(|| id.clone(), |n| n.name.clone()))
                    .collect();
                let what = if names.is_empty() { "No network for it yet".to_owned() } else { format!("Only on {}", names.join(", ")) };
                let button_w = 150.0_f32.min((r - l) * 0.5);
                draw::text_ex(
                    &p,
                    pos2(l, y + 18.0),
                    Align2::LEFT_CENTER,
                    &what,
                    13.0,
                    Weight::Medium,
                    pal.muted,
                    0.0,
                    r - l - button_w - 12.0,
                );
                let b = Rect::from_min_max(pos2(r - button_w, y), pos2(r, y + 36.0));
                if ui::pill(ui, &pal, b, "Use every network", 13.0, PillStyle::Ghost, true, "detail-every", cx.motion).clicked() && live {
                    backend.use_every_network(it.id);
                }
                y += 48.0;
            }

            let fraction = anim::motion(
                ui.ctx(),
                ("bar", it.id),
                it.fraction(),
                Motion::Effects,
                cx.motion,
            );
            draw::text(
                &p,
                pos2(l - 2.0, y + 32.0),
                Align2::LEFT_CENTER,
                &crate::fmt::percent(fraction),
                56.0,
                Weight::Light,
                pal.ink,
            );
            y += 72.0;
            let bar = Rect::from_min_size(pos2(l, y), vec2(r - l, 6.0));
            p.rect_filled(bar, 3.0, pal.track);
            if fraction > 0.0 {
                p.rect_filled(
                    Rect::from_min_size(bar.min, vec2((bar.width() * fraction).max(6.0), 6.0)),
                    3.0,
                    color,
                );
            }
            y += 22.0;
            let mut line = match it.total {
                Some(t) => fmt::of(it.done, t),
                None => fmt::size(it.done),
            };
            if it.status == St::Downloading {
                // Speed only where there is room for it beside the time left.
                let eta = it
                    .eta
                    .filter(|_| !it.waiting && !it.unanswered)
                    .map(|e| format!(" · {}", fmt::left(e)))
                    .unwrap_or_default();
                let with_speed = format!("{line} · {}{eta}", fmt::speed(it.speed));
                line = if draw::measure(&p, &with_speed, 13.0, Weight::Medium, 0.0).x <= r - l {
                    with_speed
                } else {
                    format!("{line}{eta}")
                };
            }
            draw::text(
                &p,
                pos2(l, y),
                Align2::LEFT_CENTER,
                &line,
                13.0,
                Weight::Medium,
                pal.muted,
            );
            y += 26.0;

            // What it needs most, then the quieter things.
            let (main, act): (&str, u8) = match &it.status {
                St::Downloading | St::Starting => ("Pause", 0),
                St::Paused => ("Resume", 1),
                // Waiting for a free slot: the engine starts it by itself.
                St::Queued => ("Pause", 0),
                St::Failed(_) => ("Try again", 1),
                St::Done => ("Open", 2),
            };
            let main_rect = Rect::from_min_max(pos2(l, y), pos2(r, y + 52.0));
            if ui::pill(
                ui,
                &pal,
                main_rect,
                main,
                16.0,
                PillStyle::Main,
                true,
                "detail-main",
                cx.motion,
            )
            .clicked()
                && live
            {
                match act {
                    0 => backend.pause(it.id),
                    1 => backend.resume(it.id),
                    _ => host.open(&it),
                }
            }
            y += 62.0;
            if ketchi {
                let b = Rect::from_min_max(pos2(l, y), pos2(r, y + 44.0));
                if ui::pill(ui, &pal, b, "Watch in KetChi", 14.0, PillStyle::Ghost, true, "detail-ketchi", cx.motion).clicked() && live {
                    host.watch_in_ketchi(&it);
                }
                y += ketchi_h;
            }
            let third = (r - l - 16.0) / 3.0;
            let labels = if third < 104.0 {
                ["Share", "Copy", "Folder"]
            } else {
                ["Share", "Copy link", "Show in folder"]
            };
            for (i, label) in labels.iter().enumerate() {
                // There is a folder to show once there is a file in it.
                let enabled = i != 2 || it.status == St::Done;
                let b =
                    Rect::from_min_size(pos2(l + i as f32 * (third + 8.0), y), vec2(third, 44.0));
                if ui::pill(
                    ui,
                    &pal,
                    b,
                    label,
                    13.0,
                    PillStyle::Ghost,
                    enabled,
                    ("detail-small", i),
                    cx.motion,
                )
                .clicked()
                    && live
                    && enabled
                {
                    match i {
                        // A saved file is shared as the file (its full path); otherwise the link.
                        0 => host.share_item(&it),
                        1 => host.write_clipboard(&it.url),
                        _ => host.show_in_folder(&it),
                    }
                }
            }
            y += 64.0;
            // Where the left column ends; the details start again at the top on the right.
            let left_end = y - rect.top();
            if two_col {
                l = rect.center().x + 12.0;
                r = rect.right() - 20.0;
                y = rect.top() + 12.0 + 40.0;
            }

            // Share of this download: a quiet footnote per network, good to know, not important.
            if rows > 0.0 {
                draw::text(
                    &p,
                    pos2(l, y),
                    Align2::LEFT_CENTER,
                    "Share of this download",
                    12.0,
                    Weight::Medium,
                    pal.muted,
                );
                y += 18.0;
                let sum: u64 = it.by_network.iter().map(|(_, b)| *b).sum::<u64>().max(1);
                for (net, bytes) in it.by_network.iter().filter(|(_, b)| *b > 0) {
                    let (name, c) = nets
                        .iter()
                        .find(|n| &n.id == net)
                        .map_or((net.clone(), pal.muted), |n| {
                            (n.name.clone(), n.kind.color())
                        });
                    let share = *bytes as f32 / sum as f32;
                    draw::text(
                        &p,
                        pos2(l, y + 8.0),
                        Align2::LEFT_CENTER,
                        &name,
                        12.0,
                        Weight::Medium,
                        pal.muted,
                    );
                    draw::text(
                        &p,
                        pos2(r, y + 8.0),
                        Align2::RIGHT_CENTER,
                        &format!("{:.0}% · {}", share * 100.0, fmt::size(*bytes)),
                        12.0,
                        Weight::Medium,
                        pal.muted,
                    );
                    let b = Rect::from_min_size(pos2(l, y + 20.0), vec2(r - l, 4.0));
                    p.rect_filled(b, 2.0, pal.track);
                    p.rect_filled(
                        Rect::from_min_size(b.min, vec2(b.width() * share, 4.0)),
                        2.0,
                        c.gamma_multiply(0.7),
                    );
                    y += 40.0;
                }
                y += 6.0;
            }

            // No file yet (not started, or failed at once): where it will go.
            // Where the file is now: a picked folder it was moved to, else where it was saved.
            let folder = host.moved_to(it.id).unwrap_or_else(|| fmt::folder(if it.folder.trim().is_empty() { backend.folder() } else { it.folder.clone() }.as_str()));
            for (label, value) in [("Save to", folder.as_str()), ("Link", it.url.as_str())] {
                p.line_segment([pos2(l, y), pos2(r, y)], egui::Stroke::new(1.0, pal.line));
                draw::text(
                    &p,
                    pos2(l, y + 20.0),
                    Align2::LEFT_CENTER,
                    label,
                    12.0,
                    Weight::Medium,
                    pal.muted,
                );
                draw::text_ex(
                    &p,
                    pos2(l, y + 40.0),
                    Align2::LEFT_CENTER,
                    value,
                    14.0,
                    Weight::Medium,
                    pal.ink,
                    0.0,
                    r - l,
                );
                y += 60.0;
            }
            y += 8.0;

            // Remove from list, and Hold to cancel (a tap only says to hold).
            let half = (r - l - 10.0) / 2.0;
            let remove = Rect::from_min_size(pos2(l, y), vec2(half, 48.0));
            let end = (remove.bottom() - rect.top()).max(left_end);
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(("detail-h", id)), end));
            if ui::pill(
                ui,
                &pal,
                remove,
                "Remove from list",
                14.0,
                PillStyle::Outline,
                true,
                "detail-remove",
                cx.motion,
            )
            .clicked()
                && live
            {
                // A saved file stays; an unfinished one's partial file goes with it (it is of no
                // use on its own and can take the whole file's size).
                backend.remove(it.id, it.status != St::Done);
                back = true;
            }
            if it.status != St::Done {
                let cancel = Rect::from_min_size(pos2(l + half + 10.0, y), vec2(half, 48.0));
                let resp = ui::pill(
                    ui,
                    &pal,
                    cancel,
                    if cx.quick_cancel {
                        "Cancel"
                    } else {
                        "Hold to cancel"
                    },
                    14.0,
                    PillStyle::Danger,
                    true,
                    "detail-cancel",
                    cx.motion,
                );
                // Where Cancel is, for the headless test that holds it.
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("detail-cancel-rect"), cancel));
                if cx.quick_cancel && resp.clicked() && live {
                    backend.remove(it.id, true);
                    back = true;
                }
                // Only a finger kept still on the button counts: one that has moved off it, or is
                // scrolling the page, is not holding. Read before data_mut: egui guards input and
                // data with one lock, so asking for input inside data_mut waits on itself for ever.
                // (Not is_decidedly_dragging: egui counts any press longer than a click as a drag,
                // which is exactly what a hold is. A finger that moved more than 12 points is.)
                // The finger itself, not the response: egui stops calling a press "on" a button
                // once it outlasts a click (0.8 s), just before the hold is done.
                let hit = resp.rect;
                let (down, still) = ui.input(|i| {
                    let p = &i.pointer;
                    let started_here = p.press_origin().is_some_and(|o| hit.contains(o));
                    let here = p.interact_pos().is_some_and(|q| hit.contains(q));
                    let moved = p.press_origin().zip(p.interact_pos()).is_some_and(|(a, b)| a.distance(b) > 12.0);
                    (p.primary_down() && started_here, here && !moved)
                });
                let held = ui.ctx().data_mut(|d| {
                    let t =
                        d.get_temp_mut_or_default::<f32>(egui::Id::unique(("hold-cancel", it.id)));
                    *t = if down && still {
                        *t + cx.dt
                    } else {
                        0.0
                    };
                    *t
                });
                if held > 0.0 && !cx.quick_cancel {
                    let k = (held / 0.9).min(1.0);
                    let fill =
                        Rect::from_min_size(cancel.min, vec2(cancel.width() * k, cancel.height()));
                    p.with_clip_rect(fill)
                        .rect_filled(cancel, 24.0, pal.bad.gamma_multiply(0.18));
                    cx.busy = true;
                    if k >= 1.0 && live {
                        backend.remove(it.id, true);
                        back = true;
                    }
                }
                if resp.clicked() && !cx.quick_cancel {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::unique(("hold-hint", it.id)), cx.now)
                    });
                }
                let hint = ui
                    .ctx()
                    .data(|d| d.get_temp::<f64>(egui::Id::unique(("hold-hint", it.id))));
                if let Some(at) = hint.filter(|at| cx.now - at < 2.0) {
                    let a = (1.0 - ((cx.now - at - 1.5) / 0.5).clamp(0.0, 1.0)) as f32;
                    draw::text(
                        &p,
                        pos2(cancel.center().x, cancel.bottom() + 16.0),
                        Align2::CENTER_CENTER,
                        "Keep holding to cancel",
                        12.0,
                        Weight::Medium,
                        pal.muted.gamma_multiply(a),
                    );
                    cx.busy = true;
                }
            }
        });
    // A 96-point progressive blur at the foot, over what scrolls, easing off at the end.
    let left =
        (out.content_size.y - out.inner_rect.height() - out.state.clamped_offset().y).max(0.0);
    let strength = (left / 140.0).clamp(0.0, 1.0);
    if strength > 0.01 {
        let foot = Rect::from_min_max(pos2(body.left(), body.bottom() - 96.0), body.max);
        ui::progressive(ui, start_body, foot, pal.bg, 10.0, true, strength);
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
    back
}

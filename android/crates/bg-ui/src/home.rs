//! The Downloads screen in the compact phone layout: a sharp header and tabs the list scrolls
//! under, the status card at the top of the list, the download cards, the empty state, the
//! floating New download pill, and the soft blur at both scroll edges.

use crate::anim::{self, Motion, Roll};
use crate::chart::Chart;
use crate::draw::{self, Icon};
use crate::model::{Backend, Id, Item, NetInfo, St};
use crate::threads::{self, Threads};
use crate::ui::{self, PillStyle};
use crate::{fmt, Cx, Page, Weight};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind, TextureHandle};
use std::collections::{HashMap, HashSet};

/// What the screen asks the app to do.
pub enum Ask {
    None,
    NewDownload,
    Open(Page),
    ToggleTheme,
}

const SIDE: f32 = 16.0;
const HEADER: f32 = 56.0;
const TABS: f32 = 46.0;
/// The bottom blur's height, and the room under the last card so it can scroll clear of it.
const BLUR_BOTTOM: f32 = 120.0;
const CARD_H: f32 = 112.0;
const GAP: f32 = 12.0;

#[derive(Default)]
pub struct Home {
    pub tab: usize,
    chart: Chart,
    threads: HashMap<String, Threads>,
    speed_roll: Roll,
    seen: HashSet<Id>,
    /// Finished downloads taken off the list, collapsing away: the item and when it started.
    leaving: Vec<(Item, f64)>,
    /// Which column each card was last drawn in, so a leaving card folds away in place.
    columns_of: std::collections::HashMap<u64, usize>,
    offset: f32,
    /// Room kept on the right for the details pane (sideways tablets).
    pub reserve_right: f32,
}

/// Which of the three layouts a width gets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// Phones, under 600 points.
    Compact,
    /// Tablets upright, 600 to 840.
    Medium,
    /// Tablets sideways, over 840: the side panel, the list, details beside it.
    Expanded,
}

/// By width, and by height too: a short landscape phone (or a half-open foldable lying flat)
/// has no room for the side panel's stacked status, so it gets the upright tablet layout.
pub fn layout(size: egui::Vec2) -> Layout {
    let width = size.x;
    // (`size.y` is the height the system bars leave: the side panel's status needs 600.)
    if width > 840.0 && size.y >= 600.0 {
        Layout::Expanded
    } else if width >= 600.0 {
        Layout::Medium
    } else {
        Layout::Compact
    }
}

/// The sideways tablet's side panel width.
pub const PANEL: f32 = 340.0;

fn tab_has(tab: usize, it: &Item) -> bool {
    match tab {
        // Active: still to finish. A failed one needs a look; it shows under All, not here.
        1 => !matches!(it.status, St::Done | St::Failed(_)),
        2 => it.status == St::Done,
        _ => true,
    }
}

impl Home {
    pub fn frame(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        icon: Option<&TextureHandle>,
        alpha: f32,
        live: bool,
    ) -> Ask {
        let mut ask = Ask::None;
        let pal = cx.pal;
        let start_all = ui::mark(ui);
        let lay = layout(vec2(cx.full.width(), cx.area.height()));
        // On a sideways tablet the list keeps to the right of the side panel (and left of the
        // details pane); everything below is laid out inside that region.
        let panel = (lay == Layout::Expanded).then(|| {
            Rect::from_min_max(
                pos2(cx.area.left(), cx.full.top()),
                pos2(cx.area.left() + PANEL, cx.full.bottom()),
            )
        });
        // Side bars and cutouts (cx.area) are kept clear left and right; top and bottom run
        // under the system bars and are padded inside.
        let left_edge = panel.map_or(cx.area.left(), |p| p.right());
        let full = Rect::from_min_max(
            pos2(left_edge, cx.full.top()),
            pos2(cx.area.right() - self.reserve_right, cx.full.bottom()),
        );
        let area = Rect::from_min_max(
            pos2(full.left(), cx.area.top()),
            pos2(full.right(), cx.area.bottom()),
        );
        let header_bottom = area.top() + HEADER + TABS + 10.0;
        let columns = if lay == Layout::Compact || full.width() < 640.0 {
            1
        } else {
            2
        };

        // The status card follows the first download that is moving (else the first paused).
        let subject = cx
            .items
            .iter()
            .find(|i| i.status.active())
            .or_else(|| {
                cx.items
                    .iter()
                    .find(|i| matches!(i.status, St::Paused | St::Queued))
            })
            .cloned();
        let any_active = cx.items.iter().any(|i| i.status.active());
        self.chart
            .record(cx.now, if any_active { cx.speed } else { 0.0 });

        // The list, which scrolls under the header and the gesture bar.
        let list_rect = Rect::from_min_max(pos2(full.left(), area.top()), full.max);
        let start_list = ui::mark(ui);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(list_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        // Cards on their way out are drawn as leaving cards only, never twice.
        let shown: Vec<Item> = cx
            .items
            .iter()
            .filter(|i| tab_has(self.tab, i) && !self.leaving.iter().any(|(l, _)| l.id == i.id))
            .cloned()
            .collect();
        let out = egui::ScrollArea::vertical()
            .id_salt("downloads-list")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                let w = list_rect.width();
                ui.allocate_exact_size(vec2(w, header_bottom - area.top() + 4.0), Sense::hover());
                if let Some(s) = subject.as_ref().filter(|_| lay != Layout::Expanded) {
                    let band = lay == Layout::Medium;
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(w, if band { 300.0 } else { 490.0 }),
                        Sense::hover(),
                    );
                    let card = Rect::from_min_max(
                        pos2(rect.left() + SIDE, rect.top()),
                        pos2(rect.right() - SIDE, rect.bottom()),
                    );
                    if let Some(a) = self.status_card(ui, cx, backend, card, s, live, band) {
                        ask = a;
                    }
                    ui.allocate_exact_size(vec2(w, GAP), Sense::hover());
                }
                // One column on phones, two on tablets.
                let col_w = (w - SIDE * 2.0 - GAP * (columns as f32 - 1.0)) / columns as f32;
                let mut row = Rect::NOTHING;
                // Cards taken off the list fold away; in one column, each in its own place.
                let now = cx.now;
                self.leaving.retain(|(_, t)| now - t < 0.32);
                let mut leaving = self.leaving.clone();
                leaving.sort_by(|a, b| a.0.id.cmp(&b.0.id));
                for (i, it) in shown.iter().enumerate() {
                    while columns == 1 && leaving.last().is_some_and(|(l, _)| l.id > it.id) {
                        let (l, t) = leaving.pop().unwrap_or_else(|| unreachable!());
                        self.leaving_card(ui, cx, w, col_w, columns, &l, t);
                    }
                    let fresh = self.seen.insert(it.id);
                    if fresh && cx.now > 0.0 && alpha >= 1.0 {
                        anim::spring_set(ui.ctx(), ("rise", it.id), 0.0);
                    }
                    let rise =
                        anim::motion(ui.ctx(), ("rise", it.id), 1.0, Motion::Spatial, cx.motion);
                    if i % columns == 0 {
                        row = ui
                            .allocate_exact_size(vec2(w, CARD_H + GAP), Sense::hover())
                            .0;
                    }
                    let card = Rect::from_min_size(
                        pos2(
                            row.left() + SIDE + (i % columns) as f32 * (col_w + GAP),
                            row.top(),
                        ),
                        vec2(col_w, CARD_H),
                    );
                    self.columns_of.insert(it.id, i % columns);
                    let start = ui::mark(ui);
                    if self.item_card(ui, cx, card, it) && live {
                        ask = Ask::Open(Page::Detail(it.id));
                    }
                    if rise < 1.0 {
                        ui::transform_since(
                            ui,
                            start,
                            egui::emath::TSTransform::from_translation(vec2(
                                0.0,
                                16.0 * (1.0 - rise),
                            )),
                        );
                        ui::fade_since(ui, start, rise.clamp(0.0, 1.0));
                    }
                }
                // The rest of the cards taken off the list (all of them with two columns).
                for (it, t) in leaving.into_iter().rev() {
                    self.leaving_card(ui, cx, w, col_w, columns, &it, t);
                }
                let leaving_ids: Vec<u64> = self.leaving.iter().map(|(l, _)| l.id).collect();
                self.columns_of.retain(|id, _| leaving_ids.contains(id) || cx.items.iter().any(|i| i.id == *id));
                if subject.is_none() && shown.is_empty() && self.leaving.is_empty() {
                    // The screen's own height (a sideways phone is short): the empty state fits
                    // in it, rather than running under the bottom edge.
                    let room = (area.bottom() - header_bottom - 40.0).max(260.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(w, room), Sense::hover());
                    if self.empty(ui, cx, rect, icon) && live {
                        ask = Ask::NewDownload;
                    }
                }
                ui.allocate_exact_size(
                    vec2(w, BLUR_BOTTOM + (full.bottom() - area.bottom())),
                    Sense::hover(),
                );
            });
        self.offset = out.state.clamped_offset().y;

        // The top edge: once something has scrolled under the header, a progressive blur
        // (10 px at the very top, nothing 32 points below the tabs) and a fade to the page colour.
        let under = anim::motion(
            ui.ctx(),
            "top-blur",
            (self.offset > 1.0) as u8 as f32,
            Motion::Effects,
            cx.motion,
        );
        // Cards scrolled under the header can't be tapped through it (the header's own
        // buttons are added after this, on top).
        ui.interact(
            Rect::from_min_max(list_rect.min, pos2(list_rect.right(), header_bottom)),
            egui::Id::unique("header-shield"),
            Sense::click(),
        );
        if under > 0.01 {
            let top_area = Rect::from_min_max(full.min, pos2(full.right(), header_bottom + 32.0));
            ui::progressive(ui, start_list, top_area, pal.bg, 10.0, false, under);
            let y = |k: f32| top_area.top() + top_area.height() * k;
            ui::fade_stops(
                ui.painter(),
                full.left(),
                full.right(),
                &[
                    (y(0.0), 0.95 * under),
                    (y(0.55), 0.85 * under),
                    (y(0.8), 0.35 * under),
                    (y(1.0), 0.0),
                ],
                pal.bg,
            );
        }
        // The bottom edge: on until the end of the list, then it eases off over the last 140
        // points of scrolling so it never pops away.
        let left = (out.content_size.y - out.inner_rect.height() - self.offset).max(0.0);
        let strength = (left / 140.0).clamp(0.0, 1.0);
        let bottom_area =
            Rect::from_min_max(pos2(full.left(), full.bottom() - BLUR_BOTTOM), full.max);
        if strength > 0.01 {
            ui::progressive(ui, start_list, bottom_area, pal.bg, 10.0, true, strength);
            let y = |k: f32| bottom_area.top() + bottom_area.height() * k;
            ui::fade_stops(
                ui.painter(),
                full.left(),
                full.right(),
                &[
                    (y(0.0), 0.0),
                    (y(0.35), 0.2 * strength),
                    (y(0.7), 0.6 * strength),
                    (y(1.0), 0.92 * strength),
                ],
                pal.bg,
            );
        }

        // The header and tabs: always sharp.
        let p = ui.painter().clone();
        let hy = area.top() + HEADER / 2.0;
        let title_shift = if lay == Layout::Medium && icon.is_some() { 32.0 } else { 0.0 };
        // The app's mark leads the header, except beside the side panel (which carries it).
        if lay != Layout::Expanded {
            if let Some(icon) = icon {
                ui::logo(ui, cx, Rect::from_center_size(pos2(area.left() + SIDE + 12.0, hy), vec2(22.0, 22.0)), icon, pal.ink, "header");
            }
        }
        if lay == Layout::Compact {
            // On the narrowest screens (folded foldables) the icon stands alone; large text
            // (which narrows the screen in points) keeps the name, a little smaller.
            if area.width() >= 290.0 {
                draw::text(
                    &p,
                    pos2(area.left() + SIDE + 32.0, hy),
                    Align2::LEFT_CENTER,
                    "BandwidthGoblin",
                    if area.width() >= 340.0 { 15.0 } else { 13.5 },
                    Weight::Semi,
                    pal.ink,
                );
            }
        } else {
            draw::text(
                &p,
                pos2(area.left() + SIDE + 4.0 + title_shift, hy),
                Align2::LEFT_CENTER,
                "Downloads",
                22.0,
                Weight::Semi,
                pal.ink,
            );
        }
        let right = area.right() - SIDE - 22.0 + 6.0;
        if lay != Layout::Compact {
            // Tablets: New download sits in the header instead of floating.
            // Where the list is narrow (beside details) it shrinks to a round + button.
            let label = "New download";
            let title_w = draw::measure(&p, "Downloads", 22.0, Weight::Semi, 0.0).x;
            let wide = draw::measure(&p, label, 14.0, Weight::Medium, 0.0).x + 56.0;
            let room = right - 88.0 - 22.0 - 10.0 - (area.left() + SIDE + 4.0 + title_shift + title_w + 16.0);
            let w = if room >= wide { wide } else { 40.0 };
            let b = Rect::from_min_size(
                pos2(right - 88.0 - 22.0 - 10.0 - w, hy - 20.0),
                vec2(w, 40.0),
            );
            let response = ui.interact(b, ui.make_persistent_id("header-new"), Sense::click());
            let start = ui::mark(ui);
            p.rect_filled(b, 20.0, pal.button);
            if w > 40.0 {
                draw::icon(
                    &p,
                    pos2(b.left() + 22.0, hy),
                    16.0,
                    pal.button_ink,
                    2.0,
                    Icon::Plus,
                );
                draw::text(
                    &p,
                    pos2(b.left() + 36.0, hy),
                    Align2::LEFT_CENTER,
                    label,
                    14.0,
                    Weight::Medium,
                    pal.button_ink,
                );
            } else {
                draw::icon(&p, b.center(), 16.0, pal.button_ink, 2.0, Icon::Plus);
            }
            ui::shrink_since(ui, start, b.center(), ui::press(ui, &response, cx.motion));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            if response.clicked() && live {
                ask = Ask::NewDownload;
            }
        }
        if ui::icon_button(ui, &pal, pos2(right, hy), Icon::Gear, "Settings", cx.motion).clicked()
            && live
        {
            ask = Ask::Open(Page::Settings);
        }
        let theme_icon = if pal.dark { Icon::Sun } else { Icon::Moon };
        // Sun and moon pop as they swap.
        let theme_start = ui::mark(ui);
        let theme_tap = ui::icon_button(
            ui,
            &pal,
            pos2(right - 44.0, hy),
            theme_icon,
            "Light or dark",
            cx.motion,
        )
        .clicked();
        ui::pop_since(
            ui,
            theme_start,
            pos2(right - 44.0, hy),
            anim::motion(ui.ctx(), "theme-pop", 1.0, Motion::Spatial, cx.motion),
        );
        if theme_tap && live && cx.motion {
            anim::spring_set(ui.ctx(), "theme-pop", 0.6);
        }
        if theme_tap && live {
            ask = Ask::ToggleTheme;
        }
        if ui::icon_button(
            ui,
            &pal,
            pos2(right - 88.0, hy),
            Icon::Wifi,
            "Networks",
            cx.motion,
        )
        .clicked()
            && live
        {
            ask = Ask::Open(Page::Networks);
        }

        let counts = [
            cx.items.len(),
            cx.items.iter().filter(|i| !matches!(i.status, St::Done | St::Failed(_))).count(),
            cx.items.iter().filter(|i| i.status == St::Done).count(),
        ];
        // The counts go on the narrowest screens, so the tabs leave room for Clear.
        let narrow = area.width() < 330.0;
        let label = |n: usize| (n > 0 && !narrow).then(|| n.to_string());
        let options = [
            ("All", label(counts[0])),
            ("Active", label(counts[1])),
            ("Done", label(counts[2])),
        ];
        let tab_size = if area.width() < 360.0 { 12.0 } else { 14.0 };
        let (picked, seg) = ui::segmented(
            ui,
            &pal,
            pos2(area.left() + SIDE, area.top() + HEADER),
            &options,
            self.tab,
            tab_size,
            "tabs",
            cx.motion,
        );
        if let Some(t) = picked {
            if live {
                self.tab = t;
            }
        }
        // Clear finished: only when something has finished, and not on the Active tab.
        let clear_on = counts[2] > 0 && self.tab != 1;
        let shown_clear = anim::motion(
            ui.ctx(),
            "clear-shown",
            clear_on as u8 as f32,
            Motion::Effects,
            cx.motion,
        );
        if shown_clear > 0.01 {
            let room = area.right() - SIDE - seg.right() - 8.0;
            let text = if room >= 120.0 {
                "Clear finished"
            } else {
                "Clear"
            };
            let w =
                (draw::measure(&p, text, 13.0, Weight::Medium, 0.0).x + 26.0).min(room.max(44.0));
            let rect = Rect::from_min_size(
                pos2(area.right() - SIDE - w, seg.center().y - 18.0),
                vec2(w, 36.0),
            );
            let start = ui::mark(ui);
            let r = ui::pill(
                ui,
                &pal,
                rect,
                text,
                13.0,
                PillStyle::Ghost,
                clear_on,
                "clear-finished",
                cx.motion,
            );
            let focus = anim::motion(
                ui.ctx(),
                "clear-focus",
                r.is_pointer_button_down_on() as u8 as f32,
                Motion::Effects,
                cx.motion,
            );
            ui::soften_since(ui, start, 1.2, 1.0 - focus);
            ui::fade_since(ui, start, shown_clear);
            if r.clicked() && live && clear_on {
                let done: Vec<&Item> = cx
                    .items
                    .iter()
                    .filter(|i| i.status == St::Done && tab_has(self.tab, i))
                    .collect();
                for it in &done {
                    self.leaving.push(((*it).clone(), cx.now));
                }
                backend.remove_all(&done.iter().map(|i| i.id).collect::<Vec<_>>(), false);
            }
        }

        if lay == Layout::Compact {
            // The floating New download pill, over the blur, never under it.
            let label = "New download";
            let w = draw::measure(&p, label, 15.0, Weight::Medium, 0.0).x + 66.0;
            let fab = Rect::from_min_size(
                pos2(area.right() - SIDE - w, area.bottom() - 16.0 - 52.0),
                vec2(w, 52.0),
            );
            let response = ui.interact(fab, ui.make_persistent_id("fab"), Sense::click());
            let start = ui::mark(ui);
            p.rect_filled(fab, 26.0, pal.button);
            draw::icon(
                &p,
                pos2(fab.left() + 28.0, fab.center().y),
                18.0,
                pal.button_ink,
                2.0,
                Icon::Plus,
            );
            draw::text(
                &p,
                pos2(fab.left() + 44.0, fab.center().y),
                Align2::LEFT_CENTER,
                label,
                15.0,
                Weight::Medium,
                pal.button_ink,
            );
            ui::shrink_since(ui, start, fab.center(), ui::press(ui, &response, cx.motion));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            if response.clicked() && live {
                ask = Ask::NewDownload;
            }
        }

        // Sideways tablets: the side panel, with the status stacked as on a phone.
        if let Some(panel) = panel {
            if let Some(a) = self.side_panel(ui, cx, backend, panel, subject.as_ref(), icon, live) {
                ask = a;
            }
        }

        ui::fade_since(ui, start_all, alpha);
        // The beads and the chart move only with motion on; the engine's waker brings new
        // numbers anyway, so a stalled download doesn't keep the screen redrawing.
        if any_active && cx.motion {
            cx.busy = true;
        }
        ask
    }

    /// The status card: name and state, each network as a column whose threads flow down into
    /// the speed, the % line, the chart, Average and Peak, and Pause all.
    /// `band`: the upright tablet's wide card (title line across the top with type · state on
    /// its right, the live column on the left, chart and Pause all on the right). Otherwise
    /// the phone's one centred column (also the sideways tablet's side panel).
    fn status_card(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        card: Rect,
        s: &Item,
        live: bool,
        band: bool,
    ) -> Option<Ask> {
        let pal = cx.pal;
        let p = ui.painter().clone();
        let mut ask = None;
        p.rect(
            card,
            14.0,
            pal.panel,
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
        // The title uses the card's whole width, centred at 15 px, on up to two lines; the
        // rest sits 16 points lower to leave room for the second line.
        let (x, y0) = if band {
            (card.left() + card.width() * 0.25, card.top() - 6.0)
        } else {
            (card.center().x, card.top() + 16.0)
        };
        if !band {
            let mut job = egui::text::LayoutJob::simple(
                s.name.clone(),
                crate::font(15.0, Weight::Semi),
                pal.ink,
                card.width() - 40.0,
            );
            job.wrap.max_rows = 2;
            job.wrap.overflow_character = Some('…');
            job.halign = egui::Align::Center;
            let title = p.layout_job(job);
            let title_h = title.size().y;
            p.galley(
                pos2(card.center().x, card.top() + 36.0 - title_h / 2.0),
                title,
                pal.ink,
            );
        }
        let paused = !cx.items.iter().any(|i| i.status.active());
        let calm = anim::motion(
            ui.ctx(),
            "card-paused",
            paused as u8 as f32,
            Motion::Effects,
            cx.motion,
        );

        let kind = s.kind.label();
        // (The long "Nobody is sharing… Still looking." doesn't fit the card's line.)
        let state = if s.unanswered && s.status.active() && !s.waiting { "Nobody is sharing this right now" } else { s.status_word() };
        let more = cx
            .items
            .iter()
            .filter(|i| i.status.active())
            .count()
            .saturating_sub(1);
        let rest = if more > 0 {
            format!(" · {state} · {more} more")
        } else {
            format!(" · {state}")
        };
        let (kw, rw) = (
            draw::measure(&p, kind, 13.0, Weight::Medium, 0.0).x,
            draw::measure(&p, &rest, 13.0, Weight::Medium, 0.0).x,
        );
        let (lx, ly) = if band {
            (card.right() - 20.0 - kw - rw, card.top() + 30.0)
        } else {
            (x - (kw + rw) / 2.0, y0 + 50.0)
        };
        if band {
            // The title spans the card's width on its own line, type · state on its right.
            draw::text_ex(
                &p,
                pos2(card.left() + 20.0, ly),
                Align2::LEFT_CENTER,
                &s.name,
                16.0,
                Weight::Semi,
                pal.ink,
                0.0,
                lx - card.left() - 36.0,
            );
        }
        draw::text(
            &p,
            pos2(lx, ly),
            Align2::LEFT_CENTER,
            kind,
            13.0,
            Weight::Medium,
            s.kind.color(pal.dark),
        );
        draw::text(
            &p,
            pos2(lx + kw, ly),
            Align2::LEFT_CENTER,
            &rest,
            13.0,
            Weight::Medium,
            pal.muted,
        );

        // Each available network as a column; tap one to turn it off or on.
        let nets: Vec<NetInfo> = cx.nets.clone();
        let col_w = if band {
            (card.width() * 0.5 - 24.0) / nets.len().max(1) as f32
        } else {
            // Columns share the card: four networks on a small phone still fit.
            (card.width() - 24.0) / nets.len().max(1) as f32
        }
        .min(104.0);
        let join = pos2(x, y0 + 186.0);
        let mut reach: f32 = 0.0;
        for (i, n) in nets.iter().enumerate() {
            let cx_ = x + (i as f32 - (nets.len() as f32 - 1.0) / 2.0) * col_w;
            let col = Rect::from_center_size(pos2(cx_, y0 + 104.0), vec2(col_w - 8.0, 64.0));
            let response = ui.interact(
                col,
                ui.make_persistent_id(("net-col", &n.id)),
                Sense::click(),
            );
            let on = anim::motion(
                ui.ctx(),
                ("net-on", &n.id),
                n.selected as u8 as f32,
                Motion::Effects,
                cx.motion,
            );
            let start = ui::mark(ui);
            let color = anim::mix(pal.muted, n.kind.color(), on);
            let ic = pos2(cx_, y0 + 84.0);
            let icon_start = ui::mark(ui);
            draw::icon(&p, ic, 20.0, color, 1.8, n.glyph());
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
            // The icon pops when the network is turned off or on.
            let pop = anim::motion(
                ui.ctx(),
                ("net-pop", &n.id),
                1.0,
                Motion::Spatial,
                cx.motion,
            );
            ui::pop_since(ui, icon_start, ic, pop);
            let speed = if n.selected {
                fmt::speed(n.speed)
            } else {
                "Off".to_owned()
            };
            draw::text(
                &p,
                pos2(cx_, y0 + 108.0),
                Align2::CENTER_CENTER,
                &speed,
                13.0,
                Weight::Medium,
                pal.ink,
            );
            draw::text_ex(
                &p,
                pos2(cx_, y0 + 125.0),
                Align2::CENTER_CENTER,
                &n.name,
                11.0,
                Weight::Medium,
                pal.muted,
                0.0,
                col_w - 8.0,
            );
            ui::fade_since(ui, start, 0.45 + 0.55 * on);
            ui::shrink_since(ui, start, col.center(), ui::press(ui, &response, cx.motion));
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, n.selected, &n.name)
            });
            if response.clicked() && live {
                backend.set_network(&n.id, !n.selected);
                cx.toggled.push((n.id.clone(), !n.selected));
                if cx.motion {
                    anim::spring_set(ui.ctx(), ("net-pop", &n.id), 0.72);
                }
            }
            let st = self.threads.entry(n.id.clone()).or_default();
            if !cx.motion {
                st.settle(if n.selected && !paused { n.speed } else { 0.0 });
            } else if st.step(n.speed, n.selected && !paused, cx.now, cx.dt) {
                cx.busy = true;
            }
            reach = reach.max(st.reach());
            threads::threads(
                &p,
                pos2(cx_, y0 + 138.0),
                join,
                n.kind.color(),
                pal.ink,
                st,
                i as u64 * 7919 + 17,
                46.0,
                cx.motion && !paused,
            );
        }
        // The dot they run into (r 2.6, in ink) opens over 0.22 s once a thread has reached it
        // and closes over 0.15 s before the threads leave.
        let goal = (reach >= 0.99) as u8 as f32;
        let dot = ui.ctx().data_mut(|d| {
            let g = d.get_temp_mut_or_default::<f32>(egui::Id::unique("join-dot"));
            *g = if !cx.motion {
                goal
            } else if goal > *g {
                (*g + cx.dt / 0.22).min(1.0)
            } else {
                (*g - cx.dt / 0.15).max(0.0)
            };
            *g
        });
        if dot != goal {
            cx.busy = true;
        }
        if dot > 0.01 {
            p.circle_filled(join, 2.6 * dot, pal.ink);
        }

        // The speed, rolling digit by digit.
        let speed = if paused { 0.0 } else { cx.speed };
        let (num, unit) = fmt::speed_parts(speed);
        self.speed_roll.set(&num, cx.now);
        let t = if cx.motion {
            self.speed_roll.progress(cx.now)
        } else {
            1.0
        };
        if t < 1.0 {
            cx.busy = true;
        }
        let nw = draw::roll_width(&p, &num, 64.0, Weight::Light, -1.0);
        let uw = draw::measure(&p, unit, 18.0, Weight::Medium, 0.0).x;
        let left = x - (nw + 6.0 + uw) / 2.0;
        draw::roll(
            &p,
            &self.speed_roll.from,
            &num,
            t,
            left,
            y0 + 226.0,
            64.0,
            Weight::Light,
            -1.0,
            pal.ink,
        );
        draw::text(
            &p,
            pos2(left + nw + 6.0, y0 + 240.0),
            Align2::LEFT_CENTER,
            unit,
            18.0,
            Weight::Medium,
            pal.muted,
        );

        // "95%  38.6 of 40.5 MB · About 30 s left"
        let pct = crate::fmt::percent(s.fraction());
        let mut detail = match s.total {
            Some(total) => format!("  {}", fmt::of(s.done, total)),
            None => format!("  {}", fmt::size(s.done)),
        };
        // No time left while it waits for a network: nothing is moving, so any figure is wrong.
        if let (Some(eta), false, false, false) = (s.eta, paused, s.waiting, s.unanswered) {
            detail.push_str(&format!(" · {}", fmt::left(eta)));
        }
        let (pw, dw) = (
            draw::measure(&p, &pct, 13.0, Weight::Semi, 0.0).x,
            draw::measure(&p, &detail, 13.0, Weight::Medium, 0.0).x,
        );
        let lx = x - (pw + dw) / 2.0;
        draw::text(
            &p,
            pos2(lx, y0 + 274.0),
            Align2::LEFT_CENTER,
            &pct,
            13.0,
            Weight::Semi,
            pal.ink,
        );
        draw::text(
            &p,
            pos2(lx + pw, y0 + 274.0),
            Align2::LEFT_CENTER,
            &detail,
            13.0,
            Weight::Medium,
            pal.muted,
        );

        // The chart, 8% in from each side; greys while paused.
        let chart = if band {
            Rect::from_min_max(
                pos2(card.center().x + 20.0, card.top() + 70.0),
                pos2(card.right() - 24.0, card.top() + 186.0),
            )
        } else {
            let inset = card.width() * 0.08;
            Rect::from_min_max(
                pos2(card.left() + inset, y0 + 290.0),
                pos2(card.right() - inset, y0 + 378.0),
            )
        };
        let figures_y = chart.bottom() + 16.0;
        let ink = anim::mix(s.kind.color(pal.dark), pal.muted, calm);
        if self
            .chart
            .paint(&p, chart, ink, pal.panel, cx.now, cx.dt, cx.motion)
        {
            cx.busy = true;
        }
        let (avg, peak) = self.chart.summary(cx.now, cx.motion);
        // Only once the chart has something to say: "Average 0 KB/s" beside a moving speed reads wrong.
        if peak > 0.0 {
        draw::text(
            &p,
            pos2(chart.left(), figures_y),
            Align2::LEFT_CENTER,
            &format!("Average {}", fmt::speed(avg)),
            12.0,
            Weight::Medium,
            pal.muted,
        );
        draw::text(
            &p,
            pos2(chart.right(), figures_y),
            Align2::RIGHT_CENTER,
            &format!("Peak {}", fmt::speed(peak)),
            12.0,
            Weight::Medium,
            pal.muted,
        );
        }

        // Pause all / Resume all: a plain button whose words cross-fade.
        let button = if band {
            Rect::from_min_max(
                pos2(chart.left(), card.bottom() - 68.0),
                pos2(chart.right(), card.bottom() - 20.0),
            )
        } else {
            Rect::from_min_max(
                pos2(card.left() + 16.0, y0 + 412.0),
                pos2(card.right() - 16.0, y0 + 460.0),
            )
        };
        let response = ui.interact(button, ui.make_persistent_id("pause-all"), Sense::click());
        let start = ui::mark(ui);
        p.rect_filled(button, 24.0, pal.button);
        draw::text(
            &p,
            button.center(),
            Align2::CENTER_CENTER,
            "Pause all",
            15.0,
            Weight::Medium,
            pal.button_ink.gamma_multiply(1.0 - calm),
        );
        draw::text(
            &p,
            button.center(),
            Align2::CENTER_CENTER,
            "Resume all",
            15.0,
            Weight::Medium,
            pal.button_ink.gamma_multiply(calm),
        );
        ui::shrink_since(
            ui,
            start,
            button.center(),
            ui::press(ui, &response, cx.motion),
        );
        let words = if paused { "Resume all" } else { "Pause all" };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
        if response.clicked() && live {
            if paused {
                backend.resume_all();
            } else {
                backend.pause_all();
            }
        }
        if ui
            .interact(
                Rect::from_min_max(
                    card.min,
                    pos2(
                        card.right(),
                        if band { card.top() + 50.0 } else { y0 + 60.0 },
                    ),
                ),
                ui.make_persistent_id("card-title"),
                Sense::click(),
            )
            .clicked()
            && live
        {
            ask = Some(Ask::Open(Page::Detail(s.id)));
        }
        ask
    }

    /// The sideways tablet's 340-point side panel: icon and name, the status as on a phone,
    /// and a footer with About and credits and how many networks are in use.
    #[allow(clippy::too_many_arguments)]
    fn side_panel(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        backend: &mut dyn Backend,
        panel: Rect,
        subject: Option<&Item>,
        icon: Option<&TextureHandle>,
        live: bool,
    ) -> Option<Ask> {
        let pal = cx.pal;
        let p = ui.painter().clone();
        p.rect_filled(panel, 0.0, pal.panel);
        p.line_segment(
            [
                pos2(panel.right(), panel.top()),
                pos2(panel.right(), panel.bottom()),
            ],
            Stroke::new(1.0, pal.line),
        );
        let top = cx.area.top();
        let hy = top + HEADER / 2.0;
        if let Some(icon) = icon {
            ui::logo(ui, cx, Rect::from_center_size(pos2(panel.left() + SIDE + 14.0, hy), vec2(24.0, 24.0)), icon, pal.ink, "panel");
        }
        draw::text(
            &p,
            pos2(panel.left() + SIDE + 38.0, hy),
            Align2::LEFT_CENTER,
            "BandwidthGoblin",
            16.0,
            Weight::Semi,
            pal.ink,
        );
        let mut ask = None;
        let card = Rect::from_min_size(
            pos2(panel.left() + SIDE, top + HEADER + 8.0),
            vec2(panel.width() - SIDE * 2.0, 490.0),
        );
        match subject {
            Some(s) => ask = self.status_card(ui, cx, backend, card, s, live, false),
            None => {
                draw::text(
                    &p,
                    pos2(panel.center().x, card.top() + 120.0),
                    Align2::CENTER_CENTER,
                    "Nothing downloading",
                    15.0,
                    Weight::Medium,
                    pal.muted,
                );
            }
        }
        let fy = cx.area.bottom() - 24.0;
        let about = draw::text(
            &p,
            pos2(panel.left() + SIDE + 4.0, fy),
            Align2::LEFT_CENTER,
            "About and credits",
            13.0,
            Weight::Medium,
            pal.ink,
        );
        if ui
            .interact(
                about.expand(10.0),
                ui.make_persistent_id("panel-about"),
                Sense::click(),
            )
            .clicked()
            && live
        {
            ask = Some(Ask::Open(Page::Settings));
        }
        let using = cx.nets.iter().filter(|n| n.selected).count();
        let words = if using == 1 {
            "1 network in use".to_owned()
        } else {
            format!("{using} networks in use")
        };
        draw::text(
            &p,
            pos2(panel.right() - SIDE - 4.0, fy),
            Align2::RIGHT_CENTER,
            &words,
            12.0,
            Weight::Medium,
            pal.muted,
        );
        ask
    }

    /// One download card; returns true when tapped.
    /// A card on its way off the list: it fades while the space it took closes up.
    #[allow(clippy::too_many_arguments)]
    fn leaving_card(&mut self, ui: &mut egui::Ui, cx: &mut Cx, w: f32, col_w: f32, columns: usize, it: &Item, t: f64) {
        let e = if cx.motion {
            anim::ease_in_out(((cx.now - t) / 0.3) as f32)
        } else {
            1.0
        };
        // Frames until it is off the leaving list (0.32 s), folded or not: otherwise the screen
        // can stop drawing with it still listed, and the empty state never shows.
        cx.busy = true;
        let h = (CARD_H + GAP) * (1.0 - e);
        if h < 0.5 {
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let column = self.columns_of.get(&it.id).copied().unwrap_or(0).min(columns - 1);
        let card = Rect::from_min_size(
            pos2(rect.left() + SIDE + column as f32 * (col_w + GAP), rect.top()),
            vec2(col_w, CARD_H),
        );
        let start = ui::mark(ui);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            self.item_card(ui, cx, card, it);
        });
        ui::fade_since(ui, start, 1.0 - e);
        cx.busy = true;
    }

    fn item_card(&mut self, ui: &mut egui::Ui, cx: &mut Cx, card: Rect, it: &Item) -> bool {
        let pal = cx.pal;
        let response = ui.interact(card, ui.make_persistent_id(("card", it.id)), Sense::click());
        let start = ui::mark(ui);
        let p = ui.painter().clone();
        let failed = matches!(it.status, St::Failed(_));
        let edge = if failed { pal.bad } else { pal.line };
        p.rect(
            card,
            14.0,
            pal.card,
            Stroke::new(if failed { 1.5 } else { 1.0 }, edge),
            StrokeKind::Inside,
        );
        let (l, r, y) = (card.left() + 16.0, card.right() - 16.0, card.top());
        draw::text_ex(
            &p,
            pos2(l, y + 26.0),
            Align2::LEFT_CENTER,
            &it.name,
            15.0,
            Weight::Medium,
            pal.ink,
            0.0,
            card.width() - 110.0,
        );
        let color = it.kind.color(pal.dark);
        p.circle_filled(pos2(l + 3.0, y + 49.0), 3.5, color);
        let kw = draw::text(
            &p,
            pos2(l + 12.0, y + 49.0),
            Align2::LEFT_CENTER,
            it.kind.label(),
            12.0,
            Weight::Medium,
            color,
        )
        .width();
        // A plain download needs no word: its bar says it.
        let word = match (&it.status, it.waiting) {
            (St::Downloading, false) if !it.unanswered => String::new(),
            // The short form fits a card's line.
            (St::Downloading | St::Starting, false) if it.unanswered => " · Nobody is sharing this right now".to_owned(),
            _ => format!(" · {}", it.status_word()),
        };
        draw::text(
            &p,
            pos2(l + 12.0 + kw, y + 49.0),
            Align2::LEFT_CENTER,
            &word,
            12.0,
            Weight::Medium,
            if failed { pal.bad } else { pal.muted },
        );

        let fraction = anim::motion(
            ui.ctx(),
            ("bar", it.id),
            it.fraction(),
            Motion::Effects,
            cx.motion,
        );
        // A download that has just finished: its 100% pops once.
        let pct_start = ui::mark(ui);
        let pct = draw::text(
            &p,
            pos2(r, y + 36.0),
            Align2::RIGHT_CENTER,
            &crate::fmt::percent(fraction),
            26.0,
            Weight::Light,
            pal.ink,
        );
        ui::pop_since(
            ui,
            pct_start,
            pct.center(),
            anim::motion(
                ui.ctx(),
                ("done-pop", it.id),
                1.0,
                Motion::Spatial,
                cx.motion,
            ),
        );
        let bar = Rect::from_min_size(pos2(l, y + 70.0), vec2(r - l, 4.0));
        p.rect_filled(bar, 2.0, pal.track);
        let fill = if it.status.active() || it.status == St::Done {
            color
        } else {
            pal.muted
        };
        if fraction > 0.0 {
            p.rect_filled(
                Rect::from_min_size(bar.min, vec2((bar.width() * fraction).max(4.0), 4.0)),
                2.0,
                fill,
            );
        }
        let size = match it.total {
            Some(t) if it.status == St::Done => fmt::size(t),
            Some(t) => fmt::of(it.done, t),
            None => fmt::size(it.done),
        };
        if cx.detailed {
            draw::text(
                &p,
                pos2(l, y + 92.0),
                Align2::LEFT_CENTER,
                &size,
                12.0,
                Weight::Medium,
                pal.muted,
            );
            let right = match (&it.status, it.eta) {
                (St::Downloading, _) if it.waiting || it.unanswered => String::new(),
                (St::Downloading, Some(e)) => fmt::left(e),
                (St::Downloading, None) => fmt::speed(it.speed),
                (St::Failed(_), _) => "Tap to look".to_owned(),
                (St::Done, _) => fmt::folder(&it.folder),
                _ => String::new(),
            };
            draw::text_ex(
                &p,
                pos2(r, y + 92.0),
                Align2::RIGHT_CENTER,
                &right,
                12.0,
                Weight::Medium,
                pal.muted,
                0.0,
                (r - l) * 0.55,
            );
        }
        ui::shrink_since(
            ui,
            start,
            card.center(),
            ui::press(ui, &response, cx.motion),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &it.name));
        response.clicked()
    }

    /// Nothing in the list yet: the app icon, the line, and one thing to do.
    fn empty(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        rect: Rect,
        icon: Option<&TextureHandle>,
    ) -> bool {
        let pal = cx.pal;
        let p = ui.painter().clone();
        let c = pos2(rect.center().x, rect.top() + rect.height() * 0.36);
        match self.tab {
            1 => {
                draw::text(
                    &p,
                    c,
                    Align2::CENTER_CENTER,
                    "Nothing downloading",
                    15.0,
                    Weight::Medium,
                    pal.muted,
                );
                return false;
            }
            2 => {
                draw::text(
                    &p,
                    c,
                    Align2::CENTER_CENTER,
                    "Nothing finished yet",
                    15.0,
                    Weight::Medium,
                    pal.muted,
                );
                return false;
            }
            _ => {}
        }
        // The whole block (face, line, text, button) centred in the room there is; on a short
        // sideways screen the face gets smaller first.
        let body = "Feed me a link: copy one and tap New download, or share it to BandwidthGoblin from any app.";
        let mut job = egui::text::LayoutJob::simple(
            body.to_owned(),
            crate::font(14.0, Weight::Medium),
            pal.muted,
            290.0_f32.min(rect.width() - 32.0),
        );
        job.halign = egui::Align::Center;
        let g = p.layout_job(job);
        let gh = g.size().y;
        let face = if rect.height() < 360.0 { 44.0 } else { 68.0 };
        let below = 40.0 + 22.0 + gh + 16.0 + 48.0;
        let block = face + below;
        let top = rect.top() + ((rect.height() - block) / 2.0).max(8.0).min(rect.height() * 0.36 - face / 2.0).max(8.0);
        let c = pos2(c.x, top + face / 2.0);
        let lift = 68.0 - face;
        if let Some(icon) = icon {
            ui::logo(ui, cx, Rect::from_center_size(c, vec2(face, face)), icon, pal.ink, "empty");
        }
        draw::text(
            &p,
            pos2(c.x, c.y + 74.0 - lift / 2.0),
            Align2::CENTER_CENTER,
            "Nothing to eat yet",
            18.0,
            Weight::Semi,
            pal.ink,
        );
        let text_top = c.y + 96.0 - lift / 2.0;
        p.galley(pos2(c.x, text_top), g, pal.muted);
        let button = Rect::from_center_size(pos2(c.x, text_top + gh + 40.0), vec2(180.0, 48.0));
        ui::pill(
            ui,
            &pal,
            button,
            "Paste a link",
            15.0,
            PillStyle::Main,
            true,
            "paste-a-link",
            cx.motion,
        )
        .clicked()
    }
}

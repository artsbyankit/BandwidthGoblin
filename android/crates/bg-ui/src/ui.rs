//! Building blocks shared by every screen: the real app icon, press feedback, pill and round
//! buttons, the segmented pill, the switch, and the blur.
//!
//! egui has no blur filter. The blur here works on what has been drawn: the shapes drawn in a
//! stretch of the layer are copied again a few times, shifted around a small circle and
//! averaged, inside clipped bands. Text, cards and lines all blur the same way, it costs
//! nothing when idle, and it runs the same on a phone and on the desktop.

use crate::anim::{self, Motion};
use crate::theme::Pal;
use crate::{draw, Weight};
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::{
    pos2, vec2, Align2, Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, Vec2,
};

/// The app icon exactly as it is: `icon.svg` (the desktop app's own file) rendered at the
/// size the screen needs, never redrawn.
pub const ICON_SVG: &str = include_str!("../../../assets/icon-source.svg");
/// The app's mark inside the app: the cat's face alone (eyes cut out), in white, so it can be
/// drawn in the theme's ink: dark on light, light on dark.
pub const FACE_SVG: &str = include_str!("../../../assets/face.svg");

/// Where BandwidthGoblin's code lives. A double tap on the logo, wherever the app draws it,
/// opens it in the browser.
pub const REPO_URL: &str = "https://github.com/artsbyankit/BandwidthGoblin";

/// The app's logo, tinted, at `rect`. A double tap on it asks for the repo page (the app opens
/// it after the frame); a single tap does nothing, as before.
pub fn logo(ui: &mut egui::Ui, cx: &mut crate::Cx, rect: Rect, icon: &TextureHandle, tint: egui::Color32, key: &str) {
    ui.painter().image(icon.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
    // A little room around it: the mark is small for a finger.
    let hit = ui.interact(rect.expand(8.0), egui::Id::unique(("logo", key)), egui::Sense::click());
    // Where it is, for the headless test that double-taps it.
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(("logo-rect", key)), rect));
    // Two taps within 0.4 s, counted here: on phones each lift is a "pointer gone", which
    // egui's own double-click count doesn't carry across.
    if hit.clicked() {
        let last = egui::Id::unique(("logo-last-tap", key));
        let now = cx.now;
        let second = ui.ctx().data_mut(|d| {
            let before: Option<f64> = d.get_temp(last);
            let second = before.is_some_and(|b| now - b <= 0.4);
            if second {
                d.remove::<f64>(last);
            } else {
                d.insert_temp(last, now);
            }
            second
        });
        if second {
            cx.open_repo = true;
        }
    }
}

pub fn icon_texture(ctx: &egui::Context, pixels: u32) -> Option<TextureHandle> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(
        FACE_SVG,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .ok()?;
    let mut map = tiny_skia::Pixmap::new(pixels, pixels)?;
    let k = pixels as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(k, k),
        &mut map.as_mut(),
    );
    let image =
        egui::ColorImage::from_rgba_premultiplied([pixels as usize, pixels as usize], map.data());
    Some(ctx.load_texture(
        format!("app-icon-{pixels}"),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

/// Where the next shape will go in this `Ui`'s layer.
pub fn mark(ui: &egui::Ui) -> usize {
    let layer = ui.layer_id();
    ui.ctx()
        .graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0))
}

/// Moves (or scales) everything drawn since `start`.
pub fn transform_since(ui: &egui::Ui, start: usize, t: TSTransform) {
    if t == TSTransform::IDENTITY {
        return;
    }
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        list.transform_range(egui::layers::ShapeIdx(start), end, t);
    });
}

/// Multiplies the opacity of everything drawn since `start`.
pub fn fade_since(ui: &egui::Ui, start: usize, alpha: f32) {
    if alpha >= 1.0 {
        return;
    }
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        for i in start..end {
            list.mutate_shape(egui::layers::ShapeIdx(i), |c| {
                egui::epaint::shape_transform::adjust_colors(&mut c.shape, move |col| {
                    *col = col.gamma_multiply(alpha)
                })
            });
        }
    });
}

fn shapes_since(ui: &egui::Ui, start: usize) -> Vec<ClippedShape> {
    let layer = ui.layer_id();
    ui.ctx().graphics(|g| {
        g.get(layer)
            .map(|l| l.all_entries().skip(start).cloned().collect())
            .unwrap_or_default()
    })
}

/// Offsets around a circle: the middle, then rings of eight. A wide blur gets more rings,
/// so its copies blend instead of showing as separate ghosts.
fn kernel(r: f32) -> impl Iterator<Item = Vec2> {
    let rings = if r >= 7.0 {
        3
    } else if r >= 3.0 {
        2
    } else {
        1
    };
    let ring = (0..rings * 8).map(move |i| {
        let (ring, k) = (i / 8, i % 8);
        let a = k as f32 * std::f32::consts::FRAC_PI_4 + 0.39 * (ring + 1) as f32;
        let d = r * (ring + 1) as f32 / rings as f32 * if k % 2 == 0 { 1.0 } else { 0.8 };
        vec2(a.cos(), a.sin()) * d
    });
    std::iter::once(Vec2::ZERO).chain(ring)
}

/// The phone app draws no blur at all (the user's call): soften_since does nothing and edge
/// blurs become plain fades.
const NO_BLUR: bool = true;

/// Adds blurred copies of `shapes` clipped to `band`, averaging as it goes (the k-th copy at
/// 1/(k+1) opacity keeps a running average).
fn add_blurred(ui: &egui::Ui, shapes: &[ClippedShape], band: Rect, radius: f32, opacity: f32) {
    let layer = ui.layer_id();
    let reach = band.expand(radius + 1.0);
    let near: Vec<&ClippedShape> = shapes
        .iter()
        .filter(|c| {
            c.clip_rect.intersects(band) && c.shape.visual_bounding_rect().intersects(reach)
        })
        .collect();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for (k, offset) in kernel(radius).enumerate() {
            let a = opacity / (k as f32 + 1.0);
            for c in &near {
                let mut s = c.shape.clone();
                s.translate(offset);
                egui::epaint::shape_transform::adjust_colors(&mut s, move |col| {
                    *col = col.gamma_multiply(a)
                });
                list.add(c.clip_rect.intersect(band), s);
            }
        }
    });
}

/// Blurs what was drawn since `start` inside `area`: horizontal strips whose blur radius
/// follows `radius_at(t)` (t = 0 at the top of the area, 1 at the bottom), drawn over a cover
/// of `under` so the sharp copy is hidden. `opacity` fades the whole effect in and out.
pub fn edge_blur(
    ui: &egui::Ui,
    start: usize,
    area: Rect,
    under: Color32,
    strips: usize,
    radius_at: impl Fn(f32) -> f32,
    opacity: f32,
) {
    if opacity <= 0.01 || area.height() < 1.0 {
        return;
    }
    // The phone app has no blur: what scrolls under an edge fades into the background instead,
    // as strongly as the blur would have been (none at the clear edge, solid at the strong one).
    let _ = start;
    let p = ui.painter();
    let h = area.height() / strips as f32;
    let radii: Vec<f32> = (0..strips).map(|i| radius_at((i as f32 + 0.5) / strips as f32)).collect();
    let most = radii.iter().cloned().fold(0.0_f32, f32::max);
    if most <= 0.0 {
        return;
    }
    for (i, r) in radii.into_iter().enumerate() {
        let band = Rect::from_min_max(
            pos2(area.left(), area.top() + h * i as f32),
            pos2(area.right(), area.top() + h * (i + 1) as f32 + 0.5),
        );
        let k = (r / most).clamp(0.0, 1.0);
        p.with_clip_rect(band).rect_filled(band, 0.0, under.gamma_multiply(opacity * k));
    }
}

/// A vertical fade into `color`: transparent at `clear_y`, solid at `solid_y`.
pub fn fade_band(
    p: &egui::Painter,
    left: f32,
    right: f32,
    clear_y: f32,
    solid_y: f32,
    color: Color32,
) {
    let mut mesh = Mesh::default();
    let (a, b) = (Color32::TRANSPARENT, color);
    mesh.colored_vertex(pos2(left, clear_y), a);
    mesh.colored_vertex(pos2(right, clear_y), a);
    mesh.colored_vertex(pos2(left, solid_y), b);
    mesh.colored_vertex(pos2(right, solid_y), b);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(Shape::mesh(mesh));
}

/// A progressive blur over `area`: no blur at its clear edge, `max_r` at its strong edge
/// (the bottom when `strong_at_bottom`), growing smoothly as layered blurs do (about 0.5, 1.5,
/// 3, 6, 10 px at even steps for `max_r` 10). Drawn in many thin strips so no step shows, and
/// always as an overlay over what scrolls (call it outside any rounded clip: a clip edge shows).
pub fn progressive(
    ui: &egui::Ui,
    start: usize,
    area: Rect,
    under: Color32,
    max_r: f32,
    strong_at_bottom: bool,
    strength: f32,
) {
    let strips = ((area.height() / 5.0).round() as usize).clamp(16, 40);
    edge_blur(
        ui,
        start,
        area,
        under,
        strips,
        |t| {
            let w = if strong_at_bottom { t } else { 1.0 - t };
            max_r * w * w * strength.clamp(0.0, 1.0)
        },
        strength.clamp(0.0, 1.0).sqrt(),
    );
}

/// A vertical fade into `color` through several stops: (y, opacity) pairs, top to bottom.
pub fn fade_stops(p: &egui::Painter, left: f32, right: f32, stops: &[(f32, f32)], color: Color32) {
    let mut mesh = Mesh::default();
    for (i, (y, a)) in stops.iter().enumerate() {
        let c = color.gamma_multiply(a.clamp(0.0, 1.0));
        mesh.colored_vertex(pos2(left, *y), c);
        mesh.colored_vertex(pos2(right, *y), c);
        if i > 0 {
            let b = (i as u32 - 1) * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 2, b + 3);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// Replaces what was drawn since `start` with a blurred copy (for the segmented pill's
/// unselected options). `amount` 0 is sharp, 1 is the full `radius`.
pub fn soften_since(ui: &egui::Ui, start: usize, radius: f32, amount: f32) {
    // No blur on the phone: unselected options stay sharp, only greyed.
    let r = radius * amount.clamp(0.0, 1.0);
    if r < 0.15 || NO_BLUR {
        return;
    }
    let shapes = shapes_since(ui, start);
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        for i in start..end {
            list.reset_shape(egui::layers::ShapeIdx(i));
        }
    });
    let all = shapes
        .iter()
        .fold(Rect::NOTHING, |r, c| {
            r.union(c.shape.visual_bounding_rect())
        })
        .expand(r + 2.0);
    let clip = shapes.first().map_or(all, |c| c.clip_rect);
    // A touch lighter than the sharp words: spread copies pile up and would read as bold.
    add_blurred(
        ui,
        &shapes,
        clip.intersect(all.expand(4.0)),
        r,
        1.0 - 0.3 * amount.clamp(0.0, 1.0),
    );
}

/// How pressed something is (0 to 1), eased: things shrink to 97% under a finger.
pub fn press(ui: &egui::Ui, response: &Response, motion: bool) -> f32 {
    let down = response.is_pointer_button_down_on() as u8 as f32;
    anim::motion(
        ui.ctx(),
        ("press", response.id),
        down,
        Motion::FastSpatial,
        motion,
    )
}

/// Shrinks what was drawn since `start` around `center` by `pressed` (0 to 1).
pub fn shrink_since(ui: &egui::Ui, start: usize, center: Pos2, pressed: f32) {
    let k = 1.0 - 0.03 * pressed;
    if (k - 1.0).abs() < 1e-4 {
        return;
    }
    transform_since(
        ui,
        start,
        TSTransform::from_translation(center.to_vec2())
            * TSTransform::from_scaling(k)
            * TSTransform::from_translation(-center.to_vec2()),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PillStyle {
    /// The main button: dark fill in light, light fill in dark.
    Main,
    /// A grey pill.
    Ghost,
    /// Only a thin outline.
    Outline,
    /// Outline and words in the error colour.
    Danger,
}

/// A pill button. `enabled` false greys it and ignores taps.
#[allow(clippy::too_many_arguments)]
pub fn pill(
    ui: &mut egui::Ui,
    pal: &Pal,
    rect: Rect,
    label: &str,
    size: f32,
    style: PillStyle,
    enabled: bool,
    id: impl std::hash::Hash + std::fmt::Debug,
    motion: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    // Tapped over at least 44 pt of height, however slim it is drawn.
    let hit = rect.expand2(vec2(0.0, ((44.0 - rect.height()) / 2.0).max(0.0)));
    let response = ui.interact(hit, ui.make_persistent_id(("pill", id)), sense);
    let start = mark(ui);
    let p = ui.painter();
    let r = rect.height() / 2.0;
    let (fill, ink, edge) = match style {
        PillStyle::Main => (pal.button, pal.button_ink, Color32::TRANSPARENT),
        PillStyle::Ghost => (
            if response.is_pointer_button_down_on() {
                pal.seg_on
            } else {
                pal.seg
            },
            pal.ink,
            Color32::TRANSPARENT,
        ),
        PillStyle::Outline => (Color32::TRANSPARENT, pal.ink, pal.line),
        PillStyle::Danger => (Color32::TRANSPARENT, pal.bad, pal.bad),
    };
    p.rect(rect, r, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    draw::text(
        p,
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        size,
        Weight::Medium,
        ink,
    );
    if !enabled {
        fade_since(ui, start, 0.38);
    }
    shrink_since(ui, start, rect.center(), press(ui, &response, motion));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

/// A round 44-point icon button with a soft grey disc while pressed.
pub fn icon_button(
    ui: &mut egui::Ui,
    pal: &Pal,
    center: Pos2,
    which: draw::Icon,
    label: &str,
    motion: bool,
) -> Response {
    let rect = Rect::from_center_size(center, vec2(44.0, 44.0));
    let response = ui.interact(rect, ui.make_persistent_id(("icon", label)), Sense::click());
    let start = mark(ui);
    let pressed = press(ui, &response, motion);
    if pressed > 0.01 {
        ui.painter().circle_filled(
            center,
            22.0,
            pal.seg_on.gamma_multiply(pressed.clamp(0.0, 1.0)),
        );
    }
    draw::icon(ui.painter(), center, 20.0, pal.ink, 1.7, which);
    shrink_since(ui, start, center, pressed);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// The spec's switch: 46 x 28, a 22-point knob that is thrown across, stretching on the way.
pub fn switch(ui: &mut egui::Ui, pal: &Pal, rect: Rect, on: bool, label: &str, motion: bool) {
    let t = anim::motion(
        ui.ctx(),
        ("switch", label),
        on as u8 as f32,
        Motion::FastSpatial,
        motion,
    );
    let p = ui.painter();
    p.rect_filled(
        rect,
        rect.height() / 2.0,
        anim::mix(pal.track, pal.button, t.clamp(0.0, 1.0)),
    );
    let stretch = 6.0 * (std::f32::consts::PI * t.clamp(0.0, 1.0)).sin().max(0.0);
    let x = rect.left() + 14.0 + 18.0 * t;
    let knob = Rect::from_center_size(pos2(x, rect.center().y), vec2(22.0 + stretch, 22.0));
    let color = anim::mix(Color32::WHITE, pal.button_ink, t.clamp(0.0, 1.0));
    p.rect_filled(knob, 11.0, color);
}

/// A segmented pill: the highlight slides to the picked option; the others sit back, grey
/// and blurred more the further they are from it, and come sharp while pressed. Returns the option tapped.
#[allow(clippy::too_many_arguments)]
pub fn segmented(
    ui: &mut egui::Ui,
    pal: &Pal,
    left_top: Pos2,
    options: &[(&str, Option<String>)],
    current: usize,
    size: f32,
    id: &str,
    motion: bool,
) -> (Option<usize>, Rect) {
    let p = ui.painter().clone();
    let widths: Vec<f32> = options
        .iter()
        .map(|(label, count)| {
            draw::measure(&p, label, size, Weight::Medium, 0.0).x
                + count.as_ref().map_or(0.0, |c| {
                    draw::measure(&p, c, 10.0, Weight::Medium, 0.0).x + 3.0
                })
                + 28.0
        })
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let outer = Rect::from_min_size(left_top, vec2(total, 46.0));
    p.rect_filled(outer, 23.0, pal.seg);
    let before: f32 = widths.iter().take(current).sum();
    let x = anim::motion(ui.ctx(), (id, "seg-x"), before, Motion::FastSpatial, motion);
    let w = anim::motion(
        ui.ctx(),
        (id, "seg-w"),
        widths[current.min(widths.len() - 1)],
        Motion::FastSpatial,
        motion,
    );
    p.rect_filled(
        Rect::from_min_size(
            pos2(outer.left() + 3.0 + x, outer.top() + 3.0),
            vec2(w, 40.0),
        ),
        20.0,
        pal.seg_on,
    );
    let mut picked = None;
    let mut cx = outer.left() + 3.0;
    for (i, ((label, count), w)) in options.iter().zip(&widths).enumerate() {
        let cell = Rect::from_min_size(pos2(cx, outer.top() + 3.0), vec2(*w, 40.0));
        let response = ui.interact(cell.expand2(vec2(0.0, 2.0)), ui.make_persistent_id((id, i)), Sense::click());
        let on = i == current;
        let focus = anim::motion(
            ui.ctx(),
            (id, "focus", i),
            if on || response.is_pointer_button_down_on() {
                1.0
            } else {
                0.0
            },
            Motion::Effects,
            motion,
        );
        let start = mark(ui);
        let ink = anim::mix(pal.muted, pal.ink, focus);
        let lw = draw::measure(&p, label, size, Weight::Medium, 0.0).x;
        let cw = count.as_ref().map_or(0.0, |c| {
            draw::measure(&p, c, 10.0, Weight::Medium, 0.0).x + 3.0
        });
        let tx = cell.center().x - (lw + cw) / 2.0;
        draw::text(
            &p,
            pos2(tx, cell.center().y),
            Align2::LEFT_CENTER,
            label,
            size,
            Weight::Medium,
            ink,
        );
        if let Some(c) = count {
            // The count rolls when it changes, set small and high like a superscript.
            draw::text(
                &p,
                pos2(tx + lw + 3.0, cell.center().y - 5.0),
                Align2::LEFT_CENTER,
                c,
                10.0,
                Weight::Medium,
                ink.gamma_multiply(0.7),
            );
        }
        // The further from the picked option, the softer: 1, 1.9, 2.8, 3.6 px.
        let far = [1.0, 1.9, 2.8, 3.6][i.abs_diff(current).clamp(1, 4) - 1];
        soften_since(ui, start, far, 1.0 - focus);
        if response.clicked() {
            picked = Some(i);
        }
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, *label));
        cx += w;
    }
    (picked, outer)
}

/// A 14-point card: white with a hairline in light, black with a hairline in dark.
pub fn card(p: &egui::Painter, pal: &Pal, rect: Rect, fill: Color32, edge: Color32) {
    p.rect(rect, 14.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let _ = pal;
}

/// Segmented options that fit `max_w`: smaller text first, and on a very narrow screen (an
/// old phone, a folded foldable) a list of rows with a dot by the picked one. Returns the
/// option tapped and the height used.
#[allow(clippy::too_many_arguments)]
pub fn choice(
    ui: &mut egui::Ui,
    pal: &Pal,
    left_top: Pos2,
    options: &[&str],
    current: usize,
    max_w: f32,
    id: &str,
    motion: bool,
) -> (Option<usize>, f32) {
    let p = ui.painter().clone();
    let width = |size: f32| {
        options
            .iter()
            .map(|o| draw::measure(&p, o, size, Weight::Medium, 0.0).x + 28.0)
            .sum::<f32>()
            + 6.0
    };
    let opts: Vec<(&str, Option<String>)> = options.iter().map(|o| (*o, None)).collect();
    for size in [14.0, 13.0, 12.0] {
        if width(size) <= max_w {
            let (picked, _) = segmented(ui, pal, left_top, &opts, current, size, id, motion);
            return (picked, 46.0);
        }
    }
    let mut picked = None;
    for (i, o) in options.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(left_top.x, left_top.y + i as f32 * 44.0),
            vec2(max_w, 44.0),
        );
        let response = ui.interact(row, ui.make_persistent_id((id, "row", i)), Sense::click());
        let start = mark(ui);
        let on = anim::motion(
            ui.ctx(),
            (id, "dot", i),
            (i == current) as u8 as f32,
            Motion::FastSpatial,
            motion,
        );
        let c = pos2(row.left() + 12.0, row.center().y);
        p.circle_stroke(
            c,
            9.0,
            Stroke::new(1.5, anim::mix(pal.line, pal.button, on)),
        );
        p.circle_filled(c, 5.0 * on, pal.button);
        draw::text(
            &p,
            pos2(row.left() + 32.0, row.center().y),
            Align2::LEFT_CENTER,
            o,
            14.0,
            Weight::Medium,
            anim::mix(pal.muted, pal.ink, on),
        );
        shrink_since(ui, start, row.center(), press(ui, &response, motion));
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, i == current, *o)
        });
        if response.clicked() {
            picked = Some(i);
        }
    }
    (picked, options.len() as f32 * 44.0)
}

/// Scales what was drawn since `start` by `k` around `center`: a small pop when `k` springs
/// back to 1 from below or above.
pub fn pop_since(ui: &egui::Ui, start: usize, center: Pos2, k: f32) {
    if (k - 1.0).abs() > 0.002 {
        let c = center.to_vec2();
        transform_since(
            ui,
            start,
            TSTransform::from_translation(c)
                * TSTransform::from_scaling(k)
                * TSTransform::from_translation(-c),
        );
    }
}

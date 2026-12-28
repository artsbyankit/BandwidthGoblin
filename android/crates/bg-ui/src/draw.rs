//! Drawing helpers ported from the desktop app's `bg-desktop/src/draw.rs`: text set by its
//! capitals, rolling digits, line icons, cards and the on/off switch.

use crate::{font, Weight};
use egui::{
    self, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2, Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};

fn galley(
    p: &Painter,
    s: &str,
    size: f32,
    weight: Weight,
    color: Color32,
    spacing: f32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let format = TextFormat {
        font_id: font(size, weight),
        color,
        extra_letter_spacing: spacing,
        ..Default::default()
    };
    let mut job = LayoutJob::single_section(s.to_owned(), format);
    job.wrap = TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    p.layout_job(job)
}

/// One line of text; returns the box it took.
pub fn text(
    p: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: &str,
    size: f32,
    weight: Weight,
    color: Color32,
) -> Rect {
    text_ex(p, pos, anchor, s, size, weight, color, 0.0, f32::INFINITY)
}

/// One line with letter spacing and a maximum width (longer text ends in "…").
#[allow(clippy::too_many_arguments)]
pub fn text_ex(
    p: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: &str,
    size: f32,
    weight: Weight,
    color: Color32,
    spacing: f32,
    max_width: f32,
) -> Rect {
    let g = galley(p, s, size, weight, color, spacing, max_width);
    let rect = seat(p, anchor, anchor.anchor_size(pos, g.size()), size, weight);
    p.galley(rect.min, g, color);
    rect
}

/// Text over as many lines as it needs within `max_width`, its top edge at `top`, lines
/// aligned by `align` (x is the left edge, the middle or the right edge to match). Returns
/// the height it took.
#[allow(clippy::too_many_arguments)]
pub fn paragraph(p: &Painter, x: f32, top: f32, align: egui::Align, s: &str, size: f32, weight: Weight, color: Color32, max_width: f32) -> f32 {
    let format = TextFormat { font_id: font(size, weight), color, ..Default::default() };
    let mut job = LayoutJob::single_section(s.to_owned(), format);
    job.wrap = TextWrapping { max_width, ..Default::default() };
    job.halign = align;
    let g = p.layout_job(job);
    let h = g.size().y;
    p.galley(pos2(x, top), g, color);
    h
}

/// The height of Inter's capitals, as a part of the font size.
const CAPITALS: f32 = 0.727;

/// How far below the middle of its line the capitals of a font sit, in points. A line's box
/// has room for accents and tails, so its middle is not the middle of the letters the eye
/// sees; text centred by its box looks low in a button or beside an icon. Measured up from
/// the baseline: a letter's own box starts at a whole pixel, which can be almost empty.
pub fn sag(p: &Painter, size: f32, weight: Weight) -> f32 {
    let g = galley(p, "H", size, weight, Color32::WHITE, 0.0, f32::INFINITY);
    let Some(placed) = g.rows.first() else {
        return 0.0;
    };
    let visuals = &placed.row.visuals;
    let baseline = visuals.mesh.vertices[visuals.glyph_vertex_range.clone()]
        .iter()
        .map(|v| v.pos.y + placed.pos.y)
        .fold(0.0, f32::max);
    if baseline <= 0.0 {
        return 0.0;
    }
    baseline - CAPITALS * font(size, weight).size / 2.0 - g.size().y / 2.0
}

/// Text that is centred on a height is centred by its capitals (see `sag`).
fn seat(p: &Painter, anchor: Align2, rect: Rect, size: f32, weight: Weight) -> Rect {
    if anchor.y() == egui::Align::Center {
        rect.translate(vec2(0.0, -sag(p, size, weight)))
    } else {
        rect
    }
}

/// The height a paragraph takes when wrapped to `max_width`.
pub fn measure_paragraph(p: &Painter, s: &str, size: f32, weight: Weight, max_width: f32) -> f32 {
    let format = TextFormat { font_id: font(size, weight), ..Default::default() };
    let mut job = LayoutJob::single_section(s.to_owned(), format);
    job.wrap = TextWrapping { max_width, ..Default::default() };
    p.layout_job(job).size().y
}

pub fn measure(p: &Painter, s: &str, size: f32, weight: Weight, spacing: f32) -> Vec2 {
    galley(p, s, size, weight, Color32::WHITE, spacing, f32::INFINITY).size()
}

pub fn switch(
    p: &Painter,
    ctx: &egui::Context,
    id: egui::Id,
    rect: Rect,
    on: bool,
    on_color: Color32,
    off_color: Color32,
    knob: Color32,
) {
    // The knob is thrown across: it stretches on the way, runs a touch past and settles.
    let t = crate::anim::motion(
        ctx,
        ("switch", id),
        on as u8 as f32,
        crate::anim::Motion::FastSpatial,
        true,
    );
    p.rect_filled(
        rect,
        8.0,
        crate::anim::mix(off_color, on_color, t.clamp(0.0, 1.0)),
    );
    let stretch = 4.5 * (std::f32::consts::PI * t.clamp(0.0, 1.0)).sin().max(0.0);
    let cx = rect.left() + 8.0 + 12.0 * t;
    p.rect_filled(
        Rect::from_center_size(pos2(cx, rect.center().y), vec2(12.0 + stretch, 12.0)),
        6.0,
        knob,
    );
}

pub fn card(p: &Painter, rect: Rect, radius: f32, fill: Color32, line: Color32) {
    p.rect_filled(rect, radius, fill);
    p.rect_stroke(rect, radius, Stroke::new(1.0, line), StrokeKind::Inside);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Wifi,
    Phone,
    Ethernet,
    Hotspot,
    IPhone,
    Android,
    Dongle,
    Lan,
    Router,
    Cellular,
    Globe,
    Folder,
    Cross,
    Check,
    Plus,
    Sliders,
    Gear,
    Sun,
    Moon,
    Search,
    Pause,
    Play,
}

/// Line icons on the design's 24x24 grid, drawn `size` points wide around `center`.
pub fn icon(p: &Painter, center: Pos2, size: f32, color: Color32, width: f32, which: Icon) {
    let s = size / 24.0;
    let at = |x: f32, y: f32| pos2(center.x + (x - 12.0) * s, center.y + (y - 12.0) * s);
    let stroke = Stroke::new(width, color);
    let line = |pts: &[(f32, f32)]| {
        p.line(pts.iter().map(|&(x, y)| at(x, y)).collect(), stroke);
    };
    match which {
        Icon::Wifi => {
            for radius in [4.5f32, 9.0, 13.5] {
                let pts = (0..=10)
                    .map(|i| {
                        let a = (-135.0 + 9.0 * i as f32).to_radians();
                        at(12.0 + radius * a.cos(), 19.0 + radius * a.sin())
                    })
                    .collect();
                p.line(pts, stroke);
            }
            p.circle_filled(at(12.0, 19.0), width * 0.8, color);
        }
        Icon::Phone => {
            p.rect_stroke(
                Rect::from_min_max(at(7.5, 3.0), at(16.5, 21.0)),
                2.5 * s,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(10.8, 6.0), (13.2, 6.0)]);
        }
        Icon::Ethernet => {
            p.rect_stroke(
                Rect::from_min_max(at(4.0, 5.0), at(20.0, 15.0)),
                2.0 * s,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(12.0, 15.0), (12.0, 19.0)]);
            line(&[(7.0, 19.0), (17.0, 19.0)]);
        }
        Icon::Hotspot => {
            // A dot sending out to both sides.
            p.circle_filled(at(12.0, 12.0), 1.9 * s, color);
            for radius in [5.0f32, 9.0] {
                for facing in [0.0f32, 180.0] {
                    let pts = (0..=10)
                        .map(|i| {
                            let a = (facing - 48.0 + 9.6 * i as f32).to_radians();
                            at(12.0 + radius * a.cos(), 12.0 + radius * a.sin())
                        })
                        .collect();
                    p.line(pts, stroke);
                }
            }
        }
        Icon::IPhone => {
            // Rounder corners, the island at the top and the bar at the foot.
            p.rect_stroke(
                Rect::from_min_max(at(7.0, 2.5), at(17.0, 21.5)),
                3.2 * s,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(10.6, 5.6), (13.4, 5.6)]);
            line(&[(10.4, 18.8), (13.6, 18.8)]);
        }
        Icon::Android => {
            // Squarer corners and a single camera dot.
            p.rect_stroke(
                Rect::from_min_max(at(7.0, 2.5), at(17.0, 21.5)),
                1.8 * s,
                stroke,
                StrokeKind::Middle,
            );
            p.circle_filled(at(12.0, 5.8), 1.1 * s, color);
        }
        Icon::Dongle => {
            // A USB stick: the body, and the plug with its two contacts.
            p.rect_stroke(
                Rect::from_min_max(at(7.5, 9.5), at(16.5, 21.0)),
                2.0 * s,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(9.5, 9.5), (9.5, 3.0), (14.5, 3.0), (14.5, 9.5)]);
            p.circle_filled(at(11.0, 6.2), 0.8 * s, color);
            p.circle_filled(at(13.0, 6.2), 0.8 * s, color);
        }
        Icon::Lan => {
            // A network socket.
            p.rect_stroke(
                Rect::from_min_max(at(4.0, 5.5), at(20.0, 18.5)),
                2.0 * s,
                stroke,
                StrokeKind::Middle,
            );
            line(&[
                (8.0, 18.5),
                (8.0, 13.5),
                (10.0, 13.5),
                (10.0, 11.0),
                (14.0, 11.0),
                (14.0, 13.5),
                (16.0, 13.5),
                (16.0, 18.5),
            ]);
        }
        Icon::Router => {
            p.rect_stroke(
                Rect::from_min_max(at(3.0, 13.0), at(21.0, 19.5)),
                2.0 * s,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(7.5, 13.0), (5.5, 6.0)]);
            line(&[(16.5, 13.0), (18.5, 6.0)]);
            p.circle_filled(at(7.0, 16.25), 0.9 * s, color);
            p.circle_filled(at(10.0, 16.25), 0.9 * s, color);
        }
        Icon::Cellular => {
            for (x, top) in [(5.5, 15.5), (9.8, 12.0), (14.2, 8.5), (18.5, 5.0)] {
                line(&[(x, 19.0), (x, top)]);
            }
        }
        Icon::Globe => {
            p.circle_stroke(at(12.0, 12.0), 8.5 * s, stroke);
            line(&[(3.5, 12.0), (20.5, 12.0)]);
            let pts = (0..=24)
                .map(|i| {
                    let a = (i as f32 * 15.0).to_radians();
                    at(12.0 + 3.6 * a.cos(), 12.0 + 8.5 * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(pts, stroke));
        }
        Icon::Folder => {
            let pts = [
                (3.0, 7.0),
                (4.6, 5.0),
                (9.0, 5.0),
                (11.0, 7.0),
                (19.4, 7.0),
                (21.0, 8.6),
                (21.0, 17.4),
                (19.4, 19.0),
                (4.6, 19.0),
                (3.0, 17.4),
            ];
            p.add(Shape::closed_line(
                pts.iter().map(|&(x, y)| at(x, y)).collect(),
                stroke,
            ));
        }
        Icon::Cross => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Check => line(&[(5.0, 12.0), (10.0, 17.0), (19.0, 7.0)]),
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Gear => {
            // Eight flat teeth round a ring, and the hub.
            let mut pts = Vec::new();
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                for (da, r) in [(-0.27, 7.0), (-0.15, 9.4), (0.15, 9.4), (0.27, 7.0)] {
                    pts.push(at(
                        12.0 + r * (a + da as f32).cos(),
                        12.0 + r * (a + da as f32).sin(),
                    ));
                }
            }
            p.add(Shape::closed_line(pts, stroke));
            p.circle_stroke(at(12.0, 12.0), 3.1 * s, stroke);
        }
        Icon::Sun => {
            p.circle_stroke(at(12.0, 12.0), 4.0 * s, stroke);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                p.line_segment(
                    [
                        at(12.0 + 7.0 * a.cos(), 12.0 + 7.0 * a.sin()),
                        at(12.0 + 9.5 * a.cos(), 12.0 + 9.5 * a.sin()),
                    ],
                    stroke,
                );
            }
        }
        Icon::Moon => {
            // A crescent: a disc with a second disc bitten out of its upper right.
            let (c1, r1, c2, r2) = ((11.5_f32, 12.5_f32), 8.0_f32, (16.5_f32, 7.5_f32), 7.2_f32);
            let toward = (c2.1 - c1.1).atan2(c2.0 - c1.0);
            let mut pts = Vec::new();
            for i in 0..=72 {
                let a = toward + (i as f32 * 5.0).to_radians();
                let (x, y) = (c1.0 + r1 * a.cos(), c1.1 + r1 * a.sin());
                if ((x - c2.0).powi(2) + (y - c2.1).powi(2)).sqrt() >= r2 {
                    pts.push(at(x, y));
                }
            }
            let back = toward + std::f32::consts::PI;
            for i in 0..=72 {
                let a = back + std::f32::consts::PI - (i as f32 * 5.0).to_radians();
                let (x, y) = (c2.0 + r2 * a.cos(), c2.1 + r2 * a.sin());
                if ((x - c1.0).powi(2) + (y - c1.1).powi(2)).sqrt() <= r1 {
                    pts.push(at(x, y));
                }
            }
            p.add(Shape::closed_line(pts, stroke));
        }
        Icon::Search => {
            p.circle_stroke(at(11.0, 11.0), 6.5 * s, stroke);
            line(&[(16.0, 16.0), (20.0, 20.0)]);
        }
        Icon::Pause => {
            line(&[(9.0, 6.0), (9.0, 18.0)]);
            line(&[(15.0, 6.0), (15.0, 18.0)]);
        }
        Icon::Play => {
            p.add(Shape::closed_line(
                [(8.5, 6.0), (18.0, 12.0), (8.5, 18.0)]
                    .iter()
                    .map(|&(x, y)| at(x, y))
                    .collect(),
                stroke,
            ));
        }
        Icon::Sliders => {
            line(&[(4.0, 8.0), (20.0, 8.0)]);
            line(&[(4.0, 16.0), (20.0, 16.0)]);
            p.circle_filled(at(9.0, 8.0), 2.6 * s, color);
            p.circle_filled(at(15.0, 16.0), 2.6 * s, color);
        }
    }
}

/// Width of rolling text, measured the way `roll` draws it (one character at a time).
pub fn roll_width(p: &Painter, text: &str, size: f32, weight: Weight, spacing: f32) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        measure(p, text, size, weight, spacing).x
    }
}

/// Where each character of `text` starts when the text is set as one piece, pairs of letters
/// tucked together as the font asks. Letters that move one by one are placed by this, so
/// a word sits exactly where it will rest and nothing jumps when it stops moving.
pub fn starts(p: &Painter, text: &str, size: f32, weight: Weight, spacing: f32) -> Vec<f32> {
    text.char_indices()
        .map(|(i, _)| {
            if i == 0 {
                0.0
            } else {
                measure(p, &text[..i], size, weight, spacing).x
            }
        })
        .collect()
}

/// Draws rolling text starting at `left`, centred on `cy`. `t` is the roll's progress
/// (1 or more = settled). Characters line up from the right, so "9.8" to "10.2" rolls each column.
#[allow(clippy::too_many_arguments)]
pub fn roll(
    p: &Painter,
    from: &str,
    to: &str,
    t: f32,
    left: f32,
    cy: f32,
    size: f32,
    weight: Weight,
    spacing: f32,
    color: Color32,
) {
    // Each digit springs into its place and settles; its fade does not overshoot.
    let e = crate::anim::Motion::FastSpatial.at(t * crate::anim::Roll::SECS as f32);
    let seen = e.clamp(0.0, 1.0);
    let old: Vec<char> = from.chars().collect();
    let new: Vec<char> = to.chars().collect();
    let places = starts(p, to, size, weight, spacing);
    for (i, c) in new.iter().enumerate() {
        let x = left + places[i];
        let mut buf = [0; 4];
        let glyph = &*c.encode_utf8(&mut buf);
        let before = (i + old.len())
            .checked_sub(new.len())
            .and_then(|j| old.get(j))
            .copied();
        if t < 1.0 && before != Some(*c) {
            let travel = size * 0.32;
            text_ex(
                p,
                pos2(x, cy + (1.0 - e) * travel),
                Align2::LEFT_CENTER,
                glyph,
                size,
                weight,
                color.gamma_multiply(seen),
                spacing,
                f32::INFINITY,
            );
            if let Some(b) = before {
                let mut buf = [0; 4];
                text_ex(
                    p,
                    pos2(x, cy - e * travel),
                    Align2::LEFT_CENTER,
                    b.encode_utf8(&mut buf),
                    size,
                    weight,
                    color.gamma_multiply(1.0 - seen),
                    spacing,
                    f32::INFINITY,
                );
            }
        } else {
            text_ex(
                p,
                pos2(x, cy),
                Align2::LEFT_CENTER,
                glyph,
                size,
                weight,
                color,
                spacing,
                f32::INFINITY,
            );
        }
    }
}

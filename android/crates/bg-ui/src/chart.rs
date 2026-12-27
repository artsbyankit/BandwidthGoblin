//! The speed chart, ported from the desktop app's `chart()` in `bg-desktop/src/hero.rs`:
//! a 15-second window that scrolls left, drawn 1.2 s behind the readings so the tip glides;
//! a Catmull-Rom line; a fill 38% at the top, 8% at 60% down, none at the foot; a ringed
//! dot at the live end; the height easing on a critically damped spring; and a fade-out
//! when there is nothing but zeros. One difference, the user's choice for phones: the chart
//! starts as a short stub and grows left as history builds up, and its left end never has an
//! edge: it fades out over the left half of the chart along an eased curve, and the fade
//! moves with the growing end.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Stroke};
use std::collections::VecDeque;

const WINDOW: f64 = 15.0;
const DELAY: f64 = 1.2;

#[derive(Default)]
pub struct Chart {
    /// (time, bytes a second), every half second.
    readings: VecDeque<(f64, f32)>,
    last: f64,
    scale: f32,
    vel: f32,
    shown: f32,
}

impl Chart {
    /// Takes a reading every half second.
    pub fn record(&mut self, now: f64, speed: f64) {
        if self.readings.is_empty() || now - self.last >= 0.5 {
            self.last = now;
            self.readings.push_back((now, speed as f32));
            while self
                .readings
                .front()
                .is_some_and(|r| r.0 < now - WINDOW - DELAY - 2.0)
            {
                self.readings.pop_front();
            }
        }
    }

    /// Average and peak of what the chart shows.
    pub fn summary(&self, now: f64, motion: bool) -> (f64, f64) {
        let busy: Vec<f32> = self
            .readings
            .iter()
            .filter(|s| s.0 >= now - WINDOW - DELAY && (!motion || s.0 <= now - DELAY))
            .map(|s| s.1)
            .filter(|v| *v > 0.0)
            .collect();
        let peak = busy.iter().copied().fold(0.0f32, f32::max);
        let average = if busy.is_empty() {
            0.0
        } else {
            busy.iter().sum::<f32>() / busy.len() as f32
        };
        (average as f64, peak as f64)
    }

    /// Draws it; returns true while it moves.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        p: &Painter,
        rect: Rect,
        ink: Color32,
        ring: Color32,
        now: f64,
        dt: f32,
        motion: bool,
    ) -> bool {
        let list: Vec<(f64, f32)> = self.readings.iter().copied().collect();
        if list.is_empty() {
            return false;
        }
        let still = !motion;
        let at = if still {
            list[list.len() - 1].0
        } else {
            now - DELAY
        };
        let from = at - WINDOW;
        let busy = list
            .iter()
            .any(|s| s.0 >= now - WINDOW - DELAY && s.1 > 0.0);

        // The tip: between the readings either side of this moment, eased so it never kinks.
        let mut tip_v = list[list.len() - 1].1;
        for i in (1..list.len()).rev() {
            if list[i - 1].0 <= at && list[i].0 > at {
                let k = ((at - list[i - 1].0) / (list[i].0 - list[i - 1].0)) as f32;
                tip_v = list[i - 1].1 + (list[i].1 - list[i - 1].1) * (k * k * (3.0 - 2.0 * k));
                break;
            }
        }
        if list[0].0 > at {
            tip_v = list[0].1;
        }
        // Height: what is on screen and what the tip is heading for, critically damped.
        let top = list
            .iter()
            .filter(|s| s.0 >= from - 1.0)
            .map(|s| s.1)
            .fold(tip_v, f32::max);
        let target = top.max(32.0 * 1024.0) * 1.15;
        if self.scale == 0.0 || still {
            self.scale = target;
            self.vel = 0.0;
        } else {
            let (w, step) = (6.0, dt.min(0.05));
            self.vel += (w * w * (target - self.scale) - 2.0 * w * self.vel) * step;
            self.scale += self.vel * step;
        }
        if self.scale < tip_v * 1.02 {
            self.scale = tip_v * 1.02;
            self.vel = self.vel.max(0.0);
        }

        // With nothing in it but zeros there is no graph: a flat line ending in a dot says nothing.
        let want = (busy || tip_v > 0.0) as u8 as f32;
        self.shown = if motion {
            self.shown + (want - self.shown) * (dt * 5.0).min(1.0)
        } else {
            want
        };
        let moving = motion && (busy || (self.shown - want).abs() > 0.01);
        if self.shown < 0.01 {
            return moving;
        }
        let mut p = p.clone();
        p.multiply_opacity(self.shown);

        let (left, right) = (rect.left() + 4.0, rect.right() - 4.0);
        let span = right - left;
        let scale = self.scale;
        let y = |v: f32| rect.top() + 10.0 + (1.0 - v / scale) * (rect.height() - 22.0);
        let mut points: Vec<Pos2> = Vec::new();
        for (i, s) in list.iter().enumerate() {
            if s.0 > at {
                break;
            }
            // One reading past the left edge, so the line runs off it rather than ending.
            if s.0 < from && list.get(i + 1).is_some_and(|n| n.0 < from) {
                continue;
            }
            // The line starts where data started: zeros before the first reading are not drawn.
            if points.is_empty() && s.1 <= 0.0 {
                continue;
            }
            points.push(pos2(right - ((at - s.0) / WINDOW) as f32 * span, y(s.1)));
        }
        let tip = pos2(right, y(tip_v));
        if points.last().is_some_and(|l| right - l.x < 0.5) {
            points.pop();
        }
        points.push(tip);
        if points.len() < 2 {
            // Nothing behind it yet: the line grows out of the dot.
            points.insert(0, tip - vec2(1.0, 0.0));
        }
        // A smooth path through the points (Catmull-Rom as cubic Béziers), flattened.
        let mut curve = vec![points[0]];
        for i in 0..points.len() - 1 {
            let p0 = points[i.saturating_sub(1)];
            let (p1, p2) = (points[i], points[i + 1]);
            let p3 = points[(i + 2).min(points.len() - 1)];
            let (c1, c2) = (p1 + (p2 - p0) / 6.0, p2 - (p3 - p1) / 6.0);
            for k in 1..=8 {
                let t = k as f32 / 8.0;
                let u = 1.0 - t;
                curve.push(
                    (p1.to_vec2() * (u * u * u)
                        + c1.to_vec2() * (3.0 * u * u * t)
                        + c2.to_vec2() * (3.0 * u * t * t)
                        + p2.to_vec2() * (t * t * t))
                        .to_pos2(),
                );
            }
        }
        // The fade runs from the line's left end over half the chart (less while it is short).
        let start_x = curve[0].x.max(rect.left());
        let fade = (rect.width() * 0.5).min((right - start_x) * 0.6).max(1.0);
        let mask = |x: f32| left_fade((x - start_x) / fade);
        let p = p.with_clip_rect(Rect::from_min_max(
            pos2(rect.left(), rect.top() - 8.0),
            pos2(rect.right() + 8.0, rect.bottom()),
        ));
        // The fill under the line: 38% at the top of the chart, 8% at 60% down, none at the foot.
        let depth = |py: f32| {
            let k = ((py - rect.top()) / rect.height()).clamp(0.0, 1.0);
            if k < 0.6 {
                0.38 - 0.30 * k / 0.6
            } else {
                0.08 * (1.0 - (k - 0.6) / 0.4)
            }
        };
        let mid_y = rect.top() + rect.height() * 0.6;
        let mut mesh = egui::Mesh::default();
        for (i, c) in curve.iter().enumerate() {
            let m = mask(c.x);
            let mid = c.y.max(mid_y);
            mesh.colored_vertex(*c, ink.gamma_multiply(depth(c.y) * m));
            mesh.colored_vertex(pos2(c.x, mid), ink.gamma_multiply(depth(mid) * m));
            mesh.colored_vertex(pos2(c.x, rect.bottom()), Color32::TRANSPARENT);
            if i > 0 {
                let b = (i as u32 - 1) * 3;
                for (q0, q1, q2) in [
                    (b, b + 3, b + 1),
                    (b + 1, b + 3, b + 4),
                    (b + 1, b + 4, b + 2),
                    (b + 2, b + 4, b + 5),
                ] {
                    mesh.add_triangle(q0, q1, q2);
                }
            }
        }
        p.add(egui::Shape::mesh(mesh));
        for pair in curve.windows(2) {
            let m = mask(pair[1].x);
            if m > 0.0 {
                p.line_segment([pair[0], pair[1]], Stroke::new(2.0, ink.gamma_multiply(m)));
            }
        }
        p.circle_filled(tip, 6.0, ring);
        p.circle_filled(tip, 4.0, ink);
        moving
    }
}

/// The left end's fade, from the spec: 0, 3%, 14%, 38%, 72%, 100% over five equal steps.
pub fn left_fade(k: f32) -> f32 {
    const CURVE: [f32; 6] = [0.0, 0.03, 0.14, 0.38, 0.72, 1.0];
    let k = k.clamp(0.0, 1.0) * 5.0;
    let i = (k.floor() as usize).min(4);
    CURVE[i] + (CURVE[i + 1] - CURVE[i]) * (k - i as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_end_fades_on_the_eased_curve() {
        assert_eq!(left_fade(0.0), 0.0);
        assert!((left_fade(0.4) - 0.14).abs() < 1e-5);
        assert!((left_fade(0.8) - 0.72).abs() < 1e-5);
        assert_eq!(left_fade(1.0), 1.0);
        assert_eq!(left_fade(3.0), 1.0);
    }

    #[test]
    fn summary_reads_only_what_shows() {
        let mut c = Chart::default();
        for i in 0..40 {
            c.record(i as f64 * 0.5, if i < 20 { 0.0 } else { 1000.0 * i as f64 });
        }
        let (avg, peak) = c.summary(20.0, false);
        assert!(peak >= avg && avg > 0.0);
    }
}

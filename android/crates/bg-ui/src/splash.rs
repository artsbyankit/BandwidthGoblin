//! The startup splash: the real app icon centred, the name under it, a short calm fade and
//! scale in, then a cross-fade into the Downloads screen. With reduced motion it just shows,
//! then cuts.

use crate::{font, theme::Pal, Weight};
use egui::{pos2, vec2, Align2, Painter, Rect, TextureHandle};

/// Seconds. Calm, not slow: the whole thing is over in under two seconds.
const FADE_IN: f32 = 0.5;
const HOLD_UNTIL: f32 = 1.25;
const FADE_OUT: f32 = 0.4;
/// With reduced motion: no fades, no blink, a shorter look.
const STILL_FOR: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// How visible the splash is (0 to 1).
    pub splash: f32,
    /// The splash's size, a touch smaller while it fades in.
    pub scale: f32,
    /// How visible the Downloads screen underneath is.
    pub downloads: f32,
    /// Nothing will change any more: no need to keep drawing frames.
    pub done: bool,
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What the screen looks like `t` seconds after the first frame.
pub fn at(t: f32, reduce_motion: bool) -> Look {
    if reduce_motion {
        let on = t < STILL_FOR;
        return Look {
            splash: if on { 1.0 } else { 0.0 },
            scale: 1.0,
            downloads: if on { 0.0 } else { 1.0 },
            done: !on,
        };
    }
    let fade_in = ease_out(t / FADE_IN);
    let out = ease_in_out((t - HOLD_UNTIL) / FADE_OUT);
    Look {
        splash: fade_in * (1.0 - out),
        scale: 0.94 + 0.06 * fade_in,
        downloads: out,
        done: t >= HOLD_UNTIL + FADE_OUT,
    }
}

pub fn paint(p: &Painter, full: Rect, pal: &Pal, look: Look, icon: Option<&TextureHandle>) {
    // The splash covers the screen in the page colour, so the Downloads screen comes through
    // as it fades.
    p.rect_filled(full, 0.0, pal.bg.gamma_multiply(look.splash));
    let k = look.scale;
    let side = 84.0 * k;
    let c = pos2(full.center().x, full.center().y - 30.0);
    if let Some(icon) = icon {
        let rect = Rect::from_center_size(c, vec2(side, side));
        p.image(
            icon.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            pal.ink.gamma_multiply(look.splash),
        );
    }
    p.text(
        pos2(c.x, c.y + side / 2.0 + 30.0),
        Align2::CENTER_CENTER,
        "BandwidthGoblin",
        font(24.0 * k, Weight::Semi),
        pal.ink.gamma_multiply(look.splash),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_hidden_and_ends_on_downloads() {
        let first = at(0.0, false);
        assert_eq!(
            (first.splash, first.downloads, first.done),
            (0.0, 0.0, false)
        );
        let held = at(1.0, false);
        assert!(held.splash > 0.99 && held.downloads == 0.0);
        let end = at(5.0, false);
        assert_eq!((end.splash, end.downloads, end.done), (0.0, 1.0, true));
    }

    #[test]
    fn reduced_motion_never_animates() {
        for i in 0..40 {
            let look = at(i as f32 * 0.05, true);
            assert!(look.splash == 0.0 || look.splash == 1.0);
            assert_eq!(look.scale, 1.0);
        }
        assert!(at(STILL_FOR + 0.01, true).done);
    }
}

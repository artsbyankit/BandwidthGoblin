//! The flowing threads drawn from each network down into the speed figure.
//! Copied from the desktop app's `bg-desktop/src/page.rs`.

use egui::{pos2, Color32, Painter, Pos2, Stroke};

/// One network on the page: its name, its colour, and its share of what came down.
pub struct Feed {
    pub name: String,
    pub color: Color32,
    pub share: f32,
}

/// The most threads one network is drawn with.
pub const THREADS: usize = 16;

/// How one network's threads stand: which are lit and where each bead is. Kept from frame to
/// frame so threads come and go one at a time and beads never jump.
#[derive(Clone, Copy, Default)]
pub struct Threads {
    /// The speed, smoothed, in MB/s.
    smooth: f64,
    /// How many threads are lit, and the count the speed is asking for and since when.
    count: usize,
    wanted: usize,
    since: f64,
    /// How far each thread is drawn in (0 to 1) and where its bead is along it.
    lit: [f32; THREADS],
    bead: [f32; THREADS],
}

/// Threads for a speed: one per whole MB/s up to ten, then two more each time it doubles.
pub fn thread_count(mb: f64) -> usize {
    if mb < 0.02 {
        0
    } else if mb <= 10.0 {
        (mb.floor() as usize).max(1)
    } else {
        (10 + 2 * (mb / 10.0).log2().floor() as usize).min(THREADS)
    }
}

impl Threads {
    /// Moves on by `dt` seconds towards what `speed` (bytes a second) asks for.
    /// Returns true while anything is still changing.
    pub fn step(&mut self, speed: f64, flowing: bool, now: f64, dt: f32) -> bool {
        let mb = if flowing { speed / 1_048_576.0 } else { 0.0 };
        self.smooth += (mb - self.smooth) * (dt as f64 * 2.5).min(1.0);
        // A new count is taken up only once the speed has asked for it for a second, and then
        // a thread at a time, so a speed that wobbles across a step does not blink a thread.
        let ask = thread_count(self.smooth);
        if ask != self.wanted {
            (self.wanted, self.since) = (ask, now);
        }
        if self.count != self.wanted && now - self.since > 1.0 {
            self.count = if self.wanted > self.count {
                self.count + 1
            } else {
                self.count - 1
            };
            self.since = now - 0.88;
        }
        // A trip down a thread takes about 3 s at 1 MB/s and 0.8 s at 20 and over.
        let trip = (3.0 - (self.smooth as f32 - 1.0) / 19.0 * 2.2).clamp(0.8, 3.0);
        let mut moving = self.count != self.wanted;
        for k in 0..THREADS {
            let target = if k < self.count { 1.0 } else { 0.0 };
            if self.lit[k] != target {
                let step = dt / 0.4;
                self.lit[k] = if target > self.lit[k] {
                    (self.lit[k] + step).min(1.0)
                } else {
                    (self.lit[k] - step).max(0.0)
                };
                moving = true;
            }
            if flowing {
                self.bead[k] = (self.bead[k] + dt / trip).fract();
            }
        }
        moving
    }

    /// How far down its longest thread has been drawn (0 to 1): 1 once a thread touches the
    /// point where they all meet. Drawn the same way as `threads` draws them.
    pub fn reach(&self) -> f32 {
        self.lit
            .iter()
            .map(|&lit| {
                if lit <= 0.0 {
                    0.0
                } else {
                    crate::anim::Motion::SlowEffects.at(lit * 0.3).min(1.0)
                }
            })
            .fold(0.0, f32::max)
    }

    /// Lit at once, with no growing in: for Performance mode and the first frame.
    pub fn settle(&mut self, speed: f64) {
        self.smooth = speed / 1_048_576.0;
        self.count = thread_count(self.smooth);
        self.wanted = self.count;
        for k in 0..THREADS {
            self.lit[k] = if k < self.count { 1.0 } else { 0.0 };
        }
    }
}

/// A number from 0 to 1 that is always the same for the same `seed` and `n`.
fn chance(seed: u64, n: u64) -> f32 {
    let mut x = seed ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^= x >> 33;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// A network's threads, from around `from` down into `to`. Each has its own place and its
/// own bend, always the same for that network (`seed`), so nothing reshuffles; `state` says
/// how far each is drawn in. With `beads`, a bead of the thread's own colour runs down each.
pub fn threads(
    p: &Painter,
    from: Pos2,
    to: Pos2,
    color: Color32,
    ink: Color32,
    state: &Threads,
    seed: u64,
    spread: f32,
    beads: bool,
) {
    let fall = to.y - from.y;
    // They have come together a little before the end, and run straight down the last stretch as
    // one: that is what shows that many become a single line.
    const BEND: f32 = 0.85;
    let meet = pos2(to.x, to.y - fall * (1.0 - BEND));
    // Over the lowest 38% of the picture every thread, and any bead on it, melts from its own
    // colour into the ink of the one line they make, so the join has no seam.
    let tint = |y: f32| -> Color32 {
        let k = (((y - from.y) / fall - 0.62) / 0.38).clamp(0.0, 1.0);
        crate::anim::mix(color, ink, k * k * (3.0 - 2.0 * k))
    };
    // A sheet of light under them, the wider and brighter the more threads are lit.
    let lit_sum: f32 = state.lit.iter().sum();
    if lit_sum > 0.0 {
        let weight = (lit_sum / 6.0).min(1.0);
        let (c1, c2) = (
            pos2(from.x, from.y + fall * 0.5),
            pos2(to.x, to.y - fall * 0.7),
        );
        let mid = |t: f32| -> Pos2 {
            let u = 1.0 - t;
            (from.to_vec2() * (u * u * u)
                + c1.to_vec2() * (3.0 * u * u * t)
                + c2.to_vec2() * (3.0 * u * t * t)
                + to.to_vec2() * (t * t * t))
                .to_pos2()
        };
        const ROWS: u32 = 26;
        let mut mesh = egui::Mesh::default();
        for r in 0..=ROWS {
            let t = r as f32 / ROWS as f32;
            let c = mid(t);
            let half = (spread * 0.5 + 8.0) * (1.0 - t).powf(1.4) + 1.0;
            mesh.colored_vertex(pos2(c.x - half, c.y), Color32::TRANSPARENT);
            mesh.colored_vertex(c, tint(c.y).gamma_multiply(weight * (0.05 + 0.3 * t * t)));
            mesh.colored_vertex(pos2(c.x + half, c.y), Color32::TRANSPARENT);
            if r > 0 {
                let b = r * 3;
                mesh.add_triangle(b - 3, b - 2, b);
                mesh.add_triangle(b - 2, b, b + 1);
                mesh.add_triangle(b - 2, b - 1, b + 1);
                mesh.add_triangle(b - 1, b + 1, b + 2);
            }
        }
        p.add(egui::Shape::mesh(mesh));
    }
    for k in 0..THREADS {
        let lit = state.lit[k];
        if lit <= 0.0 {
            continue;
        }
        let n = k as u64 * 8;
        // Where it leaves, how deep it sags and which way it leans: its own, for good.
        // The first thread leaves from the middle, right under the network; each one after
        // it a little further out, on alternate sides, so however many are lit they sit centred.
        // Each starts a touch higher or lower and a touch off its place: slightly random reads
        // better than a ruled line (both were tried).
        let out = ((k + 1) / 2) as f32 / (THREADS / 2) as f32;
        let side = if k % 2 == 1 { -1.0 } else { 1.0 };
        let start = pos2(
            from.x
                + side * out * spread * 0.5
                + if k == 0 {
                    0.0
                } else {
                    (chance(seed, n) - 0.5) * spread * 0.09
                },
            from.y + chance(seed, n + 1) * 5.0,
        );
        let sag = 0.3 + 0.42 * chance(seed, n + 2);
        let lean = (chance(seed, n + 3) - 0.5) * spread * if k == 0 { 0.25 } else { 0.9 };
        let grip = 0.55 + 0.3 * chance(seed, n + 4);
        let (c1, c2) = (
            pos2(start.x + lean, start.y + fall * sag),
            pos2(meet.x, meet.y - fall * grip),
        );
        let at = |t: f32| -> Pos2 {
            if t >= BEND {
                return meet + (to - meet) * ((t - BEND) / (1.0 - BEND));
            }
            let t = t / BEND;
            let u = 1.0 - t;
            (start.to_vec2() * (u * u * u)
                + c1.to_vec2() * (3.0 * u * u * t)
                + c2.to_vec2() * (3.0 * u * t * t)
                + meet.to_vec2() * (t * t * t))
                .to_pos2()
        };
        // It draws itself in from the network down, and fades as it does.
        const STEPS: usize = 30;
        let reach = crate::anim::Motion::SlowEffects.at(lit * 0.3).min(1.0);
        for i in 0..STEPS {
            let (a, b) = (i as f32 / STEPS as f32, (i + 1) as f32 / STEPS as f32);
            if a >= reach {
                break;
            }
            let (p0, p1) = (at(a), at(b.min(reach)));
            p.line_segment(
                [p0, p1],
                Stroke::new(1.5, tint(p1.y).gamma_multiply(lit * (0.32 + 0.6 * b))),
            );
        }
        p.circle_filled(start, 1.6, color.gamma_multiply(0.85 * lit));
        if beads && lit >= 1.0 {
            // Each bead starts somewhere of its own along the thread.
            let t = (state.bead[k] + chance(seed, n + 5)).fract();
            let eased = t * t * (3.0 - 2.0 * t);
            let glow = (t * std::f32::consts::PI).sin();
            let c = at(eased);
            p.circle_filled(c, 5.0, tint(c.y).gamma_multiply(0.15 * glow));
            p.circle_filled(c, 2.2, tint(c.y).gamma_multiply(glow));
        }
    }
}

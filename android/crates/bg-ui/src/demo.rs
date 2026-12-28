//! A stand-in engine for where bg-core cannot run yet (the phone, until the NDK is set up):
//! downloads move like real ones over the phone's Wi-Fi and mobile data, with speeds that
//! wander. It makes no network calls and writes nothing.

use crate::model::{Backend, Id, Item, Kind, NetInfo, NetKind, St};

const MB: f64 = 1_048_576.0;

struct Dl {
    item: Item,
    /// What each network brought, as fractions of bytes, kept in step with `item.by_network`.
    got: Vec<f64>,
}

struct Net {
    info: NetInfo,
    base: f64,
    wobble: f64,
    phase: f64,
}

pub struct Demo {
    downloads: Vec<Dl>,
    nets: Vec<Net>,
    next: Id,
    now: f64,
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo {
    pub fn new() -> Self {
        let net = |id: &str, name: &str, kind, base: f64, wobble, phase| Net {
            info: NetInfo {
                id: id.into(),
                name: name.into(),
                kind,
                speed: 0.0,
                selected: true,
                used: 0,
                over_limit: false,
                icon: None,
            },
            base: base * MB,
            wobble,
            phase,
        };
        Self {
            downloads: Vec::new(),
            nets: vec![
                net("wifi", "Wi-Fi", NetKind::Wifi, 6.5, 0.35, 0.0),
                net("mobile", "Mobile data", NetKind::Mobile, 2.6, 0.5, 1.7),
            ],
            next: 1,
            now: 0.0,
        }
    }

    /// A few downloads in different states, for pictures of a busy list.
    pub fn with_examples() -> Self {
        let mut d = Self::new();
        let _ = d.add(
            "magnet:?xt=urn:btih:08ada5a7a6183aae1e09d831df6748d566095a10&dn=Sintel",
            true,
        );
        let _ = d.add("https://www.youtube.com/watch?v=aqz-KE-bpKQ", true);
        let _ = d.add(
            "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.12.tar.xz",
            true,
        );
        if let Some(dl) = d.downloads.get_mut(2) {
            dl.item.done = dl.item.total.unwrap_or(0);
            dl.item.status = St::Done;
        }
        if let Some(dl) = d.downloads.get_mut(0) {
            dl.item.done = dl.item.total.unwrap_or(0) / 3;
        }
        d
    }

    fn running(&self) -> usize {
        self.downloads
            .iter()
            .filter(|d| d.item.status.active())
            .count()
    }
}

/// A made-up size for a link, always the same for the same link.
fn size_for(url: &str, kind: &Kind) -> u64 {
    let h = url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    });
    let (lo, hi) = match kind {
        Kind::Torrent => (600.0, 2400.0),
        Kind::YouTube => (40.0, 400.0),
        Kind::Social(_) => (8.0, 60.0),
        Kind::Direct => (20.0, 900.0),
    };
    ((lo + (h % 1000) as f64 / 1000.0 * (hi - lo)) * MB) as u64
}

impl Backend for Demo {
    fn step(&mut self, now: f64, dt: f64) {
        self.now = now;
        let running = self.running().max(1) as f64;
        for n in &mut self.nets {
            // Two slow waves and a quicker ripple, so the chart never looks ruled.
            let t = now + n.phase * 10.0;
            let swing =
                0.55 * (t * 0.21).sin() + 0.3 * (t * 0.57 + 1.3).sin() + 0.15 * (t * 1.9).sin();
            let busy = self.downloads.iter().any(|d| d.item.status.active());
            let target = if busy && n.info.selected {
                (n.base * (1.0 + n.wobble * swing)).max(0.0)
            } else {
                0.0
            };
            n.info.speed += (target - n.info.speed) * (dt * 2.0).min(1.0);
            if target == 0.0 && n.info.speed < 512.0 {
                n.info.speed = 0.0;
            }
        }
        let speeds: Vec<f64> = self.nets.iter().map(|n| n.info.speed / running).collect();
        for dl in &mut self.downloads {
            let it = &mut dl.item;
            if it.status == St::Starting && it.speed == 0.0 {
                it.status = St::Downloading;
            }
            if !it.status.active() {
                it.speed = 0.0;
                it.eta = None;
                continue;
            }
            let total = it.total.unwrap_or(0) as f64;
            let mut got = 0.0;
            for (i, s) in speeds.iter().enumerate() {
                let add = (s * dt).min(total - it.done as f64 - got).max(0.0);
                dl.got[i] += add;
                got += add;
            }
            it.done = (it.done as f64 + got) as u64;
            it.speed = speeds.iter().sum();
            it.by_network = self
                .nets
                .iter()
                .zip(&dl.got)
                .map(|(n, g)| (n.info.id.clone(), *g as u64))
                .collect();
            it.eta = (it.speed > 1.0).then(|| (total - it.done as f64) / it.speed);
            if it.done as f64 >= total {
                it.done = total as u64;
                it.status = St::Done;
                it.speed = 0.0;
                it.eta = None;
            }
        }
    }

    fn items(&self) -> Vec<Item> {
        // With every network switched off, running downloads wait (as the engine's do).
        let none = !self.nets.iter().any(|n| n.info.selected);
        self.downloads
            .iter()
            .map(|d| Item { waiting: none, ..d.item.clone() })
            .collect()
    }

    fn networks(&self) -> Vec<NetInfo> {
        self.nets.iter().map(|n| n.info.clone()).collect()
    }

    fn total_speed(&self) -> f64 {
        self.downloads.iter().map(|d| d.item.speed).sum()
    }

    fn add(&mut self, url: &str, start_now: bool) -> Result<Id, String> {
        let kind = self
            .check(url)
            .ok_or("BandwidthGoblin can't download this link")?;
        let id = self.next;
        self.next += 1;
        let name = match (&kind, crate::link::guess_name(url)) {
            (Kind::YouTube, _) => {
                "Big Buck Bunny 60fps 4K · Official Blender Foundation Short Film".to_owned()
            }
            (Kind::Social(_), _) => {
                "Launch from the pad: liftoff at dawn, filmed from 3 km away".to_owned()
            }
            (_, name) => name,
        };
        let total = size_for(url, &kind);
        self.downloads.push(Dl {
            item: Item {
                id,
                url: url.to_owned(),
                name,
                kind,
                status: if start_now { St::Starting } else { St::Queued },
                total: Some(total),
                done: 0,
                speed: 0.0,
                eta: None,
                by_network: Vec::new(),
                folder: "Downloads/BandwidthGoblin".into(),
                waiting: false,
                unanswered: false,
                networks: None,
            },
            got: vec![0.0; self.nets.len()],
        });
        Ok(id)
    }

    fn pause(&mut self, id: Id) {
        if let Some(d) = self.downloads.iter_mut().find(|d| d.item.id == id) {
            if matches!(d.item.status, St::Starting | St::Downloading | St::Queued) {
                d.item.status = St::Paused;
            }
        }
    }

    fn resume(&mut self, id: Id) {
        if let Some(d) = self.downloads.iter_mut().find(|d| d.item.id == id) {
            if matches!(d.item.status, St::Paused | St::Queued | St::Failed(_)) {
                d.item.status = St::Downloading;
            }
        }
    }

    fn pause_all(&mut self) {
        for d in &mut self.downloads {
            if matches!(d.item.status, St::Starting | St::Downloading | St::Queued) {
                d.item.status = St::Paused;
            }
        }
    }

    fn resume_all(&mut self) {
        for d in &mut self.downloads {
            if d.item.status == St::Paused {
                d.item.status = St::Downloading;
            }
        }
    }

    fn remove(&mut self, id: Id, _delete_files: bool) {
        self.downloads.retain(|d| d.item.id != id);
    }

    fn add_with(&mut self, url: &str, start_now: bool, choices: &crate::model::Choices) -> Result<Id, String> {
        let id = self.add(url, start_now)?;
        if let Some(d) = self.downloads.iter_mut().find(|d| d.item.id == id) {
            d.item.networks = choices.networks.clone();
        }
        Ok(id)
    }

    fn use_every_network(&mut self, id: Id) {
        if let Some(d) = self.downloads.iter_mut().find(|d| d.item.id == id) {
            d.item.networks = None;
        }
    }

    fn apply_prefs(&mut self, p: &crate::prefs::Prefs) {
        for n in &mut self.nets {
            n.info.selected = !p.nets.off.contains(&n.info.id);
        }
    }

    fn set_network(&mut self, id: &str, on: bool) {
        if let Some(n) = self.nets.iter_mut().find(|n| n.info.id == id) {
            n.info.selected = on;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_runs_pauses_and_finishes() {
        let mut d = Demo::new();
        let id = d.add("https://example.com/file.bin", true).unwrap();
        let mut now = 0.0;
        for _ in 0..20 {
            now += 0.1;
            d.step(now, 0.1);
        }
        let it = &d.items()[0];
        assert_eq!(it.status, St::Downloading);
        assert!(it.done > 0 && it.speed > 0.0);
        d.pause_all();
        d.step(now + 0.1, 0.1);
        assert_eq!(d.items()[0].status, St::Paused);
        d.resume(id);
        for _ in 0..20_000 {
            now += 0.5;
            d.step(now, 0.5);
        }
        assert_eq!(d.items()[0].status, St::Done);
        assert!(d.add("not a link", true).is_err());
    }
}

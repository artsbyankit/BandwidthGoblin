//! Numbers as people read them. Ported from the desktop app's `bg-desktop/src/fmt.rs`.

const KB: f64 = 1024.0;
const MB: f64 = KB * 1024.0;
const GB: f64 = MB * 1024.0;

fn unit_for(bytes: f64) -> (f64, &'static str) {
    // Just under a boundary rounds up to it, so the larger unit takes over there
    // ("1.0 MB", never "1024 KB").
    if bytes >= GB * 0.9995 {
        (GB, "GB")
    } else if bytes >= MB * 0.9995 {
        (MB, "MB")
    } else {
        (KB, "KB")
    }
}

fn number(value: f64) -> String {
    if value >= 99.95 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// "521.9 KB", "432 MB", "3.1 GB".
pub fn size(bytes: u64) -> String {
    let (div, unit) = unit_for(bytes as f64);
    format!("{} {unit}", number(bytes as f64 / div))
}

/// "0.7 of 3.1 GB": both numbers in the total's unit.
pub fn of(done: u64, total: u64) -> String {
    let (div, unit) = unit_for(total as f64);
    format!(
        "{} of {} {unit}",
        number(done as f64 / div),
        number(total as f64 / div)
    )
}

/// Speed split into number and unit: ("22.7", "MB/s").
pub fn speed_parts(bytes_per_sec: f64) -> (String, &'static str) {
    if bytes_per_sec >= MB * 0.1 {
        (format!("{:.1}", bytes_per_sec / MB), "MB/s")
    } else {
        (format!("{:.0}", bytes_per_sec / KB), "KB/s")
    }
}

pub fn speed(bytes_per_sec: f64) -> String {
    let (n, u) = speed_parts(bytes_per_sec);
    format!("{n} {u}")
}

/// A folder as people know it: its last two parts ("Download/BandwidthGoblin"), not the
/// system's whole path ("/storage/emulated/0/Download/BandwidthGoblin").
pub fn folder(path: &str) -> String {
    // A folder picked with the phone's picker: its name from the tree uri.
    if let Some(id) = path.strip_prefix("content://").and_then(|r| r.rsplit("/tree/").next()) {
        let id = id.replace("%3A", ":").replace("%3a", ":").replace("%2F", "/").replace("%2f", "/").replace("%20", " ");
        let name = id.split_once(':').map_or(id.as_str(), |(_, p)| p);
        return if name.is_empty() { "Phone storage".to_owned() } else { name.to_owned() };
    }
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    match parts.len() {
        0 => path.to_owned(),
        1 => parts[0].to_owned(),
        n => format!("{}/{}", parts[n - 2], parts[n - 1]),
    }
}

/// "About 30 sec left", or "Almost done" in its last second.
pub fn left(secs: f64) -> String {
    if secs < 1.5 {
        "Almost done".to_owned()
    } else {
        format!("About {} left", duration(secs))
    }
}

/// Time left, kept simple: "30 sec", "3 min", "1 h 30 min", "3 h".
pub fn duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 60 {
        format!("{s} sec")
    } else if s < 3600 {
        format!("{} min", s / 60)
    } else if s < 7200 {
        match s % 3600 / 60 {
            0 => "1 h".into(),
            m => format!("1 h {m} min"),
        }
    } else {
        format!("{} h", (s as f64 / 3600.0).round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_the_desktop() {
        assert_eq!(size(1023 * 1024 * 1024 + 900 * 1024 * 1024), "1.9 GB");
        assert_eq!(of(0, 5_700_000_000), "0.0 of 5.3 GB");
        assert_eq!(speed(28.2 * MB), "28.2 MB/s");
        assert_eq!(speed(20.0 * KB), "20 KB/s");
        assert_eq!(duration(245.0), "4 min");
        assert_eq!(duration(5400.0), "1 h 30 min");
    }
}

/// A share as a whole percent, never "100%" before it is all there (99.6% still says 99%).
pub fn percent(fraction: impl Into<f64>) -> String {
    let fraction: f64 = fraction.into();
    let p = if fraction >= 1.0 { 100.0 } else { (fraction.max(0.0) * 100.0).floor().min(99.0) };
    format!("{p:.0}%")
}

#[cfg(test)]
mod percent_tests {
    #[test]
    fn never_full_before_done() {
        assert_eq!(super::percent(0.996), "99%");
        assert_eq!(super::percent(1.0), "100%");
        assert_eq!(super::percent(0.0), "0%");
        assert_eq!(super::percent(0.4299), "42%");
    }
}

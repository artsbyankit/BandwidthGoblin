//! What to call a phone, modem or pocket router in a USB port, from what it says about itself: no list can
//! hold every model, but nearly every phone gives its name, and its maker's number when not.

/// What a USB device reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsbDevice {
    pub vendor: u16,
    pub product: String,
    /// The device's version, as binary-coded decimals. Apple puts the model in it: 13.02 is
    /// "iPhone13,2".
    pub version: u16,
}

/// Makers of phones, by their USB number (checked against the USB ID list, usb-ids.gowdy.us;
/// vivo isn't in it).
const MAKERS: [(u16, &str); 21] = [
    (0x04e8, "Samsung"),
    (0x18d1, "Google"),
    (0x2717, "Xiaomi"),
    (0x22d9, "OPPO"),
    (0x2a70, "OnePlus"),
    (0x2d95, "vivo"),
    (0x12d1, "Huawei"),
    (0x22b8, "Motorola"),
    (0x0fce, "Sony"),
    (0x1004, "LG"),
    (0x0bb4, "HTC"),
    (0x19d2, "ZTE"),
    (0x0b05, "ASUS"),
    (0x17ef, "Lenovo"),
    (0x0421, "Nokia"),
    (0x2e04, "Nokia"),
    (0x2ae5, "Fairphone"),
    (0x1bbb, "TCL"),
    (0x2a45, "Meizu"),
    (0x1782, "Android"),
    (0x0e8d, "Android"),
];

/// Makers of mobile modems and pocket routers.
const MODEM_MAKERS: [(u16, &str); 12] = [
    (0x1199, "Sierra"),
    (0x2c7c, "Quectel"),
    (0x1bc7, "Telit"),
    (0x1410, "Novatel"),
    (0x2357, "TP-Link"),
    (0x0846, "Netgear"),
    (0x2001, "D-Link"),
    (0x0af0, "Option"),
    (0x2cb7, "Fibocom"),
    (0x1e0e, "SIMCom"),
    (0x413c, "Dell"),
    (0x0f3d, "Netgear"),
];

/// Those that make as many plain adapters: called a modem only when it says it is one.
const ALSO_ADAPTERS: [&str; 4] = ["TP-Link", "Netgear", "D-Link", "Dell"];

/// Makers of the chips in plain LAN adapters: Realtek, ASIX, Aquantia, Microchip.
const LAN_MAKERS: [u16; 4] = [0x0bda, 0x0b95, 0x2eca, 0x0424];

const APPLE: u16 = 0x05ac;

/// The iPhones by Apple's own numbers ("iPhone13,2" is 13, 2).
const IPHONES: [(u8, u8, &str); 57] = [
    (4, 1, "4S"), (5, 1, "5"), (5, 2, "5"), (5, 3, "5c"), (5, 4, "5c"), (6, 1, "5s"), (6, 2, "5s"),
    (7, 1, "6 Plus"), (7, 2, "6"),
    (8, 1, "6s"), (8, 2, "6s Plus"), (8, 4, "SE"),
    (9, 1, "7"), (9, 2, "7 Plus"), (9, 3, "7"), (9, 4, "7 Plus"),
    (10, 1, "8"), (10, 2, "8 Plus"), (10, 3, "X"), (10, 4, "8"), (10, 5, "8 Plus"), (10, 6, "X"),
    (11, 2, "XS"), (11, 4, "XS Max"), (11, 6, "XS Max"), (11, 8, "XR"),
    (12, 1, "11"), (12, 3, "11 Pro"), (12, 5, "11 Pro Max"), (12, 8, "SE (2nd gen)"),
    (13, 1, "12 mini"), (13, 2, "12"), (13, 3, "12 Pro"), (13, 4, "12 Pro Max"),
    (14, 2, "13 Pro"), (14, 3, "13 Pro Max"), (14, 4, "13 mini"), (14, 5, "13"), (14, 6, "SE (3rd gen)"), (14, 7, "14"), (14, 8, "14 Plus"),
    (15, 2, "14 Pro"), (15, 3, "14 Pro Max"), (15, 4, "15"), (15, 5, "15 Plus"),
    (16, 1, "15 Pro"), (16, 2, "15 Pro Max"),
    (17, 1, "16 Pro"), (17, 2, "16 Pro Max"), (17, 3, "16"), (17, 4, "16 Plus"), (17, 5, "16e"),
    (18, 1, "17 Pro"), (18, 2, "17 Pro Max"), (18, 3, "17"), (18, 4, "Air"), (18, 5, "17e"),
];

impl UsbDevice {
    /// Whether it is a plain LAN adapter. Some speak the same language as phones do.
    pub fn is_lan_adapter(&self) -> bool {
        let product = self.product.to_lowercase();
        // (An Android phone may call itself "RNDIS/Ethernet Gadget".)
        let phone = self.name().is_some() || product.contains("rndis") || product.contains("gadget");
        !phone && (LAN_MAKERS.contains(&self.vendor) || ["ethernet", " lan", "gigabit", "gbe", "10/100"].iter().any(|word| product.contains(word)))
    }

    /// "iPhone 12", "Pixel 8", "Samsung phone", "Huawei modem"; `None` for anything else (an
    /// Ethernet adapter, say).
    pub fn name(&self) -> Option<String> {
        let product = tidy(&self.product);
        let lower = product.to_lowercase();
        if self.vendor == APPLE {
            if !lower.contains("iphone") {
                return lower.contains("ipad").then(|| "iPad".to_string());
            }
            let digits = |byte: u16| ((byte >> 4) * 10 + (byte & 15)) as u8;
            let (major, minor) = (digits(self.version >> 8), digits(self.version & 0xff));
            let model = IPHONES.iter().find(|(a, b, _)| (*a, *b) == (major, minor));
            return Some(model.map_or("iPhone".to_string(), |(.., name)| format!("iPhone {name}")));
        }
        // (2.5G is a speed of LAN adapters, not 5G.)
        let lower = lower.replace("2.5g", "");
        let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
        let is = |any: &[&str]| words.iter().any(|w| any.contains(w));
        let wired = is(&["lan", "ethernet", "gigabit", "gbe", "dock"]) || lower.contains("10/100");
        let what = if is(&["router", "mifi", "hotspot", "cpe", "webpocket", "aircard"]) {
            Some("router")
        } else if is(&["modem", "broadband", "hilink", "lte", "4g", "5g", "hspa", "wwan", "datacard", "dongle"]) || lower == "huawei mobile" {
            Some("modem")
        } else {
            None
        };
        let modems = MODEM_MAKERS.iter().find(|(id, _)| *id == self.vendor).map(|(_, name)| *name);
        if let Some(what) = what.or(modems.filter(|name| !wired && !ALSO_ADAPTERS.contains(name)).map(|_| "modem")) {
            let maker = modems.or(MAKERS.iter().find(|(id, _)| *id == self.vendor).map(|(_, name)| *name).filter(|name| *name != "Android"));
            return Some(maker.map_or(if what == "router" { "Pocket router".to_string() } else { "USB modem".to_string() }, |maker| format!("{maker} {what}")));
        }
        if wired && !lower.contains("rndis") {
            return None;
        }
        let maker = MAKERS.iter().find(|(id, _)| *id == self.vendor).map(|(_, name)| *name)?;
        // Plenty of phones give no more than "SAMSUNG_Android" or their chip's name.
        let says_nothing = lower.is_empty() || ["android", "rndis", "ethernet", "gadget", "usb", "tether", "interface", "composite", "-mtp", "qcom", "_sn:"].iter().any(|w| lower.contains(w));
        Some(if says_nothing { format!("{maker} phone") } else { product })
    }
}

/// A name off a device, fit to be shown: no control characters, not too long.
fn tidy(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c == '_' || c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control()).collect();
    // What is in brackets is about modes and chips.
    let plain = plain.split(['(', '[']).find(|part| !part.trim().is_empty()).unwrap_or("").to_string();
    let mut short = String::new();
    for word in plain.split_whitespace() {
        if !short.is_empty() && short.chars().count() + word.chars().count() >= 24 {
            break;
        }
        short = format!("{short} {}", word.chars().take(24).collect::<String>()).trim_start().to_string();
    }
    short
}

/// The USB device a network device belongs to, from Linux's /sys.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn usb_device(interface: &str) -> Option<UsbDevice> {
    let start = std::fs::canonicalize(format!("/sys/class/net/{interface}/device")).ok()?;
    let dir = start.ancestors().find(|dir| dir.join("idVendor").exists())?;
    let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap_or_default().trim().to_string();
    let number = |file: &str| u16::from_str_radix(&read(file), 16).unwrap_or(0);
    Some(UsbDevice { vendor: number("idVendor"), product: read("product"), version: number("bcdDevice") })
}

/// The USB devices that carry a network, by the network's device name (en5), from the text of
/// macOS's `ioreg -r -c IOUSBHostDevice -l -w0`: a tree, indented, with each part's properties
/// under its name.
#[cfg(any(target_os = "macos", test))]
pub fn parse_ioreg(text: &str) -> std::collections::HashMap<String, UsbDevice> {
    let mut found = std::collections::HashMap::new();
    // The USB devices the line is inside of, outermost first, with their depth.
    let mut inside: Vec<(usize, UsbDevice)> = Vec::new();
    let mut depth = 0;
    for line in text.lines() {
        if let Some(at) = line.find("+-o ") {
            depth = at;
            inside.retain(|(d, _)| *d < at);
            if line.contains("<class IOUSBHostDevice") {
                inside.push((at, UsbDevice::default()));
            }
            continue;
        }
        let Some((key, value)) = line.trim_start_matches([' ', '|']).split_once(" = ") else { continue };
        let Some((at, device)) = inside.last_mut() else { continue };
        let value = value.trim().trim_matches('"');
        if key == "\"BSD Name\"" {
            found.insert(value.to_string(), device.clone());
        } else if *at == depth {
            match key {
                "\"USB Product Name\"" => device.product = value.to_string(),
                "\"idVendor\"" => device.vendor = value.parse().unwrap_or(0),
                "\"bcdDevice\"" => device.version = value.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(vendor: u16, product: &str, version: u16) -> Option<String> {
        UsbDevice { vendor, product: product.into(), version }.name()
    }

    #[test]
    fn tells_a_lan_adapter_from_a_phone() {
        let is = |vendor, product: &str| UsbDevice { vendor, product: product.into(), version: 0 }.is_lan_adapter();
        assert!(is(0x0bda, "USB 10/100/1000 LAN") && is(0x1234, "2.5G Ethernet Adapter") && is(0x0b95, "AX88179A"));
        assert!(!is(0x04e8, "Galaxy S24") && !is(0x18d1, "Pixel 8") && !is(0x05ac, "iPhone") && !is(0x1234, "RNDIS/Ethernet Gadget"));
        // A phone maker's adapter is one too.
        assert!(is(0x17ef, "Lenovo USB-C to LAN"));
    }

    #[test]
    fn phones_are_called_by_their_names() {
        // As an iPhone reported itself on a real computer.
        assert_eq!(name(0x05ac, "iPhone", 0x1302).as_deref(), Some("iPhone 12"));
        assert_eq!(name(0x05ac, "iPhone", 0x1001).as_deref(), Some("iPhone 8"));
        assert_eq!(name(0x05ac, "iPhone", 0x9901).as_deref(), Some("iPhone"), "one from the future");
        assert_eq!(name(0x18d1, "Pixel 8", 0x0601).as_deref(), Some("Pixel 8"));
        assert_eq!(name(0x04e8, "SAMSUNG_Android", 0x0400).as_deref(), Some("Samsung phone"));
        assert_eq!(name(0x2717, "Redmi_Note  10\u{7}", 0).as_deref(), Some("Redmi Note 10"));
        assert_eq!(name(0x12d1, "HUAWEI_MOBILE", 0x0102).as_deref(), Some("Huawei modem"));
        assert_eq!(name(0x19d2, "ZTE Mobile Broadband", 0).as_deref(), Some("ZTE modem"));
        assert_eq!(name(0x0846, "Nighthawk Mobile Hotspot", 0).as_deref(), Some("Netgear router"));
        assert_eq!(name(0x2357, "USB 10/100/1000 LAN", 0), None);
        assert_eq!(name(0x0bda, "USB 10/100/1000 LAN", 0x3000), None, "an adapter is no phone");
    }

    #[test]
    fn the_usb_device_behind_a_mac_network_is_found() {
        let text = r#"
+-o Hub@1  <class IOUSBHostDevice, id 0x1>
  |   "USB Product Name" = "Hub"
  |   "idVendor" = 1507
  +-o Port@2  <class AppleUSB20HubPort, id 0x2>
  | +-o iPhone@2  <class IOUSBHostDevice, id 0x3>
  |   |   "bcdDevice" = 4866
  |   |   "USB Product Name" = "iPhone"
  |   |   "idVendor" = 1452
  |   +-o AppleUSBEthernet  <class AppleUSBEthernetHost, id 0x4>
  |     |   "idVendor" = 1
  |     +-o en5  <class IOEthernetInterface, id 0x5>
  |           "BSD Name" = "en5"
  +-o Mouse@3  <class IOUSBHostDevice, id 0x6>
        "USB Product Name" = "Mouse"
"#;
        let found = parse_ioreg(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found["en5"].name().as_deref(), Some("iPhone 12"));
    }

    /// BG_USB_IDS=<the USB ID list> prints what every device in it would be called (a manual check).
    #[test]
    fn everything_in_the_list() {
        let Ok(path) = std::env::var("BG_USB_IDS") else { return };
        let mut vendor = 0;
        for line in String::from_utf8_lossy(&std::fs::read(path).unwrap()).lines().take_while(|l| !l.starts_with("C 00")) {
            let (id, words) = line.trim().split_once("  ").unwrap_or(("", ""));
            let Ok(id) = u16::from_str_radix(id, 16) else { continue };
            if !line.starts_with('\t') {
                vendor = id;
            } else if let Some(name) = name(vendor, words, 0) {
                println!("NAMED {vendor:04x}:{id:04x}\t{words}\t{name}");
            }
        }
    }
}

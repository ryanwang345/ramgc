//! Cross-platform connected I/O device collector (Display, Audio, USB, Thunderbolt/USB4, Wired I/O).
//!
//! - **macOS**: combines `ioreg -c IOUSBHostDevice -r -l` (fast USB 2/3/3.1 device tree with speed
//!   and serial numbers — `SPUSBDataType` is empty on macOS 27!) with
//!   `system_profiler -json SPDisplaysDataType SPAudioDataType SPThunderboltDataType` (~0.2s).
//! - **Linux**: scans `/sys/bus/usb/devices` and `/sys/class/drm` directly (zero subprocesses).

use crate::state::{IoDevice, IoDeviceKind, IoDevicesSnapshot};

/// Collect connected displays, audio devices, USB peripherals/hubs, and Thunderbolt/USB4 buses.
pub fn scan_io_devices() -> IoDevicesSnapshot {
    #[cfg(target_os = "macos")]
    {
        let mut devices = Vec::new();

        // 1. Displays, Audio & Thunderbolt/USB4 via system_profiler JSON (~200ms)
        if let Ok(out) = std::process::Command::new("/usr/sbin/system_profiler")
            .args([
                "-json",
                "SPDisplaysDataType",
                "SPAudioDataType",
                "SPThunderboltDataType",
            ])
            .output()
            .or_else(|_| {
                std::process::Command::new("system_profiler")
                    .args([
                        "-json",
                        "SPDisplaysDataType",
                        "SPAudioDataType",
                        "SPThunderboltDataType",
                    ])
                    .output()
            })
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                devices.extend(parse_sp_io_json(&text));
            }
        }

        // 2. USB devices via `ioreg -c IOUSBHostDevice -r -l` (works on macOS 27 where SPUSBDataType is empty)
        if let Ok(out) = std::process::Command::new("/usr/sbin/ioreg")
            .args(["-c", "IOUSBHostDevice", "-r", "-l"])
            .output()
            .or_else(|_| {
                std::process::Command::new("ioreg")
                    .args(["-c", "IOUSBHostDevice", "-r", "-l"])
                    .output()
            })
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                devices.extend(parse_ioreg_usb_devices(&text));
            }
        }

        sort_io_devices(&mut devices);
        IoDevicesSnapshot { devices }
    }

    #[cfg(target_os = "linux")]
    {
        let mut devices = scan_linux_usb();
        devices.extend(scan_linux_drm());
        sort_io_devices(&mut devices);
        IoDevicesSnapshot { devices }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        IoDevicesSnapshot::default()
    }
}

/// Sort order: Connected Display -> Connected Audio -> USB peripherals -> USB Hubs -> TB/USB4 buses.
pub fn sort_io_devices(devices: &mut [IoDevice]) {
    let rank = |d: &IoDevice| -> u8 {
        match (d.kind, d.connected, d.is_hub) {
            (IoDeviceKind::Display, true, _) => 0,
            (IoDeviceKind::Audio, true, _) => 1,
            (IoDeviceKind::Usb, true, false) => 2,
            (IoDeviceKind::Thunderbolt, true, _) => 3,
            (IoDeviceKind::Usb, true, true) => 4,
            (IoDeviceKind::Thunderbolt, false, _) => 5,
            _ => 6,
        }
    };
    devices.sort_by(|a, b| {
        rank(a).cmp(&rank(b)).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
}

fn usb_speed_label(code: i64) -> &'static str {
    match code {
        0 => "1.5 Mbps",
        1 => "12 Mbps",
        2 => "480 Mbps",
        3 => "5 Gbps",
        4 => "10 Gbps",
        5 => "20 Gbps",
        _ => "-",
    }
}

fn usb_gen_label(code: i64) -> &'static str {
    match code {
        0 => "USB 1.0",
        1 => "USB 1.1",
        2 => "USB 2.0",
        3 => "USB 3.0",
        4 => "USB 3.1",
        5 => "USB 3.2",
        _ => "USB",
    }
}

/// Parse `system_profiler -json SPDisplaysDataType SPAudioDataType SPThunderboltDataType`.
pub fn parse_sp_io_json(json_str: &str) -> Vec<IoDevice> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    // Displays
    if let Some(gpus) = root.get("SPDisplaysDataType").and_then(|v| v.as_array()) {
        for gpu in gpus {
            if let Some(ndrvs) = gpu.get("spdisplays_ndrvs").and_then(|v| v.as_array()) {
                for nd in ndrvs {
                    let name = nd
                        .get("_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Display")
                        .trim()
                        .to_string();
                    let res = nd
                        .get("_spdisplays_resolution")
                        .and_then(|v| v.as_str())
                        .unwrap_or("-")
                        .replace(" x ", "×")
                        .replace(".00Hz", "Hz");
                    let conn = nd
                        .get("spdisplays_connection_type")
                        .and_then(|v| v.as_str())
                        .map(|s| {
                            if s.contains("internal") {
                                "Built-in"
                            } else if s.contains("displayport") {
                                "DP"
                            } else if s.contains("hdmi") {
                                "HDMI"
                            } else {
                                s
                            }
                        })
                        .unwrap_or("Display");
                    out.push(IoDevice {
                        kind: IoDeviceKind::Display,
                        name,
                        connected: true,
                        vendor: None,
                        transport: conn.to_string(),
                        speed_or_spec: res,
                        detail: String::new(),
                        is_hub: false,
                    });
                }
            }
        }
    }

    // Audio
    if let Some(audio_arr) = root.get("SPAudioDataType").and_then(|v| v.as_array()) {
        for grp in audio_arr {
            if let Some(items) = grp.get("_items").and_then(|v| v.as_array()) {
                for it in items {
                    let name = it
                        .get("_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Audio")
                        .trim()
                        .to_string();
                    let tr_raw = it
                        .get("coreaudio_device_transport")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let tr = if tr_raw.contains("hdmi") {
                        "HDMI"
                    } else if tr_raw.contains("displayport") {
                        "DP"
                    } else if tr_raw.contains("builtin") {
                        "Built-in"
                    } else if tr_raw.contains("usb") {
                        "USB"
                    } else if tr_raw.contains("bluetooth") {
                        "BT"
                    } else {
                        "Audio"
                    };
                    let out_ch = it.get("coreaudio_device_output").and_then(|v| v.as_u64());
                    let in_ch = it.get("coreaudio_device_input").and_then(|v| v.as_u64());
                    let spec = match (out_ch, in_ch) {
                        (Some(o), Some(i)) if o > 0 && i > 0 => format!("{}out/{}in", o, i),
                        (Some(o), _) if o > 0 => format!("{}ch Out", o),
                        (_, Some(i)) if i > 0 => format!("{}ch In", i),
                        _ => "-".to_string(),
                    };
                    let sr = it
                        .get("coreaudio_device_srate")
                        .and_then(|v| v.as_u64())
                        .map(|r| format!("{} kHz", r / 1000))
                        .unwrap_or_default();
                    out.push(IoDevice {
                        kind: IoDeviceKind::Audio,
                        name,
                        connected: true,
                        vendor: it
                            .get("coreaudio_device_manufacturer")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        transport: tr.to_string(),
                        speed_or_spec: spec,
                        detail: sr,
                        is_hub: false,
                    });
                }
            }
        }
    }

    // Thunderbolt / USB4 buses
    if let Some(tbs) = root.get("SPThunderboltDataType").and_then(|v| v.as_array()) {
        for bus in tbs {
            let raw_name = bus
                .get("_name")
                .and_then(|v| v.as_str())
                .unwrap_or("TB Bus");
            let label = if let Some(idx) = raw_name.rsplit('_').next() {
                format!("Thunderbolt/USB4 Bus {}", idx)
            } else {
                raw_name.to_string()
            };
            let items = bus
                .get("_items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if items.is_empty() {
                out.push(IoDevice {
                    kind: IoDeviceKind::Thunderbolt,
                    name: label,
                    connected: false,
                    vendor: None,
                    transport: "TB/USB4".to_string(),
                    speed_or_spec: "Idle".to_string(),
                    detail: String::new(),
                    is_hub: false,
                });
            } else {
                for sub in items {
                    let sname = sub
                        .get("_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("TB Device")
                        .to_string();
                    let speed = sub
                        .get("current_speed_key")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Connected")
                        .to_string();
                    out.push(IoDevice {
                        kind: IoDeviceKind::Thunderbolt,
                        name: sname,
                        connected: true,
                        vendor: sub
                            .get("vendor_name")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        transport: "TB/USB4".to_string(),
                        speed_or_spec: speed,
                        detail: label.clone(),
                        is_hub: false,
                    });
                }
            }
        }
    }

    out
}

#[derive(Default)]
struct UsbBuilder {
    name: Option<String>,
    vendor: Option<String>,
    vid: Option<i64>,
    pid: Option<i64>,
    serial: Option<String>,
    speed: Option<i64>,
    dev_class: Option<i64>,
}

impl UsbBuilder {
    fn finish(self) -> Option<IoDevice> {
        let name = self.name?;
        let is_hub = self.dev_class == Some(9) || name.to_ascii_lowercase().contains("hub");
        let speed_code = self.speed.unwrap_or(-1);
        let mut detail_parts = Vec::new();
        if let (Some(v), Some(p)) = (self.vid, self.pid) {
            detail_parts.push(format!("0x{:04X}:0x{:04X}", v, p));
        }
        if let Some(sn) = self.serial {
            if !sn.trim_matches('0').is_empty() {
                detail_parts.push(format!("S/N {}", sn));
            }
        }
        Some(IoDevice {
            kind: IoDeviceKind::Usb,
            name,
            connected: true,
            vendor: self.vendor,
            transport: usb_gen_label(speed_code).to_string(),
            speed_or_spec: usb_speed_label(speed_code).to_string(),
            detail: detail_parts.join(" · "),
            is_hub,
        })
    }
}

/// Parse `ioreg -c IOUSBHostDevice -r -l` into deduplicated USB devices (skipping duplicate child interfaces).
pub fn parse_ioreg_usb_devices(output: &str) -> Vec<IoDevice> {
    let mut stack: Vec<(usize, UsbBuilder)> = Vec::new();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for line in output.lines() {
        let indent = line
            .bytes()
            .take_while(|&b| b == b' ' || b == b'|')
            .count();
        let trimmed = line[indent..].trim_end();

        if trimmed.starts_with("+-o ") {
            while let Some((top_ind, _)) = stack.last() {
                if indent <= *top_ind {
                    if let Some((_, b)) = stack.pop() {
                        if let Some(dev) = b.finish() {
                            let key = (dev.name.clone(), dev.detail.clone(), dev.transport.clone());
                            if seen.insert(key) {
                                out.push(dev);
                            }
                        }
                    }
                } else {
                    break;
                }
            }
            if trimmed.contains("<class IOUSBHostDevice") {
                let raw_name = trimmed
                    .trim_start_matches("+-o ")
                    .split("  <class")
                    .next()
                    .unwrap_or("")
                    .split('@')
                    .next()
                    .unwrap_or("")
                    .trim();
                let mut b = UsbBuilder::default();
                if !raw_name.is_empty() {
                    b.name = Some(raw_name.to_string());
                }
                stack.push((indent, b));
            }
            continue;
        }

        // Only attach direct properties belonging to the topmost IOUSBHostDevice (not nested interfaces!)
        if let Some((top_ind, cur)) = stack.last_mut() {
            // Direct IOUSBHostDevice properties live at indent <= top_ind + 8 before any sub-node overrides
            if indent > *top_ind + 8 {
                continue;
            }
            if let Some(v) = extract_str(trimmed, "\"USB Product Name\"") {
                cur.name = Some(v.to_string());
            } else if let Some(v) = extract_str(trimmed, "\"USB Vendor Name\"") {
                cur.vendor = Some(v.to_string());
            } else if let Some(v) = extract_str(trimmed, "\"USB Serial Number\"") {
                cur.serial = Some(v.to_string());
            } else if let Some(v) = extract_int(trimmed, "\"idVendor\"") {
                cur.vid = Some(v);
            } else if let Some(v) = extract_int(trimmed, "\"idProduct\"") {
                cur.pid = Some(v);
            } else if let Some(v) = extract_int(trimmed, "\"Device Speed\"") {
                cur.speed = Some(v);
            } else if let Some(v) = extract_int(trimmed, "\"bDeviceClass\"") {
                cur.dev_class = Some(v);
            }
        }
    }

    while let Some((_, b)) = stack.pop() {
        if let Some(dev) = b.finish() {
            let key = (dev.name.clone(), dev.detail.clone(), dev.transport.clone());
            if seen.insert(key) {
                out.push(dev);
            }
        }
    }

    // Hide Apple's internal root hub entries so user sees real plugged hubs/peripherals first
    out.retain(|d| {
        !(d.is_hub
            && d.vendor.as_deref() == Some("Apple")
            && (d.name == "USB2.0 Hub" || d.name == "USB3.1 Hub"))
    });
    out
}

fn extract_str<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    rest.strip_prefix('"')?.strip_suffix('"')
}

fn extract_int(line: &str, key: &str) -> Option<i64> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    rest.parse::<i64>().ok()
}

#[cfg(target_os = "linux")]
fn scan_linux_usb() -> Vec<IoDevice> {
    let Ok(entries) = std::fs::read_dir("/sys/bus/usb/devices") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(prod) = std::fs::read_to_string(p.join("product")) else {
            continue;
        };
        let name = prod.trim().to_string();
        if name.is_empty() || name.contains("Host Controller") {
            continue;
        }
        let vendor = std::fs::read_to_string(p.join("manufacturer"))
            .ok()
            .map(|s| s.trim().to_string());
        let speed = std::fs::read_to_string(p.join("speed"))
            .ok()
            .map(|s| format!("{} Mbps", s.trim()))
            .unwrap_or_else(|| "-".to_string());
        let is_hub = name.to_ascii_lowercase().contains("hub");
        out.push(IoDevice {
            kind: IoDeviceKind::Usb,
            name,
            connected: true,
            vendor,
            transport: "USB".to_string(),
            speed_or_spec: speed,
            detail: String::new(),
            is_hub,
        });
    }
    out
}

#[cfg(target_os = "linux")]
fn scan_linux_drm() -> Vec<IoDevice> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.contains('-') {
            continue;
        }
        let status = std::fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        if status.trim() == "connected" {
            out.push(IoDevice {
                kind: IoDeviceKind::Display,
                name: fname,
                connected: true,
                vendor: None,
                transport: "DRM".to_string(),
                speed_or_spec: "Connected".to_string(),
                detail: String::new(),
                is_hub: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sp_io_and_ioreg_usb() {
        let sp = r#"{
  "SPDisplaysDataType": [{
    "spdisplays_ndrvs": [{
      "_name": "MAG274UPF",
      "_spdisplays_resolution": "1920 x 1080 @ 120.00Hz"
    }]
  }],
  "SPAudioDataType": [{
    "_items": [
      {"_name": "MAG274UPF", "coreaudio_device_output": 2, "coreaudio_device_transport": "coreaudio_device_type_hdmi"},
      {"_name": "Mac mini Speakers", "coreaudio_device_output": 2, "coreaudio_device_transport": "coreaudio_device_type_builtin"}
    ]
  }],
  "SPThunderboltDataType": [
    {"_name": "thunderboltusb4_bus_0", "_items": []}
  ]
}"#;
        let mut devs = parse_sp_io_json(sp);
        let usb_raw = r#"
+-o USB3.1 Hub@03200000  <class IOUSBHostDevice, id 0x1>
  |   "bDeviceClass" = 9
  |   "USB Vendor Name" = "Apple"
  |   "USB Product Name" = "USB3.1 Hub"
  |   "Device Speed" = 4
  +-o usb3-hub-port1@03210000  <class AppleUSB30HubPort, id 0x2>
    +-o AX88179A@03211000  <class IOUSBHostDevice, id 0x3>
      |   "bDeviceClass" = 0
      |   "USB Vendor Name" = "ASIX"
      |   "USB Product Name" = "AX88179A"
      |   "Device Speed" = 3
      |   "idVendor" = 2965
      |   "idProduct" = 6032
      |   "USB Serial Number" = "0068DA73A9A75E"
"#;
        devs.extend(parse_ioreg_usb_devices(usb_raw));
        sort_io_devices(&mut devs);

        assert_eq!(devs.len(), 5);
        assert_eq!(devs[0].kind, IoDeviceKind::Display);
        assert_eq!(devs[0].speed_or_spec, "1920×1080 @ 120Hz");
        assert_eq!(devs[1].name, "Mac mini Speakers");
        assert_eq!(devs[2].name, "MAG274UPF");
        assert_eq!(devs[3].name, "AX88179A");
        assert_eq!(devs[3].speed_or_spec, "5 Gbps");
        assert_eq!(devs[3].transport, "USB 3.0");
        assert_eq!(devs[4].kind, IoDeviceKind::Thunderbolt);
        assert!(!devs[4].connected);
    }
}

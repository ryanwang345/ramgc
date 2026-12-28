//! Cross-platform Bluetooth controller & device telemetry collector (zero sudo required).
//!
//! - **macOS**: parses `system_profiler -json SPBluetoothDataType` (~100ms) for controller state,
//!   connected/paired/nearby devices, RSSI, firmware, serials & services, enriches connected BLE
//!   HID peripherals with live `ReportInterval` (polling rate in Hz) from `ioreg -c IOHIDUserDevice`,
//!   and reads **real accessory battery percentages** from `/usr/bin/pmset -g accps` (~8ms — works
//!   for third-party Logitech/ASUS/etc. BLE devices as well as AirPods Left/Right/Case!).
//! - **Linux**: inspects `/sys/class/bluetooth/` and parses `bluetoothctl` output if available.

use crate::state::{BluetoothController, BluetoothDevice, BluetoothSnapshot};
use std::collections::HashMap;

/// Collect current Bluetooth controller state and all known/connected/nearby devices.
pub fn scan_bluetooth() -> Option<BluetoothSnapshot> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/sbin/system_profiler")
            .args(["-json", "SPBluetoothDataType"])
            .output()
            .or_else(|_| {
                std::process::Command::new("system_profiler")
                    .args(["-json", "SPBluetoothDataType"])
                    .output()
            })
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut snap = parse_bluetooth_json(&text)?;

        // Enrich connected BLE HID devices with polling rate (`ReportInterval`) & battery if present.
        if let Ok(io_out) = std::process::Command::new("/usr/sbin/ioreg")
            .args(["-c", "IOHIDUserDevice", "-r", "-l"])
            .output()
            .or_else(|_| {
                std::process::Command::new("ioreg")
                    .args(["-c", "IOHIDUserDevice", "-r", "-l"])
                    .output()
            })
        {
            if io_out.status.success() {
                let io_text = String::from_utf8_lossy(&io_out.stdout);
                let extras = parse_ioreg_hid_entries(&io_text);
                apply_hid_extras(&mut snap.devices, &extras);
            }
        }

        // Enrich Bluetooth accessory battery percentages via `/usr/bin/pmset -g accps` (~8ms).
        if let Ok(batt_out) = std::process::Command::new("/usr/bin/pmset")
            .args(["-g", "accps"])
            .output()
            .or_else(|_| std::process::Command::new("pmset").args(["-g", "accps"]).output())
        {
            if batt_out.status.success() {
                let batt_text = String::from_utf8_lossy(&batt_out.stdout);
                let acc_batts = parse_pmset_accps(&batt_text);
                apply_accessory_batteries(&mut snap.devices, &acc_batts);
            }
        }

        sort_bt_devices(&mut snap.devices);
        Some(snap)
    }

    #[cfg(target_os = "linux")]
    {
        scan_linux_bluetooth()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// Normalize Bluetooth MAC addresses (`e8-f2-c1-29-25-fb` or `e8:f2:c1:29:25:fb`) to uppercase colon form.
pub fn normalize_bt_addr(raw: &str) -> String {
    raw.trim()
        .replace('-', ":")
        .to_ascii_uppercase()
}

/// Parse percentage strings like `"85%"`, `"100"`, `"72 %"` into `0..=100`.
pub fn parse_percent_u8(raw: &str) -> Option<u8> {
    let digits: String = raw
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u8>().ok().filter(|&v| v <= 100)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HidExtra {
    pub report_interval_us: Option<u32>,
    pub battery_pct: Option<u8>,
    pub transport: Option<String>,
}

/// Parse `ioreg -c IOHIDUserDevice -r -l` output into a map keyed by normalized BT address.
pub fn parse_ioreg_hid_entries(output: &str) -> HashMap<String, HidExtra> {
    let mut map: HashMap<String, HidExtra> = HashMap::new();
    let mut cur_addr: Option<String> = None;
    let mut cur_extra = HidExtra::default();

    let flush = |addr: &mut Option<String>, extra: &mut HidExtra, out: &mut HashMap<String, HidExtra>| {
        if let Some(a) = addr.take() {
            let entry = out.entry(a).or_default();
            if extra.report_interval_us.is_some() && entry.report_interval_us.is_none() {
                entry.report_interval_us = extra.report_interval_us;
            }
            if extra.battery_pct.is_some() && entry.battery_pct.is_none() {
                entry.battery_pct = extra.battery_pct;
            }
            if extra.transport.is_some() && entry.transport.is_none() {
                entry.transport = extra.transport.clone();
            }
        }
        *extra = HidExtra::default();
    };

    for line in output.lines() {
        let t = line
            .trim_start_matches(|c: char| c.is_whitespace() || c == '|')
            .trim_end();
        if t.starts_with("+-o IOHIDUserDevice") {
            flush(&mut cur_addr, &mut cur_extra, &mut map);
            continue;
        }
        if let Some(val) = extract_ioreg_str(t, "\"DeviceAddress\"") {
            cur_addr = Some(normalize_bt_addr(val));
        } else if let Some(val) = extract_ioreg_str(t, "\"Transport\"") {
            if cur_extra.transport.is_none() {
                cur_extra.transport = Some(val.to_string());
            }
        } else if let Some(val) = extract_ioreg_int(t, "\"ReportInterval\"") {
            if cur_extra.report_interval_us.is_none() && val > 0 {
                cur_extra.report_interval_us = u32::try_from(val).ok();
            }
        } else if let Some(val) = extract_ioreg_int(t, "\"BatteryPercent\"") {
            if (0..=100).contains(&val) {
                cur_extra.battery_pct = Some(val as u8);
            }
        }
    }
    flush(&mut cur_addr, &mut cur_extra, &mut map);
    map
}

fn extract_ioreg_str<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner)
}

fn extract_ioreg_int(line: &str, key: &str) -> Option<i64> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    rest.parse::<i64>().ok()
}

fn apply_hid_extras(devices: &mut [BluetoothDevice], extras: &HashMap<String, HidExtra>) {
    for d in devices {
        if let Some(ex) = extras.get(&normalize_bt_addr(&d.address)) {
            if d.report_interval_us.is_none() {
                d.report_interval_us = ex.report_interval_us;
            }
            if d.battery_main.is_none() {
                d.battery_main = ex.battery_pct;
            }
            if d.transport.is_none() {
                d.transport = ex.transport.clone();
            }
        }
    }
}

/// Extract service names from strings like `"0x400020 < HID BLE >"`.
fn parse_services_tokens(raw: &str) -> Vec<String> {
    let inner = raw
        .split('<')
        .nth(1)
        .and_then(|s| s.split('>').next())
        .unwrap_or(raw);
    inner
        .split_whitespace()
        .filter(|s| !s.is_empty() && !s.starts_with("0x"))
        .map(str::to_string)
        .collect()
}

/// Parse `system_profiler -json SPBluetoothDataType` into a [`BluetoothSnapshot`].
pub fn parse_bluetooth_json(json_str: &str) -> Option<BluetoothSnapshot> {
    let root: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let arr = root.get("SPBluetoothDataType")?.as_array()?;
    let top = arr.first()?;

    let controller = top.get("controller_properties").and_then(|cp| {
        let obj = cp.as_object()?;
        let str_of = |k: &str| {
            obj.get(k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let state_raw = str_of("controller_state").unwrap_or_default();
        let state_on = state_raw.eq_ignore_ascii_case("attrib_on")
            || state_raw.eq_ignore_ascii_case("on");
        let disc_raw = str_of("controller_discoverable").unwrap_or_default();
        let discoverable = disc_raw.eq_ignore_ascii_case("attrib_on")
            || disc_raw.eq_ignore_ascii_case("on");
        let supported_services = str_of("controller_supportedServices")
            .map(|s| parse_services_tokens(&s))
            .unwrap_or_default();

        Some(BluetoothController {
            address: str_of("controller_address").unwrap_or_else(|| "-".to_string()),
            state_on,
            chipset: str_of("controller_chipset"),
            discoverable,
            firmware: str_of("controller_firmwareVersion"),
            transport: str_of("controller_transport"),
            vendor: str_of("controller_vendorID"),
            product_id: str_of("controller_productID"),
            supported_services,
        })
    });

    let mut devices = Vec::new();
    let parse_group = |key: &str, connected: bool, out: &mut Vec<BluetoothDevice>| {
        let Some(list) = top.get(key).and_then(|v| v.as_array()) else {
            return;
        };
        for item in list {
            let Some(entry_map) = item.as_object() else {
                continue;
            };
            for (name, val) in entry_map {
                let Some(props) = val.as_object() else {
                    continue;
                };
                let str_of = |k: &str| {
                    props
                        .get(k)
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                };
                let rssi_dbm = props.get("device_rssi").and_then(|v| {
                    v.as_i64()
                        .map(|n| n as i32)
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i32>().ok()))
                });
                let services = str_of("device_services");
                let transport = services.as_deref().and_then(|s| {
                    if s.contains("BLE") {
                        Some("BLE".to_string())
                    } else if s.contains("A2DP") || s.contains("HFP") || s.contains("SCO") {
                        Some("Classic Audio".to_string())
                    } else {
                        None
                    }
                });
                out.push(BluetoothDevice {
                    name: name.trim().to_string(),
                    address: str_of("device_address")
                        .map(|a| normalize_bt_addr(&a))
                        .unwrap_or_else(|| "-".to_string()),
                    connected,
                    minor_type: str_of("device_minorType"),
                    vendor_id: str_of("device_vendorID"),
                    product_id: str_of("device_productID"),
                    firmware: str_of("device_firmwareVersion"),
                    case_version: str_of("device_caseVersion"),
                    serial_number: str_of("device_serialNumber"),
                    serial_left: str_of("device_serialNumberLeft"),
                    serial_right: str_of("device_serialNumberRight"),
                    services,
                    rssi_dbm,
                    battery_main: str_of("device_batteryLevelMain").and_then(|s| parse_percent_u8(&s)),
                    battery_left: str_of("device_batteryLevelLeft").and_then(|s| parse_percent_u8(&s)),
                    battery_right: str_of("device_batteryLevelRight").and_then(|s| parse_percent_u8(&s)),
                    battery_case: str_of("device_batteryLevelCase").and_then(|s| parse_percent_u8(&s)),
                    report_interval_us: None,
                    transport,
                });
            }
        }
    };

    parse_group("device_connected", true, &mut devices);
    parse_group("device_not_connected", false, &mut devices);
    sort_bt_devices(&mut devices);

    Some(BluetoothSnapshot {
        controller,
        devices,
    })
}

/// Normalize Bluetooth names for resilient matching across MacRoman/UTF-8 smart quotes & spaces.
pub fn canonical_bt_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Parsed battery reading from `/usr/bin/pmset -g accps`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessoryBattery {
    pub raw_name: String,
    pub pct: u8,
}

/// Parse `/usr/bin/pmset -g accps` lines like:
/// ` -MX Anywhere 3S (id=59840952)	25%; `
/// ` -Xiaochen’s AirPods Pro #2 Case (id=54860251)	87%; discharging present: true`
pub fn parse_pmset_accps(output: &str) -> Vec<AccessoryBattery> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let Some(after_dash) = trimmed.strip_prefix('-') else {
            continue;
        };
        let Some((name_part, rest)) = after_dash.split_once('\t') else {
            continue;
        };
        let name = name_part
            .split(" (id=")
            .next()
            .unwrap_or(name_part)
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        if let Some(pct) = parse_percent_u8(rest) {
            out.push(AccessoryBattery {
                raw_name: name,
                pct,
            });
        }
    }
    out
}

/// Attach `pmset -g accps` accessory battery levels (main, Left, Right, Case) onto matching devices.
pub fn apply_accessory_batteries(devices: &mut [BluetoothDevice], batts: &[AccessoryBattery]) {
    for b in batts {
        let key = canonical_bt_name(&b.raw_name);
        if key.is_empty() {
            continue;
        }
        for d in devices.iter_mut() {
            let dk = canonical_bt_name(&d.name);
            if dk.is_empty() {
                continue;
            }
            if key == dk {
                d.battery_main = Some(b.pct);
            } else if key == format!("{}case", dk) {
                d.battery_case = Some(b.pct);
            } else if key == format!("{}left", dk) {
                d.battery_left = Some(b.pct);
            } else if key == format!("{}right", dk) {
                d.battery_right = Some(b.pct);
            }
        }
    }
}

/// Order: Connected first, then nearby (RSSI) or battery-reporting devices, then offline A–Z.
pub fn sort_bt_devices(devices: &mut [BluetoothDevice]) {
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.rssi_dbm.is_some().cmp(&a.rssi_dbm.is_some()))
            .then_with(|| match (a.rssi_dbm, b.rssi_dbm) {
                (Some(ra), Some(rb)) => rb.cmp(&ra),
                _ => std::cmp::Ordering::Equal,
            })
            .then_with(|| b.battery_summary().is_some().cmp(&a.battery_summary().is_some()))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
}

#[cfg(target_os = "linux")]
fn scan_linux_bluetooth() -> Option<BluetoothSnapshot> {
    let mut controller = None;
    if let Ok(entries) = std::fs::read_dir("/sys/class/bluetooth") {
        for entry in entries.flatten() {
            let p = entry.path();
            let addr = std::fs::read_to_string(p.join("address"))
                .ok()
                .map(|s| normalize_bt_addr(&s));
            if let Some(address) = addr {
                controller = Some(BluetoothController {
                    address,
                    state_on: true,
                    chipset: entry.file_name().to_str().map(str::to_string),
                    discoverable: false,
                    firmware: None,
                    transport: Some("HCI".to_string()),
                    vendor: None,
                    product_id: None,
                    supported_services: Vec::new(),
                });
                break;
            }
        }
    }

    let mut devices = Vec::new();
    if let Ok(out) = std::process::Command::new("bluetoothctl")
        .arg("devices")
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                // Format: `Device AA:BB:CC:DD:EE:FF Name`
                let Some(rest) = line.trim().strip_prefix("Device ") else {
                    continue;
                };
                let mut parts = rest.splitn(2, ' ');
                let Some(addr) = parts.next() else { continue };
                let name = parts.next().unwrap_or(addr).trim().to_string();
                let mut connected = false;
                let mut battery_main = None;
                let mut minor_type = None;
                if let Ok(info) = std::process::Command::new("bluetoothctl")
                    .args(["info", addr])
                    .output()
                {
                    if info.status.success() {
                        let itxt = String::from_utf8_lossy(&info.stdout);
                        for il in itxt.lines() {
                            let t = il.trim();
                            if t == "Connected: yes" {
                                connected = true;
                            } else if let Some(b) = t.strip_prefix("Battery Percentage:") {
                                if let Some(lp) = b.find('(') {
                                    if let Some(rp) = b[lp + 1..].find(')') {
                                        battery_main = b[lp + 1..lp + 1 + rp].trim().parse::<u8>().ok();
                                    }
                                }
                            } else if let Some(ic) = t.strip_prefix("Icon:") {
                                minor_type = Some(ic.trim().to_string());
                            }
                        }
                    }
                }
                devices.push(BluetoothDevice {
                    name,
                    address: normalize_bt_addr(addr),
                    connected,
                    minor_type,
                    vendor_id: None,
                    product_id: None,
                    firmware: None,
                    case_version: None,
                    serial_number: None,
                    serial_left: None,
                    serial_right: None,
                    services: None,
                    rssi_dbm: None,
                    battery_main,
                    battery_left: None,
                    battery_right: None,
                    battery_case: None,
                    report_interval_us: None,
                    transport: None,
                });
            }
        }
    }
    sort_bt_devices(&mut devices);
    if controller.is_none() && devices.is_empty() {
        return None;
    }
    Some(BluetoothSnapshot {
        controller,
        devices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bluetooth_json_and_ioreg_extras() {
        let sample = r#"{
  "SPBluetoothDataType" : [
    {
      "controller_properties" : {
        "controller_address" : "BC:74:EA:DC:3C:BC",
        "controller_chipset" : "Apple N1",
        "controller_discoverable" : "attrib_off",
        "controller_firmwareVersion" : "MAC FW Version: 26.319.0.0",
        "controller_productID" : "0x7938",
        "controller_state" : "attrib_on",
        "controller_supportedServices" : "0x1390039 < HFP AVRCP A2DP HID LEA >",
        "controller_transport" : "PCIe",
        "controller_vendorID" : "0x004C (Apple)"
      },
      "device_connected" : [
        {
          "MX Anywhere 3S" : {
            "device_address" : "DB:05:26:80:B1:C3",
            "device_firmwareVersion" : "RBM24.01_0006",
            "device_minorType" : "Mouse",
            "device_productID" : "0xB037",
            "device_services" : "0x400020 < HID BLE >",
            "device_vendorID" : "0x046D"
          }
        }
      ],
      "device_not_connected" : [
        {
          "AirPods Pro #2" : {
            "device_address" : "BC:80:4E:65:B5:33",
            "device_caseVersion" : "9B47",
            "device_firmwareVersion" : "9B47",
            "device_minorType" : "Headphones",
            "device_productID" : "0x2027",
            "device_vendorID" : "0x004C",
            "device_batteryLevelLeft" : "80%",
            "device_batteryLevelRight" : "75%",
            "device_batteryLevelCase" : "100%"
          }
        },
        {
          "iPhone" : {
            "device_address" : "8C:08:AA:5B:38:99",
            "device_rssi" : -45
          }
        }
      ]
    }
  ]
}"#;
        let mut snap = parse_bluetooth_json(sample).expect("bt snap");
        let ctrl = snap.controller.as_ref().expect("controller");
        assert!(ctrl.state_on);
        assert!(!ctrl.discoverable);
        assert_eq!(ctrl.chipset.as_deref(), Some("Apple N1"));
        assert_eq!(ctrl.supported_services, vec!["HFP", "AVRCP", "A2DP", "HID", "LEA"]);

        let ioreg = r#"
+-o IOHIDUserDevice  <class IOHIDUserDevice, id 0x1>
  |   "DeviceAddress" = "db-05-26-80-b1-c3"
  |   "Transport" = "Bluetooth Low Energy"
  |   "ReportInterval" = 8000
  |   "BatteryPercent" = 72
"#;
        let extras = parse_ioreg_hid_entries(ioreg);
        apply_hid_extras(&mut snap.devices, &extras);
        sort_bt_devices(&mut snap.devices);

        assert_eq!(snap.devices.len(), 3);
        assert!(snap.devices[0].connected);
        assert_eq!(snap.devices[0].name, "MX Anywhere 3S");
        assert_eq!(snap.devices[0].polling_hz(), Some(125));
        assert_eq!(snap.devices[0].battery_main, Some(72));
        assert_eq!(snap.devices[0].vendor_label().as_deref(), Some("Logitech"));

        // Nearby device with RSSI sorts ahead of offline paired device
        assert_eq!(snap.devices[1].name, "iPhone");
        assert_eq!(snap.devices[1].rssi_dbm, Some(-45));
        assert_eq!(snap.devices[2].name, "AirPods Pro #2");
        assert_eq!(snap.devices[2].battery_summary(), Some("L80 R75 C100".to_string()));
    }

    #[test]
    fn parses_pmset_accps_and_matches_devices() {
        let accps = "Now drawing from 'AC Power'\n\
 -Xiaochen\u{FFFD}s AirPods Pro #2 Case (id=54860251)\t87%; discharging present: true\n\
 -MX MCHNCL M (id=59840983)\t40%; \n\
 -MX Anywhere 3S (id=59840952)\t25%; \n\
 -ROG GIII WIRELESS AIMPOINT (id=59840088)\t95%; \n";
        let batts = parse_pmset_accps(accps);
        assert_eq!(batts.len(), 4);
        assert_eq!(batts[0].pct, 87);
        assert_eq!(batts[1].pct, 40);

        let mk = |name: &str| BluetoothDevice {
            name: name.to_string(),
            address: "00:00:00:00:00:00".to_string(),
            connected: false,
            minor_type: None,
            vendor_id: None,
            product_id: None,
            firmware: None,
            case_version: None,
            serial_number: None,
            serial_left: None,
            serial_right: None,
            services: None,
            rssi_dbm: None,
            battery_main: None,
            battery_left: None,
            battery_right: None,
            battery_case: None,
            report_interval_us: None,
            transport: None,
        };
        let mut devs = vec![
            mk("MX Anywhere 3S"),
            mk("MX MCHNCL M"),
            mk("ROG GIII WIRELESS AIMPOINT"),
            mk("Xiaochen’s AirPods Pro #2"),
        ];
        apply_accessory_batteries(&mut devs, &batts);
        assert_eq!(devs[0].battery_main, Some(25));
        assert_eq!(devs[1].battery_main, Some(40));
        assert_eq!(devs[2].battery_main, Some(95));
        assert_eq!(devs[3].battery_case, Some(87));
        assert_eq!(devs[3].battery_summary().as_deref(), Some("C87"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_pmset_accps_runs_fast() {
        let t0 = std::time::Instant::now();
        let out = std::process::Command::new("/usr/bin/pmset")
            .args(["-g", "accps"])
            .output()
            .expect("pmset");
        let text = String::from_utf8_lossy(&out.stdout);
        let batts = parse_pmset_accps(&text);
        eprintln!("PMSET ACCPS ({:.2} ms): {:?}", t0.elapsed().as_secs_f64() * 1000.0, batts);
        assert!(t0.elapsed().as_millis() < 500);
    }
}

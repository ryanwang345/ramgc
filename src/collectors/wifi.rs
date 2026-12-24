//! Cross-platform Wi-Fi status and connected LAN device discovery (zero sudo required).
//!
//! - **macOS**: parses full `system_profiler SPAirPortDataType` (SSID, PHY mode,
//!   channel, security, RSSI/noise dBm, TX rate, MCS index), `ipconfig getsummary <iface>`
//!   (router, subnet mask, DNS servers), and kernel ARP table via `sysctl` with `/usr/sbin/arp -an`
//!   fallback (active LAN peers with MAC normalization & locally-administered private-address detection).
//! - **Linux**: reads `/proc/net/arp` directly (zero subprocesses) and optional `/proc/net/wireless`.

use crate::state::{LanDevice, WifiStatus};
use std::net::Ipv4Addr;

/// Run a 2-phase progressive Wi-Fi status + connected LAN device scan:
/// 1. Phase 1 (~15ms): emits `ipconfig` + `/usr/sbin/arp -an` immediately so devices/IP/DNS render instantly.
/// 2. Phase 2 (~10s): runs full `system_profiler SPAirPortDataType` (NO `-detailLevel mini`, which
///    strips SSID/channel/signal/rate on macOS!) and emits complete radio telemetry.
pub fn scan_wifi_and_devices_streaming(
    local_ip: &str,
    primary_iface: &str,
    mut on_update: impl FnMut(Option<WifiStatus>, Vec<LanDevice>, bool),
) {
    #[cfg(target_os = "macos")]
    {
        let (gw, mask, dns) = read_macos_ipconfig(primary_iface);
        let fast_devices = read_macos_arp_devices(local_ip, gw.as_deref());
        let fast_wifi = Some(WifiStatus {
            interface: primary_iface.to_string(),
            connected: !local_ip.is_empty() && local_ip != "Offline",
            gateway_ip: gw.clone(),
            subnet_mask: mask.clone(),
            dns_servers: dns.clone(),
            ..Default::default()
        });
        on_update(fast_wifi, fast_devices, false);

        let mut full_wifi = read_macos_wifi_status(primary_iface);
        let iface_for_ip = full_wifi
            .as_ref()
            .map(|w| w.interface.as_str())
            .unwrap_or(primary_iface);
        let (gw2, mask2, dns2) = if iface_for_ip != primary_iface {
            read_macos_ipconfig(iface_for_ip)
        } else {
            (gw, mask, dns)
        };
        if let Some(ref mut w) = full_wifi {
            w.gateway_ip = gw2.clone();
            w.subnet_mask = mask2;
            w.dns_servers = dns2;
        }
        let final_devices = read_macos_arp_devices(local_ip, gw2.as_deref());
        on_update(full_wifi, final_devices, true);
    }

    #[cfg(target_os = "linux")]
    {
        let devices = read_linux_arp_devices(local_ip);
        let wifi = read_linux_wireless(primary_iface);
        on_update(wifi, devices, true);
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (local_ip, primary_iface);
        on_update(None, Vec::new(), true);
    }
}

/// Normalize short ARP MACs like `c6:86:3:cb:3b:48` into `c6:86:03:cb:3b:48`.
pub fn normalize_mac(raw: &str) -> String {
    let mut parts = Vec::with_capacity(6);
    for seg in raw.trim().split(':') {
        if seg.len() == 1 {
            parts.push(format!("0{}", seg.to_ascii_lowercase()));
        } else {
            parts.push(seg.to_ascii_lowercase());
        }
    }
    if parts.len() == 6 {
        parts.join(":")
    } else {
        raw.trim().to_ascii_lowercase()
    }
}

/// True when the IEEE 802 locally-administered bit is set (iOS/iPadOS/macOS/Android random Wi-Fi MAC).
pub fn is_locally_administered_mac(mac: &str) -> bool {
    let Some(first) = mac.split(':').next() else {
        return false;
    };
    u8::from_str_radix(first, 16)
        .map(|b| (b & 0x02) != 0)
        .unwrap_or(false)
}

fn is_skippable_ipv4(ip_str: &str) -> bool {
    let Ok(ip) = ip_str.parse::<Ipv4Addr>() else {
        return true;
    };
    ip.is_multicast() || ip.is_broadcast() || ip.is_unspecified() || ip.octets()[3] == 255
}

fn ipv4_sort_key(ip_str: &str) -> u32 {
    ip_str
        .parse::<Ipv4Addr>()
        .map(u32::from)
        .unwrap_or(u32::MAX)
}

/// Parse full `system_profiler SPAirPortDataType` output into [`WifiStatus`].
pub fn parse_airport_profiler(output: &str, fallback_iface: &str) -> Option<WifiStatus> {
    let mut in_interfaces = false;
    let mut in_current_net = false;
    let mut status = WifiStatus {
        interface: fallback_iface.to_string(),
        ..Default::default()
    };
    let mut saw_status = false;
    let mut cur_net_indent = 0usize;

    for line in output.lines() {
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "Interfaces:" {
            in_interfaces = true;
            continue;
        }
        if !in_interfaces {
            continue;
        }
        if trimmed == "Other Local Wi-Fi Networks:" || trimmed == "awdl0:" {
            if status.connected {
                break;
            }
            in_current_net = false;
            continue;
        }
        // Interface header like `en1:`
        if trimmed.ends_with(':')
            && trimmed.starts_with("en")
            && trimmed[2..trimmed.len() - 1].bytes().all(|b| b.is_ascii_digit())
        {
            status.interface = trimmed.trim_end_matches(':').to_string();
            in_current_net = false;
            continue;
        }
        if let Some(val) = trimmed.strip_prefix("Status:") {
            saw_status = true;
            let v = val.trim();
            status.connected = v.eq_ignore_ascii_case("Connected");
            continue;
        }
        if trimmed == "Current Network Information:" {
            in_current_net = true;
            cur_net_indent = indent;
            continue;
        }
        if in_current_net {
            if indent <= cur_net_indent && trimmed.ends_with(':') {
                in_current_net = false;
                continue;
            }
            if status.ssid.is_none() && trimmed.ends_with(':') && !trimmed.contains(": ") {
                let ssid = trimmed.trim_end_matches(':').trim();
                if !ssid.is_empty() && ssid != "<redacted>" {
                    status.ssid = Some(ssid.to_string());
                }
                continue;
            }
            if let Some((k, v_raw)) = trimmed.split_once(':') {
                let key = k.trim();
                let val = v_raw.trim();
                match key {
                    "PHY Mode" => status.phy_mode = Some(val.to_string()),
                    "Channel" => status.channel = Some(val.to_string()),
                    "Security" => status.security = Some(val.to_string()),
                    "Transmit Rate" => {
                        if let Some(num) = val.split_whitespace().next() {
                            status.tx_rate_mbps = num.parse::<u32>().ok();
                        }
                    }
                    "MCS Index" => {
                        status.mcs_index = val.parse::<u8>().ok();
                    }
                    "Signal / Noise" => {
                        // Format: `-48 dBm / -90 dBm`
                        let mut parts = val.split('/');
                        if let Some(sig) = parts.next() {
                            status.signal_dbm = sig
                                .trim()
                                .split_whitespace()
                                .next()
                                .and_then(|n| n.parse::<i32>().ok());
                        }
                        if let Some(ns) = parts.next() {
                            status.noise_dbm = ns
                                .trim()
                                .split_whitespace()
                                .next()
                                .and_then(|n| n.parse::<i32>().ok());
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    saw_status.then_some(status)
}

/// Parse router, subnet mask, and DNS servers from macOS `ipconfig getsummary <iface>`.
pub fn parse_ipconfig_summary(output: &str) -> (Option<String>, Option<String>, Vec<String>) {
    let mut gateway = None;
    let mut subnet = None;
    let mut dns = Vec::new();
    for line in output.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("router (ip_mult):") {
            let cleaned = rest.trim().trim_matches(|c| c == '{' || c == '}');
            if let Some(first) = cleaned.split(',').next().map(str::trim) {
                if !first.is_empty() {
                    gateway = Some(first.to_string());
                }
            }
        } else if let Some(rest) = t.strip_prefix("subnet_mask (ip):") {
            let s = rest.trim();
            if !s.is_empty() {
                subnet = Some(s.to_string());
            }
        } else if let Some(rest) = t.strip_prefix("domain_name_server (ip_mult):") {
            let cleaned = rest.trim().trim_matches(|c| c == '{' || c == '}');
            for srv in cleaned.split(',').map(str::trim) {
                if !srv.is_empty() && !dns.iter().any(|d| d == srv) {
                    dns.push(srv.to_string());
                }
            }
        }
    }
    (gateway, subnet, dns)
}

/// Parse `arp -an` output on macOS into sorted, deduplicated [`LanDevice`] entries.
pub fn parse_arp_table(output: &str, local_ip: &str, gateway_ip: Option<&str>) -> Vec<LanDevice> {
    let mut out = Vec::new();
    let mut seen_ips = std::collections::HashSet::new();

    for line in output.lines() {
        // Format: `? (10.0.0.1) at 80:da:c2:a1:7f:5b on en1 ifscope [ethernet]`
        let Some(lp) = line.find('(') else { continue };
        let Some(rp) = line[lp + 1..].find(')') else { continue };
        let ip = &line[lp + 1..lp + 1 + rp];
        if is_skippable_ipv4(ip) {
            continue;
        }
        let rest = &line[lp + 1 + rp + 1..];
        let Some(at_pos) = rest.find(" at ") else { continue };
        let after_at = rest[at_pos + 4..].trim();
        let mut toks = after_at.split_whitespace();
        let Some(mac_raw) = toks.next() else { continue };
        if mac_raw == "(incomplete)" || mac_raw == "ff:ff:ff:ff:ff:ff" {
            continue;
        }
        let mac = normalize_mac(mac_raw);
        let iface = after_at
            .split(" on ")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .unwrap_or("-")
            .to_string();
        if !seen_ips.insert(ip.to_string()) {
            continue;
        }
        let is_permanent = line.contains(" permanent");
        let is_self = ip == local_ip;
        let is_gateway = gateway_ip.map(|gw| gw == ip).unwrap_or(false);
        let is_private_mac = !is_gateway && is_locally_administered_mac(&mac);

        out.push(LanDevice {
            ip: ip.to_string(),
            mac,
            interface: iface,
            is_self,
            is_gateway,
            is_private_mac,
            is_permanent,
        });
    }

    // Order: Router/Gateway first, then This Mac, then peer devices by IPv4 numeric order
    out.sort_by(|a, b| {
        b.is_gateway
            .cmp(&a.is_gateway)
            .then_with(|| b.is_self.cmp(&a.is_self))
            .then_with(|| ipv4_sort_key(&a.ip).cmp(&ipv4_sort_key(&b.ip)))
    });
    out
}

#[cfg(target_os = "macos")]
fn read_macos_wifi_status(fallback_iface: &str) -> Option<WifiStatus> {
    // IMPORTANT: Do NOT pass `-detailLevel mini` — macOS strips Current Network Information!
    let out = std::process::Command::new("/usr/sbin/system_profiler")
        .arg("SPAirPortDataType")
        .output()
        .or_else(|_| std::process::Command::new("system_profiler").arg("SPAirPortDataType").output())
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_airport_profiler(&text, fallback_iface)
}

#[cfg(target_os = "macos")]
fn read_macos_ipconfig(iface: &str) -> (Option<String>, Option<String>, Vec<String>) {
    if iface.is_empty() || iface == "-" {
        return (None, None, Vec::new());
    }
    let out = std::process::Command::new("/usr/sbin/ipconfig")
        .args(["getsummary", iface])
        .output()
        .or_else(|_| std::process::Command::new("ipconfig").args(["getsummary", iface]).output());
    let Ok(out) = out else {
        return (None, None, Vec::new());
    };
    if !out.status.success() {
        return (None, None, Vec::new());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_ipconfig_summary(&text)
}

#[cfg(target_os = "macos")]
fn read_macos_arp_devices(local_ip: &str, gateway_ip: Option<&str>) -> Vec<LanDevice> {
    // Primary path: zero-subprocess kernel ARP table via `sysctl(NET_RT_FLAGS, RTF_LLINFO)`.
    let devs = read_macos_arp_sysctl(local_ip, gateway_ip);
    if !devs.is_empty() {
        return devs;
    }
    // Fallback: `/usr/sbin/arp -an`
    let out = std::process::Command::new("/usr/sbin/arp")
        .arg("-an")
        .output()
        .or_else(|_| std::process::Command::new("arp").arg("-an").output());
    let Ok(out) = out else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_arp_table(&text, local_ip, gateway_ip)
}

#[cfg(target_os = "macos")]
fn read_macos_arp_sysctl(local_ip: &str, gateway_ip: Option<&str>) -> Vec<LanDevice> {
    const NET_RT_FLAGS: libc::c_int = 2;
    const RTF_LLINFO: libc::c_int = 0x400;
    let mut mib: [libc::c_int; 6] = [
        libc::CTL_NET,
        libc::PF_ROUTE,
        0,
        libc::AF_INET,
        NET_RT_FLAGS,
        RTF_LLINFO,
    ];
    let mut needed: libc::size_t = 0;
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            std::ptr::null_mut(),
            &mut needed,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || needed == 0
    {
        return Vec::new();
    }
    let mut buf = vec![0u8; needed.saturating_add(512)];
    let mut buf_len: libc::size_t = buf.len();
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr().cast::<libc::c_void>(),
            &mut buf_len,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return Vec::new();
    }
    buf.truncate(buf_len);

    let mut out = Vec::new();
    let mut seen_ips = std::collections::HashSet::new();
    let mut offset = 0usize;
    let rtm_size = std::mem::size_of::<libc::rt_msghdr>();

    while offset + rtm_size <= buf.len() {
        let rtm = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(offset).cast::<libc::rt_msghdr>()) };
        let msglen = rtm.rtm_msglen as usize;
        if msglen < rtm_size || offset + msglen > buf.len() {
            break;
        }
        let sa_start = offset + rtm_size;
        let sa_end = offset + msglen;
        let mut cursor = sa_start;
        let mut ip_opt: Option<String> = None;
        let mut mac_opt: Option<String> = None;
        let mut iface = String::from("-");

        // Check RTAX_DST (sockaddr_in) and RTAX_GATEWAY (sockaddr_dl)
        if cursor + 2 <= sa_end {
            let sa_len = buf[cursor] as usize;
            let sa_fam = buf[cursor + 1] as i32;
            let step = if sa_len == 0 { 4 } else { (sa_len + 3) & !3 };
            if sa_fam == libc::AF_INET && cursor + std::mem::size_of::<libc::sockaddr_in>() <= sa_end {
                let sin = unsafe {
                    std::ptr::read_unaligned(buf.as_ptr().add(cursor).cast::<libc::sockaddr_in>())
                };
                let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                let ip_s = ip.to_string();
                if !is_skippable_ipv4(&ip_s) {
                    ip_opt = Some(ip_s);
                }
            }
            cursor += step;
        }
        if cursor + std::mem::size_of::<libc::sockaddr_dl>() <= sa_end {
            let sdl = unsafe {
                std::ptr::read_unaligned(buf.as_ptr().add(cursor).cast::<libc::sockaddr_dl>())
            };
            if sdl.sdl_family as i32 == libc::AF_LINK && sdl.sdl_alen == 6 {
                let data_off = cursor + 8 + sdl.sdl_nlen as usize; // sdl_data starts at byte 8 on Darwin
                if data_off + 6 <= sa_end {
                    let m = &buf[data_off..data_off + 6];
                    if m != [0, 0, 0, 0, 0, 0] && m != [0xff, 0xff, 0xff, 0xff, 0xff, 0xff] {
                        mac_opt = Some(format!(
                            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                            m[0], m[1], m[2], m[3], m[4], m[5]
                        ));
                    }
                }
                if sdl.sdl_index > 0 {
                    let mut nbuf = [0 as libc::c_char; libc::IF_NAMESIZE];
                    let ptr = unsafe { libc::if_indextoname(sdl.sdl_index as u32, nbuf.as_mut_ptr()) };
                    if !ptr.is_null() {
                        if let Ok(s) = unsafe { std::ffi::CStr::from_ptr(ptr) }.to_str() {
                            iface = s.to_string();
                        }
                    }
                }
            }
        }

        if let (Some(ip), Some(mac)) = (ip_opt, mac_opt) {
            if seen_ips.insert(ip.clone()) {
                let is_self = ip == local_ip;
                let is_gateway = gateway_ip.map(|gw| gw == ip).unwrap_or(false);
                let is_private_mac = !is_gateway && is_locally_administered_mac(&mac);
                let is_permanent = rtm.rtm_rmx.rmx_expire == 0;
                out.push(LanDevice {
                    ip,
                    mac,
                    interface: iface,
                    is_self,
                    is_gateway,
                    is_private_mac,
                    is_permanent,
                });
            }
        }

        offset += msglen;
    }

    out.sort_by(|a, b| {
        b.is_gateway
            .cmp(&a.is_gateway)
            .then_with(|| b.is_self.cmp(&a.is_self))
            .then_with(|| ipv4_sort_key(&a.ip).cmp(&ipv4_sort_key(&b.ip)))
    });
    out
}

#[cfg(target_os = "linux")]
fn read_linux_arp_devices(local_ip: &str) -> Vec<LanDevice> {
    let Ok(raw) = std::fs::read_to_string("/proc/net/arp") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let ip = cols[0];
        let flags = cols[2];
        let mac_raw = cols[3];
        let iface = cols[5];
        if flags == "0x0" || mac_raw == "00:00:00:00:00:00" || is_skippable_ipv4(ip) {
            continue;
        }
        let mac = normalize_mac(mac_raw);
        let is_self = ip == local_ip;
        let is_private_mac = is_locally_administered_mac(&mac);
        out.push(LanDevice {
            ip: ip.to_string(),
            mac,
            interface: iface.to_string(),
            is_self,
            is_gateway: false,
            is_private_mac,
            is_permanent: flags == "0x6",
        });
    }
    out.sort_by(|a, b| {
        b.is_self
            .cmp(&a.is_self)
            .then_with(|| ipv4_sort_key(&a.ip).cmp(&ipv4_sort_key(&b.ip)))
    });
    out
}

#[cfg(target_os = "linux")]
fn read_linux_wireless(primary_iface: &str) -> Option<WifiStatus> {
    let raw = std::fs::read_to_string("/proc/net/wireless").ok()?;
    for line in raw.lines().skip(2) {
        let mut parts = line.split_whitespace();
        let Some(iface_raw) = parts.next() else { continue };
        let iface = iface_raw.trim_end_matches(':');
        let _status = parts.next();
        let _link = parts.next();
        let level_dbm = parts
            .next()
            .and_then(|s| s.trim_end_matches('.').parse::<i32>().ok());
        let noise_dbm = parts
            .next()
            .and_then(|s| s.trim_end_matches('.').parse::<i32>().ok());
        if iface == primary_iface || !iface.is_empty() {
            return Some(WifiStatus {
                interface: iface.to_string(),
                connected: true,
                signal_dbm: level_dbm,
                noise_dbm,
                ..Default::default()
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_airport_profiler_and_ipconfig_and_arp() {
        let sp = r#"
Wi-Fi:
      Interfaces:
        en1:
          Card Type: chip id: 0x11
          Status: Connected
          Current Network Information:
            HomeWiFi-5G :
              PHY Mode: 802.11ax
              Channel: 44 (5GHz, 80MHz)
              Security: WPA2 Personal
              Signal / Noise: -48 dBm / -90 dBm
              Transmit Rate: 1080
              MCS Index: 10
          Other Local Wi-Fi Networks:
            Neighbor:
              PHY Mode: 802.11ac
"#;
        let wifi = parse_airport_profiler(sp, "en0").expect("wifi status");
        assert!(wifi.connected);
        assert_eq!(wifi.interface, "en1");
        assert_eq!(wifi.ssid.as_deref(), Some("HomeWiFi-5G"));
        assert_eq!(wifi.wifi_gen_label().as_deref(), Some("Wi-Fi 6 (802.11ax)"));
        assert_eq!(wifi.signal_dbm, Some(-48));
        assert_eq!(wifi.noise_dbm, Some(-90));
        assert_eq!(wifi.snr_db(), Some(42));
        assert_eq!(wifi.tx_rate_mbps, Some(1080));
        assert_eq!(wifi.mcs_index, Some(10));

        let ipcfg = r#"
subnet_mask (ip): 255.255.255.0
router (ip_mult): {10.0.0.1}
domain_name_server (ip_mult): {64.71.255.204, 64.71.255.198}
"#;
        let (gw, mask, dns) = parse_ipconfig_summary(ipcfg);
        assert_eq!(gw.as_deref(), Some("10.0.0.1"));
        assert_eq!(mask.as_deref(), Some("255.255.255.0"));
        assert_eq!(dns, vec!["64.71.255.204", "64.71.255.198"]);

        let arp = r#"
? (10.0.0.226) at ba:51:e6:36:13:f8 on en1 ifscope [ethernet]
? (10.0.0.83) at c6:86:3:cb:3b:48 on en1 ifscope permanent [ethernet]
? (10.0.0.1) at 80:da:c2:a1:7f:5b on en1 ifscope [ethernet]
? (10.0.0.210) at 90:9b:6f:17:a4:a5 on en1 ifscope [ethernet]
? (169.254.254.254) at (incomplete) on en1 [ethernet]
? (224.0.0.251) at 1:0:5e:0:0:fb on en1 ifscope permanent [ethernet]
"#;
        let devs = parse_arp_table(arp, "10.0.0.83", Some("10.0.0.1"));
        assert_eq!(devs.len(), 4);
        assert!(devs[0].is_gateway && devs[0].ip == "10.0.0.1");
        assert!(devs[1].is_self && devs[1].mac == "c6:86:03:cb:3b:48");
        assert!(!devs[2].is_private_mac && devs[2].ip == "10.0.0.210");
        assert!(devs[3].is_private_mac && devs[3].ip == "10.0.0.226");
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "slow live system_profiler probe (~15s)"]
    fn live_wifi_status_runs_cleanly() {
        let w = read_macos_wifi_status("en1");
        eprintln!("LIVE WIFI: {:?}", w);
        // Should succeed without panicking; SSID/signal may be redacted depending on macOS privacy settings
        assert!(w.is_some());
    }
}

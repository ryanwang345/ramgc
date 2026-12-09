use crate::state::{NetInterfaceInfo, NetMetrics};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::net::Ipv4Addr;
use std::time::Instant;

pub struct NetCollector {
    prev_rx: Option<u64>,
    prev_tx: Option<u64>,
    prev_time: Instant,
}

impl NetCollector {
    pub fn new() -> Self {
        let (_, rx, tx) = read_interfaces();
        Self {
            prev_rx: Some(rx),
            prev_tx: Some(tx),
            prev_time: Instant::now(),
        }
    }

    pub fn sample(&mut self) -> NetMetrics {
        let (interfaces, cur_rx, cur_tx) = read_interfaces();
        let now = Instant::now();
        let elapsed = now.duration_since(self.prev_time).as_secs_f64().max(0.05);

        let down_bps = match self.prev_rx {
            Some(pr) => cur_rx.saturating_sub(pr) as f64 / elapsed,
            None => 0.0,
        };
        let up_bps = match self.prev_tx {
            Some(pt) => cur_tx.saturating_sub(pt) as f64 / elapsed,
            None => 0.0,
        };

        self.prev_rx = Some(cur_rx);
        self.prev_tx = Some(cur_tx);
        self.prev_time = now;

        // Pick en0 first, otherwise first active non-loopback interface with IPv4
        let primary = interfaces
            .iter()
            .find(|i| i.name == "en0" && i.ipv4.is_some())
            .or_else(|| {
                interfaces
                    .iter()
                    .find(|i| i.name.starts_with("en") && i.ipv4.is_some())
            })
            .or_else(|| interfaces.iter().find(|i| i.ipv4.is_some()));

        let (primary_iface, local_ip) = match primary {
            Some(iface) => (
                iface.name.clone(),
                iface.ipv4.clone().unwrap_or_else(|| "Offline".to_string()),
            ),
            None => ("-".to_string(), "Offline".to_string()),
        };

        NetMetrics {
            down_bytes_per_sec: down_bps,
            up_bytes_per_sec: up_bps,
            local_ip,
            primary_iface,
            interfaces,
        }
    }
}

fn read_interfaces() -> (Vec<NetInterfaceInfo>, u64, u64) {
    let mut map: BTreeMap<String, NetInterfaceInfo> = BTreeMap::new();
    let mut total_rx = 0u64;
    let mut total_tx = 0u64;

    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 || ifap.is_null() {
            return (Vec::new(), 0, 0);
        }

        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_name.is_null() && !ifa.ifa_addr.is_null() {
                let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                let is_loopback = (ifa.ifa_flags as i32 & libc::IFF_LOOPBACK) != 0;
                let is_up = (ifa.ifa_flags as i32 & libc::IFF_UP) != 0;
                let family = (*ifa.ifa_addr).sa_family as i32;

                if !is_loopback && (name.starts_with("en") || name.starts_with("utun") || name.starts_with("bridge")) {
                    let entry = map.entry(name.clone()).or_insert_with(|| NetInterfaceInfo {
                        name: name.clone(),
                        ipv4: None,
                        rx_bytes: 0,
                        tx_bytes: 0,
                        is_up,
                    });
                    entry.is_up = entry.is_up || is_up;

                    if family == libc::AF_INET {
                        let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                        let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                        if !ip.is_link_local() {
                            entry.ipv4 = Some(ip.to_string());
                        }
                    } else if family == libc::AF_LINK && !ifa.ifa_data.is_null() {
                        let data = &*(ifa.ifa_data as *const libc::if_data);
                        let rx = data.ifi_ibytes as u64;
                        let tx = data.ifi_obytes as u64;
                        entry.rx_bytes = rx;
                        entry.tx_bytes = tx;
                        // Count physical en* interfaces only to avoid double-counting VPN tunnels
                        if name.starts_with("en") && is_up {
                            total_rx = total_rx.saturating_add(rx);
                            total_tx = total_tx.saturating_add(tx);
                        }
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }

    let mut list: Vec<NetInterfaceInfo> = map
        .into_values()
        .filter(|i| i.ipv4.is_some() || i.rx_bytes > 0 || i.tx_bytes > 0)
        .collect();
    list.sort_by(|a, b| {
        let a_en = a.name.starts_with("en");
        let b_en = b.name.starts_with("en");
        b_en.cmp(&a_en).then_with(|| a.name.cmp(&b.name))
    });

    (list, total_rx, total_tx)
}

use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use crate::collectors::wifi::{
    active_subnet_sweep_with_rtts, ipv4_sort_key, probe_host_rtt_ms, subnet_host_range,
};
use crate::state::{
    HomeNetworkTopology, LanDevice, LanNodeRole, LanServiceInfo, LanTopologyNode, WifiStatus,
};

#[cfg(target_os = "linux")]
use crate::collectors::wifi::{read_linux_arp_devices, read_linux_wireless};
#[cfg(target_os = "macos")]
use crate::collectors::wifi::{read_macos_arp_devices, read_macos_corewlan, read_macos_ipconfig};

/// Household LAN service ports probed concurrently via non-blocking TCP sockets (~200-350ms total).
const LAN_SCAN_PORTS: &[(u16, &str)] = &[
    (22, "SSH"),
    (53, "DNS"),
    (80, "HTTP"),
    (443, "HTTPS"),
    (445, "SMB"),
    (548, "AFP"),
    (554, "RTSP"),
    (631, "IPP/Print"),
    (1883, "MQTT"),
    (3000, "Web App"),
    (5000, "AirPlay/DSM"),
    (5001, "HTTPS/NAS"),
    (5900, "VNC/Screen"),
    (7000, "AirPlay"),
    (8008, "Cast/HTTP"),
    (8080, "HTTP-Alt"),
    (8123, "HomeAssist"),
    (8443, "HTTPS-Alt"),
    (9100, "JetDirect"),
    (62077, "Apple Sync"),
    (62078, "iOS Sync"),
];

const MDNS_QUERY_TYPES: &[&str] = &[
    "_services._dns-sd._udp.local",
    "_companion-link._tcp.local",
    "_airplay._tcp.local",
    "_raop._tcp.local",
    "_remotepairing._tcp.local",
    "_hap._tcp.local",
    "_ipp._tcp.local",
    "_smb._tcp.local",
    "_http._tcp.local",
    "_googlecast._tcp.local",
    "_spotify-connect._tcp.local",
];

#[derive(Debug, Default, Clone)]
pub(crate) struct MdnsHostInfo {
    pub hostname: Option<String>,
    pub model_hint: Option<String>,
    pub services: BTreeSet<String>,
}

/// Scan the local home network topology in ~0.9-1.2s using unprivileged standard sockets:
/// 1) Read Wi-Fi interface, gateway, subnet mask & DNS configuration
/// 2) Concurrently run active `/24` ICMP/UDP sweep + mDNS QU multicast browse + WAN RTT probe
/// 3) Re-read OS ARP neighbor table (warmed by sweep) & probe household TCP ports + banners
pub fn scan_home_network_topology(local_ip: &str, primary_iface: &str) -> HomeNetworkTopology {
    let scan_t0 = Instant::now();
    let scanned_at = local_clock_hhmmss();

    let (wifi_opt, gw_opt, mask_opt, dns_servers) = gather_iface_context(primary_iface);
    let iface = wifi_opt
        .as_ref()
        .map(|w| w.interface.clone())
        .filter(|s| !s.is_empty() && s != "-")
        .unwrap_or_else(|| primary_iface.to_string());
    let ssid = wifi_opt.as_ref().and_then(|w| w.ssid.clone());

    let effective_local_ip = if is_usable_lan_ip(local_ip) {
        local_ip.trim().to_string()
    } else {
        "-".to_string()
    };

    let subnet_cidr = format_subnet_cidr(&effective_local_ip, mask_opt.as_deref());

    let (sweep_rtts, mdns_map, (wan_target, wan_rtt_ms, gw_probe_rtt)) = std::thread::scope(|s| {
        let sweep_h = s.spawn(|| {
            if is_usable_lan_ip(&effective_local_ip) {
                active_subnet_sweep_with_rtts(&effective_local_ip, mask_opt.as_deref())
            } else {
                Vec::new()
            }
        });
        let mdns_h = s.spawn(|| {
            if is_usable_lan_ip(&effective_local_ip) {
                query_mdns_lan_services(360)
            } else {
                HashMap::new()
            }
        });
        let wan_h = s.spawn(|| {
            if is_usable_lan_ip(&effective_local_ip) {
                probe_wan_summary(gw_opt.as_deref(), &dns_servers)
            } else {
                (None, None, None)
            }
        });
        (
            sweep_h.join().unwrap_or_default(),
            mdns_h.join().unwrap_or_default(),
            wan_h.join().unwrap_or((None, None, None)),
        )
    });

    // Re-read ARP cache now that active sweep & mDNS warmed neighbor entries
    let arp_devices = read_platform_arp(&effective_local_ip, gw_opt.as_deref());

    // Build unified host IP -> metadata map
    let mut arp_by_ip: HashMap<String, LanDevice> = HashMap::new();
    for dev in arp_devices {
        arp_by_ip.insert(dev.ip.clone(), dev);
    }

    let mut rtt_by_ip: HashMap<String, f32> = HashMap::new();
    let mut sweep_ips: HashSet<String> = HashSet::new();
    for (ip, rtt) in sweep_rtts {
        let s = ip.to_string();
        sweep_ips.insert(s.clone());
        if let Some(ms) = rtt {
            rtt_by_ip.insert(s, ms);
        }
    }
    if let (Some(gw), Some(ms)) = (&gw_opt, gw_probe_rtt) {
        rtt_by_ip.entry(gw.clone()).or_insert(ms);
    }

    let mut all_ips: BTreeSet<String> = BTreeSet::new();
    for ip in arp_by_ip.keys() {
        all_ips.insert(ip.clone());
    }
    for ip in &sweep_ips {
        all_ips.insert(ip.clone());
    }
    for ip in mdns_map.keys() {
        if is_usable_lan_ip(ip) {
            all_ips.insert(ip.clone());
        }
    }
    if let Some(ref gw) = gw_opt {
        if is_usable_lan_ip(gw) {
            all_ips.insert(gw.clone());
        }
    }
    if is_usable_lan_ip(&effective_local_ip) {
        all_ips.insert(effective_local_ip.clone());
    }

    let ipv4_targets: Vec<Ipv4Addr> = all_ips
        .iter()
        .filter_map(|s| s.parse::<Ipv4Addr>().ok())
        .collect();

    // Probe household TCP ports + HTTP Server banners concurrently in FD-bounded batches
    let port_scan = scan_lan_ports_batch(&ipv4_targets);

    let mut nodes: Vec<LanTopologyNode> = Vec::with_capacity(all_ips.len());
    for ip_str in &all_ips {
        let arp = arp_by_ip.get(ip_str);
        let mdns = mdns_map.get(ip_str);
        let scanned = port_scan.get(ip_str);

        let is_self = ip_str == &effective_local_ip;
        let is_gateway = gw_opt.as_deref() == Some(ip_str.as_str())
            || arp.map(|d| d.is_gateway).unwrap_or(false);
        let mac = arp
            .map(|d| d.mac.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "-".to_string());
        let is_private_mac = !is_gateway && arp.map(|d| d.is_private_mac).unwrap_or(false);
        let node_iface = arp
            .map(|d| d.interface.clone())
            .filter(|s| !s.is_empty() && s != "-")
            .unwrap_or_else(|| iface.clone());

        let mut hostname = mdns.and_then(|m| m.hostname.clone());
        if is_self && hostname.is_none() {
            hostname = local_short_hostname();
        }
        let device_model = mdns.and_then(|m| m.model_hint.clone());
        let mdns_services: Vec<String> = mdns
            .map(|m| m.services.iter().cloned().collect())
            .unwrap_or_default();

        let open_ports = scanned
            .map(|s| s.services.clone())
            .unwrap_or_default();
        let tcp_rtt = scanned.and_then(|s| s.min_rtt_ms);
        let rtt_ms = if is_self {
            Some(0.1)
        } else {
            rtt_by_ip.get(ip_str).copied().or(tcp_rtt)
        };

        let mut sources = Vec::new();
        if arp.is_some() {
            sources.push("ARP");
        }
        if sweep_ips.contains(ip_str) {
            sources.push("ICMP");
        }
        if mdns.is_some() {
            sources.push("mDNS");
        }
        if !open_ports.is_empty() {
            sources.push("TCP");
        }
        let discovery_source = if sources.is_empty() {
            "Route".to_string()
        } else {
            sources.join("+")
        };

        let role = classify_lan_node(
            is_gateway,
            is_self,
            is_private_mac,
            hostname.as_deref(),
            &open_ports,
            &mdns_services,
        );

        nodes.push(LanTopologyNode {
            ip: ip_str.clone(),
            mac,
            interface: node_iface,
            hostname,
            device_model,
            role,
            rtt_ms,
            is_self,
            is_gateway,
            is_private_mac,
            open_ports,
            mdns_services,
            discovery_source,
        });
    }

    nodes.sort_by(|a, b| {
        b.is_gateway
            .cmp(&a.is_gateway)
            .then_with(|| b.is_self.cmp(&a.is_self))
            .then_with(|| ipv4_sort_key(&a.ip).cmp(&ipv4_sort_key(&b.ip)))
    });

    HomeNetworkTopology {
        ssid,
        interface: iface,
        subnet_cidr,
        local_ip: effective_local_ip,
        gateway_ip: gw_opt,
        dns_servers,
        wan_target,
        wan_rtt_ms,
        nodes,
        scan_duration_ms: scan_t0.elapsed().as_millis() as u64,
        scanned_at,
    }
}

fn gather_iface_context(
    primary_iface: &str,
) -> (Option<WifiStatus>, Option<String>, Option<String>, Vec<String>) {
    #[cfg(target_os = "macos")]
    {
        let wifi = read_macos_corewlan(primary_iface);
        let iface = wifi
            .as_ref()
            .map(|w| w.interface.as_str())
            .filter(|s| !s.is_empty() && *s != "-")
            .unwrap_or(primary_iface);
        let (gw, mask, dns) = read_macos_ipconfig(iface);
        (wifi, gw, mask, dns)
    }

    #[cfg(target_os = "linux")]
    {
        let wifi = read_linux_wireless(primary_iface);
        let gw = wifi.as_ref().and_then(|w| w.gateway_ip.clone());
        let mask = wifi.as_ref().and_then(|w| w.subnet_mask.clone());
        let dns = wifi.as_ref().map(|w| w.dns_servers.clone()).unwrap_or_default();
        (wifi, gw, mask, dns)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = primary_iface;
        (None, None, None, Vec::new())
    }
}

fn read_platform_arp(local_ip: &str, gateway_ip: Option<&str>) -> Vec<LanDevice> {
    #[cfg(target_os = "macos")]
    {
        read_macos_arp_devices(local_ip, gateway_ip)
    }
    #[cfg(target_os = "linux")]
    {
        let mut devs = read_linux_arp_devices(local_ip);
        if let Some(gw) = gateway_ip {
            for d in &mut devs {
                if d.ip == gw {
                    d.is_gateway = true;
                    d.is_private_mac = false;
                }
            }
        }
        devs
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (local_ip, gateway_ip);
        Vec::new()
    }
}

fn is_usable_lan_ip(ip: &str) -> bool {
    let Ok(addr) = ip.trim().parse::<Ipv4Addr>() else {
        return false;
    };
    !addr.is_unspecified()
        && !addr.is_loopback()
        && !addr.is_multicast()
        && !addr.is_link_local()
        && !addr.is_broadcast()
}

fn format_subnet_cidr(local_ip: &str, mask: Option<&str>) -> String {
    let Ok(ip) = local_ip.trim().parse::<Ipv4Addr>() else {
        return "-".to_string();
    };
    if let Some((start_u, end_u)) = subnet_host_range(local_ip, mask) {
        let net = Ipv4Addr::from(start_u.saturating_sub(1));
        let prefix = mask
            .and_then(|m| m.trim().parse::<Ipv4Addr>().ok())
            .map(|m| u32::from(m).count_ones())
            .filter(|&p| p > 0 && p <= 32)
            .unwrap_or(24);
        let _ = end_u;
        return format!("{}/{}", net, prefix);
    }
    let o = ip.octets();
    format!("{}.{}.{}.0/24", o[0], o[1], o[2])
}

fn probe_wan_summary(
    gateway_ip: Option<&str>,
    dns_servers: &[String],
) -> (Option<String>, Option<f32>, Option<f32>) {
    let gw_addr = gateway_ip
        .and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
        .filter(|ip| !ip.is_unspecified() && !ip.is_loopback());

    let public_dns = dns_servers
        .iter()
        .filter_map(|s| s.trim().parse::<Ipv4Addr>().ok())
        .find(|ip| {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_unspecified()
                && Some(*ip) != gw_addr
        });
    let wan_primary = public_dns.unwrap_or(Ipv4Addr::new(1, 1, 1, 1));
    let use_fallback = public_dns.is_none();

    std::thread::scope(|s| {
        let gw_h = s.spawn(|| {
            gw_addr.and_then(|ip| probe_host_rtt_ms(ip, &[80, 53, 443], true, 300))
        });

        let mut wan_rtt = probe_host_rtt_ms(wan_primary, &[53, 443], false, 360);
        let mut wan_lbl = wan_primary.to_string();
        if wan_rtt.is_none() && use_fallback {
            let alt = Ipv4Addr::new(223, 5, 5, 5);
            if let Some(ms) = probe_host_rtt_ms(alt, &[53, 443], false, 340) {
                wan_rtt = Some(ms);
                wan_lbl = alt.to_string();
            }
        }
        (Some(wan_lbl), wan_rtt, gw_h.join().ok().flatten())
    })
}

/// Pure-Rust mDNS (`224.0.0.251:5353`) QU unicast-response service & `.local` hostname discovery (~360ms).
fn query_mdns_lan_services(listen_ms: i32) -> HashMap<String, MdnsHostInfo> {
    let mut results: HashMap<String, MdnsHostInfo> = HashMap::new();

    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            return results;
        }
        let fl = libc::fcntl(fd, libc::F_GETFL, 0);
        let _ = libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);

        let ttl: libc::c_int = 255;
        let _ = libc::setsockopt(
            fd,
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_TTL,
            (&ttl as *const libc::c_int) as *const libc::c_void,
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );

        let mut dst: libc::sockaddr_in = std::mem::zeroed();
        #[cfg(target_os = "macos")]
        {
            dst.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
        }
        dst.sin_family = libc::AF_INET as libc::sa_family_t;
        dst.sin_port = 5353u16.to_be();
        dst.sin_addr.s_addr = u32::from(Ipv4Addr::new(224, 0, 0, 251)).to_be();

        // Send 2 compact QU multicast query packets covering all household Bonjour service types
        for chunk in MDNS_QUERY_TYPES.chunks(6) {
            let pkt = build_mdns_ptr_query(chunk);
            let _ = libc::sendto(
                fd,
                pkt.as_ptr() as *const libc::c_void,
                pkt.len(),
                0,
                (&dst as *const libc::sockaddr_in) as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            );
        }

        let t0 = Instant::now();
        let mut buf = [0u8; 4096];
        loop {
            let elapsed_ms = (t0.elapsed().as_secs_f64() * 1000.0) as i32;
            let remain = listen_ms - elapsed_ms;
            if remain <= 0 {
                break;
            }
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let pr = libc::poll(&mut pfd, 1, remain);
            if pr <= 0 {
                break;
            }
            loop {
                let mut from: libc::sockaddr_in = std::mem::zeroed();
                let mut flen = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
                let n = libc::recvfrom(
                    fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    0,
                    (&mut from as *mut libc::sockaddr_in) as *mut libc::sockaddr,
                    &mut flen,
                );
                if n <= 0 {
                    break;
                }
                let src_ip = Ipv4Addr::from(u32::from_be(from.sin_addr.s_addr)).to_string();
                if is_usable_lan_ip(&src_ip) {
                    parse_mdns_response(&buf[..n as usize], &src_ip, &mut results);
                }
            }
        }

        libc::close(fd);
    }

    results
}

fn build_mdns_ptr_query(names: &[&str]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(256);
    pkt.extend_from_slice(&[0x00, 0x00]); // ID = 0
    pkt.extend_from_slice(&[0x00, 0x00]); // Flags = standard query
    pkt.extend_from_slice(&(names.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // ANCOUNT, NSCOUNT, ARCOUNT
    for name in names {
        for label in name.trim_end_matches('.').split('.') {
            if !label.is_empty() && label.len() <= 63 {
                pkt.push(label.len() as u8);
                pkt.extend_from_slice(label.as_bytes());
            }
        }
        pkt.push(0);
        pkt.extend_from_slice(&12u16.to_be_bytes()); // QTYPE = PTR (12)
        pkt.extend_from_slice(&0x8001u16.to_be_bytes()); // QCLASS = IN + QU bit
    }
    pkt
}

/// Zero-allocation-heavy DNS wire parser extracting PTR service names, SRV targets, TXT model tags,
/// and A records from mDNS replies (associating records with both `sender_ip` and explicit A RDATA IPs).
pub(crate) fn parse_mdns_response(
    pkt: &[u8],
    sender_ip: &str,
    out: &mut HashMap<String, MdnsHostInfo>,
) {
    if pkt.len() < 12 {
        return;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let nscount = u16::from_be_bytes([pkt[8], pkt[9]]) as usize;
    let arcount = u16::from_be_bytes([pkt[10], pkt[11]]) as usize;

    let mut off = 12usize;
    for _ in 0..qdcount {
        if let Some((_, next)) = read_dns_name(pkt, off) {
            if next + 4 > pkt.len() {
                return;
            }
            off = next + 4;
        } else {
            return;
        }
    }

    let sender_entry = out.entry(sender_ip.to_string()).or_default();
    let total_rr = ancount.saturating_add(nscount).saturating_add(arcount);
    let mut a_mappings: Vec<(String, String)> = Vec::new();
    let mut candidate_host: Option<String> = None;
    let mut candidate_model: Option<String> = None;
    let mut services: Vec<String> = Vec::new();

    for _ in 0..total_rr.min(64) {
        let Some((rr_name, after_name)) = read_dns_name(pkt, off) else {
            break;
        };
        if after_name + 10 > pkt.len() {
            break;
        }
        let rtype = u16::from_be_bytes([pkt[after_name], pkt[after_name + 1]]);
        let rdlen = u16::from_be_bytes([pkt[after_name + 8], pkt[after_name + 9]]) as usize;
        let rdata_start = after_name + 10;
        if rdata_start + rdlen > pkt.len() {
            break;
        }
        let rdata_end = rdata_start + rdlen;

        match rtype {
            1 if rdlen == 4 => {
                // A record -> IPv4
                let ip = Ipv4Addr::new(
                    pkt[rdata_start],
                    pkt[rdata_start + 1],
                    pkt[rdata_start + 2],
                    pkt[rdata_start + 3],
                );
                if rr_name.ends_with(".local") && !ip.is_unspecified() && !ip.is_loopback() {
                    a_mappings.push((ip.to_string(), rr_name.clone()));
                }
            }
            12 => {
                // PTR record -> service discovery
                if let Some((ptr_target, _)) = read_dns_name(pkt, rdata_start) {
                    if !rr_name.starts_with("_services._dns-sd") {
                        if let Some(svc) = friendly_mdns_service(&rr_name) {
                            services.push(svc.to_string());
                        }
                        if candidate_host.is_none() && ptr_target.contains("._tcp.") {
                            if let Some(inst) = ptr_target.split("._").next() {
                                let cleaned = inst.trim();
                                if !cleaned.is_empty() && !cleaned.contains('@') {
                                    // Keep instance hint as fallback if no .local hostname arrives
                                    if !cleaned.chars().all(|c| c.is_ascii_hexdigit() || c == ':') {
                                        candidate_model.get_or_insert_with(|| cleaned.to_string());
                                    }
                                }
                            }
                        }
                    } else if let Some(svc) = friendly_mdns_service(&ptr_target) {
                        services.push(svc.to_string());
                    }
                }
            }
            33 if rdlen > 6 => {
                // SRV record -> target .local hostname
                if let Some((target, _)) = read_dns_name(pkt, rdata_start + 6) {
                    if target.ends_with(".local") {
                        candidate_host.get_or_insert(target);
                    }
                }
                if let Some(svc) = friendly_mdns_service(&rr_name) {
                    services.push(svc.to_string());
                }
            }
            16 => {
                // TXT record -> model hints like `model=Mac16,1` or `rpMd=Mac14,5` or `ty=...`
                let mut p = rdata_start;
                while p < rdata_end {
                    let l = pkt[p] as usize;
                    p += 1;
                    if l == 0 || p + l > rdata_end {
                        break;
                    }
                    if let Ok(kv) = std::str::from_utf8(&pkt[p..p + l]) {
                        if let Some(val) = kv
                            .strip_prefix("model=")
                            .or_else(|| kv.strip_prefix("rpMd="))
                            .or_else(|| kv.strip_prefix("md="))
                            .or_else(|| kv.strip_prefix("ty="))
                        {
                            let v = val.trim();
                            if !v.is_empty() && v.len() <= 32 {
                                candidate_model = Some(v.to_string());
                            }
                        }
                    }
                    p += l;
                }
            }
            _ => {}
        }

        off = rdata_end;
    }

    if let Some(host) = candidate_host {
        if sender_entry.hostname.is_none() {
            sender_entry.hostname = Some(host);
        }
    }
    if let Some(model) = candidate_model {
        if sender_entry.model_hint.is_none() {
            sender_entry.model_hint = Some(model);
        }
    }
    for svc in services {
        sender_entry.services.insert(svc);
    }
    for (ip, name) in a_mappings {
        let e = out.entry(ip).or_default();
        if e.hostname.is_none() {
            e.hostname = Some(name);
        }
    }
}

fn read_dns_name(pkt: &[u8], mut off: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut jumped = false;
    let mut next_off = off;
    let mut steps = 0usize;

    loop {
        if off >= pkt.len() || steps > 64 {
            return None;
        }
        steps += 1;
        let len = pkt[off];
        if len == 0 {
            if !jumped {
                next_off = off + 1;
            }
            break;
        }
        if (len & 0xC0) == 0xC0 {
            if off + 1 >= pkt.len() {
                return None;
            }
            if !jumped {
                next_off = off + 2;
                jumped = true;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (pkt[off + 1] as usize);
            off = ptr;
            continue;
        }
        let llen = len as usize;
        let start = off + 1;
        if start + llen > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[start..start + llen]).to_string());
        off = start + llen;
        if !jumped {
            next_off = off;
        }
    }

    Some((labels.join("."), next_off))
}

fn friendly_mdns_service(name: &str) -> Option<&'static str> {
    if name.contains("_companion-link") {
        Some("Apple Companion")
    } else if name.contains("_remotepairing") {
        Some("RemotePairing")
    } else if name.contains("_airplay") {
        Some("AirPlay")
    } else if name.contains("_raop") {
        Some("AirTunes/RAOP")
    } else if name.contains("_hap.") || name.contains("_homekit") {
        Some("HomeKit")
    } else if name.contains("_ipp.") || name.contains("_ipps.") || name.contains("_printer") {
        Some("IPP Printer")
    } else if name.contains("_smb") {
        Some("SMB Share")
    } else if name.contains("_afpovertcp") {
        Some("AFP Share")
    } else if name.contains("_googlecast") {
        Some("Chromecast")
    } else if name.contains("_spotify-connect") {
        Some("Spotify Connect")
    } else if name.contains("_http.") {
        Some("HTTP Service")
    } else {
        None
    }
}

#[derive(Default)]
struct HostPortScan {
    services: Vec<LanServiceInfo>,
    min_rtt_ms: Option<f32>,
}

/// Non-blocking concurrent multi-host TCP port + HTTP `Server:` banner scanner.
/// Caps simultaneous FDs per batch to `<= 48` so shells with low `ulimit -n` never fail with `EMFILE`.
fn scan_lan_ports_batch(hosts: &[Ipv4Addr]) -> HashMap<String, HostPortScan> {
    let mut out: HashMap<String, HostPortScan> = HashMap::new();
    if hosts.is_empty() {
        return out;
    }

    let mut targets: Vec<(Ipv4Addr, u16, &'static str)> =
        Vec::with_capacity(hosts.len() * LAN_SCAN_PORTS.len());
    for &ip in hosts {
        for &(port, label) in LAN_SCAN_PORTS {
            targets.push((ip, port, label));
        }
    }

    struct ProbeFd {
        fd: libc::c_int,
        ip: Ipv4Addr,
        port: u16,
        label: &'static str,
        t0: Instant,
        done: bool,
    }

    let mut open_endpoints: Vec<(Ipv4Addr, u16, &'static str)> = Vec::new();

    for chunk in targets.chunks(48) {
        let mut active: Vec<ProbeFd> = Vec::with_capacity(chunk.len());
        unsafe {
            for &(ip, port, label) in chunk {
                let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
                if fd < 0 {
                    continue;
                }
                let fl = libc::fcntl(fd, libc::F_GETFL, 0);
                let _ = libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);

                let mut addr: libc::sockaddr_in = std::mem::zeroed();
                #[cfg(target_os = "macos")]
                {
                    addr.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
                }
                addr.sin_family = libc::AF_INET as libc::sa_family_t;
                addr.sin_port = port.to_be();
                addr.sin_addr.s_addr = u32::from(ip).to_be();

                let t0 = Instant::now();
                let rc = libc::connect(
                    fd,
                    (&addr as *const libc::sockaddr_in) as *const libc::sockaddr,
                    std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                );
                if rc == 0 {
                    let rtt = (t0.elapsed().as_secs_f32() * 1000.0).max(0.1);
                    let entry = out.entry(ip.to_string()).or_default();
                    entry.min_rtt_ms = Some(entry.min_rtt_ms.map_or(rtt, |m| m.min(rtt)));
                    open_endpoints.push((ip, port, label));
                    libc::close(fd);
                    continue;
                }
                let err = *libc::__error();
                if err != libc::EINPROGRESS {
                    libc::close(fd);
                    continue;
                }
                active.push(ProbeFd {
                    fd,
                    ip,
                    port,
                    label,
                    t0,
                    done: false,
                });
            }

            let batch_t0 = Instant::now();
            while active.iter().any(|p| !p.done) {
                let elapsed_ms = (batch_t0.elapsed().as_secs_f64() * 1000.0) as i32;
                let remain = 140 - elapsed_ms;
                if remain <= 0 {
                    break;
                }
                let mut pfds: Vec<libc::pollfd> = active
                    .iter()
                    .filter(|p| !p.done)
                    .map(|p| libc::pollfd {
                        fd: p.fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    })
                    .collect();
                if pfds.is_empty() {
                    break;
                }
                let pr = libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, remain);
                if pr <= 0 {
                    break;
                }

                for pfd in &pfds {
                    if pfd.revents == 0 {
                        continue;
                    }
                    if let Some(item) = active.iter_mut().find(|p| !p.done && p.fd == pfd.fd) {
                        item.done = true;
                        let mut so_err: libc::c_int = 0;
                        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
                        let g = libc::getsockopt(
                            item.fd,
                            libc::SOL_SOCKET,
                            libc::SO_ERROR,
                            (&mut so_err as *mut libc::c_int) as *mut libc::c_void,
                            &mut len,
                        );
                        if g == 0 {
                            let rtt = (item.t0.elapsed().as_secs_f32() * 1000.0).max(0.2);
                            if so_err == 0 {
                                let entry = out.entry(item.ip.to_string()).or_default();
                                entry.min_rtt_ms =
                                    Some(entry.min_rtt_ms.map_or(rtt, |m| m.min(rtt)));
                                open_endpoints.push((item.ip, item.port, item.label));
                            } else if so_err == libc::ECONNREFUSED {
                                let entry = out.entry(item.ip.to_string()).or_default();
                                entry.min_rtt_ms =
                                    Some(entry.min_rtt_ms.map_or(rtt, |m| m.min(rtt)));
                            }
                        }
                    }
                }
            }

            for item in active {
                libc::close(item.fd);
            }
        }
    }

    // Grab lightweight HTTP/banner info on responsive endpoints in parallel (max ~150ms)
    let banners: HashMap<(String, u16), Option<String>> = std::thread::scope(|s| {
        let handles: Vec<_> = open_endpoints
            .iter()
            .filter(|(_, port, _)| matches!(port, 80 | 5000 | 7000 | 8008 | 8080 | 8123))
            .map(|&(ip, port, _)| {
                s.spawn(move || ((ip.to_string(), port), probe_http_server_banner(ip, port)))
            })
            .collect();
        let mut map = HashMap::new();
        for h in handles {
            if let Ok((k, v)) = h.join() {
                map.insert(k, v);
            }
        }
        map
    });

    for (ip, port, default_label) in open_endpoints {
        let ip_s = ip.to_string();
        let detail = banners.get(&(ip_s.clone(), port)).cloned().flatten();
        let label = if let Some(ref det) = detail {
            if det.contains("AirTunes") {
                "AirTunes/AirPlay".to_string()
            } else {
                default_label.to_string()
            }
        } else {
            default_label.to_string()
        };
        let entry = out.entry(ip_s).or_default();
        entry.services.push(LanServiceInfo {
            port,
            protocol: "TCP".to_string(),
            label,
            detail,
        });
    }

    for scan in out.values_mut() {
        scan.services.sort_by_key(|s| s.port);
    }

    out
}

fn probe_http_server_banner(ip: Ipv4Addr, port: u16) -> Option<String> {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};

    let addr = SocketAddr::from((ip, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(120)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(140)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));
    let req = format!("HEAD / HTTP/1.0\r\nHost: {}\r\n\r\n", ip);
    let _ = stream.write_all(req.as_bytes());
    let mut buf = [0u8; 320];
    let n = stream.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&buf[..n]);
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("server:") {
            let offset = line.len() - rest.len();
            let val = line[offset..].trim();
            if !val.is_empty() {
                return Some(val.chars().take(36).collect());
            }
        }
    }
    None
}

pub(crate) fn classify_lan_node(
    is_gateway: bool,
    is_self: bool,
    is_private_mac: bool,
    hostname: Option<&str>,
    open_ports: &[LanServiceInfo],
    mdns_services: &[String],
) -> LanNodeRole {
    if is_gateway {
        return LanNodeRole::Gateway;
    }
    if is_self {
        return LanNodeRole::ThisMac;
    }

    let has_port = |p: u16| open_ports.iter().any(|s| s.port == p);
    let has_mdns = |needle: &str| mdns_services.iter().any(|s| s.contains(needle));
    let has_airtunes_banner = open_ports
        .iter()
        .any(|s| s.detail.as_deref().unwrap_or("").contains("AirTunes"));

    if has_port(631) || has_port(9100) || has_mdns("Printer") {
        return LanNodeRole::Printer;
    }

    if has_airtunes_banner
        || has_port(62077)
        || has_port(62078)
        || has_mdns("Apple Companion")
        || has_mdns("RemotePairing")
        || has_mdns("AirPlay")
        || has_mdns("AirTunes")
    {
        return LanNodeRole::AppleDevice;
    }

    if has_port(8123)
        || has_port(1883)
        || has_port(8008)
        || has_port(554)
        || has_mdns("HomeKit")
        || has_mdns("Chromecast")
    {
        return LanNodeRole::SmartIot;
    }

    if has_port(445)
        || has_port(548)
        || has_port(5001)
        || has_mdns("SMB")
        || has_mdns("AFP")
        || (has_port(22) && (has_port(80) || has_port(443) || has_port(3000)))
    {
        return LanNodeRole::NasOrServer;
    }

    if let Some(h) = hostname {
        let lower = h.to_ascii_lowercase();
        if lower.contains("mac")
            || lower.contains("iphone")
            || lower.contains("ipad")
            || lower.contains("mbp")
            || lower.contains("mba")
        {
            return LanNodeRole::AppleDevice;
        }
        if lower.contains("nas") || lower.contains("synology") || lower.contains("qnap") {
            return LanNodeRole::NasOrServer;
        }
        if lower.contains("printer") || lower.contains("epson") || lower.contains("brother") {
            return LanNodeRole::Printer;
        }
    }

    if is_private_mac {
        return LanNodeRole::MobilePrivate;
    }

    LanNodeRole::LanHost
}

fn local_short_hostname() -> Option<String> {
    let mut buf = [0 as libc::c_char; 128];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr(), buf.len()) };
    if rc != 0 {
        return None;
    }
    let raw = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .trim()
        .to_string();
    if raw.is_empty() {
        None
    } else if raw.ends_with(".local") {
        Some(raw)
    } else {
        Some(format!("{}.local", raw))
    }
}

fn local_clock_hhmmss() -> String {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mdns_ptr_srv_and_a_records() {
        // Synthetic mDNS response packet:
        // Header (12 bytes): ANCOUNT=2 (PTR + SRV), ARCOUNT=1 (A)
        let mut pkt = vec![
            0x00, 0x00, // ID
            0x84, 0x00, // Flags: Response, Authoritative
            0x00, 0x00, // QDCOUNT=0
            0x00, 0x02, // ANCOUNT=2
            0x00, 0x00, // NSCOUNT=0
            0x00, 0x01, // ARCOUNT=1
        ];
        // RR1: `_airplay._tcp.local` PTR -> `LivingRoom._airplay._tcp.local`
        let r1_name = b"\x08_airplay\x04_tcp\x05local\x00";
        let r1_target = b"\x0aLivingRoom\x08_airplay\x04_tcp\x05local\x00";
        pkt.extend_from_slice(r1_name);
        pkt.extend_from_slice(&12u16.to_be_bytes()); // PTR
        pkt.extend_from_slice(&1u16.to_be_bytes()); // IN
        pkt.extend_from_slice(&120u32.to_be_bytes()); // TTL
        pkt.extend_from_slice(&(r1_target.len() as u16).to_be_bytes());
        pkt.extend_from_slice(r1_target);

        // RR2: `LivingRoom._airplay._tcp.local` SRV -> `rwang-ltm.local`
        let r2_target = b"\x09rwang-ltm\x05local\x00";
        pkt.extend_from_slice(r1_target);
        pkt.extend_from_slice(&33u16.to_be_bytes()); // SRV
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&((6 + r2_target.len()) as u16).to_be_bytes());
        pkt.extend_from_slice(&[0, 0, 0, 0, 0x1b, 0x58]); // prio, weight, port 7000
        pkt.extend_from_slice(r2_target);

        // RR3: `rwang-ltm.local` A -> 10.0.0.210
        pkt.extend_from_slice(r2_target);
        pkt.extend_from_slice(&1u16.to_be_bytes()); // A
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[10, 0, 0, 210]);

        let mut map = HashMap::new();
        parse_mdns_response(&pkt, "10.0.0.210", &mut map);
        let info = map.get("10.0.0.210").expect("sender entry parsed");
        assert_eq!(info.hostname.as_deref(), Some("rwang-ltm.local"));
        assert!(info.services.contains("AirPlay"));
    }

    #[test]
    fn classifies_router_apple_printer_nas_and_iot_nodes() {
        assert_eq!(
            classify_lan_node(true, false, false, None, &[], &[]),
            LanNodeRole::Gateway
        );
        assert_eq!(
            classify_lan_node(false, true, false, None, &[], &[]),
            LanNodeRole::ThisMac
        );
        // Apple Mac listens on port 5000 (AirTunes) + 62077 (Companion) -> must classify as AppleDevice, not NAS
        assert_eq!(
            classify_lan_node(
                false,
                false,
                false,
                Some("rwang-ltm.local"),
                &[
                    LanServiceInfo {
                        port: 5000,
                        protocol: "TCP".into(),
                        label: "AirTunes/AirPlay".into(),
                        detail: Some("AirTunes/865.7.1".into()),
                    },
                    LanServiceInfo {
                        port: 62077,
                        protocol: "TCP".into(),
                        label: "Apple Sync".into(),
                        detail: None,
                    },
                ],
                &["AirPlay".into()]
            ),
            LanNodeRole::AppleDevice
        );
        assert_eq!(
            classify_lan_node(
                false,
                false,
                false,
                None,
                &[LanServiceInfo {
                    port: 631,
                    protocol: "TCP".into(),
                    label: "IPP/Print".into(),
                    detail: None,
                }],
                &[]
            ),
            LanNodeRole::Printer
        );
        assert_eq!(
            classify_lan_node(
                false,
                false,
                false,
                Some("diskstation.local"),
                &[LanServiceInfo {
                    port: 445,
                    protocol: "TCP".into(),
                    label: "SMB".into(),
                    detail: None,
                }],
                &[]
            ),
            LanNodeRole::NasOrServer
        );
        assert_eq!(
            classify_lan_node(
                false,
                false,
                true,
                None,
                &[],
                &[]
            ),
            LanNodeRole::MobilePrivate
        );
    }
}

#![allow(dead_code)]

use std::collections::HashMap;

/// Raw CPU jiffies parsed from a single line of `/proc/stat`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinuxCpuTicks {
    pub user: u64,
    pub system: u64,
    pub idle: u64,
}

impl LinuxCpuTicks {
    pub fn total(self) -> u64 {
        self.user
            .saturating_add(self.system)
            .saturating_add(self.idle)
    }

    pub fn delta_pct(self, prev: Self) -> (f32, f32, f32) {
        let du = self.user.saturating_sub(prev.user);
        let ds = self.system.saturating_sub(prev.system);
        let di = self.idle.saturating_sub(prev.idle);
        let tot = du.saturating_add(ds).saturating_add(di);
        if tot == 0 {
            return (0.0, 0.0, 100.0);
        }
        let u = (du as f64 / tot as f64 * 100.0) as f32;
        let s = (ds as f64 / tot as f64 * 100.0) as f32;
        let i = (di as f64 / tot as f64 * 100.0) as f32;
        (u.clamp(0.0, 100.0), s.clamp(0.0, 100.0), i.clamp(0.0, 100.0))
    }
}

/// Parse `/proc/stat` into aggregate CPU ticks + per-core (`cpu0`, `cpu1`, ...) ticks.
pub fn parse_proc_stat(raw: &str) -> (LinuxCpuTicks, Vec<LinuxCpuTicks>) {
    let mut agg = LinuxCpuTicks::default();
    let mut cores = Vec::new();
    for line in raw.lines() {
        let mut it = line.split_whitespace();
        let Some(tag) = it.next() else { continue };
        if !tag.starts_with("cpu") {
            continue;
        }
        let nums: Vec<u64> = it.filter_map(|s| s.parse::<u64>().ok()).collect();
        if nums.len() < 4 {
            continue;
        }
        // fields: user nice system idle iowait irq softirq steal
        let user = nums[0].saturating_add(nums[1]);
        let idle = nums[3].saturating_add(*nums.get(4).unwrap_or(&0));
        let system = nums[2]
            .saturating_add(*nums.get(5).unwrap_or(&0))
            .saturating_add(*nums.get(6).unwrap_or(&0))
            .saturating_add(*nums.get(7).unwrap_or(&0));
        let t = LinuxCpuTicks { user, system, idle };
        if tag == "cpu" {
            agg = t;
        } else if tag[3..].chars().all(|c| c.is_ascii_digit()) {
            cores.push(t);
        }
    }
    (agg, cores)
}

/// Parse CPU model name from `/proc/cpuinfo` (handles both x86_64 and ARM64 servers/VMs).
pub fn parse_cpu_model(raw: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    let mut arm_implementer: Option<String> = None;
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if val.is_empty() {
                continue;
            }
            if key.eq_ignore_ascii_case("model name") {
                return Some(val.to_string());
            }
            // Never treat numeric core indices (`processor : 0`) as a CPU model name.
            let is_numeric = val.chars().all(|c| c.is_ascii_digit());
            if fallback.is_none()
                && !is_numeric
                && (key.eq_ignore_ascii_case("Hardware")
                    || key.eq_ignore_ascii_case("Model")
                    || key == "Processor")
            {
                fallback = Some(val.to_string());
            }
            if arm_implementer.is_none() && key.eq_ignore_ascii_case("CPU implementer") {
                arm_implementer = Some(val.to_ascii_lowercase());
            }
        }
    }
    if fallback.is_some() {
        return fallback;
    }
    match arm_implementer.as_deref() {
        Some("0x61") => Some("Apple Silicon (ARM64)".to_string()),
        Some("0x41") => Some("ARM Neoverse / Cortex (ARM64)".to_string()),
        Some("0xc0") => Some("Ampere ARM64".to_string()),
        Some("0x51") => Some("Qualcomm ARM64".to_string()),
        Some("0x42") => Some("Broadcom ARM64".to_string()),
        Some("0x4e") => Some("NVIDIA Grace (ARM64)".to_string()),
        _ => None,
    }
}

/// Parse `/proc/loadavg` -> `[1m, 5m, 15m]`.
pub fn parse_loadavg(raw: &str) -> [f64; 3] {
    let mut it = raw.split_whitespace();
    let l1 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let l5 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let l15 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    [l1, l5, l15]
}

/// Parse `/proc/uptime` -> elapsed uptime seconds.
pub fn parse_uptime(raw: &str) -> u64 {
    raw.split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64)
        .unwrap_or(0)
}

/// Parsed values from `/proc/meminfo` (all in bytes).
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxMemInfo {
    pub mem_total: u64,
    pub mem_available: u64,
    pub mem_free: u64,
    pub buffers: u64,
    pub cached: u64,
    pub anon_pages: u64,
    pub shmem: u64,
    pub slab: u64,
    pub s_reclaimable: u64,
    pub s_unreclaim: u64,
    pub kernel_stack: u64,
    pub page_tables: u64,
    pub mlocked: u64,
    pub zswap: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

pub fn parse_meminfo(raw: &str) -> LinuxMemInfo {
    let mut m = LinuxMemInfo::default();
    for line in raw.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let kb = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match k.trim() {
            "MemTotal" => m.mem_total = bytes,
            "MemAvailable" => m.mem_available = bytes,
            "MemFree" => m.mem_free = bytes,
            "Buffers" => m.buffers = bytes,
            "Cached" => m.cached = bytes,
            "AnonPages" => m.anon_pages = bytes,
            "Shmem" => m.shmem = bytes,
            "Slab" => m.slab = bytes,
            "SReclaimable" => m.s_reclaimable = bytes,
            "SUnreclaim" => m.s_unreclaim = bytes,
            "KernelStack" => m.kernel_stack = bytes,
            "PageTables" => m.page_tables = bytes,
            "Mlocked" => m.mlocked = bytes,
            "Zswap" | "Zswapped" if m.zswap == 0 => m.zswap = bytes,
            "SwapTotal" => m.swap_total = bytes,
            "SwapFree" => m.swap_free = bytes,
            _ => {}
        }
    }
    if m.mem_available == 0 && m.mem_total > 0 {
        m.mem_available = m
            .mem_free
            .saturating_add(m.buffers)
            .saturating_add(m.cached)
            .min(m.mem_total);
    }
    m
}

/// Parse `/proc/vmstat` -> `(pswpin, pswpout)`.
pub fn parse_vmstat_swap(raw: &str) -> (u64, u64) {
    let mut pin = 0u64;
    let mut pout = 0u64;
    for line in raw.lines() {
        let mut it = line.split_whitespace();
        match (it.next(), it.next().and_then(|v| v.parse::<u64>().ok())) {
            (Some("pswpin"), Some(v)) => pin = v,
            (Some("pswpout"), Some(v)) => pout = v,
            _ => {}
        }
    }
    (pin, pout)
}

/// Parse `/proc/pressure/memory` `some avg10=...` percentage (Linux PSI).
pub fn parse_psi_some_avg10(raw: &str) -> Option<f32> {
    for line in raw.lines() {
        if !line.starts_with("some ") {
            continue;
        }
        for tok in line.split_whitespace() {
            if let Some(val) = tok.strip_prefix("avg10=") {
                if let Ok(v) = val.parse::<f32>() {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Check if a `/proc/diskstats` device name represents a whole physical/virtual block disk
/// (excludes partitions like `sda1`, `nvme0n1p1`, `vda2`, `loop0`, `ram0`).
pub fn is_whole_disk_name(name: &str) -> bool {
    if name.starts_with("loop")
        || name.starts_with("ram")
        || name.starts_with("zram")
        || name.starts_with("dm-")
        || name.starts_with("sr")
    {
        return false;
    }
    if let Some(rest) = name.strip_prefix("nvme") {
        // nvme0n1 is a whole disk; nvme0n1p1 is a partition
        return rest.contains('n') && !rest.contains('p');
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return !rest.is_empty() && !rest.contains('p');
    }
    if name.starts_with("sd") || name.starts_with("vd") || name.starts_with("xvd") || name.starts_with("hd") {
        // Whole disks end with an ASCII letter (sda, vda, xvda); partitions end with digits (sda1)
        return name.bytes().last().map(|b| b.is_ascii_alphabetic()).unwrap_or(false);
    }
    false
}

/// Parse `/proc/diskstats` -> cumulative `(read_bytes, write_bytes)` across whole disks (512 B/sector).
pub fn parse_diskstats_bytes(raw: &str) -> (u64, u64) {
    let mut read_sectors = 0u64;
    let mut write_sectors = 0u64;
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let dev = cols[2];
        if !is_whole_disk_name(dev) {
            continue;
        }
        if let Ok(rs) = cols[5].parse::<u64>() {
            read_sectors = read_sectors.saturating_add(rs);
        }
        if let Ok(ws) = cols[9].parse::<u64>() {
            write_sectors = write_sectors.saturating_add(ws);
        }
    }
    (read_sectors.saturating_mul(512), write_sectors.saturating_mul(512))
}

/// Parse `/proc/net/dev` -> map of `iface_name -> (rx_bytes, tx_bytes)`.
pub fn parse_proc_net_dev(raw: &str) -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for line in raw.lines().skip(2) {
        let Some((name_part, stats_part)) = line.split_once(':') else {
            continue;
        };
        let iface = name_part.trim().to_string();
        if iface.is_empty() {
            continue;
        }
        let cols: Vec<&str> = stats_part.split_whitespace().collect();
        if cols.len() < 9 {
            continue;
        }
        let rx = cols[0].parse::<u64>().unwrap_or(0);
        let tx = cols[8].parse::<u64>().unwrap_or(0);
        out.push((iface, rx, tx));
    }
    out
}

/// Decoded listening TCP socket entry from `/proc/net/tcp` or `/proc/net/tcp6`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxListenSocket {
    pub bind_addr: String,
    pub port: u16,
    pub inode: u64,
}

/// Parse `/proc/net/tcp` (IPv4) or `/proc/net/tcp6` (IPv6) for `st == 0A` (TCP_LISTEN).
pub fn parse_proc_net_tcp(raw: &str, ipv6: bool) -> Vec<LinuxListenSocket> {
    let mut out = Vec::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        // State 0A = TCP_LISTEN
        if cols[3] != "0A" {
            continue;
        }
        let Some((ip_hex, port_hex)) = cols[1].split_once(':') else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(port_hex, 16) else {
            continue;
        };
        let Ok(inode) = cols[9].parse::<u64>() else {
            continue;
        };
        if port == 0 || inode == 0 {
            continue;
        }
        let bind_addr = if ipv6 {
            decode_proc_ipv6(ip_hex)
        } else {
            decode_proc_ipv4(ip_hex)
        };
        out.push(LinuxListenSocket {
            bind_addr,
            port,
            inode,
        });
    }
    out
}

fn decode_proc_ipv4(hex: &str) -> String {
    if hex.len() != 8 {
        return "0.0.0.0".to_string();
    }
    let Ok(v) = u32::from_str_radix(hex, 16) else {
        return "0.0.0.0".to_string();
    };
    let b = v.to_ne_bytes();
    // On little-endian CPUs (x86_64/arm64), /proc/net/tcp prints the 32-bit network-order IP in host byte order.
    if cfg!(target_endian = "little") {
        format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
    } else {
        format!("{}.{}.{}.{}", b[3], b[2], b[1], b[0])
    }
}

fn decode_proc_ipv6(hex: &str) -> String {
    if hex.len() != 32 {
        return "::".to_string();
    }
    if hex == "00000000000000000000000000000000" {
        return "::".to_string();
    }
    if hex == "00000000000000000000000001000000" || hex == "00000000000000000000000000000001" {
        return "::1".to_string();
    }
    // IPv4-mapped IPv6 (::ffff:a.b.c.d)
    if let Some(v4_hex) = hex.strip_prefix("0000000000000000FFFF0000").or_else(|| hex.strip_prefix("00000000000000000000FFFF")) {
        return decode_proc_ipv4(v4_hex);
    }
    "::".to_string()
}

/// Parsed fields from `/proc/<pid>/status`.
#[derive(Debug, Clone, Default)]
pub struct LinuxProcStatus {
    pub name: String,
    pub state: char,
    pub ppid: i32,
    pub uid: u32,
    pub rss_bytes: u64,
    pub locked_bytes: u64,
    pub threads: u32,
}

pub fn parse_proc_status(raw: &str) -> LinuxProcStatus {
    let mut s = LinuxProcStatus::default();
    for line in raw.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let v = rest.trim();
        match k.trim() {
            "Name" => s.name = v.to_string(),
            "State" => s.state = v.chars().next().unwrap_or('?'),
            "PPid" => s.ppid = v.parse().unwrap_or(0),
            "Uid" => {
                s.uid = v
                    .split_whitespace()
                    .next()
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(0);
            }
            "VmRSS" => {
                let kb = v
                    .split_whitespace()
                    .next()
                    .and_then(|x| x.parse::<u64>().ok())
                    .unwrap_or(0);
                s.rss_bytes = kb.saturating_mul(1024);
            }
            "VmLck" => {
                let kb = v
                    .split_whitespace()
                    .next()
                    .and_then(|x| x.parse::<u64>().ok())
                    .unwrap_or(0);
                s.locked_bytes = kb.saturating_mul(1024);
            }
            "Threads" => s.threads = v.parse().unwrap_or(1),
            _ => {}
        }
    }
    s
}

/// Parse `/proc/<pid>/stat` safely (handles spaces/parentheses inside process `comm`).
/// Returns `(utime_ticks + stime_ticks, starttime_ticks)`.
pub fn parse_proc_pid_stat(raw: &str) -> Option<(u64, u64)> {
    let rparen = raw.rfind(')')?;
    let after = raw.get(rparen + 2..)?;
    let cols: Vec<&str> = after.split_whitespace().collect();
    // After ')': index 0 = state (field 3), index 11 = utime (field 14), index 12 = stime (field 15), index 19 = starttime (field 22)
    if cols.len() < 20 {
        return None;
    }
    let utime = cols[11].parse::<u64>().ok()?;
    let stime = cols[12].parse::<u64>().ok()?;
    let starttime = cols[19].parse::<u64>().ok()?;
    Some((utime.saturating_add(stime), starttime))
}

/// Parse `/proc/<pid>/io` -> `(read_bytes, write_bytes)`.
pub fn parse_proc_pid_io(raw: &str) -> (u64, u64) {
    let mut r = 0u64;
    let mut w = 0u64;
    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("read_bytes:") {
            r = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("write_bytes:") {
            w = v.trim().parse().unwrap_or(0);
        }
    }
    (r, w)
}

/// Parse `/proc/mounts` into `(device, mount_point, fs_type)` filtering out pseudo/virtual filesystems.
pub fn parse_proc_mounts(raw: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut seen_dev = HashMap::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let dev = cols[0];
        let mnt = cols[1].replace("\\040", " ");
        let fstype = cols[2];

        // Skip virtual/pseudo/container-overlay filesystems
        if matches!(
            fstype,
            "proc"
                | "sysfs"
                | "tmpfs"
                | "devtmpfs"
                | "devpts"
                | "cgroup"
                | "cgroup2"
                | "pstore"
                | "securityfs"
                | "debugfs"
                | "tracefs"
                | "configfs"
                | "fusectl"
                | "mqueue"
                | "hugetlbfs"
                | "autofs"
                | "squashfs"
                | "overlay"
                | "nsfs"
                | "ramfs"
                | "bpf"
                | "efivarfs"
                | "binfmt_misc"
                | "rpc_pipefs"
        ) {
            continue;
        }
        if !dev.starts_with('/') && !fstype.starts_with("nfs") && fstype != "cifs" && fstype != "smb3" {
            continue;
        }
        if mnt.starts_with("/snap/") || mnt.starts_with("/boot/efi") || mnt.starts_with("/run/") {
            continue;
        }
        // Keep shortest mount path per block device (so bind mounts don't duplicate `/`)
        if let Some(&prev_idx) = seen_dev.get(dev) {
            let prev: &(String, String, String) = &out[prev_idx];
            if mnt.len() < prev.1.len() {
                out[prev_idx] = (dev.to_string(), mnt, fstype.to_string());
            }
            continue;
        }
        seen_dev.insert(dev.to_string(), out.len());
        out.push((dev.to_string(), mnt, fstype.to_string()));
    }
    out
}

/// Parse `nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu[,power.draw] --format=csv,noheader,nounits`
pub fn parse_nvidia_smi_csv(raw: &str) -> Option<(String, f32, u64, u64, Option<f32>, Option<f32>)> {
    let line = raw.lines().find(|l| !l.trim().is_empty())?;
    let cols: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
    if cols.len() < 5 {
        return None;
    }
    let name = cols[0].to_string();
    let util = cols[1].parse::<f32>().ok()?.clamp(0.0, 100.0);
    let mem_used_mb = cols[2].parse::<u64>().unwrap_or(0);
    let mem_total_mb = cols[3].parse::<u64>().unwrap_or(0);
    let temp = cols[4].parse::<f32>().ok().filter(|&t| t > 0.0 && t < 130.0);
    let power_w = cols
        .get(5)
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|&w| (0.0..2000.0).contains(&w));
    Some((
        name,
        util,
        mem_used_mb.saturating_mul(1024 * 1024),
        mem_total_mb.saturating_mul(1024 * 1024),
        temp,
        power_w,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_linux_proc_stat_and_cpuinfo() {
        let s1 = "cpu  1000 100 300 8000 200 10 20 0 0 0\ncpu0 500 50 150 4000 100 5 10 0 0 0\ncpu1 500 50 150 4000 100 5 10 0 0 0\n";
        let s2 = "cpu  1200 100 400 8700 200 10 20 0 0 0\ncpu0 650 50 200 4300 100 5 10 0 0 0\ncpu1 550 50 200 4400 100 5 10 0 0 0\n";
        let (a1, c1) = parse_proc_stat(s1);
        let (a2, c2) = parse_proc_stat(s2);
        assert_eq!(c1.len(), 2);
        assert_eq!(c2.len(), 2);
        let (u, sys, idle) = a2.delta_pct(a1);
        assert!((u - 20.0).abs() < 0.1);
        assert!((sys - 10.0).abs() < 0.1);
        assert!((idle - 70.0).abs() < 0.1);

        let ci = "processor\t: 0\nmodel name\t: AMD EPYC 9654 96-Core Processor\n";
        assert_eq!(parse_cpu_model(ci).as_deref(), Some("AMD EPYC 9654 96-Core Processor"));

        // ARM64 Linux (e.g. OrbStack on Apple Silicon) has `processor : 0` and no `model name`
        let arm_ci = "processor\t: 0\nBogoMIPS\t: 48.00\nCPU implementer\t: 0x61\nCPU architecture: 8\n";
        assert_eq!(parse_cpu_model(arm_ci).as_deref(), Some("Apple Silicon (ARM64)"));

        // Generic ARM64 without implementer must return None, never "0"
        let bare_ci = "processor\t: 0\nBogoMIPS\t: 48.00\n";
        assert_eq!(parse_cpu_model(bare_ci), None);
    }

    #[test]
    fn test_linux_meminfo_psi_and_vmstat() {
        let raw = "\
MemTotal:       32768000 kB
MemFree:         4096000 kB
MemAvailable:   20480000 kB
Buffers:          512000 kB
Cached:         12000000 kB
AnonPages:      10240000 kB
Slab:            1024000 kB
SReclaimable:     512000 kB
KernelStack:       16000 kB
PageTables:        32000 kB
SwapTotal:       8388608 kB
SwapFree:        8000000 kB
";
        let m = parse_meminfo(raw);
        assert_eq!(m.mem_total, 32768000 * 1024);
        assert_eq!(m.mem_available, 20480000 * 1024);
        assert_eq!(m.swap_total - m.swap_free, 388608 * 1024);

        let psi = "some avg10=12.50 avg60=3.10 avg300=1.00 total=12345\nfull avg10=1.20 avg60=0.50 avg300=0.10 total=999\n";
        assert_eq!(parse_psi_some_avg10(psi), Some(12.5));

        let vm = "nr_free_pages 100\npswpin 42\npswpout 108\n";
        assert_eq!(parse_vmstat_swap(vm), (42, 108));
    }

    #[test]
    fn test_linux_diskstats_mounts_net_and_tcp() {
        assert!(is_whole_disk_name("nvme0n1"));
        assert!(!is_whole_disk_name("nvme0n1p1"));
        assert!(is_whole_disk_name("sda"));
        assert!(!is_whole_disk_name("sda1"));
        assert!(is_whole_disk_name("vda"));
        assert!(!is_whole_disk_name("loop0"));

        let ds = "\
 259       0 nvme0n1 100 0 2000 50 80 0 4000 40 0 30 90
 259       1 nvme0n1p1 100 0 2000 50 80 0 4000 40 0 30 90
";
        assert_eq!(parse_diskstats_bytes(ds), (2000 * 512, 4000 * 512));

        let mnt = "\
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
tmpfs /run tmpfs rw,nosuid 0 0
/dev/sda1 /data xfs rw,relatime 0 0
overlay /var/lib/docker/overlay2/abc/merged overlay rw 0 0
";
        let vols = parse_proc_mounts(mnt);
        assert_eq!(vols.len(), 2);
        assert_eq!(vols[0].1, "/");
        assert_eq!(vols[1].1, "/data");

        let tcp = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 98765 1 0000000000000000 100 0 0 10 0
   1: 00000000:0050 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1 0000000000000000 100 0 0 10 0
   2: 0100007F:1234 0100007F:5678 01 00000000:00000000 00:00000000 00000000  1000        0 55555 1 0000000000000000 100 0 0 10 0
";
        let socks = parse_proc_net_tcp(tcp, false);
        assert_eq!(socks.len(), 2);
        assert_eq!(socks[0].bind_addr, "127.0.0.1");
        assert_eq!(socks[0].port, 3000);
        assert_eq!(socks[0].inode, 98765);
        assert_eq!(socks[1].bind_addr, "0.0.0.0");
        assert_eq!(socks[1].port, 80);

        let smi = "NVIDIA H100 80GB HBM3, 74, 42100, 81559, 61, 315.4\n";
        let (name, util, used, tot, temp, pwr) = parse_nvidia_smi_csv(smi).unwrap();
        assert_eq!(name, "NVIDIA H100 80GB HBM3");
        assert_eq!(util, 74.0);
        assert_eq!(used, 42100 * 1024 * 1024);
        assert_eq!(tot, 81559 * 1024 * 1024);
        assert_eq!(temp, Some(61.0));
        assert_eq!(pwr, Some(315.4));
    }

    #[test]
    fn test_linux_proc_status_stat_and_io() {
        let status = "Name:\tpython3\nState:\tT (stopped)\nPPid:\t1\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t204800 kB\nVmLck:\t1024 kB\nThreads:\t8\n";
        let st = parse_proc_status(status);
        assert_eq!(st.name, "python3");
        assert_eq!(st.state, 'T');
        assert_eq!(st.ppid, 1);
        assert_eq!(st.uid, 1000);
        assert_eq!(st.rss_bytes, 204800 * 1024);
        assert_eq!(st.locked_bytes, 1024 * 1024);
        assert_eq!(st.threads, 8);

        let stat_line = "4821 (Web Content (1)) S 1 4821 4821 0 -1 4194304 100 0 0 0 350 120 0 0 20 0 12 0 987654 123456 5000";
        assert_eq!(parse_proc_pid_stat(stat_line), Some((470, 987654)));

        let io = "rchar: 1000\nwchar: 2000\nread_bytes: 4096000\nwrite_bytes: 1024000\n";
        assert_eq!(parse_proc_pid_io(io), (4096000, 1024000));
    }
}

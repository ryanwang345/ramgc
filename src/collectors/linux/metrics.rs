//! Linux hardware telemetry collectors: CPU, GPU, Disk, Network, Battery, and hwmon PWM Fan.

use crate::collectors::linux_parse::{
    parse_cpu_model, parse_diskstats_bytes, parse_loadavg, parse_nvidia_smi_csv, parse_proc_mounts,
    parse_proc_net_dev, parse_proc_stat, parse_uptime, LinuxCpuTicks,
};
use crate::collectors::game_curve_pct;
use crate::state::{
    BatteryMetrics, CpuMetrics, DiskMetrics, FanControlMode, FanInfo, FanMetrics, GpuMetrics,
    NetInterfaceInfo, NetMetrics, ThermalState, VolumeInfo,
};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs;
use std::path::Path;
use std::time::Instant;

pub(super) struct LinuxCpuCollector {
    chip_name: String,
    prev_agg: LinuxCpuTicks,
    prev_cores: Vec<LinuxCpuTicks>,
    prev_rapl_uj: Option<u64>,
    prev_rapl_time: Instant,
    cached_power_w: Option<f32>,
}

impl LinuxCpuCollector {
    pub(super) fn new() -> Self {
        let chip_name = fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| parse_cpu_model(&s))
            .unwrap_or_else(|| format!("Linux {}", std::env::consts::ARCH));
        let (prev_agg, prev_cores) = fs::read_to_string("/proc/stat")
            .map(|s| parse_proc_stat(&s))
            .unwrap_or_default();
        let prev_rapl_uj = read_linux_rapl_energy_uj();
        Self {
            chip_name,
            prev_agg,
            prev_cores,
            prev_rapl_uj,
            prev_rapl_time: Instant::now(),
            cached_power_w: None,
        }
    }

    pub(super) fn sample(&mut self) -> CpuMetrics {
        let (agg, cores) = fs::read_to_string("/proc/stat")
            .map(|s| parse_proc_stat(&s))
            .unwrap_or_default();
        let (user_pct, system_pct, idle_pct) = agg.delta_pct(self.prev_agg);
        let per_core_pct: Vec<f32> = cores
            .iter()
            .enumerate()
            .map(|(i, &cur)| {
                let prev = self.prev_cores.get(i).copied().unwrap_or(cur);
                let (u, s, _) = cur.delta_pct(prev);
                (u + s).clamp(0.0, 100.0)
            })
            .collect();
        self.prev_agg = agg;
        self.prev_cores = cores;

        let core_count = per_core_pct.len().max(1);
        let load_avg = fs::read_to_string("/proc/loadavg")
            .map(|s| parse_loadavg(&s))
            .unwrap_or([0.0; 3]);
        let uptime_secs = fs::read_to_string("/proc/uptime")
            .map(|s| parse_uptime(&s))
            .unwrap_or(0);
        let temp_c = read_linux_cpu_temp();
        let power_watts = self.sample_power_watts();
        let thermal_state = match temp_c {
            Some(t) if t >= 92.0 => ThermalState::Critical,
            Some(t) if t >= 82.0 => ThermalState::Serious,
            Some(t) if t >= 70.0 => ThermalState::Fair,
            _ => ThermalState::Nominal,
        };

        CpuMetrics {
            chip_name: self.chip_name.clone(),
            user_pct,
            system_pct,
            idle_pct,
            temp_c,
            power_watts,
            thermal_state,
            core_count,
            p_core_count: None,
            e_core_count: None,
            per_core_pct,
            load_avg,
            uptime_secs,
        }
    }
}

impl LinuxCpuCollector {
    fn sample_power_watts(&mut self) -> Option<f32> {
        let dt = self.prev_rapl_time.elapsed().as_secs_f64();
        if dt < 0.08 {
            return self.cached_power_w.or_else(read_linux_cpu_hwmon_power);
        }
        if let Some(cur_uj) = read_linux_rapl_energy_uj() {
            let w = match self.prev_rapl_uj {
                Some(prev_uj) if cur_uj >= prev_uj => {
                    let watts = ((cur_uj - prev_uj) as f64 / 1_000_000.0 / dt) as f32;
                    (0.0..=1500.0).contains(&watts).then_some(watts)
                }
                _ => None,
            };
            self.prev_rapl_uj = Some(cur_uj);
            self.prev_rapl_time = Instant::now();
            if w.is_some() {
                self.cached_power_w = w;
                return w;
            }
        }
        let hwmon_w = read_linux_cpu_hwmon_power();
        self.cached_power_w = hwmon_w;
        hwmon_w
    }
}

fn read_linux_rapl_energy_uj() -> Option<u64> {
    let entries = fs::read_dir("/sys/class/powercap").ok()?;
    let mut sum_uj = 0u64;
    let mut found = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("intel-rapl:") || name.matches(':').count() != 1 {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(entry.path().join("energy_uj")) {
            if let Ok(uj) = raw.trim().parse::<u64>() {
                sum_uj = sum_uj.saturating_add(uj);
                found = true;
            }
        }
    }
    found.then_some(sum_uj)
}

fn read_linux_hwmon_microwatts(dir: &Path) -> Option<f32> {
    for fname in ["power1_average", "power1_input"] {
        if let Ok(raw) = fs::read_to_string(dir.join(fname)) {
            if let Ok(uw) = raw.trim().parse::<f64>() {
                let w = (uw / 1_000_000.0) as f32;
                if (0.01..=2000.0).contains(&w) {
                    return Some(w);
                }
            }
        }
    }
    None
}

fn read_linux_cpu_hwmon_power() -> Option<f32> {
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = fs::read_to_string(p.join("name"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if name.contains("zenpower")
            || name.contains("amd_energy")
            || name.contains("k10temp")
            || name.contains("coretemp")
            || name.contains("cpu_thermal")
            || name.contains("soc_thermal")
        {
            if let Some(w) = read_linux_hwmon_microwatts(&p) {
                return Some(w);
            }
        }
    }
    None
}

pub(super) fn read_linux_system_power(
    battery: Option<&BatteryMetrics>,
    cpu_w: Option<f32>,
    gpu_w: Option<f32>,
) -> Option<f32> {
    let floor = cpu_w.unwrap_or(0.0) + gpu_w.unwrap_or(0.0);
    if let Some(w) = battery.and_then(|b| b.power_watts) {
        return Some(w.max(floor));
    }
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if name.contains("power_meter")
                || name.contains("acpi_power")
                || name.contains("ibmpex")
                || name.contains("ina2")
                || name.contains("ltc29")
            {
                if let Some(w) = read_linux_hwmon_microwatts(&p) {
                    return Some(w.max(floor));
                }
            }
        }
    }
    (floor > 0.0).then_some(floor)
}

fn read_linux_cpu_temp() -> Option<f32> {
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        let mut fallback = None;
        for entry in entries.flatten() {
            let p = entry.path();
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let is_cpu = name.contains("coretemp")
                || name.contains("k10temp")
                || name.contains("zenpower")
                || name.contains("cpu_thermal")
                || name.contains("acpitz")
                || name.contains("soc_thermal");
            if let Ok(raw) = fs::read_to_string(p.join("temp1_input")) {
                if let Ok(milli) = raw.trim().parse::<f32>() {
                    let c = milli / 1000.0;
                    if (5.0..=125.0).contains(&c) {
                        if is_cpu {
                            return Some(c);
                        }
                        if fallback.is_none() && !name.contains("nvme") && !name.contains("gpu") {
                            fallback = Some(c);
                        }
                    }
                }
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(raw) = fs::read_to_string(p.join("temp")) {
                if let Ok(milli) = raw.trim().parse::<f32>() {
                    let c = milli / 1000.0;
                    if (5.0..=125.0).contains(&c) {
                        return Some(c);
                    }
                }
            }
        }
    }
    None
}

pub(super) struct LinuxGpuCollector {
    has_nvidia: bool,
    last_nvidia_poll: Option<Instant>,
    cached: GpuMetrics,
}

impl LinuxGpuCollector {
    pub(super) fn new() -> Self {
        let has_nvidia = Path::new("/proc/driver/nvidia").exists()
            || Path::new("/sys/bus/pci/drivers/nvidia").exists();
        Self {
            has_nvidia,
            last_nvidia_poll: None,
            cached: GpuMetrics {
                chip_name: if has_nvidia {
                    "NVIDIA GPU".to_string()
                } else {
                    "Linux GPU / Headless".to_string()
                },
                core_count: None,
                die_core_slots: None,
                mgpu_count: None,
                gp_count: None,
                gpu_gen: None,
                metal_plugin: None,
                core_masks: Vec::new(),
                device_pct: 0.0,
                render_pct: 0.0,
                tiler_pct: 0.0,
                temp_c: None,
                power_watts: None,
                in_use_mem_bytes: 0,
                alloc_mem_bytes: 0,
                pb_size_bytes: 0,
                tiled_scene_bytes: 0,
                split_scene_count: 0,
                recovery_count: 0,
                last_submit_pid: None,
            },
        }
    }

    pub(super) fn sample(&mut self) -> GpuMetrics {
        if self.has_nvidia {
            let should_poll = self
                .last_nvidia_poll
                .map(|t| t.elapsed() >= Duration::from_secs(2))
                .unwrap_or(true);
            if should_poll {
                self.last_nvidia_poll = Some(Instant::now());
                if let Ok(out) = std::process::Command::new("nvidia-smi")
                    .args([
                        "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw",
                        "--format=csv,noheader,nounits",
                    ])
                    .output()
                {
                    if out.status.success() {
                        let s = String::from_utf8_lossy(&out.stdout);
                        if let Some((name, util, used, total, temp, power_w)) =
                            parse_nvidia_smi_csv(&s)
                        {
                            self.cached.chip_name = name;
                            self.cached.device_pct = util;
                            self.cached.render_pct = util;
                            self.cached.in_use_mem_bytes = used;
                            self.cached.alloc_mem_bytes = total;
                            self.cached.temp_c = temp;
                            self.cached.power_watts = power_w;
                        }
                    }
                }
            }
            return self.cached.clone();
        }

        // AMD / Intel DRM sysfs fallback (zero subprocesses)
        if let Ok(entries) = fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("card") || name.contains('-') {
                    continue;
                }
                let dev = entry.path().join("device");
                if let Ok(busy) = fs::read_to_string(dev.join("gpu_busy_percent")) {
                    if let Ok(pct) = busy.trim().parse::<f32>() {
                        self.cached.chip_name = format!("DRM GPU ({})", name);
                        self.cached.device_pct = pct.clamp(0.0, 100.0);
                        self.cached.render_pct = self.cached.device_pct;
                        if let Ok(used) = fs::read_to_string(dev.join("mem_info_vram_used")) {
                            self.cached.in_use_mem_bytes = used.trim().parse().unwrap_or(0);
                        }
                        if let Ok(tot) = fs::read_to_string(dev.join("mem_info_vram_total")) {
                            self.cached.alloc_mem_bytes = tot.trim().parse().unwrap_or(0);
                        }
                        if let Ok(hwmons) = fs::read_dir(dev.join("hwmon")) {
                            for hw in hwmons.flatten() {
                                if let Some(w) = read_linux_hwmon_microwatts(&hw.path()) {
                                    self.cached.power_watts = Some(w);
                                    break;
                                }
                            }
                        }
                        break;
                    }
                }
            }
        }
        self.cached.clone()
    }
}

pub(super) struct LinuxDiskCollector {
    prev_read: u64,
    prev_write: u64,
    prev_time: Instant,
    volumes: Vec<VolumeInfo>,
    last_vol_poll: Option<Instant>,
}

impl LinuxDiskCollector {
    pub(super) fn new() -> Self {
        let (r, w) = fs::read_to_string("/proc/diskstats")
            .map(|s| parse_diskstats_bytes(&s))
            .unwrap_or((0, 0));
        Self {
            prev_read: r,
            prev_write: w,
            prev_time: Instant::now(),
            volumes: enumerate_linux_volumes(),
            last_vol_poll: Some(Instant::now()),
        }
    }

    pub(super) fn sample(&mut self) -> DiskMetrics {
        let (r, w) = fs::read_to_string("/proc/diskstats")
            .map(|s| parse_diskstats_bytes(&s))
            .unwrap_or((self.prev_read, self.prev_write));
        let dt = self.prev_time.elapsed().as_secs_f64().max(0.05);
        let read_bps = r.saturating_sub(self.prev_read) as f64 / dt;
        let write_bps = w.saturating_sub(self.prev_write) as f64 / dt;
        self.prev_read = r;
        self.prev_write = w;
        self.prev_time = Instant::now();

        if self
            .last_vol_poll
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true)
        {
            self.volumes = enumerate_linux_volumes();
            self.last_vol_poll = Some(Instant::now());
        }

        let (used_bytes, total_bytes) = read_statvfs_bytes("/");
        let (ssd_temp_c, ssd_power_watts) = read_linux_nvme_telemetry();

        DiskMetrics {
            volume_name: "/".to_string(),
            used_bytes,
            total_bytes,
            read_bytes_per_sec: read_bps,
            write_bytes_per_sec: write_bps,
            internal_read_bytes_per_sec: read_bps,
            internal_write_bytes_per_sec: write_bps,
            external_read_bytes_per_sec: 0.0,
            external_write_bytes_per_sec: 0.0,
            ssd_temp_c,
            external_ssd_temp_c: None,
            external_ssd_health_pct: None,
            ssd_power_watts,
            ssd_health_pct: None,
            ssd_tbw_tb: None,
            smart_status: None,
            volumes: self.volumes.clone(),
        }
    }
}

fn read_statvfs_bytes(path: &str) -> (u64, u64) {
    let Ok(c_path) = CString::new(path) else {
        return (0, 0);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } != 0 {
        return (0, 0);
    }
    let frsize = (st.f_frsize as u64).max(st.f_bsize as u64).max(512);
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    let avail = (st.f_bavail as u64).saturating_mul(frsize);
    (total.saturating_sub(avail), total)
}

fn enumerate_linux_volumes() -> Vec<VolumeInfo> {
    let Ok(raw) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (dev, mnt, fstype) in parse_proc_mounts(&raw) {
        let (used, total) = read_statvfs_bytes(&mnt);
        if total < 64 * 1024 * 1024 {
            continue;
        }
        let is_internal = !mnt.starts_with("/media/")
            && !mnt.starts_with("/mnt/")
            && !fstype.starts_with("nfs")
            && fstype != "cifs"
            && fstype != "smb3";
        let name = if mnt == "/" {
            "Root (/)".to_string()
        } else {
            mnt.rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(&dev)
                .to_string()
        };
        out.push(VolumeInfo {
            name,
            mount_point: mnt,
            fs_type: fstype,
            used_bytes: used,
            total_bytes: total,
            is_internal,
        });
    }
    out.sort_by(|a, b| {
        (b.mount_point == "/")
            .cmp(&(a.mount_point == "/"))
            .then_with(|| b.is_internal.cmp(&a.is_internal))
            .then_with(|| a.mount_point.cmp(&b.mount_point))
    });
    out
}

fn read_linux_nvme_telemetry() -> (Option<f32>, Option<f32>) {
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return (None, None);
    };
    let mut temp = None;
    let mut power = None;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = fs::read_to_string(p.join("name"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if name.contains("nvme") || name.contains("drivetemp") {
            if temp.is_none() {
                if let Ok(raw) = fs::read_to_string(p.join("temp1_input")) {
                    if let Ok(milli) = raw.trim().parse::<f32>() {
                        let c = milli / 1000.0;
                        if (5.0..=110.0).contains(&c) {
                            temp = Some(c);
                        }
                    }
                }
            }
            if power.is_none() {
                power = read_linux_hwmon_microwatts(&p);
            }
        }
    }
    (temp, power)
}

pub(super) struct LinuxNetCollector {
    prev_rx: u64,
    prev_tx: u64,
    prev_time: Instant,
}

impl LinuxNetCollector {
    pub(super) fn new() -> Self {
        let (rx, tx) = sum_linux_net_bytes();
        Self {
            prev_rx: rx,
            prev_tx: tx,
            prev_time: Instant::now(),
        }
    }

    pub(super) fn sample(&mut self) -> NetMetrics {
        let raw = fs::read_to_string("/proc/net/dev").unwrap_or_default();
        let parsed = parse_proc_net_dev(&raw);
        let ipv4_map = read_linux_ipv4_map();

        let mut total_rx = 0u64;
        let mut total_tx = 0u64;
        let mut interfaces = Vec::new();
        let mut primary_iface = String::new();
        let mut local_ip = "127.0.0.1".to_string();

        for (name, rx, tx) in parsed {
            if name == "lo" {
                continue;
            }
            let is_virtual = name.starts_with("docker")
                || name.starts_with("veth")
                || name.starts_with("br-")
                || name.starts_with("virbr");
            if !is_virtual {
                total_rx = total_rx.saturating_add(rx);
                total_tx = total_tx.saturating_add(tx);
            }
            let oper = fs::read_to_string(format!("/sys/class/net/{}/operstate", name))
                .unwrap_or_default()
                .trim()
                .to_string();
            let ipv4 = ipv4_map.get(&name).cloned();
            let is_up = oper == "up" || (oper == "unknown" && ipv4.is_some());
            if primary_iface.is_empty() && !is_virtual && is_up && ipv4.is_some() {
                primary_iface = name.clone();
                if let Some(ip) = &ipv4 {
                    local_ip = ip.clone();
                }
            }
            if !is_virtual || ipv4.is_some() {
                interfaces.push(NetInterfaceInfo {
                    name,
                    ipv4,
                    rx_bytes: rx,
                    tx_bytes: tx,
                    is_up,
                });
            }
        }
        if primary_iface.is_empty() {
            if let Some(first) = interfaces.first() {
                primary_iface = first.name.clone();
                if let Some(ip) = &first.ipv4 {
                    local_ip = ip.clone();
                }
            } else {
                primary_iface = "eth0".to_string();
            }
        }

        let dt = self.prev_time.elapsed().as_secs_f64().max(0.05);
        let down_bps = total_rx.saturating_sub(self.prev_rx) as f64 / dt;
        let up_bps = total_tx.saturating_sub(self.prev_tx) as f64 / dt;
        self.prev_rx = total_rx;
        self.prev_tx = total_tx;
        self.prev_time = Instant::now();

        NetMetrics {
            down_bytes_per_sec: down_bps,
            up_bytes_per_sec: up_bps,
            local_ip,
            primary_iface,
            interfaces,
        }
    }
}

fn sum_linux_net_bytes() -> (u64, u64) {
    let raw = fs::read_to_string("/proc/net/dev").unwrap_or_default();
    let mut rx_sum = 0u64;
    let mut tx_sum = 0u64;
    for (name, rx, tx) in parse_proc_net_dev(&raw) {
        if name == "lo"
            || name.starts_with("docker")
            || name.starts_with("veth")
            || name.starts_with("br-")
        {
            continue;
        }
        rx_sum = rx_sum.saturating_add(rx);
        tx_sum = tx_sum.saturating_add(tx);
    }
    (rx_sum, tx_sum)
}

fn read_linux_ipv4_map() -> HashMap<String, String> {
    let mut map = HashMap::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 || ifap.is_null() {
            return map;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_name.is_null() && !ifa.ifa_addr.is_null() {
                if (*ifa.ifa_addr).sa_family as i32 == libc::AF_INET {
                    let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let b = sin.sin_addr.s_addr.to_ne_bytes();
                    map.entry(name)
                        .or_insert_with(|| format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]));
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    map
}

pub(super) fn sample_linux_battery() -> Option<BatteryMetrics> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let kind = fs::read_to_string(p.join("type"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if kind != "Battery" {
            continue;
        }
        let cap: f32 = fs::read_to_string(p.join("capacity"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let status = fs::read_to_string(p.join("status"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let power_uw: Option<f32> = fs::read_to_string(p.join("power_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .map(|u| u / 1_000_000.0);
        let cycles = fs::read_to_string(p.join("cycle_count"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        let full = fs::read_to_string(p.join("energy_full"))
            .or_else(|_| fs::read_to_string(p.join("charge_full")))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok());
        let design = fs::read_to_string(p.join("energy_full_design"))
            .or_else(|_| fs::read_to_string(p.join("charge_full_design")))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok());
        let health_pct = match (full, design) {
            (Some(f), Some(d)) if d > 0.0 => Some((f / d * 100.0).clamp(0.0, 100.0)),
            _ => None,
        };
        return Some(BatteryMetrics {
            charge_pct: cap.clamp(0.0, 100.0),
            is_charging: status == "charging",
            external_connected: status != "discharging",
            fully_charged: status == "full",
            power_watts: power_uw,
            adapter_watts: None,
            health_pct,
            cycle_count: cycles,
            temp_c: None,
            time_remaining_mins: None,
        });
    }
    None
}

pub(super) fn sample_linux_fans() -> FanMetrics {
    let mut fans = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return FanMetrics { fans };
    };
    for entry in entries.flatten() {
        let p = entry.path();
        for n in 1..=4usize {
            let input_p = p.join(format!("fan{}_input", n));
            if let Ok(raw) = fs::read_to_string(&input_p) {
                if let Ok(rpm) = raw.trim().parse::<f32>() {
                    if (0.0..20_000.0).contains(&rpm) {
                        let min_rpm = fs::read_to_string(p.join(format!("fan{}_min", n)))
                            .ok()
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .filter(|&v| v >= 0.0 && v < 20_000.0);
                        let max_rpm = fs::read_to_string(p.join(format!("fan{}_max", n)))
                            .ok()
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .filter(|&v| v > 100.0 && v < 20_000.0);
                        let manual_mode = fs::read_to_string(p.join(format!("pwm{}_enable", n)))
                            .ok()
                            .map(|s| s.trim() == "1")
                            .unwrap_or(false);
                        let duty_pct = fs::read_to_string(p.join(format!("pwm{}", n)))
                            .ok()
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .map(|v| (v / 255.0 * 100.0).clamp(0.0, 100.0));
                        fans.push(FanInfo {
                            index: fans.len(),
                            rpm,
                            min_rpm,
                            max_rpm,
                            target_rpm: None,
                            duty_pct,
                            power_watts: None,
                            power_is_estimated: false,
                            manual_mode,
                        });
                    }
                }
            }
        }
    }
    FanMetrics { fans }
}

pub(super) fn apply_linux_fan_control(mode: FanControlMode, max_temp_c: Option<f32>) -> Result<String, String> {
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return Err("No /sys/class/hwmon fan controllers found".to_string());
    };
    let mut pwm_paths = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        for n in 1..=4usize {
            let pwm = p.join(format!("pwm{}", n));
            let en = p.join(format!("pwm{}_enable", n));
            if pwm.exists() && en.exists() {
                pwm_paths.push((en, pwm));
            }
        }
    }
    if pwm_paths.is_empty() {
        return Err("No controllable PWM fan found (VM or unsupported hwmon)".to_string());
    }
    if matches!(mode, FanControlMode::Auto) {
        for (en, _) in &pwm_paths {
            fs::write(en, "2").map_err(|_| "Root required — run `sudo vitals` to control fan speed".to_string())?;
        }
        return Ok("Restored Linux Auto PWM fan control".to_string());
    }
    let thermal_override = max_temp_c.map(|t| t >= 92.0).unwrap_or(false);
    let pct = if thermal_override {
        100u8
    } else {
        match mode {
            FanControlMode::Auto => 0,
            FanControlMode::Game => game_curve_pct(max_temp_c, None),
            FanControlMode::Boost => 70,
            FanControlMode::Manual(p) => p.clamp(20, 100),
        }
    };
    let pwm_val = ((pct as f32 / 100.0) * 255.0).round() as u8;
    for (en, pwm) in &pwm_paths {
        fs::write(en, "1").map_err(|_| "Root required — run `sudo vitals` to control fan speed".to_string())?;
        fs::write(pwm, format!("{}\n", pwm_val))
            .map_err(|_| "Root required — run `sudo vitals` to control fan speed".to_string())?;
    }
    Ok(format!("{} -> {}% (PWM {}/255)", mode.label(false), pct, pwm_val))
}

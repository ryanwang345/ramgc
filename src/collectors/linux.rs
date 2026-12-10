use crate::collectors::linux_parse::{
    parse_cpu_model, parse_diskstats_bytes, parse_loadavg, parse_meminfo, parse_nvidia_smi_csv,
    parse_proc_mounts, parse_proc_net_dev, parse_proc_net_tcp, parse_proc_pid_io,
    parse_proc_pid_stat, parse_proc_stat, parse_proc_status, parse_psi_some_avg10, parse_uptime,
    parse_vmstat_swap, LinuxCpuTicks,
};
use crate::collectors::osinfo::{collect_os_info, resolve_uid_name};
use crate::state::{
    BatteryMetrics, CpuMetrics, DevJunkEntry, DiskMetrics, FanControlMode, FanInfo, FanMetrics,
    GpuMetrics, ListeningPort, MemoryPressure, NetInterfaceInfo, NetMetrics, OsInfo, ProcessEntry,
    ProcessInspectInfo, RamMetrics, SystemSnapshot, ThermalState, VolumeInfo,
};
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DEV_PATTERNS: &[&str] = &[
    "node", "npm", "pnpm", "yarn", "bun", "deno", "tsserver", "esbuild", "vite", "webpack",
    "next-server", "python", "python3", "uvicorn", "gunicorn", "celery", "jupyter", "pytest",
    "cargo", "rustc", "rust-analyzer", "go", "gopls", "java", "gradle", "mvn", "kotlin", "dotnet",
    "ruby", "rails", "php", "clangd", "gcc", "g++", "cmake", "ninja", "postgres", "mysqld",
    "mariadbd", "redis-server", "mongod", "nginx", "caddy", "caddy2", "code", "cursor", "nvim",
];

const AI_PATTERNS: &[&str] = &[
    "ollama", "llama-server", "llama-cli", "vllm", "tgi", "text-generation", "tritonserver",
    "comfyui", "lm-studio", "koboldcpp", "sglang", "mlx", "pytorch", "torchrun", "deepspeed",
];

const VM_PATTERNS: &[&str] = &[
    "docker", "dockerd", "containerd", "podman", "conmon", "qemu", "libvirtd", "kvm",
    "firecracker", "kubelet", "k3s", "runc", "crun", "virtualbox", "vbox",
];

const PROTECTED_SERVER_NAMES: &[&str] = &[
    "systemd", "init", "sshd", "dbus-daemon", "journald", "systemd-journald", "systemd-udevd",
    "systemd-logind", "systemd-networkd", "systemd-resolved", "NetworkManager", "cron", "crond",
    "rsyslogd", "polkitd", "login", "agetty", "getty", "bash", "zsh", "fish", "sh", "dash",
    "tmux", "screen", "sudo", "su", "vitals",
];

pub struct SystemCollector {
    cpu: LinuxCpuCollector,
    gpu: LinuxGpuCollector,
    disk: LinuxDiskCollector,
    pub ram: RamCollector,
    net: LinuxNetCollector,
    os: Option<OsInfo>,
    cached_battery: Option<BatteryMetrics>,
    last_battery_poll: Option<Instant>,
    fan_override_active: bool,
}

impl SystemCollector {
    pub fn new() -> Self {
        Self::with_protected(Vec::new())
    }

    pub fn with_protected(extra_protected: Vec<String>) -> Self {
        Self {
            cpu: LinuxCpuCollector::new(),
            gpu: LinuxGpuCollector::new(),
            disk: LinuxDiskCollector::new(),
            ram: RamCollector::with_protected(extra_protected),
            net: LinuxNetCollector::new(),
            os: None,
            cached_battery: None,
            last_battery_poll: None,
            fan_override_active: false,
        }
    }

    pub fn apply_fan_control(
        &mut self,
        snap: &SystemSnapshot,
        mode: FanControlMode,
    ) -> Result<String, String> {
        let max_temp = match (snap.cpu.temp_c, snap.gpu.temp_c) {
            (Some(c), Some(g)) => Some(c.max(g)),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        };
        let res = apply_linux_fan_control(mode, max_temp);
        if res.is_ok() {
            self.fan_override_active = !matches!(mode, FanControlMode::Auto);
        }
        res
    }

    pub fn restore_fans_auto(&mut self) {
        if self.fan_override_active {
            let _ = apply_linux_fan_control(FanControlMode::Auto, None);
            self.fan_override_active = false;
        }
    }

    fn poll_battery(&mut self) -> Option<BatteryMetrics> {
        let stale = self
            .last_battery_poll
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true);
        if stale {
            self.cached_battery = sample_linux_battery();
            self.last_battery_poll = Some(Instant::now());
        }
        self.cached_battery.clone()
    }

    pub fn sample(&mut self, refresh_processes: bool) -> SystemSnapshot {
        let cpu = self.cpu.sample();
        let gpu = self.gpu.sample();
        let disk = self.disk.sample();
        let ram = self.ram.sample_ram();
        let battery = self.poll_battery();
        let fan = sample_linux_fans();
        let net = self.net.sample();

        let os = self
            .os
            .get_or_insert_with(|| {
                let cpu_sum = format!("{} ({} cores)", cpu.chip_name, cpu.core_count);
                collect_os_info(cpu_sum, ram.total_bytes, cpu.uptime_secs)
            })
            .clone();

        let (top_processes, listening_ports) = if refresh_processes {
            self.ram.sample_processes_and_ports()
        } else {
            (Vec::new(), Vec::new())
        };

        SystemSnapshot {
            os,
            cpu,
            gpu,
            disk,
            ram,
            battery,
            fan,
            net,
            top_processes,
            listening_ports,
        }
    }

    pub fn update_in_place(&mut self, snap: &mut SystemSnapshot, refresh_processes: bool) {
        snap.cpu = self.cpu.sample();
        snap.gpu = self.gpu.sample();
        snap.disk = self.disk.sample();
        snap.ram = self.ram.sample_ram();
        snap.battery = self.poll_battery();
        snap.fan = sample_linux_fans();
        snap.net = self.net.sample();

        if refresh_processes {
            let (procs, ports) = self.ram.sample_processes_and_ports();
            snap.top_processes = procs;
            snap.listening_ports = ports;
        }
    }
}

impl Drop for SystemCollector {
    fn drop(&mut self) {
        self.restore_fans_auto();
    }
}

struct LinuxCpuCollector {
    chip_name: String,
    prev_agg: LinuxCpuTicks,
    prev_cores: Vec<LinuxCpuTicks>,
}

impl LinuxCpuCollector {
    fn new() -> Self {
        let chip_name = fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| parse_cpu_model(&s))
            .unwrap_or_else(|| format!("Linux {}", std::env::consts::ARCH));
        let (prev_agg, prev_cores) = fs::read_to_string("/proc/stat")
            .map(|s| parse_proc_stat(&s))
            .unwrap_or_default();
        Self {
            chip_name,
            prev_agg,
            prev_cores,
        }
    }

    fn sample(&mut self) -> CpuMetrics {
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

struct LinuxGpuCollector {
    has_nvidia: bool,
    last_nvidia_poll: Option<Instant>,
    cached: GpuMetrics,
}

impl LinuxGpuCollector {
    fn new() -> Self {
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

    fn sample(&mut self) -> GpuMetrics {
        if self.has_nvidia {
            let should_poll = self
                .last_nvidia_poll
                .map(|t| t.elapsed() >= Duration::from_secs(2))
                .unwrap_or(true);
            if should_poll {
                self.last_nvidia_poll = Some(Instant::now());
                if let Ok(out) = std::process::Command::new("nvidia-smi")
                    .args([
                        "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
                        "--format=csv,noheader,nounits",
                    ])
                    .output()
                {
                    if out.status.success() {
                        let s = String::from_utf8_lossy(&out.stdout);
                        if let Some((name, util, used, total, temp)) = parse_nvidia_smi_csv(&s) {
                            self.cached.chip_name = name;
                            self.cached.device_pct = util;
                            self.cached.render_pct = util;
                            self.cached.in_use_mem_bytes = used;
                            self.cached.alloc_mem_bytes = total;
                            self.cached.temp_c = temp;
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
                        break;
                    }
                }
            }
        }
        self.cached.clone()
    }
}

struct LinuxDiskCollector {
    prev_read: u64,
    prev_write: u64,
    prev_time: Instant,
    volumes: Vec<VolumeInfo>,
    last_vol_poll: Option<Instant>,
}

impl LinuxDiskCollector {
    fn new() -> Self {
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

    fn sample(&mut self) -> DiskMetrics {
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
        let ssd_temp_c = read_linux_nvme_temp();

        DiskMetrics {
            volume_name: "/".to_string(),
            used_bytes,
            total_bytes,
            read_bytes_per_sec: read_bps,
            write_bytes_per_sec: write_bps,
            ssd_temp_c,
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

fn read_linux_nvme_temp() -> Option<f32> {
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = fs::read_to_string(p.join("name"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if name.contains("nvme") || name.contains("drivetemp") {
            if let Ok(raw) = fs::read_to_string(p.join("temp1_input")) {
                if let Ok(milli) = raw.trim().parse::<f32>() {
                    let c = milli / 1000.0;
                    if (5.0..=110.0).contains(&c) {
                        return Some(c);
                    }
                }
            }
        }
    }
    None
}

struct LinuxNetCollector {
    prev_rx: u64,
    prev_tx: u64,
    prev_time: Instant,
}

impl LinuxNetCollector {
    fn new() -> Self {
        let (rx, tx) = sum_linux_net_bytes();
        Self {
            prev_rx: rx,
            prev_tx: tx,
            prev_time: Instant::now(),
        }
    }

    fn sample(&mut self) -> NetMetrics {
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

fn sample_linux_battery() -> Option<BatteryMetrics> {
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

fn sample_linux_fans() -> FanMetrics {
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
                        fans.push(FanInfo {
                            index: fans.len(),
                            rpm,
                            min_rpm,
                            max_rpm,
                            target_rpm: None,
                            manual_mode,
                        });
                    }
                }
            }
        }
    }
    FanMetrics { fans }
}

fn linux_smart_curve_pct(max_temp_c: Option<f32>) -> u8 {
    let Some(t) = max_temp_c else {
        return 45;
    };
    if t <= 48.0 {
        25
    } else if t >= 80.0 {
        100
    } else {
        let frac = (t - 48.0) / (80.0 - 48.0);
        (25.0 + frac * 75.0).round().clamp(25.0, 100.0) as u8
    }
}

fn apply_linux_fan_control(mode: FanControlMode, max_temp_c: Option<f32>) -> Result<String, String> {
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
            FanControlMode::Smart => linux_smart_curve_pct(max_temp_c),
            FanControlMode::Boost => 100,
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

pub struct RamCollector {
    uid: u32,
    clk_tck: f64,
    protected_ancestors: HashSet<i32>,
    extra_protected: Vec<String>,
    prev_vm: Option<(u64, u64)>,
    prev_vm_time: Instant,
    prev_proc_cpu: HashMap<i32, u64>,
    prev_proc_io: HashMap<i32, (u64, u64)>,
    baseline_proc_mem: HashMap<i32, u64>,
    uid_cache: HashMap<u32, String>,
    prev_proc_time: Instant,
    pub frozen_pids: HashSet<i32>,
}

impl RamCollector {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_protected(Vec::new())
    }

    pub fn with_protected(extra_protected: Vec<String>) -> Self {
        let uid = unsafe { libc::getuid() };
        let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
        let protected_ancestors = collect_linux_ancestors();
        let init_vm = fs::read_to_string("/proc/vmstat")
            .ok()
            .map(|s| parse_vmstat_swap(&s));
        Self {
            uid,
            clk_tck,
            protected_ancestors,
            extra_protected: extra_protected
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            prev_vm: init_vm,
            prev_vm_time: Instant::now(),
            prev_proc_cpu: HashMap::new(),
            prev_proc_io: HashMap::new(),
            baseline_proc_mem: HashMap::new(),
            uid_cache: HashMap::new(),
            prev_proc_time: Instant::now(),
            frozen_pids: HashSet::new(),
        }
    }

    /// Release per-process delta maps back to the allocator when modals close.
    pub fn release_scan_buffers(&mut self) {
        self.prev_proc_cpu.clear();
        self.prev_proc_cpu.shrink_to_fit();
        self.prev_proc_io.clear();
        self.prev_proc_io.shrink_to_fit();
        self.baseline_proc_mem.clear();
        self.baseline_proc_mem.shrink_to_fit();
        self.uid_cache.clear();
        self.uid_cache.shrink_to_fit();
    }

    pub fn sample_ram(&mut self) -> RamMetrics {
        let m = fs::read_to_string("/proc/meminfo")
            .map(|s| parse_meminfo(&s))
            .unwrap_or_default();
        let used_bytes = m.mem_total.saturating_sub(m.mem_available);
        let compressed_bytes = m.zswap.min(used_bytes);
        let non_comp = used_bytes.saturating_sub(compressed_bytes);
        let s_unreclaim = if m.s_unreclaim > 0 {
            m.s_unreclaim
        } else {
            m.slab.saturating_sub(m.s_reclaimable)
        };
        let kernel_min = s_unreclaim
            .saturating_add(m.kernel_stack)
            .saturating_add(m.page_tables)
            .saturating_add(m.mlocked);
        let raw_app = m.anon_pages.saturating_add(m.shmem);
        // Ensure App + Wire + Comp == Used so the segmented RAM bar always matches U:X GB 1:1
        let app_bytes = if raw_app > 0 {
            raw_app.min(non_comp)
        } else {
            non_comp.saturating_sub(kernel_min)
        };
        let wired_bytes = non_comp.saturating_sub(app_bytes);
        let swap_used_bytes = m.swap_total.saturating_sub(m.swap_free);

        let cur_vm = fs::read_to_string("/proc/vmstat")
            .ok()
            .map(|s| parse_vmstat_swap(&s));
        let dt = self.prev_vm_time.elapsed().as_secs_f64().max(0.1);
        let (pageins_per_sec, pageouts_per_sec) = match (self.prev_vm, cur_vm) {
            (Some((p_in, p_out)), Some((c_in, c_out))) => (
                c_in.saturating_sub(p_in) as f64 / dt,
                c_out.saturating_sub(p_out) as f64 / dt,
            ),
            _ => (0.0, 0.0),
        };
        self.prev_vm = cur_vm;
        self.prev_vm_time = Instant::now();

        let psi = fs::read_to_string("/proc/pressure/memory")
            .ok()
            .and_then(|s| parse_psi_some_avg10(&s));
        let avail_pct = if m.mem_total > 0 {
            m.mem_available as f64 / m.mem_total as f64 * 100.0
        } else {
            100.0
        };
        let pressure = if psi.map(|v| v >= 25.0).unwrap_or(false) || avail_pct < 5.0 {
            MemoryPressure::Critical
        } else if psi.map(|v| v >= 5.0).unwrap_or(false) || avail_pct < 15.0 {
            MemoryPressure::Warn
        } else {
            MemoryPressure::Normal
        };

        RamMetrics {
            used_bytes,
            total_bytes: m.mem_total,
            app_bytes,
            wired_bytes,
            compressed_bytes,
            swap_used_bytes,
            swap_total_bytes: m.swap_total,
            pageins_per_sec,
            pageouts_per_sec,
            decompressions_per_sec: 0.0,
            pressure,
        }
    }

    pub fn sample_processes_and_ports(&mut self) -> (Vec<ProcessEntry>, Vec<ListeningPort>) {
        // 1. Collect listening TCP sockets (IPv4 + IPv6) indexed by socket inode
        let mut inode_to_sock: HashMap<u64, (String, u16)> = HashMap::new();
        if let Ok(raw) = fs::read_to_string("/proc/net/tcp") {
            for s in parse_proc_net_tcp(&raw, false) {
                inode_to_sock.insert(s.inode, (s.bind_addr, s.port));
            }
        }
        if let Ok(raw) = fs::read_to_string("/proc/net/tcp6") {
            for s in parse_proc_net_tcp(&raw, true) {
                inode_to_sock.insert(s.inode, (s.bind_addr, s.port));
            }
        }

        let dt = self.prev_proc_time.elapsed().as_secs_f64().max(0.05);
        let mut next_cpu: HashMap<i32, u64> = HashMap::with_capacity(self.prev_proc_cpu.len().max(64));
        let mut next_io: HashMap<i32, (u64, u64)> = HashMap::with_capacity(self.prev_proc_io.len().max(64));
        let mut alive_pids: HashSet<i32> = HashSet::with_capacity(256);

        let mut entries = Vec::with_capacity(128);
        let mut ports = Vec::new();
        let mut seen_port_keys: HashSet<(i32, u16, String)> = HashSet::new();

        let Ok(proc_dir) = fs::read_dir("/proc") else {
            return (entries, ports);
        };
        for entry in proc_dir.flatten() {
            let fname = entry.file_name();
            let Ok(pid) = fname.to_string_lossy().parse::<i32>() else {
                continue;
            };
            if pid <= 0 {
                continue;
            }
            let pdir = entry.path();
            let Ok(status_raw) = fs::read_to_string(pdir.join("status")) else {
                continue;
            };
            let st = parse_proc_status(&status_raw);
            let is_other_user = self.uid != 0 && st.uid != self.uid;
            if st.rss_bytes == 0 {
                continue;
            }

            alive_pids.insert(pid);
            let exe_path = fs::read_link(pdir.join("exe"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();

            let cpu_pct = fs::read_to_string(pdir.join("stat"))
                .ok()
                .and_then(|s| parse_proc_pid_stat(&s))
                .map(|(ticks, _)| {
                    next_cpu.insert(pid, ticks);
                    if let Some(&prev_ticks) = self.prev_proc_cpu.get(&pid) {
                        let d_secs = ticks.saturating_sub(prev_ticks) as f64 / self.clk_tck;
                        ((d_secs / dt) * 100.0).clamp(0.0, 9999.0) as f32
                    } else {
                        0.0
                    }
                })
                .unwrap_or(0.0);

            let (disk_read_bps, disk_write_bps) = fs::read_to_string(pdir.join("io"))
                .ok()
                .map(|s| parse_proc_pid_io(&s))
                .map(|(rb, wb)| {
                    next_io.insert(pid, (rb, wb));
                    if let Some(&(pr, pw)) = self.prev_proc_io.get(&pid) {
                        (
                            rb.saturating_sub(pr) as f64 / dt,
                            wb.saturating_sub(pw) as f64 / dt,
                        )
                    } else {
                        (0.0, 0.0)
                    }
                })
                .unwrap_or((0.0, 0.0));

            let baseline = *self.baseline_proc_mem.entry(pid).or_insert(st.rss_bytes);
            let mem_delta_bytes = (st.rss_bytes as i128 - baseline as i128)
                .clamp(i64::MIN as i128, i64::MAX as i128) as i64;

            let name = if st.name.is_empty() {
                format!("pid-{}", pid)
            } else {
                st.name
            };
            let is_protected = self.is_protected_proc(pid, &name) || is_other_user;
            let is_ai = matches_any(&name, AI_PATTERNS);
            let is_vm = matches_any(&name, VM_PATTERNS);
            let is_dev = is_ai || is_vm || matches_any(&name, DEV_PATTERNS);
            let is_orphan = st.ppid == 1 && is_dev && !is_protected;
            let is_frozen = st.state == 'T' || self.frozen_pids.contains(&pid);
            let app_group = derive_app_group(&exe_path, &name);

            // Map open socket inodes to listening TCP ports
            let mut proc_ports = Vec::new();
            if !inode_to_sock.is_empty() {
                if let Ok(fds) = fs::read_dir(pdir.join("fd")) {
                    for fd in fds.flatten() {
                        if let Ok(link) = fs::read_link(fd.path()) {
                            let s = link.to_string_lossy();
                            if let Some(ino_s) = s.strip_prefix("socket:[").and_then(|x| x.strip_suffix(']')) {
                                if let Ok(ino) = ino_s.parse::<u64>() {
                                    if let Some((bind_addr, port)) = inode_to_sock.get(&ino) {
                                        if !proc_ports.contains(port) {
                                            proc_ports.push(*port);
                                        }
                                        if seen_port_keys.insert((pid, *port, bind_addr.clone())) {
                                            ports.push(ListeningPort {
                                                port: *port,
                                                bind_addr: bind_addr.clone(),
                                                pid,
                                                process_name: name.clone(),
                                                phys_footprint: st.rss_bytes,
                                                is_dev,
                                                is_protected,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            proc_ports.sort_unstable();

            let user = resolve_uid_name(st.uid, &mut self.uid_cache);
            entries.push(ProcessEntry {
                pid,
                ppid: st.ppid,
                user,
                name,
                app_group,
                phys_footprint: st.rss_bytes,
                cpu_pct,
                disk_read_bps,
                disk_write_bps,
                mem_delta_bytes,
                ports: proc_ports,
                is_dev,
                is_ai,
                is_vm,
                is_orphan,
                is_frozen,
                is_protected,
            });
        }

        self.prev_proc_cpu = next_cpu;
        self.prev_proc_io = next_io;
        self.baseline_proc_mem.retain(|pid, _| alive_pids.contains(pid));
        self.prev_proc_time = Instant::now();

        entries.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));
        ports.sort_by(|a, b| a.port.cmp(&b.port).then_with(|| a.pid.cmp(&b.pid)));
        (entries, ports)
    }

    fn is_protected_proc(&self, pid: i32, name: &str) -> bool {
        if pid <= 1 || self.protected_ancestors.contains(&pid) {
            return true;
        }
        let lower = name.to_ascii_lowercase();
        if PROTECTED_SERVER_NAMES
            .iter()
            .any(|p| lower == p.to_ascii_lowercase())
        {
            return true;
        }
        self.extra_protected
            .iter()
            .any(|p| lower == *p || lower.contains(p.as_str()))
    }

    pub fn is_pid_protected(&self, pid: i32) -> bool {
        if pid <= 1 || self.protected_ancestors.contains(&pid) {
            return true;
        }
        let name = fs::read_to_string(format!("/proc/{}/status", pid))
            .map(|s| parse_proc_status(&s).name)
            .unwrap_or_default();
        self.is_protected_proc(pid, &name)
    }

    pub fn send_signal(&mut self, pid: i32, sig: i32) -> Result<(), String> {
        if sig != libc::SIGCONT && self.is_pid_protected(pid) {
            return Err(format!("PID {} is a protected system/shell process", pid));
        }
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 {
            if sig == libc::SIGSTOP {
                self.frozen_pids.insert(pid);
            } else if sig == libc::SIGCONT || sig == libc::SIGTERM || sig == libc::SIGKILL {
                self.frozen_pids.remove(&pid);
            }
            Ok(())
        } else {
            Err(format!("kill({}, {}) failed: {}", pid, sig, std::io::Error::last_os_error()))
        }
    }

    pub fn resume_all_frozen(&mut self) -> usize {
        let mut count = 0usize;
        let tracked: Vec<i32> = self.frozen_pids.iter().copied().collect();
        for pid in tracked {
            if unsafe { libc::kill(pid, libc::SIGCONT) } == 0 {
                count += 1;
            }
        }
        self.frozen_pids.clear();
        if let Ok(rd) = fs::read_dir("/proc") {
            for entry in rd.flatten() {
                let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                    continue;
                };
                if let Ok(raw) = fs::read_to_string(entry.path().join("status")) {
                    let st = parse_proc_status(&raw);
                    if st.state == 'T' && (self.uid == 0 || st.uid == self.uid) {
                        if unsafe { libc::kill(pid, libc::SIGCONT) } == 0 {
                            count += 1;
                        }
                    }
                }
            }
        }
        count
    }
}

pub fn inspect_process(pid: i32) -> ProcessInspectInfo {
    let base = format!("/proc/{}", pid);
    let exe_path = fs::read_link(format!("{}/exe", base))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".to_string());
    let cwd = fs::read_link(format!("{}/cwd", base))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".to_string());
    let cmdline = fs::read(format!("{}/cmdline", base))
        .ok()
        .map(|bytes| {
            bytes
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".to_string());

    let st = fs::read_to_string(format!("{}/status", base))
        .ok()
        .map(|s| parse_proc_status(&s));
    let thread_count = st.as_ref().map(|s| s.threads);
    let wired_bytes = st.as_ref().map(|s| s.locked_bytes).unwrap_or(0);
    let open_fds = fs::read_dir(format!("{}/fd", base))
        .ok()
        .map(|rd| rd.count() as u32);
    let (disk_read_bytes, disk_write_bytes) = fs::read_to_string(format!("{}/io", base))
        .ok()
        .map(|s| parse_proc_pid_io(&s))
        .unwrap_or((0, 0));

    let uptime_secs = fs::read_to_string(format!("{}/stat", base))
        .ok()
        .and_then(|s| parse_proc_pid_stat(&s))
        .and_then(|(_, start_ticks)| {
            let sys_up = fs::read_to_string("/proc/uptime")
                .ok()
                .map(|u| parse_uptime(&u))?;
            let clk = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
            let start_s = start_ticks / clk;
            Some(sys_up.saturating_sub(start_s))
        });

    ProcessInspectInfo {
        exe_path,
        cmdline,
        cwd,
        uptime_secs,
        thread_count,
        open_fds,
        disk_read_bytes,
        disk_write_bytes,
        wired_bytes,
    }
}

pub fn derive_app_group(exe_path: &str, name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.contains("ollama") {
        return "Ollama".to_string();
    }
    if lower.contains("docker") || lower.contains("containerd") {
        return "Docker / containerd".to_string();
    }
    if lower.contains("postgres") {
        return "PostgreSQL".to_string();
    }
    if lower.contains("nginx") {
        return "nginx".to_string();
    }
    if lower.contains("chrome") {
        return "Google Chrome".to_string();
    }
    if !exe_path.is_empty() {
        if let Some(base) = Path::new(exe_path).file_name().and_then(|s| s.to_str()) {
            if !base.is_empty() {
                return base.to_string();
            }
        }
    }
    name.to_string()
}

fn matches_any(name: &str, patterns: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    patterns
        .iter()
        .any(|p| lower == *p || lower.starts_with(p) || lower.contains(p))
}

fn collect_linux_ancestors() -> HashSet<i32> {
    let mut set = HashSet::new();
    let mut cur = unsafe { libc::getpid() };
    for _ in 0..32 {
        if cur <= 1 || !set.insert(cur) {
            break;
        }
        let Ok(raw) = fs::read_to_string(format!("/proc/{}/status", cur)) else {
            break;
        };
        cur = parse_proc_status(&raw).ppid;
    }
    set
}

pub fn scan_dev_junk() -> Vec<DevJunkEntry> {
    let Ok(home) = std::env::var("HOME") else {
        return Vec::new();
    };
    let hp = PathBuf::from(&home);
    let roots = [
        hp.join("projects"),
        hp.join("Projects"),
        hp.join("src"),
        hp.join("work"),
        hp.join("workspace"),
        hp.join("code"),
        hp.join("Downloads"),
    ];
    const JUNK_DIRS: &[(&str, &str)] = &[
        ("node_modules", "Node"),
        ("target", "Rust/Cargo"),
        (".venv", "Python venv"),
        ("__pycache__", "Python cache"),
        (".next", "Next.js"),
        ("build", "Build"),
    ];
    let mut results = Vec::new();
    for root in &roots {
        if root.is_dir() {
            find_junk_recursive(root, 0, 4, JUNK_DIRS, &mut results);
        }
    }
    results.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    results.truncate(30);
    results
}

fn find_junk_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    junk_dirs: &[(&str, &str)],
    out: &mut Vec<DevJunkEntry>,
) {
    if depth > max_depth || out.len() >= 120 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') && name_str != ".venv" && name_str != ".next" {
            continue;
        }
        let path = entry.path();
        if let Some(&(_, kind)) = junk_dirs.iter().find(|&&(k, _)| k == name_str) {
            if name_str == "target"
                && !path.join("CACHEDIR.TAG").exists()
                && !path.join("debug").exists()
                && !path.join("release").exists()
            {
                continue;
            }
            let size = dir_size_bounded(&path, 8);
            if size >= 5 * 1024 * 1024 {
                out.push(DevJunkEntry {
                    path: path.to_string_lossy().into_owned(),
                    kind: kind.to_string(),
                    size_bytes: size,
                });
            }
        } else {
            find_junk_recursive(&path, depth + 1, max_depth, junk_dirs, out);
        }
    }
}

fn dir_size_bounded(dir: &Path, max_depth: usize) -> u64 {
    if max_depth == 0 {
        return 0;
    }
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            sum = sum.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
        } else if ft.is_dir() {
            sum = sum.saturating_add(dir_size_bounded(&entry.path(), max_depth - 1));
        }
    }
    sum
}

//! Platform-agnostic telemetry data structures, fixed-capacity ring buffers,
//! and human-readable unit formatters shared by CLI, collectors, and TUI.

use serde::Serialize;

pub const HISTORY_LEN: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ThermalState {
    Nominal,
    Fair,
    Serious,
    Critical,
}

impl ThermalState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ThermalState::Nominal => "Nominal",
            ThermalState::Fair => "Fair",
            ThermalState::Serious => "Serious",
            ThermalState::Critical => "Critical",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CpuMetrics {
    pub chip_name: String,
    pub user_pct: f32,
    pub system_pct: f32,
    pub idle_pct: f32,
    pub temp_c: Option<f32>,
    /// Real-time CPU package/cluster power consumption in Watts
    pub power_watts: Option<f32>,
    pub thermal_state: ThermalState,
    pub core_count: usize,
    pub p_core_count: Option<usize>,
    pub e_core_count: Option<usize>,
    pub per_core_pct: Vec<f32>,
    pub load_avg: [f64; 3],
    pub uptime_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuMetrics {
    pub chip_name: String,
    pub core_count: Option<u32>,
    pub die_core_slots: Option<u32>,
    pub mgpu_count: Option<u32>,
    pub gp_count: Option<u32>,
    pub gpu_gen: Option<u32>,
    pub metal_plugin: Option<String>,
    pub core_masks: Vec<u32>,
    pub device_pct: f32,
    pub render_pct: f32,
    pub tiler_pct: f32,
    pub temp_c: Option<f32>,
    /// Real-time GPU power consumption in Watts
    pub power_watts: Option<f32>,
    pub in_use_mem_bytes: u64,
    pub alloc_mem_bytes: u64,
    pub pb_size_bytes: u64,
    pub tiled_scene_bytes: u64,
    pub split_scene_count: u64,
    pub recovery_count: u64,
    pub last_submit_pid: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VolumeInfo {
    pub name: String,
    pub mount_point: String,
    pub fs_type: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub is_internal: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskMetrics {
    pub volume_name: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
    pub ssd_temp_c: Option<f32>,
    pub ssd_health_pct: Option<u8>,
    pub ssd_tbw_tb: Option<f64>,
    pub smart_status: Option<String>,
    pub volumes: Vec<VolumeInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RamMetrics {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub app_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub pageins_per_sec: f64,
    pub pageouts_per_sec: f64,
    pub decompressions_per_sec: f64,
    pub pressure: MemoryPressure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MemoryPressure {
    Normal,
    Warn,
    Critical,
}

impl MemoryPressure {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryPressure::Normal => "Normal",
            MemoryPressure::Warn => "Warn",
            MemoryPressure::Critical => "Critical",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BatteryMetrics {
    pub charge_pct: f32,
    pub is_charging: bool,
    pub external_connected: bool,
    pub fully_charged: bool,
    /// Real-time system/battery power draw in Watts
    pub power_watts: Option<f32>,
    /// Wall adapter input power in Watts when plugged in
    pub adapter_watts: Option<f32>,
    /// Battery health = AppleRawMaxCapacity / DesignCapacity * 100
    pub health_pct: Option<f32>,
    pub cycle_count: Option<u32>,
    pub temp_c: Option<f32>,
    pub time_remaining_mins: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessEntry {
    pub pid: i32,
    pub ppid: i32,
    pub user: String,
    pub name: String,
    pub app_group: String,
    pub phys_footprint: u64,
    pub cpu_pct: f32,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub mem_delta_bytes: i64,
    pub ports: Vec<u16>,
    pub is_dev: bool,
    pub is_ai: bool,
    pub is_vm: bool,
    pub is_orphan: bool,
    pub is_frozen: bool,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessInspectInfo {
    pub exe_path: String,
    pub cmdline: String,
    pub cwd: String,
    pub uptime_secs: Option<u64>,
    pub thread_count: Option<u32>,
    pub open_fds: Option<u32>,
    pub disk_read_bytes: u64,
    pub disk_write_bytes: u64,
    pub wired_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ProcessGroup {
    pub name: String,
    pub user: String,
    pub member_indices: Vec<usize>,
    pub pids: Vec<i32>,
    pub killable_pids: Vec<i32>,
    pub total_footprint: u64,
    pub total_cpu_pct: f32,
    pub total_disk_io_bps: f64,
    pub total_mem_delta_bytes: i64,
    pub ports: Vec<u16>,
    pub is_dev: bool,
    pub is_ai: bool,
    pub is_vm: bool,
    pub is_orphan: bool,
    pub is_frozen: bool,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ListeningPort {
    pub port: u16,
    pub bind_addr: String,
    pub pid: i32,
    pub process_name: String,
    pub phys_footprint: u64,
    pub is_dev: bool,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FanControlMode {
    Auto,
    Smart,
    Boost,
    Manual(u8),
}

impl FanControlMode {
    pub fn label(self, zh: bool) -> String {
        match (self, zh) {
            (Self::Auto, true) => "系统自动".to_string(),
            (Self::Auto, false) => "Auto".to_string(),
            (Self::Smart, true) => "智能温控".to_string(),
            (Self::Smart, false) => "Smart".to_string(),
            (Self::Boost, true) => "一键强冷".to_string(),
            (Self::Boost, false) => "Boost".to_string(),
            (Self::Manual(pct), true) => format!("手动 {}%", pct),
            (Self::Manual(pct), false) => format!("Manual {}%", pct),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FanInfo {
    pub index: usize,
    pub rpm: f32,
    pub min_rpm: Option<f32>,
    pub max_rpm: Option<f32>,
    pub target_rpm: Option<f32>,
    pub manual_mode: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FanMetrics {
    pub fans: Vec<FanInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetInterfaceInfo {
    pub name: String,
    pub ipv4: Option<String>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub is_up: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetMetrics {
    pub down_bytes_per_sec: f64,
    pub up_bytes_per_sec: f64,
    pub local_ip: String,
    pub primary_iface: String,
    pub interfaces: Vec<NetInterfaceInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevJunkEntry {
    pub path: String,
    pub kind: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OsInfo {
    pub os_name: String,
    pub os_build: String,
    pub kernel_version: String,
    pub arch: String,
    pub hostname: String,
    pub model: String,
    pub username: String,
    pub shell: String,
    pub terminal: String,
    pub cpu_summary: String,
    pub total_ram_bytes: u64,
    pub boot_time_str: String,
    pub timezone: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemSnapshot {
    pub os: OsInfo,
    pub cpu: CpuMetrics,
    pub gpu: GpuMetrics,
    pub disk: DiskMetrics,
    pub ram: RamMetrics,
    pub battery: Option<BatteryMetrics>,
    /// Real-time whole-system power consumption in Watts (works on both desktops & laptops)
    pub system_power_watts: Option<f32>,
    pub fan: FanMetrics,
    pub net: NetMetrics,
    pub top_processes: Vec<ProcessEntry>,
    pub listening_ports: Vec<ListeningPort>,
}

/// Fixed-size stack-allocated ring buffer — zero heap allocations across the app lifetime.
#[derive(Debug, Clone)]
pub struct RingHistory<T: Copy> {
    buf: [T; HISTORY_LEN],
    head: usize,
}

impl<T: Copy> RingHistory<T> {
    pub fn new(fill: T) -> Self {
        Self {
            buf: [fill; HISTORY_LEN],
            head: 0,
        }
    }

    pub fn push(&mut self, val: T) {
        self.buf[self.head] = val;
        self.head = (self.head + 1) % HISTORY_LEN;
    }

    pub fn copy_ordered(&self, out: &mut [T; HISTORY_LEN]) {
        let first_len = HISTORY_LEN - self.head;
        out[..first_len].copy_from_slice(&self.buf[self.head..]);
        out[first_len..].copy_from_slice(&self.buf[..self.head]);
    }
}

#[derive(Debug, Clone)]
pub struct TelemetryHistory {
    pub cpu: RingHistory<(f32, f32, f32)>,
    pub gpu: RingHistory<(f32, f32, f32)>,
    pub net: RingHistory<(f64, f64)>,
}

impl TelemetryHistory {
    pub fn new() -> Self {
        Self {
            cpu: RingHistory::new((0.0, 0.0, 0.0)),
            gpu: RingHistory::new((0.0, 0.0, 0.0)),
            net: RingHistory::new((0.0, 0.0)),
        }
    }

    pub fn push(&mut self, snap: &SystemSnapshot) {
        self.cpu
            .push((snap.cpu.user_pct, snap.cpu.system_pct, 0.0));
        self.gpu.push((
            snap.gpu.device_pct,
            snap.gpu.render_pct,
            snap.gpu.tiler_pct,
        ));
        self.net
            .push((snap.net.down_bytes_per_sec, snap.net.up_bytes_per_sec));
    }

    pub fn cpu_ordered(&self) -> [(f32, f32, f32); HISTORY_LEN] {
        let mut out = [(0.0, 0.0, 0.0); HISTORY_LEN];
        self.cpu.copy_ordered(&mut out);
        out
    }

    pub fn gpu_ordered(&self) -> [(f32, f32, f32); HISTORY_LEN] {
        let mut out = [(0.0, 0.0, 0.0); HISTORY_LEN];
        self.gpu.copy_ordered(&mut out);
        for item in &mut out {
            let sum = item.0 + item.1 + item.2;
            if sum > 100.0 {
                let scale = 100.0 / sum;
                item.0 *= scale;
                item.1 *= scale;
                item.2 *= scale;
            }
        }
        out
    }

    pub fn net_ordered(&self) -> [(f64, f64); HISTORY_LEN] {
        let mut out = [(0.0, 0.0); HISTORY_LEN];
        self.net.copy_ordered(&mut out);
        out
    }
}

pub fn format_gb_decimal(bytes: u64) -> String {
    let gb = bytes as f64 / 1_000_000_000.0;
    if gb >= 100.0 {
        format!("{:.2} GB", gb)
    } else {
        format!("{:.1} GB", gb)
    }
}

pub fn format_gib(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gib >= 1.0 {
        format!("{:.1} GB", gib)
    } else {
        let mib = bytes as f64 / (1024.0 * 1024.0);
        format!("{:.0} MB", mib)
    }
}

pub fn format_gib_short(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gib >= 1.0 {
        format!("{:.1}G", gib)
    } else {
        let mib = bytes as f64 / (1024.0 * 1024.0);
        format!("{:.0}M", mib)
    }
}

pub fn format_signed_bytes_short(delta: i64) -> String {
    let abs = delta.unsigned_abs();
    if abs < 1024 * 1024 {
        return "0".to_string();
    }
    let sign = if delta > 0 { "+" } else { "-" };
    format!("{}{}", sign, format_gib_short(abs))
}

pub fn format_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB/s", bytes_per_sec / (1024.0 * 1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_sec / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB/s", bytes_per_sec / 1024.0)
    }
}

pub fn format_rate_short(bytes_per_sec: f64) -> String {
    if bytes_per_sec >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1}G", bytes_per_sec / (1024.0 * 1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024.0 * 1024.0 {
        format!("{:.1}M", bytes_per_sec / (1024.0 * 1024.0))
    } else {
        format!("{:.0}K", bytes_per_sec / 1024.0)
    }
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{}d {}h", days, hours)
    } else if hours > 0 {
        format!("{}h {}m", hours, mins)
    } else {
        format!("{}m", mins)
    }
}

pub fn format_minutes(mins: u32) -> String {
    let h = mins / 60;
    let m = mins % 60;
    if h > 0 {
        format!("{}h{:02}m", h, m)
    } else {
        format!("{}m", m)
    }
}

pub fn format_ports_compact(ports: &[u16]) -> String {
    if ports.is_empty() {
        return String::new();
    }
    let shown: Vec<String> = ports.iter().take(2).map(|p| format!(":{}", p)).collect();
    if ports.len() > 2 {
        format!("{}+{}", shown.join(","), ports.len() - 2)
    } else {
        shown.join(",")
    }
}

use serde::Serialize;
use std::collections::VecDeque;

pub const HISTORY_LEN: usize = 60;

#[derive(Debug, Clone, Serialize)]
pub struct CpuMetrics {
    pub chip_name: String,
    pub user_pct: f32,
    pub system_pct: f32,
    pub idle_pct: f32,
    pub temp_c: Option<f32>,
    pub core_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuMetrics {
    pub chip_name: String,
    pub core_count: Option<u32>,
    pub device_pct: f32,
    pub render_pct: f32,
    pub tiler_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskMetrics {
    pub volume_name: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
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
pub struct ProcessEntry {
    pub pid: i32,
    pub ppid: i32,
    pub name: String,
    pub path: String,
    pub phys_footprint: u64,
    pub cpu_pct: f32,
    pub is_dev: bool,
    pub is_orphan: bool,
    pub is_frozen: bool,
    pub is_protected: bool,
    pub score: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct FanInfo {
    pub index: usize,
    pub rpm: f32,
    pub max_rpm: Option<f32>,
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
pub struct SystemSnapshot {
    pub cpu: CpuMetrics,
    pub gpu: GpuMetrics,
    pub disk: DiskMetrics,
    pub ram: RamMetrics,
    pub fan: FanMetrics,
    pub net: NetMetrics,
    pub top_processes: Vec<ProcessEntry>,
}

#[derive(Debug, Clone)]
pub struct TelemetryHistory {
    /// (user_pct, system_pct)
    pub cpu: VecDeque<(f32, f32)>,
    /// (device_pct, render_pct, tiler_pct)
    pub gpu: VecDeque<(f32, f32, f32)>,
}

impl TelemetryHistory {
    pub fn new() -> Self {
        let mut cpu = VecDeque::with_capacity(HISTORY_LEN);
        let mut gpu = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            cpu.push_back((0.0, 0.0));
            gpu.push_back((0.0, 0.0, 0.0));
        }
        Self { cpu, gpu }
    }

    pub fn push(&mut self, snap: &SystemSnapshot) {
        if self.cpu.len() >= HISTORY_LEN {
            self.cpu.pop_front();
        }
        self.cpu.push_back((snap.cpu.user_pct, snap.cpu.system_pct));

        if self.gpu.len() >= HISTORY_LEN {
            self.gpu.pop_front();
        }
        self.gpu.push_back((
            snap.gpu.device_pct,
            snap.gpu.render_pct,
            snap.gpu.tiler_pct,
        ));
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

pub fn format_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB/s", bytes_per_sec / (1024.0 * 1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_sec / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB/s", bytes_per_sec / 1024.0)
    }
}

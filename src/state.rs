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
    pub internal_read_bytes_per_sec: f64,
    pub internal_write_bytes_per_sec: f64,
    pub external_read_bytes_per_sec: f64,
    pub external_write_bytes_per_sec: f64,
    pub ssd_temp_c: Option<f32>,
    /// Real-time external SSD composite temperature in °C (native NVMe SMART plugin / registry)
    pub external_ssd_temp_c: Option<f32>,
    /// Real-time external SSD health percentage (0..=100)
    pub external_ssd_health_pct: Option<u8>,
    /// Real-time NAND SSD power consumption in Watts (`AppleSMC` `PH*R` rails / Linux NVMe `hwmon`)
    pub ssd_power_watts: Option<f32>,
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
    Game,
    Boost,
    Manual(u8),
}

/// Live telemetry passed into the fan control modal for the CrossOver Game EMA + Power Feed-Forward view.
#[derive(Debug, Clone, Default)]
pub struct FanGameTelemetry {
    pub raw_max_temp_c: Option<f32>,
    pub ema_temp_c: Option<f32>,
    pub raw_power_w: Option<f32>,
    pub ema_power_w: Option<f32>,
    pub power_ff_pct: u8,
    pub target_pct: u8,
    pub crossover_proc: Option<String>,
    pub engaged: bool,
}

impl FanControlMode {
    pub fn label(self, zh: bool) -> String {
        match (self, zh) {
            (Self::Auto, true) => "系统自动".to_string(),
            (Self::Auto, false) => "Auto".to_string(),
            (Self::Game, true) => "CrossOver游戏".to_string(),
            (Self::Game, false) => "Game".to_string(),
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
    /// Real hardware PWM duty cycle in percent (0..=100), e.g. AppleSMC `F0Dc` or Linux `pwm1`.
    pub duty_pct: Option<f32>,
    /// Fan's own electrical power draw in Watts (measured if hardware sensor exists, else affinity-law estimate).
    pub power_watts: Option<f32>,
    /// True when `power_watts` is estimated from PWM/RPM rather than read from a dedicated power rail sensor.
    pub power_is_estimated: bool,
    pub manual_mode: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FanMetrics {
    pub fans: Vec<FanInfo>,
}

impl FanMetrics {
    /// Total power draw across all detected fans: `(sum_watts, any_estimated)`.
    pub fn total_power_watts(&self) -> Option<(f32, bool)> {
        let mut sum = 0.0f32;
        let mut any = false;
        let mut any_est = false;
        for f in &self.fans {
            if let Some(w) = f.power_watts {
                sum += w.max(0.0);
                any = true;
                any_est |= f.power_is_estimated;
            }
        }
        any.then_some((sum, any_est))
    }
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

#[derive(Debug, Clone, Default, Serialize)]
pub struct WifiStatus {
    pub interface: String,
    pub connected: bool,
    pub ssid: Option<String>,
    pub phy_mode: Option<String>,
    pub channel: Option<String>,
    pub security: Option<String>,
    pub signal_dbm: Option<i32>,
    pub noise_dbm: Option<i32>,
    pub tx_rate_mbps: Option<u32>,
    pub mcs_index: Option<u8>,
    pub gateway_ip: Option<String>,
    pub subnet_mask: Option<String>,
    pub dns_servers: Vec<String>,
}

impl WifiStatus {
    /// Human-friendly Wi-Fi generation label (e.g. `Wi-Fi 6 (802.11ax)`).
    pub fn wifi_gen_label(&self) -> Option<String> {
        let phy = self.phy_mode.as_deref()?;
        if phy.contains("be") {
            Some(format!("Wi-Fi 7 ({})", phy))
        } else if phy.contains("ax") {
            Some(format!("Wi-Fi 6 ({})", phy))
        } else if phy.contains("ac") {
            Some(format!("Wi-Fi 5 ({})", phy))
        } else if phy.contains("n") {
            Some(format!("Wi-Fi 4 ({})", phy))
        } else {
            Some(phy.to_string())
        }
    }

    /// Signal-to-noise ratio in dB when both readings are available.
    pub fn snr_db(&self) -> Option<i32> {
        match (self.signal_dbm, self.noise_dbm) {
            (Some(s), Some(n)) => Some((s - n).max(0)),
            _ => None,
        }
    }

    /// Signal strength normalized to `0.0..=1.0` (`-90 dBm -> 0%`, `-35 dBm -> 100%`).
    pub fn signal_ratio(&self) -> Option<f64> {
        let s = self.signal_dbm?;
        Some(((s + 90) as f64 / 55.0).clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LanDevice {
    pub ip: String,
    pub mac: String,
    pub interface: String,
    pub is_self: bool,
    pub is_gateway: bool,
    pub is_private_mac: bool,
    pub is_permanent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LanServiceInfo {
    pub port: u16,
    pub protocol: String,
    pub label: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LanNodeRole {
    Gateway,
    ThisMac,
    AppleDevice,
    NasOrServer,
    Printer,
    SmartIot,
    MobilePrivate,
    LanHost,
}

impl LanNodeRole {
    /// Single-width crisp Unicode icon (avoids multi-cell emoji alignment drift in terminals).
    pub fn icon(self) -> &'static str {
        match self {
            LanNodeRole::Gateway => "◈",
            LanNodeRole::ThisMac => "★",
            LanNodeRole::AppleDevice => "◆",
            LanNodeRole::NasOrServer => "▣",
            LanNodeRole::Printer => "⎙",
            LanNodeRole::SmartIot => "◎",
            LanNodeRole::MobilePrivate => "●",
            LanNodeRole::LanHost => "○",
        }
    }

    pub fn label(self, is_zh: bool) -> &'static str {
        match (self, is_zh) {
            (LanNodeRole::Gateway, true) => "网关路由",
            (LanNodeRole::Gateway, false) => "Router",
            (LanNodeRole::ThisMac, true) => "本机 Mac",
            (LanNodeRole::ThisMac, false) => "This Mac",
            (LanNodeRole::AppleDevice, true) => "Apple 设备",
            (LanNodeRole::AppleDevice, false) => "Apple",
            (LanNodeRole::NasOrServer, true) => "NAS/服务",
            (LanNodeRole::NasOrServer, false) => "Server/NAS",
            (LanNodeRole::Printer, true) => "打印机",
            (LanNodeRole::Printer, false) => "Printer",
            (LanNodeRole::SmartIot, true) => "智能家居",
            (LanNodeRole::SmartIot, false) => "Smart IoT",
            (LanNodeRole::MobilePrivate, true) => "移动终端",
            (LanNodeRole::MobilePrivate, false) => "Mobile",
            (LanNodeRole::LanHost, true) => "局域网设备",
            (LanNodeRole::LanHost, false) => "LAN Host",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LanTopologyNode {
    pub ip: String,
    pub mac: String,
    pub interface: String,
    pub hostname: Option<String>,
    pub device_model: Option<String>,
    pub role: LanNodeRole,
    pub rtt_ms: Option<f32>,
    pub is_self: bool,
    pub is_gateway: bool,
    pub is_private_mac: bool,
    pub open_ports: Vec<LanServiceInfo>,
    pub mdns_services: Vec<String>,
    pub discovery_source: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct HomeNetworkTopology {
    pub ssid: Option<String>,
    pub interface: String,
    pub subnet_cidr: String,
    pub local_ip: String,
    pub gateway_ip: Option<String>,
    pub dns_servers: Vec<String>,
    pub wan_target: Option<String>,
    pub wan_rtt_ms: Option<f32>,
    pub nodes: Vec<LanTopologyNode>,
    pub scan_duration_ms: u64,
    pub scanned_at: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BluetoothController {
    pub address: String,
    pub state_on: bool,
    pub chipset: Option<String>,
    pub discoverable: bool,
    pub firmware: Option<String>,
    pub transport: Option<String>,
    pub vendor: Option<String>,
    pub product_id: Option<String>,
    pub supported_services: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BluetoothDevice {
    pub name: String,
    pub address: String,
    pub connected: bool,
    pub minor_type: Option<String>,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    pub firmware: Option<String>,
    pub case_version: Option<String>,
    pub serial_number: Option<String>,
    pub serial_left: Option<String>,
    pub serial_right: Option<String>,
    pub services: Option<String>,
    pub rssi_dbm: Option<i32>,
    pub battery_main: Option<u8>,
    pub battery_left: Option<u8>,
    pub battery_right: Option<u8>,
    pub battery_case: Option<u8>,
    pub report_interval_us: Option<u32>,
    pub transport: Option<String>,
}

impl BluetoothDevice {
    /// Derived HID polling rate in Hz from `ReportInterval` microseconds (e.g. `8000 µs -> 125 Hz`).
    pub fn polling_hz(&self) -> Option<u32> {
        let us = self.report_interval_us?;
        (us > 0).then(|| (1_000_000u32 + us / 2) / us)
    }

    /// Friendly manufacturer label from common Bluetooth/USB Vendor IDs.
    pub fn vendor_label(&self) -> Option<String> {
        let vid = self.vendor_id.as_deref()?.trim().to_ascii_uppercase();
        let name = match vid.as_str() {
            "0X004C" | "0X05AC" => "Apple",
            "0X046D" => "Logitech",
            "0X0B05" => "ASUS",
            "0X2DC8" => "8BitDo",
            "0X054C" | "0X012D" => "Sony",
            "0X0075" => "Samsung",
            "0X0006" | "0X045E" => "Microsoft",
            "0X009E" => "Bose",
            "0X02B0" => "Beats",
            "0X1532" => "Razer",
            "0X3434" => "Keychron",
            "0X0951" => "HyperX",
            "0X00E0" => "Google",
            "0X038F" => "Xiaomi",
            "0X01DA" => "Garmin",
            "0X8087" => "Intel",
            "0X0A5C" => "Broadcom",
            "0X0046" => "MediaTek",
            "0X0171" => "Amazon",
            _ => return Some(self.vendor_id.clone()?),
        };
        Some(name.to_string())
    }

    /// Localized device type label (e.g. `Mouse` -> `鼠标`).
    pub fn type_label(&self, zh: bool) -> &'static str {
        match (self.minor_type.as_deref(), zh) {
            (Some("Mouse"), true) => "鼠标",
            (Some("Mouse"), false) => "Mouse",
            (Some("Keyboard"), true) => "键盘",
            (Some("Keyboard"), false) => "Keyboard",
            (Some("Headphones"), true) => "耳机",
            (Some("Headphones"), false) => "Headphones",
            (Some("Headset"), true) => "耳麦",
            (Some("Headset"), false) => "Headset",
            (Some("Gamepad"), true) => "手柄",
            (Some("Gamepad"), false) => "Gamepad",
            (Some("Speaker"), true) => "音箱",
            (Some("Speaker"), false) => "Speaker",
            (Some("Phone"), true) => "手机",
            (Some("Phone"), false) => "Phone",
            (Some("Watch"), true) => "手表",
            (Some("Watch"), false) => "Watch",
            (Some("Trackpad"), true) => "触控板",
            (Some("Trackpad"), false) => "Trackpad",
            (Some("Tablet"), true) => "平板",
            (Some("Tablet"), false) => "Tablet",
            (None, true) => {
                let low = self.name.to_ascii_lowercase();
                if low.contains("iphone") {
                    "手机"
                } else if low.contains("ipad") {
                    "平板"
                } else if low.contains("watch") {
                    "手表"
                } else if low.contains("airpods") || low.contains("beats") {
                    "耳机"
                } else {
                    "设备"
                }
            }
            (None, false) => {
                let low = self.name.to_ascii_lowercase();
                if low.contains("iphone") {
                    "Phone"
                } else if low.contains("ipad") {
                    "Tablet"
                } else if low.contains("watch") {
                    "Watch"
                } else if low.contains("airpods") || low.contains("beats") {
                    "Headphones"
                } else {
                    "Device"
                }
            }
            (Some(_), true) => "外设",
            (Some(_), false) => "Device",
        }
    }

    /// Compact battery string (`"85%"` or `"L80 R75 C100"`), `None` if OS exposes no battery reading.
    pub fn battery_summary(&self) -> Option<String> {
        if self.battery_left.is_some() || self.battery_right.is_some() || self.battery_case.is_some()
        {
            let mut parts = Vec::with_capacity(3);
            if let Some(l) = self.battery_left {
                parts.push(format!("L{}", l));
            }
            if let Some(r) = self.battery_right {
                parts.push(format!("R{}", r));
            }
            if let Some(c) = self.battery_case {
                parts.push(format!("C{}", c));
            }
            return Some(parts.join(" "));
        }
        self.battery_main.map(|p| format!("{}%", p))
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BluetoothSnapshot {
    pub controller: Option<BluetoothController>,
    pub devices: Vec<BluetoothDevice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum IoDeviceKind {
    Display,
    Audio,
    Storage,
    Usb,
    Thunderbolt,
}

impl IoDeviceKind {
    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Display, true) => "显示",
            (Self::Display, false) => "Disp",
            (Self::Audio, true) => "音频",
            (Self::Audio, false) => "Audio",
            (Self::Storage, true) => "硬盘",
            (Self::Storage, false) => "SSD",
            (Self::Usb, true) => "USB",
            (Self::Usb, false) => "USB",
            (Self::Thunderbolt, true) => "雷电",
            (Self::Thunderbolt, false) => "TB",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IoDevice {
    pub kind: IoDeviceKind,
    pub name: String,
    pub connected: bool,
    pub vendor: Option<String>,
    pub transport: String,
    pub speed_or_spec: String,
    pub detail: String,
    pub is_hub: bool,
    /// Optional BSD disk identifier (e.g. `"disk4"`) for per-drive live throughput/SMART monitoring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bsd_name: Option<String>,
    /// Optional capacity in bytes for storage devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity_bytes: Option<u64>,
    /// True when the storage device is attached externally (USB/TB/PCIe enclosure).
    pub is_external: bool,
}

impl IoDevice {
    /// Returns true only for devices that expose real throughput telemetry:
    /// storage drives (IOBlockStorageDriver), Thunderbolt/USB4 buses (hot-plug enclosures),
    /// or USB Ethernet adapters (`en*` interface RX/TX).
    pub fn supports_throughput_monitor(&self) -> bool {
        match self.kind {
            IoDeviceKind::Storage | IoDeviceKind::Thunderbolt => true,
            IoDeviceKind::Usb => {
                let lower = self.name.to_ascii_lowercase();
                lower.contains("ax88179")
                    || lower.contains("ethernet")
                    || lower.contains("rtl815")
                    || lower.contains("lan")
            }
            IoDeviceKind::Display | IoDeviceKind::Audio => false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct IoDevicesSnapshot {
    pub devices: Vec<IoDevice>,
}

/// Single NVMe Power State Descriptor (`PSD0..PSD31`) from Identify Controller.
#[derive(Debug, Clone, Default, Serialize)]
pub struct NvmePowerState {
    pub state: u8,
    pub operational: bool,
    pub max_watts: f32,
    pub active_watts: Option<f32>,
    pub idle_watts: Option<f32>,
    pub entry_lat_us: u32,
    pub exit_lat_us: u32,
}

/// Controller identity & capability fields from NVMe Identify Controller (`CNS = 01h`, 4096 bytes).
#[derive(Debug, Clone, Default, Serialize)]
pub struct NvmeIdentifySpecs {
    pub pci_vendor_id: Option<u16>,
    pub ieee_oui: Option<u32>,
    pub controller_id: Option<u16>,
    pub nvme_version: Option<String>,
    pub num_namespaces: Option<u32>,
    pub max_transfer_pages: Option<u32>,
    pub warn_temp_c: Option<i16>,
    pub crit_temp_c: Option<i16>,
    pub fw_slots: Option<u8>,
    pub fw_no_reset: bool,
    pub power_states: Vec<NvmePowerState>,
}

/// Parsed NVMe SMART / Health Information Log (Log Identifier 02h) for internal & TB/USB4 drives.
#[derive(Debug, Clone, Default, Serialize)]
pub struct NvmeSmartInfo {
    pub critical_warning: Option<u8>,
    pub temp_c: Option<f32>,
    /// Optional NVMe Temperature Sensors 1..=8 (bytes 200..=215).
    pub sensors_c: [Option<f32>; 8],
    pub available_spare_pct: Option<u8>,
    pub spare_threshold_pct: Option<u8>,
    pub percentage_used: Option<u8>,
    pub health_pct: Option<u8>,
    pub read_tb: Option<f64>,
    pub written_tb: Option<f64>,
    pub host_read_cmds: Option<u64>,
    pub host_write_cmds: Option<u64>,
    pub controller_busy_mins: Option<u64>,
    pub power_cycles: Option<u64>,
    pub power_on_hours: Option<u64>,
    pub unsafe_shutdowns: Option<u64>,
    pub media_errors: Option<u64>,
    pub error_log_entries: Option<u64>,
    pub warning_temp_mins: Option<u32>,
    pub critical_temp_mins: Option<u32>,
}

/// Raw cumulative counters from a single `IOBlockStorageDriver` instance.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BlockDeviceRawStats {
    pub bsd_name: String,
    pub product_name: String,
    pub vendor_name: Option<String>,
    pub firmware_rev: Option<String>,
    pub serial_number: Option<String>,
    pub interconnect: String,
    pub is_external: bool,
    pub capacity_bytes: u64,
    pub bytes_read: u64,
    pub bytes_write: u64,
    pub ops_read: u64,
    pub ops_write: u64,
    pub total_time_read_ns: u64,
    pub total_time_write_ns: u64,
    pub errors_read: u64,
    pub errors_write: u64,
    pub retries_read: u64,
    pub retries_write: u64,
    pub smart: NvmeSmartInfo,
    pub nvme_specs: Option<NvmeIdentifySpecs>,
    /// Live IOKit `IOPowerManagement` state (`CurrentPowerState`, `MaxPowerState`).
    pub power_state_cur: Option<u8>,
    pub power_state_max: Option<u8>,
}

/// Single partition or container slice reported under a physical drive (`disk0s1`, `disk4s2`, ...).
#[derive(Debug, Clone, Default, Serialize)]
pub struct DiskPartitionInfo {
    pub bsd_name: String,
    pub label: String,
    pub size_bytes: u64,
    pub content_type: String,
    pub role_desc: String,
    pub is_writable: bool,
}

/// Complete physical-to-logical anatomy of a drive (`Controller -> Whole Disk -> Partitions`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct DriveLayoutInfo {
    pub controller_name: String,
    pub partition_scheme: String,
    pub block_size_bytes: u64,
    pub total_bytes: u64,
    pub removable: bool,
    pub ejectable: bool,
    pub trim_supported: Option<bool>,
    pub partitions: Vec<DiskPartitionInfo>,
}

/// Live computed telemetry snapshot shown in the per-device I/O monitor view.
#[derive(Debug, Clone)]
pub struct IoMonitorViewData {
    pub device_name: String,
    pub vendor_name: Option<String>,
    pub firmware_rev: Option<String>,
    pub serial_number: Option<String>,
    pub kind_label: String,
    pub transport: String,
    pub link_spec: String,
    pub bsd_name: Option<String>,
    pub is_external: bool,
    pub capacity_bytes: Option<u64>,
    pub is_waiting_for_device: bool,
    pub is_network_fallback: bool,
    pub show_layout: bool,
    pub drive_layout: Option<DriveLayoutInfo>,
    pub read_bps: f64,
    pub write_bps: f64,
    pub peak_read_bps: f64,
    pub peak_write_bps: f64,
    pub total_read_bytes: u64,
    pub total_write_bytes: u64,
    pub read_iops: f64,
    pub write_iops: f64,
    pub avg_read_us: Option<f64>,
    pub avg_write_us: Option<f64>,
    pub errors: u64,
    pub retries: u64,
    pub smart: NvmeSmartInfo,
    pub nvme_specs: Option<NvmeIdentifySpecs>,
    pub internal_ssd_power_w: Option<f32>,
    /// Live IOKit `IOPowerManagement` state (`CurrentPowerState`, `MaxPowerState`).
    pub power_state_cur: Option<u8>,
    pub power_state_max: Option<u8>,
    pub history_ordered: [(f64, f64); HISTORY_LEN],
}

impl Default for IoMonitorViewData {
    fn default() -> Self {
        Self {
            device_name: String::new(),
            vendor_name: None,
            firmware_rev: None,
            serial_number: None,
            kind_label: String::new(),
            transport: String::new(),
            link_spec: String::new(),
            bsd_name: None,
            is_external: false,
            capacity_bytes: None,
            is_waiting_for_device: false,
            is_network_fallback: false,
            show_layout: false,
            drive_layout: None,
            read_bps: 0.0,
            write_bps: 0.0,
            peak_read_bps: 0.0,
            peak_write_bps: 0.0,
            total_read_bytes: 0,
            total_write_bytes: 0,
            read_iops: 0.0,
            write_iops: 0.0,
            avg_read_us: None,
            avg_write_us: None,
            errors: 0,
            retries: 0,
            smart: NvmeSmartInfo::default(),
            nvme_specs: None,
            internal_ssd_power_w: None,
            power_state_cur: None,
            power_state_max: None,
            history_ordered: [(0.0, 0.0); HISTORY_LEN],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum StorageCategoryKind {
    Applications,
    Developer,
    Documents,
    ICloudDrive,
    Mail,
    Messages,
    MusicCreation,
    Photos,
    Trash,
    MacOs,
    SystemData,
}

impl StorageCategoryKind {
    pub const ALL: [StorageCategoryKind; 11] = [
        Self::Applications,
        Self::Developer,
        Self::Documents,
        Self::ICloudDrive,
        Self::Mail,
        Self::Messages,
        Self::MusicCreation,
        Self::Photos,
        Self::Trash,
        Self::MacOs,
        Self::SystemData,
    ];

    pub fn ascii_glyph(self) -> &'static str {
        match self {
            Self::Applications => "A",
            Self::Developer => "D",
            Self::Documents => "F",
            Self::ICloudDrive => "C",
            Self::Mail => "M",
            Self::Messages => "S",
            Self::MusicCreation => "♪",
            Self::Photos => "P",
            Self::Trash => "T",
            Self::MacOs => "⌘",
            Self::SystemData => "≡",
        }
    }

    pub fn title(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Applications, true) => "应用程序",
            (Self::Applications, false) => "Applications",
            (Self::Developer, true) => "开发者",
            (Self::Developer, false) => "Developer",
            (Self::Documents, true) => "文稿与大文件",
            (Self::Documents, false) => "Documents",
            (Self::ICloudDrive, true) => "iCloud 云盘",
            (Self::ICloudDrive, false) => "iCloud Drive",
            (Self::Mail, true) => "邮件",
            (Self::Mail, false) => "Mail",
            (Self::Messages, true) => "信息",
            (Self::Messages, false) => "Messages",
            (Self::MusicCreation, true) => "音乐创作",
            (Self::MusicCreation, false) => "Music Creation",
            (Self::Photos, true) => "照片",
            (Self::Photos, false) => "Photos",
            (Self::Trash, true) => "废纸篓",
            (Self::Trash, false) => "Trash",
            (Self::MacOs, true) => "macOS",
            (Self::MacOs, false) => "macOS",
            (Self::SystemData, true) => "系统数据",
            (Self::SystemData, false) => "System Data",
        }
    }

    pub fn subtitle(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Applications, true) => "移除不常用的应用程序与游戏（含 Steam）以释放存储空间。",
            (Self::Applications, false) => "Remove applications and games (incl. Steam) you no longer need to free storage space.",
            (Self::Developer, true) => "Xcode 缓存、模拟器、node_modules、Cargo target 与各类开发依赖。",
            (Self::Developer, false) => "Xcode caches, simulators, node_modules, Cargo targets and developer artifacts.",
            (Self::Documents, true) => "文稿、桌面与下载中的大体积文件和项目，可按大小或访问时间清理。",
            (Self::Documents, false) => "Large files and folders across Documents, Desktop and Downloads.",
            (Self::ICloudDrive, true) => "本地缓存的 iCloud 云盘文件与文件夹。",
            (Self::ICloudDrive, false) => "Locally stored iCloud Drive documents and folders.",
            (Self::Mail, true) => "邮件正文、缓存与附件存储数据。",
            (Self::Mail, false) => "Cached mail messages and attachments.",
            (Self::Messages, true) => "信息对话中的照片、视频与附件缓存。",
            (Self::Messages, false) => "Photos, videos and attachments stored by Messages.",
            (Self::MusicCreation, true) => "音乐、Logic Pro / GarageBand 音色库与音频项目。",
            (Self::MusicCreation, false) => "Music, Logic Pro / GarageBand sound libraries and audio projects.",
            (Self::Photos, true) => "图库与本地图片资源。",
            (Self::Photos, false) => "Photo libraries and local images.",
            (Self::Trash, true) => "废纸篓中的项目仍占用磁盘空间，可单独移出或一键清空。",
            (Self::Trash, false) => "Items in Trash still occupy storage space. Delete or empty Trash to reclaim.",
            (Self::MacOs, true) => "受系统完整性保护 (SIP) 的操作系统核心卷（只读浏览）。",
            (Self::MacOs, false) => "Sealed macOS operating system volume protected by SIP (read-only).",
            (Self::SystemData, true) => "缓存、日志、应用支持数据、容器、虚拟内存与其他未分类空间。",
            (Self::SystemData, false) => "Caches, logs, Application Support, containers, VM and other uncategorized files.",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageItemEntry {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub size_bytes: u64,
    pub accessed_secs: Option<u64>,
    pub modified_secs: Option<u64>,
    pub is_dir: bool,
    pub safety: FileSafety,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageCategoryData {
    pub kind: StorageCategoryKind,
    pub size_bytes: u64,
    pub ready: bool,
    pub items: Vec<StorageItemEntry>,
    pub root_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevJunkEntry {
    pub path: String,
    pub kind: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FileSafety {
    /// Safe to clean/remove (caches, logs, trash, temp, dev artifacts)
    Safe,
    /// User/app data — inspect carefully before removing
    Caution,
    /// Protected core OS path — read-only browsing, deletion blocked by vitals
    SystemReadOnly,
}

#[derive(Debug, Clone, Serialize)]
pub struct LargeFileEntry {
    pub path: String,
    pub name: String,
    pub category: String,
    pub size_bytes: u64,
    pub modified_secs: Option<u64>,
    pub safety: FileSafety,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemFileEntry {
    pub path: String,
    pub label: String,
    pub label_zh: String,
    pub scope: String, // "USER" | "SYS"
    pub size_bytes: u64,
    pub size_known: bool,
    pub safety: FileSafety,
    pub exists: bool,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemJunkEntry {
    pub path: String,
    pub category: String,
    pub category_zh: String,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub is_trash: bool,
    pub is_snapshot: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirItemEntry {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_hidden: bool,
    pub size_bytes: u64,
    /// False for directories whose recursive size hasn't been calculated yet
    pub size_known: bool,
    pub modified_secs: Option<u64>,
    pub mode: u32,
    pub safety: FileSafety,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileInspectInfo {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub symlink_target: Option<String>,
    pub size_bytes: u64,
    pub item_count: Option<u64>,
    pub modified_secs: Option<u64>,
    pub created_secs: Option<u64>,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub safety: FileSafety,
    pub is_readonly: bool,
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

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct NetProbeSample {
    /// Round-trip latency in milliseconds to local default gateway / Wi-Fi router (`None` = timeout/unprobed)
    pub gateway_rtt_ms: Option<f32>,
    /// Round-trip latency in milliseconds to external WAN / DNS target (`None` = timeout/unprobed)
    pub wan_rtt_ms: Option<f32>,
    pub gateway_attempted: bool,
    pub wan_attempted: bool,
    /// Fresh Wi-Fi RSSI in dBm (e.g. `-47`), if connected via Wi-Fi
    pub wifi_rssi_dbm: Option<i32>,
    /// Fresh Wi-Fi noise floor in dBm (e.g. `-92`), if available
    pub wifi_noise_dbm: Option<i32>,
    /// Fresh Wi-Fi transmit link rate in Mbps (e.g. `1080`), if available
    pub wifi_tx_mbps: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NetQualitySummary {
    pub gateway_last_ms: Option<f32>,
    pub wan_last_ms: Option<f32>,
    pub wan_avg_ms: Option<f32>,
    pub latency_peak_ms: f32,
    pub jitter_ms: Option<f32>,
    pub loss_pct: f32,
    pub probe_count: usize,
    pub down_peak_bps: f64,
    pub up_peak_bps: f64,
    pub down_avg_bps: f64,
    pub up_avg_bps: f64,
    pub rssi_min_dbm: Option<i16>,
    pub rssi_max_dbm: Option<i16>,
}

#[derive(Debug, Clone)]
pub struct TelemetryHistory {
    pub cpu: RingHistory<(f32, f32, f32)>,
    pub gpu: RingHistory<(f32, f32, f32)>,
    pub gpu_mem: RingHistory<f32>,
    /// `(cpu_temp_c, gpu_temp_c, combined_temp_c)`: `0.0` means unavailable/unrecorded.
    pub thermal: RingHistory<(f32, f32, f32)>,
    /// Actual fan speed percentage (`0.0..=100.0`, `< 0.0` = unrecorded slot).
    pub fan_pct: RingHistory<f32>,
    pub net: RingHistory<(f64, f64)>,
    /// `(gateway_ms, wan_ms)`: `0.0` = unprobed slot, `< 0.0` = timeout/packet loss, `> 0.0` = RTT in ms.
    pub net_latency: RingHistory<(f32, f32)>,
    /// Live Wi-Fi RSSI history in dBm (`0` = unprobed slot, `< 0` = RSSI e.g. `-47`).
    pub wifi_rssi: RingHistory<i16>,
    pub latest_probe: NetProbeSample,
    pub wan_target: String,
    pub per_core: Vec<RingHistory<f32>>,
}

impl TelemetryHistory {
    pub fn new() -> Self {
        Self {
            cpu: RingHistory::new((0.0, 0.0, 0.0)),
            gpu: RingHistory::new((0.0, 0.0, 0.0)),
            gpu_mem: RingHistory::new(0.0),
            thermal: RingHistory::new((0.0, 0.0, 0.0)),
            fan_pct: RingHistory::new(-1.0),
            net: RingHistory::new((0.0, 0.0)),
            net_latency: RingHistory::new((0.0, 0.0)),
            wifi_rssi: RingHistory::new(0),
            latest_probe: NetProbeSample::default(),
            wan_target: String::new(),
            per_core: Vec::new(),
        }
    }

    pub fn push_net_probe(&mut self, sample: NetProbeSample, wan_target: Option<&str>) {
        let gw_v = if sample.gateway_attempted {
            sample.gateway_rtt_ms.map(|v| v.max(0.05)).unwrap_or(-1.0)
        } else {
            0.0
        };
        let wan_v = if sample.wan_attempted {
            sample.wan_rtt_ms.map(|v| v.max(0.05)).unwrap_or(-1.0)
        } else {
            0.0
        };
        if sample.gateway_attempted || sample.wan_attempted {
            self.net_latency.push((gw_v, wan_v));
        }
        if let Some(rssi) = sample.wifi_rssi_dbm {
            if (-110..=-15).contains(&rssi) {
                self.wifi_rssi.push(rssi as i16);
            }
        }
        self.latest_probe = sample;
        if let Some(t) = wan_target {
            if !t.is_empty() {
                self.wan_target.clear();
                self.wan_target.push_str(t);
            }
        }
    }

    pub fn net_latency_ordered(&self) -> [(f32, f32); HISTORY_LEN] {
        let mut out = [(0.0, 0.0); HISTORY_LEN];
        self.net_latency.copy_ordered(&mut out);
        out
    }

    pub fn wifi_rssi_ordered(&self) -> [i16; HISTORY_LEN] {
        let mut out = [0i16; HISTORY_LEN];
        self.wifi_rssi.copy_ordered(&mut out);
        out
    }

    /// Compute rolling throughput peaks/averages, Gateway/WAN latency stats, jitter, loss %, and RSSI range.
    pub fn net_quality_summary(&self) -> NetQualitySummary {
        let net_arr = self.net_ordered();
        let mut down_peak_bps = 0.0f64;
        let mut up_peak_bps = 0.0f64;
        let mut down_sum = 0.0f64;
        let mut up_sum = 0.0f64;
        let mut net_active = 0usize;
        for &(d, u) in &net_arr {
            if d > down_peak_bps {
                down_peak_bps = d;
            }
            if u > up_peak_bps {
                up_peak_bps = u;
            }
            if d > 0.0 || u > 0.0 {
                down_sum += d;
                up_sum += u;
                net_active += 1;
            }
        }
        let down_avg_bps = if net_active > 0 { down_sum / net_active as f64 } else { 0.0 };
        let up_avg_bps = if net_active > 0 { up_sum / net_active as f64 } else { 0.0 };

        let lat_arr = self.net_latency_ordered();
        let mut gateway_last_ms = self.latest_probe.gateway_rtt_ms;
        let mut wan_last_ms = self.latest_probe.wan_rtt_ms;
        let mut latency_peak_ms = 0.0f32;
        let mut wan_sum = 0.0f32;
        let mut wan_ok = 0usize;
        let mut wan_attempted = 0usize;
        let mut wan_lost = 0usize;
        let mut gw_attempted = 0usize;
        let mut gw_lost = 0usize;
        let mut prev_primary: Option<f32> = None;
        let mut jitter_sum = 0.0f32;
        let mut jitter_cnt = 0usize;

        for &(gw, wan) in &lat_arr {
            if gw > 0.0 {
                gateway_last_ms = Some(gw);
                if gw > latency_peak_ms {
                    latency_peak_ms = gw;
                }
                gw_attempted += 1;
            } else if gw < 0.0 {
                gw_attempted += 1;
                gw_lost += 1;
            }

            if wan > 0.0 {
                wan_last_ms = Some(wan);
                wan_sum += wan;
                wan_ok += 1;
                if wan > latency_peak_ms {
                    latency_peak_ms = wan;
                }
                wan_attempted += 1;
                if let Some(prev) = prev_primary {
                    jitter_sum += (wan - prev).abs();
                    jitter_cnt += 1;
                }
                prev_primary = Some(wan);
            } else if wan < 0.0 {
                wan_attempted += 1;
                wan_lost += 1;
            } else if gw > 0.0 {
                if let Some(prev) = prev_primary {
                    jitter_sum += (gw - prev).abs();
                    jitter_cnt += 1;
                }
                prev_primary = Some(gw);
            }
        }

        let (probe_count, loss_pct) = if wan_attempted > 0 {
            (wan_attempted, (wan_lost as f32 * 100.0) / wan_attempted as f32)
        } else if gw_attempted > 0 {
            (gw_attempted, (gw_lost as f32 * 100.0) / gw_attempted as f32)
        } else {
            (0, 0.0)
        };

        let jitter_ms = if jitter_cnt > 0 {
            Some(jitter_sum / jitter_cnt as f32)
        } else {
            None
        };

        let rssi_arr = self.wifi_rssi_ordered();
        let mut rssi_min_dbm: Option<i16> = None;
        let mut rssi_max_dbm: Option<i16> = None;
        for &r in &rssi_arr {
            if r < 0 {
                rssi_min_dbm = Some(rssi_min_dbm.map_or(r, |m| m.min(r)));
                rssi_max_dbm = Some(rssi_max_dbm.map_or(r, |m| m.max(r)));
            }
        }

        NetQualitySummary {
            gateway_last_ms,
            wan_last_ms,
            wan_avg_ms: (wan_ok > 0).then(|| wan_sum / wan_ok as f32),
            latency_peak_ms,
            jitter_ms,
            loss_pct,
            probe_count,
            down_peak_bps,
            up_peak_bps,
            down_avg_bps,
            up_avg_bps,
            rssi_min_dbm,
            rssi_max_dbm,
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
        let mem_denom = snap
            .gpu
            .alloc_mem_bytes
            .max(snap.gpu.in_use_mem_bytes)
            .max(1) as f64;
        let mem_pct = ((snap.gpu.in_use_mem_bytes as f64 / mem_denom) * 100.0).clamp(0.0, 100.0) as f32;
        self.gpu_mem.push(mem_pct);
        let combined_temp = crate::collectors::combined_soc_temp_c(snap.cpu.temp_c, snap.gpu.temp_c)
            .unwrap_or(0.0);
        self.thermal.push((
            snap.cpu.temp_c.unwrap_or(0.0),
            snap.gpu.temp_c.unwrap_or(0.0),
            combined_temp,
        ));
        let pct_now = if snap.fan.fans.is_empty() {
            -1.0
        } else {
            let sum: f32 = snap
                .fan
                .fans
                .iter()
                .map(|f| {
                    let max_r = f.max_rpm.unwrap_or(5500.0).max(1000.0);
                    ((f.rpm / max_r) * 100.0).clamp(0.0, 100.0)
                })
                .sum();
            sum / snap.fan.fans.len() as f32
        };
        self.fan_pct.push(pct_now);
        self.net
            .push((snap.net.down_bytes_per_sec, snap.net.up_bytes_per_sec));
        let n_cores = snap.cpu.per_core_pct.len();
        if self.per_core.len() != n_cores {
            self.per_core = (0..n_cores).map(|_| RingHistory::new(0.0)).collect();
        }
        for (ring, &pct) in self.per_core.iter_mut().zip(snap.cpu.per_core_pct.iter()) {
            ring.push(pct.clamp(0.0, 100.0));
        }
    }

    pub fn gpu_mem_ordered(&self) -> [f32; HISTORY_LEN] {
        let mut out = [0.0; HISTORY_LEN];
        self.gpu_mem.copy_ordered(&mut out);
        out
    }

    pub fn thermal_ordered(&self) -> [(f32, f32, f32); HISTORY_LEN] {
        let mut out = [(0.0, 0.0, 0.0); HISTORY_LEN];
        self.thermal.copy_ordered(&mut out);
        out
    }

    pub fn fan_pct_ordered(&self) -> [f32; HISTORY_LEN] {
        let mut out = [-1.0; HISTORY_LEN];
        self.fan_pct.copy_ordered(&mut out);
        out
    }

    pub fn copy_core_ordered(&self, idx: usize, fallback_pct: f32, out: &mut [f32; HISTORY_LEN]) {
        if let Some(ring) = self.per_core.get(idx) {
            ring.copy_ordered(out);
        } else {
            out.fill(0.0);
            out[HISTORY_LEN - 1] = fallback_pct.clamp(0.0, 100.0);
        }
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

/// Apple macOS Storage Settings decimal (SI base-1000) formatter:
/// e.g. `116.12 GB`, `86.71 GB`, `999 MB`, `985.1 MB`, `35.5 MB`, `2 MB`, `512 KB`.
pub fn format_storage_size(bytes: u64) -> String {
    const KB: f64 = 1_000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    const TB: f64 = 1_000_000_000_000.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        let g = b / GB;
        let s = format!("{:.2}", g);
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        format!("{} GB", trimmed)
    } else if b >= MB {
        let s = format!("{:.1}", b / MB);
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        format!("{} MB", trimmed)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else if bytes == 0 {
        "Zero KB".to_string()
    } else {
        format!("{} B", bytes)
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

pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        if b >= 100.0 * MB {
            format!("{:.0} MB", b / MB)
        } else {
            format!("{:.1} MB", b / MB)
        }
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn format_bytes_short(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1}T", b / TB)
    } else if b >= GB {
        format!("{:.1}G", b / GB)
    } else if b >= MB {
        format!("{:.0}M", b / MB)
    } else if b >= KB {
        format!("{:.0}K", b / KB)
    } else {
        format!("{}B", bytes)
    }
}

pub fn format_unix_mode(mode: u32, is_dir: bool, is_symlink: bool) -> String {
    let kind = if is_symlink {
        'l'
    } else if is_dir {
        'd'
    } else {
        '-'
    };
    let mut s = String::with_capacity(10);
    s.push(kind);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 0o4 != 0 { 'r' } else { '-' });
        s.push(if bits & 0o2 != 0 { 'w' } else { '-' });
        s.push(if bits & 0o1 != 0 { 'x' } else { '-' });
    }
    s
}

pub fn format_unix_date(secs: Option<u64>, short: bool) -> String {
    let Some(ts) = secs else {
        return "-".to_string();
    };
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if !ok {
        return "-".to_string();
    }
    if short {
        format!("{:02}-{:02}", tm.tm_mon + 1, tm.tm_mday)
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min
        )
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

/// Format power consumption in Watts with uniform `0.01W` (10 mW) precision.
pub fn format_watts(watts: f32) -> String {
    format!("{:.2}W", watts.max(0.0))
}

/// Reconcile `Other` power at `0.01W` display precision so `CPU + GPU + SSD + Other == Total` holds exactly.
pub fn calc_other_watts_precise(total_w: f32, cpu_w: f32, gpu_w: f32, ssd_w: f32) -> f32 {
    let r2 = |v: f32| (v.max(0.0) * 100.0).round() / 100.0;
    (r2(total_w) - r2(cpu_w) - r2(gpu_w) - r2(ssd_w)).max(0.0)
}

pub fn format_ssd_watts(watts: f32) -> String {
    format_watts(watts)
}

/// Format fan power consumption, prefixing `~` when estimated from PWM/RPM physics.
pub fn format_fan_watts(watts: f32, estimated: bool) -> String {
    if estimated {
        format!("~{:.2}W", watts.max(0.0))
    } else {
        format_watts(watts)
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

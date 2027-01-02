//! Interactive terminal user interface (TUI) for `vitals`.
//!
//! Architecture (Model-View-Update):
//! - **State ([`TuiApp`], [`RamModalState`], [`DiskModalState`], [`FanUiState`])**:
//!   owns telemetry snapshots, modal selections, and lazy scan buffers.
//! - **Views ([`cards`], [`modals`], [`stacked_chart`], [`theme`], [`i18n`])**:
//!   pure `ratatui` renderers that emit clickable regions into [`actions::HitMap`].
//! - **Actions & Controller ([`actions`], [`process_ops`])**:
//!   unified [`actions::UiAction`] dispatcher so keyboard shortcuts and mouse clicks
//!   execute identical state transitions.

pub mod actions;
pub mod cards;
pub mod i18n;
pub mod modals;
mod process_ops;
pub mod stacked_chart;
pub mod theme;

#[cfg(test)]
mod tests;

pub use process_ops::{build_process_groups, evaluate_alert, send_macos_notification};

use crate::collectors::files::{
    clean_system_junk_paths, delete_permanently, empty_trash, inspect_file,
    is_protected_delete_target, list_directory, move_to_trash, quick_roots, rename_entry,
    reveal_in_file_manager,
};
use crate::collectors::io_devices::{
    read_drive_layout, sample_all_block_devices, sample_block_device_stats,
};
use crate::collectors::ram::{inspect_process, purge_memory_cache};
use crate::collectors::{detect_crossover_process, game_curve_components, CachePurgeOutcome, SystemCollector};
use crate::config::AppConfig;
use crate::state::{
    format_bytes_human, format_bytes_short, format_gib, format_storage_size, BlockDeviceRawStats,
    BluetoothSnapshot, DevJunkEntry, DirItemEntry, FanControlMode, FanGameTelemetry,
    FileInspectInfo, HomeNetworkTopology, IoDevice, IoDeviceKind, IoDevicesSnapshot, IoMonitorViewData, LanDevice,
    LargeFileEntry, ProcessGroup, RingHistory, StorageCategoryData, StorageCategoryKind,
    SystemFileEntry, SystemJunkEntry, SystemSnapshot, TelemetryHistory, WifiStatus, HISTORY_LEN,
};
use crate::ui::actions::{
    DiskDeleteKind, DiskModalTab, FileSortMode, HitMap, NetModalTab, ProcFilterPreset, SortMode,
    UiAction,
};
use crate::ui::cards::{render_dashboard, DashboardPeripherals, FocusCard, ToastKind};
use crate::ui::i18n::Lang;
use crate::ui::modals::{
    render_cpu_modal, render_disk_modal, render_fan_modal, render_gpu_modal, render_help_modal,
    render_net_modal, render_ram_modal, render_system_modal, ConfirmSignalRequest,
    DiskConfirmDeleteRequest, DiskModalContext, FreeUpBanner, NetModalContext, RamInspectTarget,
    RamModalContext,
};
use crate::ui::theme::ThemeKind;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use process_ops::{
    apply_batch_signal, fill_browse_indices, fill_junk_indices, fill_large_indices,
    fill_storage_item_indices, fill_sys_indices, fill_sys_junk_indices, fill_visible_proc_indices,
    resolve_ram_signal_targets, start_bluetooth_scan, start_dir_size_calc, start_io_scan,
    start_junk_scan, start_large_scan, start_net_probe, start_storage_scan,
    start_system_junk_scan, start_system_scan, start_topology_scan, start_wifi_scan,
    toggle_check_at, toggle_check_group_at, DiskScanMsg, NetProbeResult, WifiScanResult,
};
use ratatui::backend::CrosstermBackend;
use ratatui::widgets::TableState;
use ratatui::{Frame, Terminal};
use std::collections::HashSet;
use std::io::{self, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct TuiOptions {
    pub interval_ms: u64,
    pub theme: ThemeKind,
    pub lang: Lang,
    pub compact: bool,
    pub alert_ram_gb: Option<f64>,
    pub alert_temp_c: Option<f32>,
    pub protected_names: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveModal {
    None,
    CpuDetail,
    GpuDetail,
    RamFreeUp,
    DiskDetail,
    NetDetail,
    FanControl,
    SystemInfo,
    HelpGuide,
}

/// RAII guard that restores terminal raw mode and mouse capture on normal exit.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
    }
}

/// State owned exclusively by the RAM & Process Manager modal (`[f]`).
/// Buffers start empty and are shrunk back to 0 bytes whenever the modal closes.
struct RamModalState {
    proc_indices: Vec<usize>,
    proc_groups: Vec<ProcessGroup>,
    table_state: TableState,
    selected: usize,
    checked_pids: HashSet<i32>,
    sort_mode: SortMode,
    sort_asc: bool,
    group_mode: bool,
    filter_preset: ProcFilterPreset,
    filter: String,
    filtering: bool,
    inspect_target: Option<RamInspectTarget>,
    pending_confirm: Option<ConfirmSignalRequest>,
    banner: Option<FreeUpBanner>,
    purge_in_progress: bool,
    purge_rx: Option<std::sync::mpsc::Receiver<CachePurgeOutcome>>,
}

impl Default for RamModalState {
    fn default() -> Self {
        Self {
            proc_indices: Vec::new(),
            proc_groups: Vec::new(),
            table_state: TableState::default(),
            selected: 0,
            checked_pids: HashSet::new(),
            sort_mode: SortMode::Memory,
            sort_asc: false,
            // Default to App Group Mode so users recognize familiar apps (Chrome, VS Code, Ollama)
            group_mode: true,
            filter_preset: ProcFilterPreset::All,
            filter: String::new(),
            filtering: false,
            inspect_target: None,
            pending_confirm: None,
            banner: None,
            purge_in_progress: false,
            purge_rx: None,
        }
    }
}

impl RamModalState {
    fn visible_len(&self) -> usize {
        if self.group_mode {
            self.proc_groups.len()
        } else {
            self.proc_indices.len()
        }
    }

    fn reset_and_shrink(&mut self) {
        self.filtering = false;
        self.filter.clear();
        self.filter.shrink_to_fit();
        self.filter_preset = ProcFilterPreset::All;
        self.checked_pids.clear();
        self.checked_pids.shrink_to_fit();
        self.banner = None;
        self.proc_indices.clear();
        self.proc_indices.shrink_to_fit();
        self.proc_groups.clear();
        self.proc_groups.shrink_to_fit();
    }
}

/// State owned by the Disk & Apple-style Full Storage / File Manager modal (`[d]`).
struct DiskModalState {
    tab: DiskModalTab,
    categories: Vec<StorageCategoryData>,
    active_category: Option<StorageCategoryKind>,
    category_indices: Vec<usize>,
    category_selected: usize,
    storage_scanned: bool,
    storage_scanning: bool,

    dev_junk: Vec<DevJunkEntry>,
    junk_indices: Vec<usize>,
    scanned: bool,
    scanning: bool,

    large_files: Vec<LargeFileEntry>,
    large_indices: Vec<usize>,
    large_scanned: bool,
    large_scanning: bool,
    large_min_bytes: u64,
    large_root: String,

    sys_files: Vec<SystemFileEntry>,
    sys_indices: Vec<usize>,
    sys_scanned: bool,
    sys_scanning: bool,

    sys_junk: Vec<SystemJunkEntry>,
    sys_junk_indices: Vec<usize>,
    sys_junk_scanned: bool,
    sys_junk_scanning: bool,
    sys_junk_prechecked: bool,

    browse_dir: String,
    browse_items: Vec<DirItemEntry>,
    browse_indices: Vec<usize>,
    browse_loaded: bool,
    browse_error: Option<String>,
    sizing_busy: bool,
    show_hidden: bool,

    sort_mode: FileSortMode,
    sort_asc: bool,
    filter: String,
    filtering: bool,
    rename_target: Option<String>,
    rename_input: String,
    checked_paths: HashSet<String>,
    inspect: Option<FileInspectInfo>,
    pending_confirm: Option<DiskConfirmDeleteRequest>,
    banner: Option<FreeUpBanner>,

    table_state: TableState,
    selected: usize,
    tx: mpsc::Sender<DiskScanMsg>,
    rx: mpsc::Receiver<DiskScanMsg>,
}

const LARGE_MIN_PRESETS: [u64; 4] = [
    50 * 1024 * 1024,
    100 * 1024 * 1024,
    500 * 1024 * 1024,
    1024 * 1024 * 1024,
];

impl DiskModalState {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
        Self {
            tab: DiskModalTab::Storage,
            categories: Vec::new(),
            active_category: None,
            category_indices: Vec::new(),
            category_selected: 0,
            storage_scanned: false,
            storage_scanning: false,

            dev_junk: Vec::new(),
            junk_indices: Vec::new(),
            scanned: false,
            scanning: false,

            large_files: Vec::new(),
            large_indices: Vec::new(),
            large_scanned: false,
            large_scanning: false,
            large_min_bytes: LARGE_MIN_PRESETS[1], // 100 MB default
            large_root: home.clone(),

            sys_files: Vec::new(),
            sys_indices: Vec::new(),
            sys_scanned: false,
            sys_scanning: false,

            sys_junk: Vec::new(),
            sys_junk_indices: Vec::new(),
            sys_junk_scanned: false,
            sys_junk_scanning: false,
            sys_junk_prechecked: false,

            browse_dir: home,
            browse_items: Vec::new(),
            browse_indices: Vec::new(),
            browse_loaded: false,
            browse_error: None,
            sizing_busy: false,
            show_hidden: false,

            sort_mode: FileSortMode::Size,
            sort_asc: false,
            filter: String::new(),
            filtering: false,
            rename_target: None,
            rename_input: String::new(),
            checked_paths: HashSet::new(),
            inspect: None,
            pending_confirm: None,
            banner: None,

            table_state: TableState::default(),
            selected: 0,
            tx,
            rx,
        }
    }

    fn visible_len(&self) -> usize {
        match self.tab {
            DiskModalTab::Storage => match self.active_category {
                Some(_) => self.category_indices.len(),
                None => StorageCategoryKind::ALL.len(),
            },
            DiskModalTab::DevCache => self.junk_indices.len(),
            DiskModalTab::LargeFiles => self.large_indices.len(),
            DiskModalTab::SystemFiles => self.sys_indices.len(),
            DiskModalTab::SystemJunk => self.sys_junk_indices.len(),
            DiskModalTab::Browser => self.browse_indices.len(),
        }
    }

    fn selected_entry(&self) -> Option<(String, u64, bool)> {
        match self.tab {
            DiskModalTab::Storage => {
                let kind = self.active_category?;
                let cat = self.categories.iter().find(|c| c.kind == kind)?;
                let &idx = self.category_indices.get(self.selected)?;
                let it = cat.items.get(idx)?;
                Some((it.path.clone(), it.size_bytes, it.is_dir))
            }
            DiskModalTab::DevCache => self
                .junk_indices
                .get(self.selected)
                .map(|&i| &self.dev_junk[i])
                .map(|j| (j.path.clone(), j.size_bytes, true)),
            DiskModalTab::LargeFiles => self
                .large_indices
                .get(self.selected)
                .map(|&i| &self.large_files[i])
                .map(|f| (f.path.clone(), f.size_bytes, false)),
            DiskModalTab::SystemFiles => self
                .sys_indices
                .get(self.selected)
                .map(|&i| &self.sys_files[i])
                .map(|s| (s.path.clone(), s.size_bytes, s.is_dir)),
            DiskModalTab::SystemJunk => self
                .sys_junk_indices
                .get(self.selected)
                .map(|&i| &self.sys_junk[i])
                .map(|j| (j.path.clone(), j.size_bytes, j.is_dir)),
            DiskModalTab::Browser => self
                .browse_indices
                .get(self.selected)
                .map(|&i| &self.browse_items[i])
                .map(|it| (it.path.clone(), it.size_bytes, it.is_dir)),
        }
    }

    fn load_browser_dir(&mut self, path: String) {
        self.browse_dir = path;
        self.sizing_busy = false;
        self.selected = 0;
        self.banner = None;
        self.inspect = None;
        self.checked_paths.clear();
        match list_directory(std::path::Path::new(&self.browse_dir), self.show_hidden) {
            Ok(items) => {
                self.browse_items = items;
                self.browse_error = None;
            }
            Err(e) => {
                self.browse_items.clear();
                self.browse_error = Some(e);
            }
        }
        self.browse_loaded = true;
    }

    fn reset_and_shrink(&mut self) {
        self.filtering = false;
        self.filter.clear();
        self.filter.shrink_to_fit();
        self.rename_target = None;
        self.rename_input.clear();
        self.checked_paths.clear();
        self.checked_paths.shrink_to_fit();
        self.inspect = None;
        self.pending_confirm = None;
        self.banner = None;
        if !self.storage_scanning {
            self.active_category = None;
            self.categories.clear();
            self.categories.shrink_to_fit();
            self.category_indices.clear();
            self.storage_scanned = false;
        }
        if !self.scanning {
            self.dev_junk.clear();
            self.dev_junk.shrink_to_fit();
            self.junk_indices.clear();
            self.scanned = false;
        }
        if !self.large_scanning {
            self.large_files.clear();
            self.large_files.shrink_to_fit();
            self.large_indices.clear();
            self.large_scanned = false;
        }
        if !self.sys_scanning {
            self.sys_files.clear();
            self.sys_files.shrink_to_fit();
            self.sys_indices.clear();
            self.sys_scanned = false;
        }
        if !self.sizing_busy {
            self.browse_items.clear();
            self.browse_items.shrink_to_fit();
            self.browse_indices.clear();
            self.browse_loaded = false;
        }
    }
}

/// State owned by the Smart Fan & Cooling Control modal (`[v]`).
struct FanUiState {
    mode: FanControlMode,
    manual_pct: u8,
    status: Option<(String, ToastKind)>,
    ema_temp_c: Option<f32>,
    ema_power_w: Option<f32>,
    last_game_pct: Option<u8>,
    last_game_write: Option<Instant>,
    crossover_proc: Option<String>,
    last_proc_check: Option<Instant>,
    game_engaged: bool,
    last_ff_pct: u8,
    last_target_pct: u8,
    show_details: bool,
    boost_pct: u8,
    confirm_boost: bool,
    boost_choice_pct: u8,
}

impl Default for FanUiState {
    fn default() -> Self {
        Self {
            mode: FanControlMode::Auto,
            manual_pct: 70,
            status: None,
            ema_temp_c: None,
            ema_power_w: None,
            last_game_pct: None,
            last_game_write: None,
            crossover_proc: None,
            last_proc_check: None,
            game_engaged: false,
            last_ff_pct: 0,
            last_target_pct: 25,
            show_details: false,
            boost_pct: 70,
            confirm_boost: false,
            boost_choice_pct: 70,
        }
    }
}

impl FanUiState {
    fn update_ema_and_probe(&mut self, snap: &SystemSnapshot) -> (Option<f32>, Option<f32>) {
        let raw_max_t = match (snap.cpu.temp_c, snap.gpu.temp_c) {
            (Some(c), Some(g)) => Some(c.max(g)),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        };
        let combined_t = crate::collectors::combined_soc_temp_c(snap.cpu.temp_c, snap.gpu.temp_c);
        if let Some(t) = combined_t {
            self.ema_temp_c = Some(match self.ema_temp_c {
                Some(prev) => 0.15 * t + 0.85 * prev,
                None => t,
            });
        }
        let raw_pwr = match (snap.cpu.power_watts, snap.gpu.power_watts) {
            (Some(c), Some(g)) => Some(c + g),
            _ => snap.system_power_watts,
        };
        if let Some(w) = raw_pwr {
            self.ema_power_w = Some(match self.ema_power_w {
                Some(prev) => 0.20 * w + 0.80 * prev,
                None => w,
            });
        }
        let need_proc = self
            .last_proc_check
            .map(|t| t.elapsed() >= Duration::from_secs(3))
            .unwrap_or(true);
        if need_proc {
            self.crossover_proc = detect_crossover_process();
            self.last_proc_check = Some(Instant::now());
        }
        let (tgt, _, ff) = game_curve_components(self.ema_temp_c, self.ema_power_w);
        self.last_ff_pct = ff;
        self.last_target_pct = match self.mode {
            FanControlMode::Game => {
                if raw_max_t.map(|t| t >= 92.0).unwrap_or(false) {
                    100
                } else {
                    tgt
                }
            }
            FanControlMode::Boost => self.boost_pct,
            FanControlMode::Manual(p) => p,
            FanControlMode::Auto => 20,
        };
        (raw_max_t, raw_pwr)
    }

    fn telemetry(&self, snap: &SystemSnapshot) -> FanGameTelemetry {
        let raw_max_t = match (snap.cpu.temp_c, snap.gpu.temp_c) {
            (Some(c), Some(g)) => Some(c.max(g)),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        };
        let raw_pwr = match (snap.cpu.power_watts, snap.gpu.power_watts) {
            (Some(c), Some(g)) => Some(c + g),
            _ => snap.system_power_watts,
        };
        FanGameTelemetry {
            raw_max_temp_c: raw_max_t,
            ema_temp_c: self.ema_temp_c,
            raw_power_w: raw_pwr,
            ema_power_w: self.ema_power_w,
            power_ff_pct: self.last_ff_pct,
            target_pct: self.last_target_pct,
            crossover_proc: self.crossover_proc.clone(),
            engaged: self.game_engaged,
        }
    }
}

/// Per-device real-time I/O throughput, SMART temperature, and SMC power delta tracker.
struct IoMonitorTracker {
    source_kind: IoDeviceKind,
    target_bsd: Option<String>,
    watch_external_tb: bool,
    watch_net_iface: Option<String>,
    prev_raw: Option<BlockDeviceRawStats>,
    prev_time: Instant,
    prev_net_rx_tx: Option<(u64, u64)>,
    history: RingHistory<(f64, f64)>,
    view: IoMonitorViewData,
}

impl IoMonitorTracker {
    fn from_device(dev: &IoDevice, snap: &SystemSnapshot, lang: crate::ui::i18n::Lang) -> Self {
        let watch_external_tb = dev.kind == IoDeviceKind::Thunderbolt && dev.bsd_name.is_none();
        let watch_net_iface = if dev.kind == IoDeviceKind::Usb {
            let lower = dev.name.to_ascii_lowercase();
            if lower.contains("ax88179")
                || lower.contains("ethernet")
                || lower.contains("rtl815")
                || lower.contains("lan")
            {
                snap.net
                    .interfaces
                    .iter()
                    .find(|i| i.is_up && i.name.starts_with("en"))
                    .map(|i| i.name.clone())
            } else {
                None
            }
        } else {
            None
        };

        let mut target_bsd = dev.bsd_name.clone();
        if target_bsd.is_none() && watch_external_tb {
            target_bsd = sample_all_block_devices()
                .into_iter()
                .find(|d| d.is_external)
                .map(|d| d.bsd_name);
        }

        let prev_raw = target_bsd.as_deref().and_then(sample_block_device_stats);
        let prev_net_rx_tx = watch_net_iface.as_ref().and_then(|iface| {
            snap.net
                .interfaces
                .iter()
                .find(|i| &i.name == iface)
                .map(|i| (i.rx_bytes, i.tx_bytes))
        });

        let drive_layout = target_bsd.as_deref().and_then(read_drive_layout);
        let mut view = IoMonitorViewData {
            device_name: dev.name.clone(),
            vendor_name: dev.vendor.clone(),
            firmware_rev: None,
            serial_number: None,
            kind_label: dev.kind.label(lang.is_zh()).to_string(),
            transport: dev.transport.clone(),
            link_spec: dev.speed_or_spec.clone(),
            bsd_name: target_bsd.clone(),
            is_external: dev.is_external,
            capacity_bytes: dev.capacity_bytes,
            is_waiting_for_device: watch_external_tb && prev_raw.is_none(),
            is_network_fallback: watch_net_iface.is_some() && prev_raw.is_none(),
            show_layout: false,
            drive_layout,
            internal_ssd_power_w: snap.disk.ssd_power_watts,
            history_ordered: [(0.0, 0.0); HISTORY_LEN],
            ..Default::default()
        };
        if let Some(ref raw) = prev_raw {
            view.smart = raw.smart.clone();
            view.nvme_specs = raw.nvme_specs.clone();
            view.power_state_cur = raw.power_state_cur;
            view.power_state_max = raw.power_state_max;
            if raw.vendor_name.is_some() {
                view.vendor_name = raw.vendor_name.clone();
            }
            view.firmware_rev = raw.firmware_rev.clone();
            view.serial_number = raw.serial_number.clone();
            view.total_read_bytes = raw.bytes_read;
            view.total_write_bytes = raw.bytes_write;
            view.errors = raw.errors_read.saturating_add(raw.errors_write);
            view.retries = raw.retries_read.saturating_add(raw.retries_write);
            view.capacity_bytes = Some(raw.capacity_bytes);
            if watch_external_tb {
                view.device_name = raw.product_name.clone();
                view.is_external = raw.is_external;
                view.transport = raw.interconnect.clone();
            }
        }
        // Built-in Apple Silicon SSD does not expose raw NVMeSMARTData on IOKit;
        // fall back to `snap.disk`'s real IOHID/SMC NAND thermal sensor (never for external drives!).
        if !view.is_external && view.bsd_name.is_some() {
            if view.smart.temp_c.is_none() {
                view.smart.temp_c = snap.disk.ssd_temp_c;
            }
            if view.smart.health_pct.is_none() {
                view.smart.health_pct = snap.disk.ssd_health_pct;
            }
            if view.smart.written_tb.is_none() {
                view.smart.written_tb = snap.disk.ssd_tbw_tb;
            }
        }

        Self {
            source_kind: dev.kind,
            target_bsd,
            watch_external_tb,
            watch_net_iface,
            prev_raw,
            prev_time: Instant::now(),
            prev_net_rx_tx,
            history: RingHistory::new((0.0, 0.0)),
            view,
        }
    }

    fn reset_peaks(&mut self) {
        self.view.peak_read_bps = 0.0;
        self.view.peak_write_bps = 0.0;
        self.history = RingHistory::new((0.0, 0.0));
        self.view.history_ordered = [(0.0, 0.0); HISTORY_LEN];
    }

    fn toggle_layout(&mut self) {
        self.view.show_layout = !self.view.show_layout;
        if self.view.show_layout {
            if let Some(ref bsd) = self.target_bsd {
                self.view.drive_layout = read_drive_layout(bsd);
            }
        }
    }

    fn sample_tick(&mut self, snap: &SystemSnapshot, lang: crate::ui::i18n::Lang) {
        let now = Instant::now();
        let dt = now.duration_since(self.prev_time).as_secs_f64().max(0.05);
        self.prev_time = now;

        self.view.kind_label = self.source_kind.label(lang.is_zh()).to_string();
        self.view.internal_ssd_power_w = snap.disk.ssd_power_watts;

        // Auto-attach newly plugged external enclosure when watching a Thunderbolt/USB4 bus
        if self.target_bsd.is_none() && self.watch_external_tb {
            if let Some(ext) = sample_all_block_devices()
                .into_iter()
                .find(|d| d.is_external)
            {
                self.target_bsd = Some(ext.bsd_name.clone());
                self.view.bsd_name = Some(ext.bsd_name.clone());
                self.view.device_name = ext.product_name.clone();
                self.view.is_external = true;
                self.view.capacity_bytes = Some(ext.capacity_bytes);
                self.view.vendor_name = ext.vendor_name.clone();
                self.view.firmware_rev = ext.firmware_rev.clone();
                self.view.serial_number = ext.serial_number.clone();
                self.view.transport = ext.interconnect.clone();
                self.view.is_waiting_for_device = false;
                self.view.smart = ext.smart.clone();
                self.view.nvme_specs = ext.nvme_specs.clone();
                self.view.power_state_cur = ext.power_state_cur;
                self.view.power_state_max = ext.power_state_max;
                self.view.drive_layout = read_drive_layout(&ext.bsd_name);
                self.prev_raw = Some(ext);
                return;
            }
        }

        if let Some(ref bsd) = self.target_bsd {
            if let Some(cur) = sample_block_device_stats(bsd) {
                self.view.is_waiting_for_device = false;
                if let Some(ref prev) = self.prev_raw {
                    let d_read_b = cur.bytes_read.saturating_sub(prev.bytes_read) as f64;
                    let d_write_b = cur.bytes_write.saturating_sub(prev.bytes_write) as f64;
                    let d_read_ops = cur.ops_read.saturating_sub(prev.ops_read) as f64;
                    let d_write_ops = cur.ops_write.saturating_sub(prev.ops_write) as f64;
                    let d_read_ns = cur.total_time_read_ns.saturating_sub(prev.total_time_read_ns) as f64;
                    let d_write_ns = cur.total_time_write_ns.saturating_sub(prev.total_time_write_ns) as f64;

                    let r_bps = d_read_b / dt;
                    let w_bps = d_write_b / dt;
                    self.view.read_bps = r_bps;
                    self.view.write_bps = w_bps;
                    if r_bps > self.view.peak_read_bps {
                        self.view.peak_read_bps = r_bps;
                    }
                    if w_bps > self.view.peak_write_bps {
                        self.view.peak_write_bps = w_bps;
                    }
                    self.view.read_iops = d_read_ops / dt;
                    self.view.write_iops = d_write_ops / dt;
                    self.view.avg_read_us = if d_read_ops > 0.0 && d_read_ns > 0.0 {
                        Some((d_read_ns / d_read_ops) / 1000.0)
                    } else {
                        None
                    };
                    self.view.avg_write_us = if d_write_ops > 0.0 && d_write_ns > 0.0 {
                        Some((d_write_ns / d_write_ops) / 1000.0)
                    } else {
                        None
                    };
                    self.history.push((r_bps, w_bps));
                }
                self.view.total_read_bytes = cur.bytes_read;
                self.view.total_write_bytes = cur.bytes_write;
                self.view.errors = cur.errors_read.saturating_add(cur.errors_write);
                self.view.retries = cur.retries_read.saturating_add(cur.retries_write);
                self.view.smart = cur.smart.clone();
                self.view.power_state_cur = cur.power_state_cur;
                self.view.power_state_max = cur.power_state_max;
                if cur.nvme_specs.is_some() {
                    self.view.nvme_specs = cur.nvme_specs.clone();
                }
                if !self.view.is_external {
                    if self.view.smart.temp_c.is_none() {
                        self.view.smart.temp_c = snap.disk.ssd_temp_c;
                    }
                    if self.view.smart.health_pct.is_none() {
                        self.view.smart.health_pct = snap.disk.ssd_health_pct;
                    }
                    if self.view.smart.written_tb.is_none() {
                        self.view.smart.written_tb = snap.disk.ssd_tbw_tb;
                    }
                }
                self.prev_raw = Some(cur);
            } else {
                // Enclosure unplugged while monitoring
                self.view.is_waiting_for_device = true;
                self.view.read_bps = 0.0;
                self.view.write_bps = 0.0;
                self.history.push((0.0, 0.0));
                self.prev_raw = None;
                if self.watch_external_tb {
                    self.target_bsd = None;
                }
            }
        } else if let Some(ref iface) = self.watch_net_iface {
            if let Some(ni) = snap.net.interfaces.iter().find(|i| &i.name == iface) {
                if let Some((pr, pt)) = self.prev_net_rx_tx {
                    let r_bps = ni.rx_bytes.saturating_sub(pr) as f64 / dt;
                    let w_bps = ni.tx_bytes.saturating_sub(pt) as f64 / dt;
                    self.view.read_bps = r_bps;
                    self.view.write_bps = w_bps;
                    if r_bps > self.view.peak_read_bps {
                        self.view.peak_read_bps = r_bps;
                    }
                    if w_bps > self.view.peak_write_bps {
                        self.view.peak_write_bps = w_bps;
                    }
                    self.history.push((r_bps, w_bps));
                }
                self.view.total_read_bytes = ni.rx_bytes;
                self.view.total_write_bytes = ni.tx_bytes;
                self.prev_net_rx_tx = Some((ni.rx_bytes, ni.tx_bytes));
            }
        }

        self.history.copy_ordered(&mut self.view.history_ordered);
    }
}

/// State owned by the Network, Wi-Fi Devices, Listening Ports, Bluetooth & I/O modal (`[n]` / `[b]` / `[i]`).
struct NetModalState {
    tab: NetModalTab,
    chart_expanded: bool,
    wifi: Option<WifiStatus>,
    devices: Vec<LanDevice>,
    device_table_state: TableState,
    selected_device: usize,
    scanned: bool,
    scanning: bool,
    last_wifi_poll: Option<Instant>,
    last_sweep_poll: Option<Instant>,
    last_wifi_ip: String,
    tx: mpsc::Sender<WifiScanResult>,
    rx: mpsc::Receiver<WifiScanResult>,
    probing: bool,
    last_net_probe: Option<Instant>,
    probe_tx: mpsc::Sender<NetProbeResult>,
    probe_rx: mpsc::Receiver<NetProbeResult>,
    bluetooth: Option<BluetoothSnapshot>,
    bt_table_state: TableState,
    selected_bt: usize,
    bt_scanned: bool,
    bt_scanning: bool,
    last_bt_poll: Option<Instant>,
    bt_tx: mpsc::Sender<Option<BluetoothSnapshot>>,
    bt_rx: mpsc::Receiver<Option<BluetoothSnapshot>>,
    io_devices: Option<IoDevicesSnapshot>,
    io_table_state: TableState,
    selected_io: usize,
    io_scanned: bool,
    io_scanning: bool,
    last_io_poll: Option<Instant>,
    io_tx: mpsc::Sender<IoDevicesSnapshot>,
    io_rx: mpsc::Receiver<IoDevicesSnapshot>,
    io_monitor: Option<IoMonitorTracker>,
    topology: Option<HomeNetworkTopology>,
    selected_topo: usize,
    topo_scanned: bool,
    topo_scanning: bool,
    topo_tx: mpsc::Sender<HomeNetworkTopology>,
    topo_rx: mpsc::Receiver<HomeNetworkTopology>,
}

impl NetModalState {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let (probe_tx, probe_rx) = mpsc::channel();
        let (bt_tx, bt_rx) = mpsc::channel();
        let (io_tx, io_rx) = mpsc::channel();
        let (topo_tx, topo_rx) = mpsc::channel();
        Self {
            tab: NetModalTab::WifiDevices,
            chart_expanded: false,
            wifi: None,
            devices: Vec::new(),
            device_table_state: TableState::default(),
            selected_device: 0,
            scanned: false,
            scanning: false,
            last_wifi_poll: None,
            last_sweep_poll: None,
            last_wifi_ip: String::new(),
            tx,
            rx,
            probing: false,
            last_net_probe: None,
            probe_tx,
            probe_rx,
            bluetooth: None,
            bt_table_state: TableState::default(),
            selected_bt: 0,
            bt_scanned: false,
            bt_scanning: false,
            last_bt_poll: None,
            bt_tx,
            bt_rx,
            io_devices: None,
            io_table_state: TableState::default(),
            selected_io: 0,
            io_scanned: false,
            io_scanning: false,
            last_io_poll: None,
            io_tx,
            io_rx,
            io_monitor: None,
            topology: None,
            selected_topo: 0,
            topo_scanned: false,
            topo_scanning: false,
            topo_tx,
            topo_rx,
        }
    }

    fn reset_and_shrink(&mut self) {
        // Keep latest snapshots warm so the live main-dashboard tables stay populated!
    }
}

/// Top-level interactive TUI session state.
struct TuiApp {
    opts: TuiOptions,
    collector: SystemCollector,
    shared_client: crate::shared::SharedClient,
    snapshot: SystemSnapshot,
    history: TelemetryHistory,

    tick_rate: Duration,
    last_tick: Instant,
    tick_count: u64,

    paused: bool,
    compact: bool,
    modal: ActiveModal,
    focus: FocusCard,
    theme_kind: ThemeKind,
    lang: Lang,
    hits: HitMap,

    ram: RamModalState,
    disk: DiskModalState,
    fan: FanUiState,
    net_modal: NetModalState,

    net_table_state: TableState,
    selected_port: usize,
    cpu_scroll: u16,
    sys_scroll: u16,
    help_scroll: u16,

    toast: Option<(String, ToastKind, Instant)>,
    session_freed_bytes: u64,
    last_alert_notify: Option<Instant>,

    dirty: bool,
    should_quit: bool,
}

impl TuiApp {
    fn new(opts: TuiOptions) -> Self {
        let mut collector = SystemCollector::with_protected(opts.protected_names.clone());
        let mut shared_client = crate::shared::SharedClient::new();
        // Zero-latency launch: overlay the live cached hub snapshot immediately (< 1 ms, no 100ms sleep!)
        // and fall back silently to an instant local sample if no shared hub is running.
        let mut snapshot = collector.sample(false);
        let instant_synced = if let Some(cached) = crate::shared::read_cached_snapshot() {
            crate::shared::apply_shared_json(&cached, &mut snapshot)
        } else {
            false
        };
        if !instant_synced {
            if let Some(line) = shared_client.poll_latest() {
                let _ = crate::shared::apply_shared_json(&line, &mut snapshot);
            }
        }
        let mut history = TelemetryHistory::new();
        history.push(&snapshot);

        let mut net_modal = NetModalState::new();
        net_modal.last_wifi_ip = snapshot.net.local_ip.clone();
        // Kick off non-blocking background scans (including gentle /24 LAN sweep) right away!
        start_wifi_scan(
            &net_modal.tx,
            &mut net_modal.scanning,
            snapshot.net.local_ip.clone(),
            snapshot.net.primary_iface.clone(),
            None,
            None,
            true,
        );
        net_modal.last_wifi_poll = Some(Instant::now());
        net_modal.last_sweep_poll = Some(Instant::now());
        start_bluetooth_scan(&net_modal.bt_tx, &mut net_modal.bt_scanning);
        net_modal.last_bt_poll = Some(Instant::now());
        start_io_scan(&net_modal.io_tx, &mut net_modal.io_scanning);
        net_modal.last_io_poll = Some(Instant::now());

        let tick_rate = Duration::from_millis(opts.interval_ms.max(250));
        // If standalone (no shared hub yet), fire the first delta tick quickly (~150ms) so rates appear fast
        let initial_last_tick = if instant_synced {
            Instant::now()
        } else {
            Instant::now()
                .checked_sub(tick_rate.saturating_sub(Duration::from_millis(150)))
                .unwrap_or_else(Instant::now)
        };

        Self {
            tick_rate,
            theme_kind: opts.theme,
            lang: opts.lang,
            compact: opts.compact,
            opts,
            collector,
            shared_client,
            snapshot,
            history,
            last_tick: initial_last_tick,
            tick_count: 0,
            paused: false,
            modal: ActiveModal::None,
            focus: FocusCard::None,
            hits: HitMap::with_capacity(32),
            ram: RamModalState::default(),
            disk: DiskModalState::new(),
            fan: FanUiState::default(),
            net_modal,
            net_table_state: TableState::default(),
            selected_port: 0,
            cpu_scroll: 0,
            sys_scroll: 0,
            help_scroll: 0,
            toast: None,
            session_freed_bytes: 0,
            last_alert_notify: None,
            dirty: true,
            should_quit: false,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toast = Some((msg.into(), kind, Instant::now()));
    }

    /// Expire temporary toasts and ingest finished background dev-junk scans.
    fn poll_background_updates(&mut self) {
        if let Some((_, _, ts)) = &self.toast {
            if ts.elapsed() > Duration::from_secs(4) {
                self.toast = None;
                self.dirty = true;
            }
        }
        while let Ok(msg) = self.disk.rx.try_recv() {
            match msg {
                DiskScanMsg::StorageCategory(cat) => {
                    if let Some(pos) = self.disk.categories.iter().position(|c| c.kind == cat.kind) {
                        self.disk.categories[pos] = cat;
                    } else {
                        self.disk.categories.push(cat);
                    }
                }
                DiskScanMsg::StorageDone => {
                    self.disk.storage_scanned = true;
                    self.disk.storage_scanning = false;
                }
                DiskScanMsg::DevJunk(found) => {
                    self.disk.dev_junk = found;
                    self.disk.scanned = true;
                    self.disk.scanning = false;
                    if self.disk.tab == DiskModalTab::DevCache {
                        self.disk.selected = 0;
                    }
                }
                DiskScanMsg::LargeFiles(found) => {
                    self.disk.large_files = found;
                    self.disk.large_scanned = true;
                    self.disk.large_scanning = false;
                    if self.disk.tab == DiskModalTab::LargeFiles {
                        self.disk.selected = 0;
                    }
                }
                DiskScanMsg::SystemFiles(found) => {
                    self.disk.sys_files = found;
                    self.disk.sys_scanned = true;
                    self.disk.sys_scanning = false;
                    if self.disk.tab == DiskModalTab::SystemFiles {
                        self.disk.selected = 0;
                    }
                }
                DiskScanMsg::SystemJunk(found) => {
                    if !self.disk.sys_junk_prechecked {
                        for it in &found {
                            if !it.is_trash && !it.is_snapshot {
                                self.disk.checked_paths.insert(it.path.clone());
                            }
                        }
                        self.disk.sys_junk_prechecked = true;
                    }
                    self.disk.sys_junk = found;
                    self.disk.sys_junk_scanned = true;
                    self.disk.sys_junk_scanning = false;
                    if self.disk.tab == DiskModalTab::SystemJunk {
                        self.disk.selected = 0;
                    }
                }
                DiskScanMsg::DirSizes(dir, sizes) => {
                    if dir == self.disk.browse_dir {
                        self.disk.sizing_busy = false;
                        let map: std::collections::HashMap<String, u64> =
                            sizes.into_iter().collect();
                        for it in &mut self.disk.browse_items {
                            if let Some(&sz) = map.get(&it.path) {
                                it.size_bytes = sz;
                                it.size_known = true;
                            }
                        }
                    }
                }
            }
            self.dirty = true;
        }
        while let Ok((wifi, devices, done)) = self.net_modal.rx.try_recv() {
            let has_wifi = wifi.is_some();
            if let Some(mut w) = wifi {
                if let Some(rssi) = w.signal_dbm {
                    if (-110..=-15).contains(&rssi) && self.history.latest_probe.wifi_rssi_dbm.is_none() {
                        self.history.wifi_rssi.push(rssi as i16);
                        self.history.latest_probe.wifi_rssi_dbm = Some(rssi);
                        self.history.latest_probe.wifi_noise_dbm = w.noise_dbm;
                        self.history.latest_probe.wifi_tx_mbps = w.tx_rate_mbps;
                    }
                }
                // Preserve cached SSID/MCS/IP fields if a fast poll missed them while still connected
                if w.connected {
                    if let Some(prev) = &self.net_modal.wifi {
                        if w.ssid.is_none() {
                            w.ssid = prev.ssid.clone();
                        }
                        if w.mcs_index.is_none() {
                            w.mcs_index = prev.mcs_index;
                        }
                        if w.gateway_ip.is_none() {
                            w.gateway_ip = prev.gateway_ip.clone();
                        }
                        if w.subnet_mask.is_none() {
                            w.subnet_mask = prev.subnet_mask.clone();
                        }
                        if w.dns_servers.is_empty() {
                            w.dns_servers = prev.dns_servers.clone();
                        }
                    }
                }
                self.net_modal.wifi = Some(w);
            }
            if done || !devices.is_empty() {
                if !devices.is_empty() || self.net_modal.devices.is_empty() {
                    self.net_modal.devices = devices;
                } else {
                    // Retain any non-ARP ICMP-only peers if a fast passive poll skipped active sweep
                    let existing_icmp: Vec<LanDevice> = self
                        .net_modal
                        .devices
                        .iter()
                        .filter(|d| d.mac == "-")
                        .cloned()
                        .collect();
                    if existing_icmp.is_empty() {
                        self.net_modal.devices = devices;
                    }
                }
            }
            // Phase 1 already resolved ARP devices cleanly; never stall the UI on Phase 2 fallback
            if has_wifi || done {
                self.net_modal.scanned = true;
            }
            if done {
                self.net_modal.scanning = false;
            }
            // Kick off immediate latency + RF probe as soon as gateway/DNS info lands!
            if !self.net_modal.probing && self.net_modal.last_net_probe.is_none() {
                self.net_modal.last_net_probe = Some(Instant::now());
                let gw = self.net_modal.wifi.as_ref().and_then(|w| w.gateway_ip.clone());
                let dns = self
                    .net_modal
                    .wifi
                    .as_ref()
                    .map(|w| w.dns_servers.clone())
                    .unwrap_or_default();
                start_net_probe(
                    &self.net_modal.probe_tx,
                    &mut self.net_modal.probing,
                    self.snapshot.net.local_ip.clone(),
                    self.snapshot.net.primary_iface.clone(),
                    gw,
                    dns,
                );
            }
            self.net_modal.selected_device = self
                .net_modal
                .selected_device
                .min(self.net_modal.devices.len().saturating_sub(1));
            self.dirty = true;
        }
        while let Ok((probe_sample, wan_target)) = self.net_modal.probe_rx.try_recv() {
            self.net_modal.probing = false;
            if let Some(ref mut w) = self.net_modal.wifi {
                if probe_sample.wifi_rssi_dbm.is_some() {
                    w.signal_dbm = probe_sample.wifi_rssi_dbm;
                }
                if probe_sample.wifi_noise_dbm.is_some() {
                    w.noise_dbm = probe_sample.wifi_noise_dbm;
                }
                if probe_sample.wifi_tx_mbps.is_some() {
                    w.tx_rate_mbps = probe_sample.wifi_tx_mbps;
                }
            }
            self.history.push_net_probe(probe_sample, Some(&wan_target));
            self.dirty = true;
        }
        while let Ok(bt_opt) = self.net_modal.bt_rx.try_recv() {
            if bt_opt.is_some() {
                self.net_modal.bluetooth = bt_opt;
            }
            self.net_modal.bt_scanned = true;
            self.net_modal.bt_scanning = false;
            let bt_len = self
                .net_modal
                .bluetooth
                .as_ref()
                .map(|b| b.devices.len())
                .unwrap_or(0);
            self.net_modal.selected_bt = self.net_modal.selected_bt.min(bt_len.saturating_sub(1));
            self.dirty = true;
        }
        while let Ok(io_snap) = self.net_modal.io_rx.try_recv() {
            self.net_modal.io_devices = Some(io_snap);
            self.net_modal.io_scanned = true;
            self.net_modal.io_scanning = false;
            let io_len = self
                .net_modal
                .io_devices
                .as_ref()
                .map(|b| b.devices.len())
                .unwrap_or(0);
            self.net_modal.selected_io = self.net_modal.selected_io.min(io_len.saturating_sub(1));
            self.dirty = true;
        }
        while let Ok(topo) = self.net_modal.topo_rx.try_recv() {
            let topo_len = topo.nodes.len();
            self.net_modal.topology = Some(topo);
            self.net_modal.topo_scanned = true;
            self.net_modal.topo_scanning = false;
            self.net_modal.selected_topo = self.net_modal.selected_topo.min(topo_len.saturating_sub(1));
            self.dirty = true;
        }
        let purge_outcome = self
            .ram
            .purge_rx
            .as_ref()
            .and_then(|rx| rx.try_recv().ok());
        if let Some(outcome) = purge_outcome {
            self.ram.purge_in_progress = false;
            self.ram.purge_rx = None;
            self.collector.update_in_place(&mut self.snapshot, self.modal == ActiveModal::RamFreeUp);
            let zh = self.lang.is_zh();
            if outcome.ok {
                let cache_freed = outcome
                    .cache_before_bytes
                    .saturating_sub(outcome.cache_after_bytes);
                let used_freed = outcome
                    .used_before_bytes
                    .saturating_sub(outcome.used_after_bytes);
                let freed = cache_freed.max(used_freed);
                self.session_freed_bytes = self.session_freed_bytes.saturating_add(freed);
                let (title, detail) = if zh {
                    let msg = if cache_freed >= 5 * 1024 * 1024 {
                        format!(
                            "已释放 Cache {}（{} → {}）· 内存 {} → {}",
                            format_gib(cache_freed),
                            format_gib(outcome.cache_before_bytes),
                            format_gib(outcome.cache_after_bytes),
                            format_gib(outcome.used_before_bytes),
                            format_gib(outcome.used_after_bytes),
                        )
                    } else if used_freed >= 5 * 1024 * 1024 {
                        format!(
                            "已释放 {} · Cache {} → {} · 内存 {} → {}",
                            format_gib(used_freed),
                            format_gib(outcome.cache_before_bytes),
                            format_gib(outcome.cache_after_bytes),
                            format_gib(outcome.used_before_bytes),
                            format_gib(outcome.used_after_bytes),
                        )
                    } else {
                        format!(
                            "系统缓存已很干净（Cache {} → {} · 内存 {} → {}）",
                            format_gib(outcome.cache_before_bytes),
                            format_gib(outcome.cache_after_bytes),
                            format_gib(outcome.used_before_bytes),
                            format_gib(outcome.used_after_bytes),
                        )
                    };
                    ("✓ 缓存释放完成".to_string(), msg)
                } else {
                    let msg = if cache_freed >= 5 * 1024 * 1024 {
                        format!(
                            "Freed {} cache ({} → {}) · RAM {} → {}",
                            format_gib(cache_freed),
                            format_gib(outcome.cache_before_bytes),
                            format_gib(outcome.cache_after_bytes),
                            format_gib(outcome.used_before_bytes),
                            format_gib(outcome.used_after_bytes),
                        )
                    } else if used_freed >= 5 * 1024 * 1024 {
                        format!(
                            "Reclaimed {} ({} → {} cache) · RAM {} → {}",
                            format_gib(used_freed),
                            format_gib(outcome.cache_before_bytes),
                            format_gib(outcome.cache_after_bytes),
                            format_gib(outcome.used_before_bytes),
                            format_gib(outcome.used_after_bytes),
                        )
                    } else {
                        format!(
                            "Cache already clean ({} → {} · RAM {} → {})",
                            format_gib(outcome.cache_before_bytes),
                            format_gib(outcome.cache_after_bytes),
                            format_gib(outcome.used_before_bytes),
                            format_gib(outcome.used_after_bytes),
                        )
                    };
                    ("✓ CACHE PURGED".to_string(), msg)
                };
                self.ram.banner = Some(FreeUpBanner {
                    title: title.clone(),
                    detail: detail.clone(),
                    kind: ToastKind::Success,
                });
                self.show_toast(format!("{} · {}", title, detail), ToastKind::Success);
            } else {
                let err = outcome.error.unwrap_or_else(|| "purge failed".to_string());
                let (title, detail) = if err == "Cancelled by user" {
                    if zh {
                        ("已取消清理缓存".to_string(), "未执行管理员授权，缓存未改动".to_string())
                    } else {
                        ("PURGE CANCELLED".to_string(), "Admin authorization cancelled; cache unchanged".to_string())
                    }
                } else if zh {
                    ("缓存释放失败".to_string(), err.clone())
                } else {
                    ("PURGE FAILED".to_string(), err.clone())
                };
                self.ram.banner = Some(FreeUpBanner {
                    title,
                    detail: detail.clone(),
                    kind: ToastKind::Warn,
                });
                self.show_toast(detail, ToastKind::Warn);
            }
            self.dirty = true;
        }
    }

    /// Recompute filtered/sorted lists and clamp table selections for the active modal.
    fn sync_modal_state(&mut self) {
        match self.modal {
            ActiveModal::RamFreeUp => {
                fill_visible_proc_indices(
                    &self.snapshot,
                    self.ram.filter_preset,
                    self.ram.sort_mode,
                    self.ram.sort_asc,
                    &self.ram.filter,
                    &mut self.ram.proc_indices,
                );
                if self.ram.group_mode {
                    build_process_groups(
                        &self.snapshot,
                        &self.ram.proc_indices,
                        self.ram.sort_mode,
                        self.ram.sort_asc,
                        &mut self.ram.proc_groups,
                    );
                } else {
                    self.ram.proc_groups.clear();
                }
                let vis_len = self.ram.visible_len();
                if vis_len == 0 {
                    self.ram.selected = 0;
                    self.ram.table_state.select(None);
                } else {
                    self.ram.selected = self.ram.selected.min(vis_len - 1);
                    self.ram.table_state.select(Some(self.ram.selected));
                }
                if !self.ram.checked_pids.is_empty() {
                    self.ram
                        .checked_pids
                        .retain(|pid| self.snapshot.top_processes.iter().any(|p| p.pid == *pid));
                }
            }
            ActiveModal::DiskDetail => {
                match self.disk.tab {
                    DiskModalTab::Storage => {
                        if let Some(kind) = self.disk.active_category {
                            if let Some(cat) = self.disk.categories.iter().find(|c| c.kind == kind)
                            {
                                fill_storage_item_indices(
                                    &cat.items,
                                    &self.disk.filter,
                                    self.disk.sort_mode,
                                    self.disk.sort_asc,
                                    &mut self.disk.category_indices,
                                );
                            } else {
                                self.disk.category_indices.clear();
                            }
                        } else {
                            self.disk.category_selected = self
                                .disk
                                .category_selected
                                .min(StorageCategoryKind::ALL.len().saturating_sub(1));
                        }
                    }
                    DiskModalTab::DevCache => fill_junk_indices(
                        &self.disk.dev_junk,
                        &self.disk.filter,
                        self.disk.sort_mode,
                        self.disk.sort_asc,
                        &mut self.disk.junk_indices,
                    ),
                    DiskModalTab::LargeFiles => fill_large_indices(
                        &self.disk.large_files,
                        &self.disk.filter,
                        self.disk.sort_mode,
                        self.disk.sort_asc,
                        &mut self.disk.large_indices,
                    ),
                    DiskModalTab::SystemFiles => fill_sys_indices(
                        &self.disk.sys_files,
                        &self.disk.filter,
                        self.disk.sort_mode,
                        self.disk.sort_asc,
                        &mut self.disk.sys_indices,
                    ),
                    DiskModalTab::SystemJunk => fill_sys_junk_indices(
                        &self.disk.sys_junk,
                        &self.disk.filter,
                        self.disk.sort_mode,
                        self.disk.sort_asc,
                        &mut self.disk.sys_junk_indices,
                    ),
                    DiskModalTab::Browser => fill_browse_indices(
                        &self.disk.browse_items,
                        &self.disk.filter,
                        self.disk.sort_mode,
                        self.disk.sort_asc,
                        &mut self.disk.browse_indices,
                    ),
                }
                let vis_len = self.disk.visible_len();
                if vis_len == 0 {
                    self.disk.selected = 0;
                    self.disk.table_state.select(None);
                } else {
                    self.disk.selected = self.disk.selected.min(vis_len - 1);
                    self.disk.table_state.select(Some(self.disk.selected));
                }
            }
            ActiveModal::NetDetail => {
                if self.snapshot.listening_ports.is_empty() {
                    self.selected_port = 0;
                    self.net_table_state.select(None);
                } else {
                    self.selected_port =
                        self.selected_port.min(self.snapshot.listening_ports.len() - 1);
                    self.net_table_state.select(Some(self.selected_port));
                }
                if self.net_modal.devices.is_empty() {
                    self.net_modal.selected_device = 0;
                    self.net_modal.device_table_state.select(None);
                } else {
                    self.net_modal.selected_device = self
                        .net_modal
                        .selected_device
                        .min(self.net_modal.devices.len() - 1);
                    self.net_modal
                        .device_table_state
                        .select(Some(self.net_modal.selected_device));
                }
                let bt_len = self
                    .net_modal
                    .bluetooth
                    .as_ref()
                    .map(|b| b.devices.len())
                    .unwrap_or(0);
                if bt_len == 0 {
                    self.net_modal.selected_bt = 0;
                    self.net_modal.bt_table_state.select(None);
                } else {
                    self.net_modal.selected_bt = self.net_modal.selected_bt.min(bt_len - 1);
                    self.net_modal
                        .bt_table_state
                        .select(Some(self.net_modal.selected_bt));
                }
                let io_len = self
                    .net_modal
                    .io_devices
                    .as_ref()
                    .map(|b| b.devices.len())
                    .unwrap_or(0);
                if io_len == 0 {
                    self.net_modal.selected_io = 0;
                    self.net_modal.io_table_state.select(None);
                } else {
                    self.net_modal.selected_io = self.net_modal.selected_io.min(io_len - 1);
                    self.net_modal
                        .io_table_state
                        .select(Some(self.net_modal.selected_io));
                }
                let topo_len = self
                    .net_modal
                    .topology
                    .as_ref()
                    .map(|t| t.nodes.len())
                    .unwrap_or(0);
                self.net_modal.selected_topo = if topo_len == 0 {
                    0
                } else {
                    self.net_modal.selected_topo.min(topo_len - 1)
                };
            }
            _ => {}
        }
    }

    fn render(&mut self, f: &mut Frame) {
        let active_alert = evaluate_alert(
            &self.snapshot,
            self.opts.alert_ram_gb,
            self.opts.alert_temp_c,
        );
        let theme = self.theme_kind.palette();
        let toast_ref = self.toast.as_ref().map(|(s, k, _)| (s.as_str(), *k));
        let alert_ref = active_alert.as_deref();
        self.hits.clear();

        let area = f.area();
        let periph = DashboardPeripherals {
            wifi: self.net_modal.wifi.as_ref(),
            lan_devices: &self.net_modal.devices,
            bluetooth: self.net_modal.bluetooth.as_ref(),
            io_devices: self.net_modal.io_devices.as_ref(),
            scanning_wifi: self.net_modal.scanning && !self.net_modal.scanned,
            scanning_bt: self.net_modal.bt_scanning && !self.net_modal.bt_scanned,
            scanning_io: self.net_modal.io_scanning && !self.net_modal.io_scanned,
        };
        render_dashboard(
            f,
            area,
            &self.snapshot,
            &self.history,
            &periph,
            &theme,
            self.lang,
            self.focus,
            self.tick_count,
            self.paused,
            self.compact,
            alert_ref,
            self.session_freed_bytes,
            toast_ref,
            &mut self.hits,
        );

        match self.modal {
            ActiveModal::None => {}
            ActiveModal::CpuDetail => {
                render_cpu_modal(
                    f,
                    area,
                    &self.snapshot,
                    &self.history,
                    self.cpu_scroll,
                    self.lang,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::GpuDetail => {
                render_gpu_modal(
                    f,
                    area,
                    &self.snapshot,
                    &self.history,
                    self.lang,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::RamFreeUp => {
                let ram_ctx = RamModalContext {
                    proc_indices: &self.ram.proc_indices,
                    groups: &self.ram.proc_groups,
                    group_mode: self.ram.group_mode,
                    preset: self.ram.filter_preset,
                    checked_pids: &self.ram.checked_pids,
                    sort_mode: self.ram.sort_mode,
                    sort_asc: self.ram.sort_asc,
                    filter: &self.ram.filter,
                    filtering: self.ram.filtering,
                    banner: self.ram.banner.as_ref(),
                    session_freed_bytes: self.session_freed_bytes,
                    inspect: self.ram.inspect_target.as_ref(),
                    confirm: self.ram.pending_confirm.as_ref(),
                    lang: self.lang,
                };
                render_ram_modal(
                    f,
                    area,
                    &self.snapshot,
                    &mut self.ram.table_state,
                    &ram_ctx,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::DiskDetail => {
                let disk_ctx = DiskModalContext {
                    tab: self.disk.tab,
                    categories: &self.disk.categories,
                    active_category: self.disk.active_category,
                    category_indices: &self.disk.category_indices,
                    storage_scanning: self.disk.storage_scanning,
                    category_selected: self.disk.category_selected,
                    junk: &self.disk.dev_junk,
                    junk_indices: &self.disk.junk_indices,
                    junk_scanning: self.disk.scanning,
                    large_files: &self.disk.large_files,
                    large_indices: &self.disk.large_indices,
                    large_scanning: self.disk.large_scanning,
                    large_min_bytes: self.disk.large_min_bytes,
                    large_root: &self.disk.large_root,
                    sys_files: &self.disk.sys_files,
                    sys_indices: &self.disk.sys_indices,
                    sys_scanning: self.disk.sys_scanning,
                    sys_junk: &self.disk.sys_junk,
                    sys_junk_indices: &self.disk.sys_junk_indices,
                    sys_junk_scanning: self.disk.sys_junk_scanning,
                    browse_dir: &self.disk.browse_dir,
                    browse_items: &self.disk.browse_items,
                    browse_indices: &self.disk.browse_indices,
                    browse_error: self.disk.browse_error.as_deref(),
                    sizing_busy: self.disk.sizing_busy,
                    show_hidden: self.disk.show_hidden,
                    sort_mode: self.disk.sort_mode,
                    sort_asc: self.disk.sort_asc,
                    checked_paths: &self.disk.checked_paths,
                    filter: &self.disk.filter,
                    filtering: self.disk.filtering,
                    rename_target: self.disk.rename_target.as_deref(),
                    rename_input: &self.disk.rename_input,
                    banner: self.disk.banner.as_ref(),
                    inspect: self.disk.inspect.as_ref(),
                    confirm: self.disk.pending_confirm.as_ref(),
                    lang: self.lang,
                };
                render_disk_modal(
                    f,
                    area,
                    &self.snapshot,
                    &mut self.disk.table_state,
                    &disk_ctx,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::NetDetail => {
                let net_ctx = NetModalContext {
                    tab: self.net_modal.tab,
                    history: &self.history,
                    chart_expanded: self.net_modal.chart_expanded,
                    wifi: self.net_modal.wifi.as_ref(),
                    devices: &self.net_modal.devices,
                    scanned: self.net_modal.scanned,
                    scanning: self.net_modal.scanning,
                    topology: self.net_modal.topology.as_ref(),
                    selected_topo: self.net_modal.selected_topo,
                    topo_scanning: self.net_modal.topo_scanning,
                    bluetooth: self.net_modal.bluetooth.as_ref(),
                    bt_scanning: self.net_modal.bt_scanning,
                    io_devices: self.net_modal.io_devices.as_ref(),
                    io_scanning: self.net_modal.io_scanning,
                    io_monitor: self.net_modal.io_monitor.as_ref().map(|m| &m.view),
                    lang: self.lang,
                    toast: toast_ref,
                };
                render_net_modal(
                    f,
                    area,
                    &self.snapshot,
                    &mut self.net_table_state,
                    &mut self.net_modal.device_table_state,
                    &mut self.net_modal.bt_table_state,
                    &mut self.net_modal.io_table_state,
                    &net_ctx,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::FanControl => {
                let fs_ref = self.fan.status.as_ref().map(|(s, k)| (s.as_str(), *k));
                let telem = self.fan.telemetry(&self.snapshot);
                render_fan_modal(
                    f,
                    area,
                    &self.snapshot,
                    &self.history,
                    self.tick_rate.as_millis() as u64,
                    self.fan.mode,
                    self.fan.boost_pct,
                    self.fan.confirm_boost.then_some(self.fan.boost_choice_pct),
                    fs_ref,
                    Some(&telem),
                    self.fan.show_details,
                    self.lang,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::SystemInfo => {
                render_system_modal(
                    f,
                    area,
                    &self.snapshot,
                    self.sys_scroll,
                    self.lang,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::HelpGuide => {
                render_help_modal(f, area, self.help_scroll, self.lang, &theme, &mut self.hits);
            }
        }
    }

    fn poll_and_handle_events(&mut self) -> io::Result<()> {
        let timeout = self
            .tick_rate
            .checked_sub(self.last_tick.elapsed())
            .unwrap_or_else(|| Duration::from_millis(50))
            .min(Duration::from_millis(200));

        let mut pending_action: Option<UiAction> = None;

        if event::poll(timeout)? {
            match event::read()? {
                Event::Resize(_, _) => {
                    self.dirty = true;
                }
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    self.dirty = true;
                    pending_action = self.handle_key_press(key.code, key.modifiers);
                }
                Event::Mouse(mouse) => {
                    pending_action = self.handle_mouse(mouse);
                }
                _ => {}
            }
        }

        if let Some(action) = pending_action {
            self.dispatch_action(action);
            self.dirty = true;
        }
        Ok(())
    }

    fn handle_key_press(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Option<UiAction> {
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
            self.should_quit = true;
            return None;
        }

        if self.ram.filtering && self.modal == ActiveModal::RamFreeUp {
            match code {
                KeyCode::Esc | KeyCode::Enter => self.ram.filtering = false,
                KeyCode::Backspace => {
                    self.ram.filter.pop();
                    self.ram.selected = 0;
                }
                KeyCode::Char(c) => {
                    self.ram.filter.push(c);
                    self.ram.selected = 0;
                }
                _ => {}
            }
            return None;
        }

        if self.disk.filtering && self.modal == ActiveModal::DiskDetail {
            match code {
                KeyCode::Esc | KeyCode::Enter => self.disk.filtering = false,
                KeyCode::Backspace => {
                    self.disk.filter.pop();
                    self.disk.selected = 0;
                }
                KeyCode::Char(c) => {
                    self.disk.filter.push(c);
                    self.disk.selected = 0;
                }
                _ => {}
            }
            return None;
        }

        if self.disk.rename_target.is_some() && self.modal == ActiveModal::DiskDetail {
            match code {
                KeyCode::Esc => {
                    self.disk.rename_target = None;
                    self.disk.rename_input.clear();
                }
                KeyCode::Enter => {
                    self.commit_disk_rename();
                }
                KeyCode::Backspace => {
                    self.disk.rename_input.pop();
                }
                KeyCode::Char(c) => {
                    self.disk.rename_input.push(c);
                }
                _ => {}
            }
            return None;
        }

        if self.ram.pending_confirm.is_some() {
            return match code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    Some(UiAction::ConfirmOk)
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Char('q') => {
                    Some(UiAction::ConfirmCancel)
                }
                _ => None,
            };
        }

        if self.disk.pending_confirm.is_some() {
            return match code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    Some(UiAction::DiskConfirmOk)
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Char('q') => {
                    Some(UiAction::DiskConfirmCancel)
                }
                _ => None,
            };
        }

        match self.modal {
            ActiveModal::None => self.key_on_dashboard(code),
            ActiveModal::CpuDetail => self.key_on_cpu_modal(code),
            ActiveModal::GpuDetail => match code {
                KeyCode::Esc | KeyCode::Char('q') => Some(UiAction::CloseModal),
                KeyCode::Char('c') => Some(UiAction::OpenCpu),
                KeyCode::Char('f') => Some(UiAction::OpenRam),
                _ => None,
            },
            ActiveModal::SystemInfo => self.key_on_system_modal(code),
            ActiveModal::HelpGuide => self.key_on_help_modal(code),
            ActiveModal::RamFreeUp => self.key_on_ram_modal(code),
            ActiveModal::DiskDetail => self.key_on_disk_modal(code),
            ActiveModal::NetDetail => self.key_on_net_modal(code),
            ActiveModal::FanControl => {
                if self.fan.confirm_boost {
                    return match code {
                        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('n') | KeyCode::Char('N') => {
                            Some(UiAction::FanBoostCancel)
                        }
                        KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
                            Some(UiAction::FanBoostConfirm)
                        }
                        KeyCode::Char('1') => Some(UiAction::FanBoostPick(70)),
                        KeyCode::Char('2') => Some(UiAction::FanBoostPick(80)),
                        KeyCode::Char('3') => Some(UiAction::FanBoostPick(90)),
                        KeyCode::Char('4') => Some(UiAction::FanBoostPick(100)),
                        KeyCode::Left | KeyCode::Char('h') | KeyCode::Down | KeyCode::Char('-') => {
                            let next = match self.fan.boost_choice_pct {
                                100 => 90,
                                90 => 80,
                                _ => 70,
                            };
                            Some(UiAction::FanBoostPick(next))
                        }
                        KeyCode::Right | KeyCode::Char('l') | KeyCode::Up | KeyCode::Char('+') | KeyCode::Char('=') => {
                            let next = match self.fan.boost_choice_pct {
                                70 => 80,
                                80 => 90,
                                _ => 100,
                            };
                            Some(UiAction::FanBoostPick(next))
                        }
                        _ => None,
                    };
                }
                match code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('v') => {
                        Some(UiAction::CloseModal)
                    }
                    KeyCode::Char('1') | KeyCode::Char('a') => Some(UiAction::FanSetAuto),
                    KeyCode::Char('2') | KeyCode::Char('c') => Some(UiAction::FanSetGame),
                    KeyCode::Char('3') | KeyCode::Char('b') => Some(UiAction::FanSetBoost),
                    KeyCode::Char('4') | KeyCode::Char('m') => Some(UiAction::FanSetManual),
                    KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Right | KeyCode::Up => {
                        Some(UiAction::FanStepUp)
                    }
                    KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Left | KeyCode::Down => {
                        Some(UiAction::FanStepDown)
                    }
                    KeyCode::Char('d') | KeyCode::Char('D') => Some(UiAction::FanToggleDetails),
                    _ => None,
                }
            }
        }
    }

    fn key_on_dashboard(&mut self, code: KeyCode) -> Option<UiAction> {
        match code {
            KeyCode::Char('q') => Some(UiAction::Quit),
            KeyCode::Char('p') => Some(UiAction::TogglePause),
            KeyCode::Char('m') => Some(UiAction::ToggleCompact),
            KeyCode::Char('t') => Some(UiAction::CycleTheme),
            KeyCode::Char('l') => Some(UiAction::ToggleLang),
            KeyCode::Tab | KeyCode::Down | KeyCode::Right | KeyCode::Char('j') => {
                self.focus = self.focus.next();
                None
            }
            KeyCode::BackTab | KeyCode::Up | KeyCode::Left | KeyCode::Char('k') => {
                self.focus = self.focus.prev();
                None
            }
            KeyCode::Enter => match self.focus {
                FocusCard::Cpu => Some(UiAction::OpenCpu),
                FocusCard::Fan => Some(UiAction::OpenFan),
                FocusCard::Gpu => Some(UiAction::OpenGpu),
                FocusCard::Ram => Some(UiAction::OpenRam),
                FocusCard::Disk => Some(UiAction::OpenDisk),
                FocusCard::Net => Some(UiAction::OpenNet),
                FocusCard::Wifi => Some(UiAction::OpenWifi),
                FocusCard::Bluetooth => Some(UiAction::OpenBluetooth),
                FocusCard::Io => Some(UiAction::OpenIo),
                FocusCard::None => None,
            },
            KeyCode::Char('c') | KeyCode::Char('1') => Some(UiAction::OpenCpu),
            KeyCode::Char('g') | KeyCode::Char('2') => Some(UiAction::OpenGpu),
            KeyCode::Char('f') | KeyCode::Char('3') => Some(UiAction::OpenRam),
            KeyCode::Char('d') | KeyCode::Char('4') => Some(UiAction::OpenDisk),
            KeyCode::Char('n') | KeyCode::Char('5') => Some(UiAction::OpenNet),
            KeyCode::Char('w') => Some(UiAction::OpenTopology),
            KeyCode::Char('b') => Some(UiAction::OpenBluetooth),
            KeyCode::Char('i') => Some(UiAction::OpenIo),
            KeyCode::Char('v') => Some(UiAction::OpenFan),
            KeyCode::Char('o') | KeyCode::Char('7') => Some(UiAction::OpenSystem),
            KeyCode::Char('?') | KeyCode::Char('h') | KeyCode::Char('6') => {
                Some(UiAction::OpenHelp)
            }
            _ => None,
        }
    }

    fn key_on_cpu_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        match code {
            KeyCode::Esc | KeyCode::Char('q') => Some(UiAction::CloseModal),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                self.cpu_scroll = self.cpu_scroll.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let max_s = self.snapshot.cpu.per_core_pct.len().saturating_sub(1) as u16;
                self.cpu_scroll = (self.cpu_scroll + 1).min(max_s);
                None
            }
            KeyCode::Char('g') => Some(UiAction::OpenGpu),
            KeyCode::Char('f') => Some(UiAction::OpenRam),
            _ => None,
        }
    }

    fn key_on_system_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        match code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('o') => Some(UiAction::CloseModal),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                self.sys_scroll = self.sys_scroll.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.sys_scroll = (self.sys_scroll + 1).min(30);
                None
            }
            KeyCode::PageUp => {
                self.sys_scroll = self.sys_scroll.saturating_sub(6);
                None
            }
            KeyCode::PageDown => {
                self.sys_scroll = (self.sys_scroll + 6).min(30);
                None
            }
            KeyCode::Char('c') => Some(UiAction::OpenCpu),
            KeyCode::Char('g') => Some(UiAction::OpenGpu),
            KeyCode::Char('f') => Some(UiAction::OpenRam),
            KeyCode::Char('d') => Some(UiAction::OpenDisk),
            KeyCode::Char('n') => Some(UiAction::OpenNet),
            KeyCode::Char('l') => Some(UiAction::ToggleLang),
            _ => None,
        }
    }

    fn key_on_help_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        match code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => Some(UiAction::CloseModal),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                self.help_scroll = self.help_scroll.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.help_scroll = (self.help_scroll + 1).min(40);
                None
            }
            KeyCode::PageUp => {
                self.help_scroll = self.help_scroll.saturating_sub(6);
                None
            }
            KeyCode::PageDown => {
                self.help_scroll = (self.help_scroll + 6).min(40);
                None
            }
            KeyCode::Char('c') => Some(UiAction::OpenCpu),
            KeyCode::Char('g') => Some(UiAction::OpenGpu),
            KeyCode::Char('f') => Some(UiAction::OpenRam),
            KeyCode::Char('d') => Some(UiAction::OpenDisk),
            KeyCode::Char('n') => Some(UiAction::OpenNet),
            KeyCode::Char('l') => Some(UiAction::ToggleLang),
            _ => None,
        }
    }

    fn key_on_ram_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        if self.ram.inspect_target.is_some() {
            return match code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter | KeyCode::Char('i') => {
                    Some(UiAction::RamCloseInspect)
                }
                KeyCode::Char('k') => Some(UiAction::RamTerm),
                KeyCode::Char('K') => Some(UiAction::RamKill),
                KeyCode::Char('z') => Some(UiAction::RamFreeze),
                KeyCode::Char('r') => Some(UiAction::RamResume),
                KeyCode::Char('c') => Some(UiAction::RamPurgeCache),
                _ => None,
            };
        }

        let vis_len = self.ram.visible_len();
        match code {
            KeyCode::Esc | KeyCode::Char('q') => Some(UiAction::CloseModal),
            KeyCode::Up | KeyCode::Char('w') => {
                self.ram.selected = self.ram.selected.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if vis_len > 0 {
                    self.ram.selected = (self.ram.selected + 1).min(vis_len - 1);
                }
                None
            }
            KeyCode::PageUp => {
                self.ram.selected = self.ram.selected.saturating_sub(8);
                None
            }
            KeyCode::PageDown => {
                if vis_len > 0 {
                    self.ram.selected = (self.ram.selected + 8).min(vis_len - 1);
                }
                None
            }
            KeyCode::Home => {
                self.ram.selected = 0;
                None
            }
            KeyCode::End => {
                if vis_len > 0 {
                    self.ram.selected = vis_len - 1;
                }
                None
            }
            KeyCode::Tab => Some(UiAction::RamSetPreset(self.ram.filter_preset.next())),
            KeyCode::BackTab => Some(UiAction::RamSetPreset(self.ram.filter_preset.prev())),
            KeyCode::Char('1') => Some(UiAction::RamSetPreset(ProcFilterPreset::All)),
            KeyCode::Char('2') => Some(UiAction::RamSetPreset(ProcFilterPreset::Dev)),
            KeyCode::Char('3') => Some(UiAction::RamSetPreset(ProcFilterPreset::Ai)),
            KeyCode::Char('4') => Some(UiAction::RamSetPreset(ProcFilterPreset::Vm)),
            KeyCode::Char('5') => Some(UiAction::RamSetPreset(ProcFilterPreset::Orphan)),
            KeyCode::Char('6') => Some(UiAction::RamSetPreset(ProcFilterPreset::Frozen)),
            KeyCode::Char('7') => Some(UiAction::RamSetPreset(ProcFilterPreset::Ports)),
            KeyCode::Char(' ') => Some(UiAction::RamToggleCheck),
            KeyCode::Char('a') => Some(UiAction::RamSelectAllVisible),
            KeyCode::Char('g') => Some(UiAction::RamToggleGroup),
            KeyCode::Enter | KeyCode::Char('i') => Some(UiAction::RamInspect),
            KeyCode::Char('s') => Some(UiAction::RamToggleSort),
            KeyCode::Char('/') => Some(UiAction::RamStartFilter),
            KeyCode::Char('k') => Some(UiAction::RamTerm),
            KeyCode::Char('K') => Some(UiAction::RamKill),
            KeyCode::Char('z') => Some(UiAction::RamFreeze),
            KeyCode::Char('r') => Some(UiAction::RamResume),
            KeyCode::Char('R') => Some(UiAction::RamResumeAll),
            KeyCode::Char('c') => Some(UiAction::RamPurgeCache),
            _ => None,
        }
    }

    fn key_on_disk_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        if self.disk.inspect.is_some() {
            return match code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter | KeyCode::Char('i') => {
                    Some(UiAction::DiskCloseInspect)
                }
                KeyCode::Char('b') => Some(UiAction::DiskBrowseSelected),
                KeyCode::Char('o') => Some(UiAction::DiskRevealFinder),
                KeyCode::Char('x') => Some(UiAction::DiskRequestTrash),
                KeyCode::Char('X') | KeyCode::Delete => Some(UiAction::DiskRequestDelete),
                _ => None,
            };
        }
        let vis_len = self.disk.visible_len();
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                if self.disk.tab == DiskModalTab::Storage && self.disk.active_category.is_some() {
                    Some(UiAction::DiskCloseCategory)
                } else {
                    Some(UiAction::CloseModal)
                }
            }
            KeyCode::Tab => Some(UiAction::DiskSetTab(self.disk.tab.next())),
            KeyCode::BackTab => Some(UiAction::DiskSetTab(self.disk.tab.prev())),
            KeyCode::Char('1') => Some(UiAction::DiskSetTab(DiskModalTab::Storage)),
            KeyCode::Char('2') => Some(UiAction::DiskSetTab(DiskModalTab::DevCache)),
            KeyCode::Char('3') => Some(UiAction::DiskSetTab(DiskModalTab::LargeFiles)),
            KeyCode::Char('4') => Some(UiAction::DiskSetTab(DiskModalTab::SystemFiles)),
            KeyCode::Char('5') => Some(UiAction::DiskSetTab(DiskModalTab::Browser)),
            KeyCode::Char('6') => Some(UiAction::DiskSetTab(DiskModalTab::SystemJunk)),
            KeyCode::Char('C') => Some(UiAction::DiskRequestCleanJunk),
            KeyCode::Char('l') if self.disk.tab == DiskModalTab::Storage && self.disk.active_category.is_none() => {
                Some(UiAction::DiskSetTab(DiskModalTab::LargeFiles))
            }
            KeyCode::Char('E') => Some(UiAction::DiskEmptyTrash),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                if self.disk.tab == DiskModalTab::Storage && self.disk.active_category.is_none() {
                    self.disk.category_selected = self.disk.category_selected.saturating_sub(1);
                } else {
                    self.disk.selected = self.disk.selected.saturating_sub(1);
                }
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.disk.tab == DiskModalTab::Storage && self.disk.active_category.is_none() {
                    self.disk.category_selected =
                        (self.disk.category_selected + 1).min(StorageCategoryKind::ALL.len() - 1);
                } else if vis_len > 0 {
                    self.disk.selected = (self.disk.selected + 1).min(vis_len - 1);
                }
                None
            }
            KeyCode::PageUp => {
                self.disk.selected = self.disk.selected.saturating_sub(10);
                None
            }
            KeyCode::PageDown => {
                if vis_len > 0 {
                    self.disk.selected = (self.disk.selected + 10).min(vis_len - 1);
                }
                None
            }
            KeyCode::Home => {
                self.disk.selected = 0;
                None
            }
            KeyCode::End => {
                if vis_len > 0 {
                    self.disk.selected = vis_len - 1;
                }
                None
            }
            KeyCode::Char(' ') => Some(UiAction::DiskToggleCheck),
            KeyCode::Char('a') => Some(UiAction::DiskSelectAll),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') | KeyCode::Char('i') => {
                Some(UiAction::DiskOpenOrInspect)
            }
            KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                if self.disk.tab == DiskModalTab::Storage && self.disk.active_category.is_some() {
                    Some(UiAction::DiskCloseCategory)
                } else if self.disk.tab == DiskModalTab::Browser {
                    Some(UiAction::DiskParentDir)
                } else {
                    None
                }
            }
            KeyCode::Char('b') => Some(UiAction::DiskBrowseSelected),
            KeyCode::Char('s') => Some(UiAction::DiskCycleSort),
            KeyCode::Char('t') => Some(UiAction::DiskCycleMinSize),
            KeyCode::Char('.') => Some(UiAction::DiskToggleHidden),
            KeyCode::Char('/') => Some(UiAction::DiskStartFilter),
            KeyCode::Char('e') => Some(UiAction::DiskStartRename),
            KeyCode::Char('c') => {
                if self.disk.tab == DiskModalTab::Browser {
                    Some(UiAction::DiskCalcSizes)
                } else {
                    Some(UiAction::DiskRequestCleanJunk)
                }
            }
            KeyCode::Char('o') => Some(UiAction::DiskRevealFinder),
            KeyCode::Char('x') => Some(UiAction::DiskRequestTrash),
            KeyCode::Char('X') | KeyCode::Delete => Some(UiAction::DiskRequestDelete),
            KeyCode::Char('r') => Some(UiAction::DiskRescan),
            _ => None,
        }
    }

    fn key_on_net_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        let bt_len = self
            .net_modal
            .bluetooth
            .as_ref()
            .map(|b| b.devices.len())
            .unwrap_or(0);
        let io_len = self
            .net_modal
            .io_devices
            .as_ref()
            .map(|b| b.devices.len())
            .unwrap_or(0);
        let topo_len = self
            .net_modal
            .topology
            .as_ref()
            .map(|t| t.nodes.len())
            .unwrap_or(0);
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                if self.net_modal.tab == NetModalTab::IoDevices
                    && self.net_modal.io_monitor.is_some()
                {
                    Some(UiAction::IoCloseMonitor)
                } else {
                    Some(UiAction::CloseModal)
                }
            }
            KeyCode::Enter | KeyCode::Char(' ')
                if self.net_modal.tab == NetModalTab::IoDevices
                    && self.net_modal.io_monitor.is_none() =>
            {
                Some(UiAction::IoOpenMonitor)
            }
            KeyCode::Char('z')
                if self.net_modal.tab == NetModalTab::IoDevices
                    && self.net_modal.io_monitor.is_some() =>
            {
                Some(UiAction::IoResetPeak)
            }
            KeyCode::Char('p')
                if self.net_modal.tab == NetModalTab::IoDevices
                    && self.net_modal.io_monitor.is_some() =>
            {
                Some(UiAction::IoToggleLayout)
            }
            KeyCode::Up | KeyCode::Left | KeyCode::Char('w') => {
                match self.net_modal.tab {
                    NetModalTab::WifiDevices => {
                        self.net_modal.selected_device =
                            self.net_modal.selected_device.saturating_sub(1);
                    }
                    NetModalTab::Topology => {
                        self.net_modal.selected_topo =
                            self.net_modal.selected_topo.saturating_sub(1);
                    }
                    NetModalTab::Ports => {
                        self.selected_port = self.selected_port.saturating_sub(1);
                    }
                    NetModalTab::Bluetooth => {
                        self.net_modal.selected_bt =
                            self.net_modal.selected_bt.saturating_sub(1);
                    }
                    NetModalTab::IoDevices => {
                        self.net_modal.selected_io =
                            self.net_modal.selected_io.saturating_sub(1);
                    }
                }
                None
            }
            KeyCode::Down | KeyCode::Right | KeyCode::Char('j') => {
                match self.net_modal.tab {
                    NetModalTab::WifiDevices => {
                        if !self.net_modal.devices.is_empty() {
                            self.net_modal.selected_device = (self.net_modal.selected_device + 1)
                                .min(self.net_modal.devices.len() - 1);
                        }
                    }
                    NetModalTab::Topology => {
                        if topo_len > 0 {
                            self.net_modal.selected_topo =
                                (self.net_modal.selected_topo + 1).min(topo_len - 1);
                        }
                    }
                    NetModalTab::Ports => {
                        if !self.snapshot.listening_ports.is_empty() {
                            self.selected_port =
                                (self.selected_port + 1).min(self.snapshot.listening_ports.len() - 1);
                        }
                    }
                    NetModalTab::Bluetooth => {
                        if bt_len > 0 {
                            self.net_modal.selected_bt =
                                (self.net_modal.selected_bt + 1).min(bt_len - 1);
                        }
                    }
                    NetModalTab::IoDevices => {
                        if io_len > 0 {
                            self.net_modal.selected_io =
                                (self.net_modal.selected_io + 1).min(io_len - 1);
                        }
                    }
                }
                None
            }
            KeyCode::Char('r') => Some(UiAction::NetRefresh),
            KeyCode::Char('m')
                if matches!(
                    self.net_modal.tab,
                    NetModalTab::WifiDevices | NetModalTab::Ports
                ) =>
            {
                Some(UiAction::OpenTopology)
            }
            KeyCode::Char('p') if self.net_modal.tab == NetModalTab::Topology => {
                Some(UiAction::OpenNet)
            }
            KeyCode::Char('g') | KeyCode::Tab
                if matches!(
                    self.net_modal.tab,
                    NetModalTab::WifiDevices | NetModalTab::Topology | NetModalTab::Ports
                ) =>
            {
                Some(UiAction::NetToggleView)
            }
            KeyCode::Char('z')
                if matches!(self.net_modal.tab, NetModalTab::WifiDevices | NetModalTab::Ports) =>
            {
                Some(UiAction::NetToggleChartZoom)
            }
            KeyCode::Char('k') => match self.net_modal.tab {
                NetModalTab::Ports => Some(UiAction::NetTermPort),
                NetModalTab::WifiDevices => {
                    self.net_modal.selected_device =
                        self.net_modal.selected_device.saturating_sub(1);
                    None
                }
                NetModalTab::Topology => {
                    self.net_modal.selected_topo =
                        self.net_modal.selected_topo.saturating_sub(1);
                    None
                }
                NetModalTab::Bluetooth => {
                    self.net_modal.selected_bt = self.net_modal.selected_bt.saturating_sub(1);
                    None
                }
                NetModalTab::IoDevices => {
                    self.net_modal.selected_io = self.net_modal.selected_io.saturating_sub(1);
                    None
                }
            },
            _ => None,
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) -> Option<UiAction> {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(act) = self.hits.hit_test(mouse.column, mouse.row) {
                    self.dirty = true;
                    return Some(act);
                }
            }
            MouseEventKind::ScrollUp => match self.modal {
                ActiveModal::CpuDetail => {
                    self.cpu_scroll = self.cpu_scroll.saturating_sub(2);
                    self.dirty = true;
                }
                ActiveModal::SystemInfo => {
                    self.sys_scroll = self.sys_scroll.saturating_sub(2);
                    self.dirty = true;
                }
                ActiveModal::HelpGuide => {
                    self.help_scroll = self.help_scroll.saturating_sub(2);
                    self.dirty = true;
                }
                ActiveModal::RamFreeUp => {
                    self.ram.selected = self.ram.selected.saturating_sub(2);
                    self.dirty = true;
                }
                ActiveModal::DiskDetail => {
                    self.disk.selected = self.disk.selected.saturating_sub(2);
                    self.dirty = true;
                }
                ActiveModal::NetDetail => {
                    match self.net_modal.tab {
                        NetModalTab::WifiDevices => {
                            self.net_modal.selected_device =
                                self.net_modal.selected_device.saturating_sub(2);
                        }
                        NetModalTab::Topology => {
                            self.net_modal.selected_topo =
                                self.net_modal.selected_topo.saturating_sub(1);
                        }
                        NetModalTab::Ports => {
                            self.selected_port = self.selected_port.saturating_sub(2);
                        }
                        NetModalTab::Bluetooth => {
                            self.net_modal.selected_bt =
                                self.net_modal.selected_bt.saturating_sub(2);
                        }
                        NetModalTab::IoDevices => {
                            self.net_modal.selected_io =
                                self.net_modal.selected_io.saturating_sub(2);
                        }
                    }
                    self.dirty = true;
                }
                _ => {}
            },
            MouseEventKind::ScrollDown => match self.modal {
                ActiveModal::CpuDetail => {
                    let max_s = self.snapshot.cpu.per_core_pct.len().saturating_sub(1) as u16;
                    self.cpu_scroll = (self.cpu_scroll + 2).min(max_s);
                    self.dirty = true;
                }
                ActiveModal::SystemInfo => {
                    self.sys_scroll = (self.sys_scroll + 2).min(30);
                    self.dirty = true;
                }
                ActiveModal::HelpGuide => {
                    self.help_scroll = (self.help_scroll + 2).min(40);
                    self.dirty = true;
                }
                ActiveModal::RamFreeUp if self.ram.inspect_target.is_none() => {
                    let vis_len = self.ram.visible_len();
                    if vis_len > 0 {
                        self.ram.selected = (self.ram.selected + 2).min(vis_len - 1);
                        self.dirty = true;
                    }
                }
                ActiveModal::DiskDetail if self.disk.inspect.is_none() => {
                    let vis_len = self.disk.visible_len();
                    if vis_len > 0 {
                        self.disk.selected = (self.disk.selected + 2).min(vis_len - 1);
                        self.dirty = true;
                    }
                }
                ActiveModal::NetDetail => {
                    match self.net_modal.tab {
                        NetModalTab::WifiDevices => {
                            if !self.net_modal.devices.is_empty() {
                                self.net_modal.selected_device =
                                    (self.net_modal.selected_device + 2)
                                        .min(self.net_modal.devices.len() - 1);
                                self.dirty = true;
                            }
                        }
                        NetModalTab::Topology => {
                            let topo_len = self
                                .net_modal
                                .topology
                                .as_ref()
                                .map(|t| t.nodes.len())
                                .unwrap_or(0);
                            if topo_len > 0 {
                                self.net_modal.selected_topo =
                                    (self.net_modal.selected_topo + 1).min(topo_len - 1);
                                self.dirty = true;
                            }
                        }
                        NetModalTab::Ports => {
                            if !self.snapshot.listening_ports.is_empty() {
                                self.selected_port = (self.selected_port + 2)
                                    .min(self.snapshot.listening_ports.len() - 1);
                                self.dirty = true;
                            }
                        }
                        NetModalTab::Bluetooth => {
                            let bt_len = self
                                .net_modal
                                .bluetooth
                                .as_ref()
                                .map(|b| b.devices.len())
                                .unwrap_or(0);
                            if bt_len > 0 {
                                self.net_modal.selected_bt =
                                    (self.net_modal.selected_bt + 2).min(bt_len - 1);
                                self.dirty = true;
                            }
                        }
                        NetModalTab::IoDevices => {
                            let io_len = self
                                .net_modal
                                .io_devices
                                .as_ref()
                                .map(|b| b.devices.len())
                                .unwrap_or(0);
                            if io_len > 0 {
                                self.net_modal.selected_io =
                                    (self.net_modal.selected_io + 2).min(io_len - 1);
                                self.dirty = true;
                            }
                        }
                    }
                }
                _ => {}
            },
            // Ignore MouseEventKind::Moved so idle cursor movement causes zero redraws
            _ => {}
        }
        None
    }

    /// Unified Action Dispatcher — identical behavior for mouse clicks and keyboard shortcuts.
    fn dispatch_action(&mut self, action: UiAction) {
        match action {
            UiAction::Quit => self.should_quit = true,
            UiAction::CloseModal => self.close_modal(),
            UiAction::ConfirmCancel => self.ram.pending_confirm = None,
            UiAction::ConfirmOk => self.confirm_ram_signal(),
            UiAction::ToggleLang => {
                self.lang = self.lang.toggle();
                let mut cfg = AppConfig::load();
                cfg.lang = self.lang;
                let _ = cfg.save();
                self.show_toast(
                    if self.lang.is_zh() {
                        "已切换为通俗中文界面（已保存配置）"
                    } else {
                        "Switched to English UI (saved)"
                    },
                    ToastKind::Info,
                );
            }
            UiAction::OpenCpu => {
                self.cpu_scroll = 0;
                self.modal = ActiveModal::CpuDetail;
            }
            UiAction::OpenGpu => self.modal = ActiveModal::GpuDetail,
            UiAction::OpenRam => {
                self.collector.update_in_place(&mut self.snapshot, true);
                self.ram.banner = None;
                self.ram.inspect_target = None;
                self.modal = ActiveModal::RamFreeUp;
                self.ram.selected = 0;
            }
            UiAction::OpenDisk => {
                self.modal = ActiveModal::DiskDetail;
                self.disk.banner = None;
                self.disk.inspect = None;
                self.disk.pending_confirm = None;
                self.ensure_active_disk_tab_loaded(false);
            }
            UiAction::OpenNet => {
                self.collector.update_in_place(&mut self.snapshot, true);
                self.modal = ActiveModal::NetDetail;
                self.net_modal.tab = NetModalTab::Ports;
                self.selected_port = 0;
            }
            UiAction::OpenWifi => {
                self.modal = ActiveModal::NetDetail;
                self.net_modal.tab = NetModalTab::WifiDevices;
                let stale = self
                    .net_modal
                    .last_wifi_poll
                    .map(|t| t.elapsed() >= Duration::from_secs(10))
                    .unwrap_or(true);
                let sweep_stale = self
                    .net_modal
                    .last_sweep_poll
                    .map(|t| t.elapsed() >= Duration::from_secs(45))
                    .unwrap_or(true);
                if !self.net_modal.scanning && (!self.net_modal.scanned || stale || sweep_stale) {
                    self.net_modal.last_wifi_poll = Some(Instant::now());
                    if sweep_stale {
                        self.net_modal.last_sweep_poll = Some(Instant::now());
                    }
                    let cached_ssid = self.net_modal.wifi.as_ref().and_then(|w| w.ssid.clone());
                    let cached_mcs = self.net_modal.wifi.as_ref().and_then(|w| w.mcs_index);
                    start_wifi_scan(
                        &self.net_modal.tx,
                        &mut self.net_modal.scanning,
                        self.snapshot.net.local_ip.clone(),
                        self.snapshot.net.primary_iface.clone(),
                        cached_ssid,
                        cached_mcs,
                        sweep_stale,
                    );
                }
            }
            UiAction::OpenTopology => {
                self.modal = ActiveModal::NetDetail;
                self.net_modal.tab = NetModalTab::Topology;
                if !self.net_modal.topo_scanned && !self.net_modal.topo_scanning {
                    start_topology_scan(
                        &self.net_modal.topo_tx,
                        &mut self.net_modal.topo_scanning,
                        self.snapshot.net.local_ip.clone(),
                        self.snapshot.net.primary_iface.clone(),
                    );
                }
            }
            UiAction::OpenBluetooth => {
                self.modal = ActiveModal::NetDetail;
                self.net_modal.tab = NetModalTab::Bluetooth;
                if !self.net_modal.bt_scanned && !self.net_modal.bt_scanning {
                    start_bluetooth_scan(&self.net_modal.bt_tx, &mut self.net_modal.bt_scanning);
                }
            }
            UiAction::OpenIo => {
                self.modal = ActiveModal::NetDetail;
                self.net_modal.tab = NetModalTab::IoDevices;
                if !self.net_modal.io_scanned && !self.net_modal.io_scanning {
                    start_io_scan(&self.net_modal.io_tx, &mut self.net_modal.io_scanning);
                }
            }
            UiAction::OpenFan => {
                self.fan.status = None;
                if !matches!(self.fan.mode, FanControlMode::Manual(_)) {
                    self.fan.manual_pct = self.current_fan_pct();
                }
                self.modal = ActiveModal::FanControl;
            }
            UiAction::FanSetAuto => self.set_fan_mode(FanControlMode::Auto),
            UiAction::FanSetGame => self.set_fan_mode(FanControlMode::Game),
            UiAction::FanSetBoost => {
                self.fan.confirm_boost = true;
                self.fan.boost_choice_pct = 70;
            }
            UiAction::FanBoostPick(pct) => {
                self.fan.boost_choice_pct = pct;
            }
            UiAction::FanBoostConfirm => {
                self.fan.confirm_boost = false;
                self.fan.boost_pct = self.fan.boost_choice_pct;
                self.set_fan_mode(FanControlMode::Boost);
            }
            UiAction::FanBoostCancel => {
                self.fan.confirm_boost = false;
            }
            UiAction::FanSetManual => {
                if !matches!(self.fan.mode, FanControlMode::Manual(_)) {
                    self.fan.manual_pct = self.current_fan_pct();
                }
                self.set_fan_mode(FanControlMode::Manual(self.fan.manual_pct));
            }
            UiAction::FanStepUp => {
                if !matches!(self.fan.mode, FanControlMode::Manual(_)) {
                    self.fan.manual_pct = self.current_fan_pct();
                }
                self.fan.manual_pct = self.fan.manual_pct.saturating_add(10).min(100);
                self.set_fan_mode(FanControlMode::Manual(self.fan.manual_pct));
            }
            UiAction::FanStepDown => {
                if !matches!(self.fan.mode, FanControlMode::Manual(_)) {
                    self.fan.manual_pct = self.current_fan_pct();
                }
                self.fan.manual_pct = self.fan.manual_pct.saturating_sub(10).max(20);
                self.set_fan_mode(FanControlMode::Manual(self.fan.manual_pct));
            }
            UiAction::FanToggleDetails => {
                self.fan.show_details = !self.fan.show_details;
            }
            UiAction::OpenSystem => {
                self.sys_scroll = 0;
                self.modal = ActiveModal::SystemInfo;
            }
            UiAction::OpenHelp => {
                self.help_scroll = 0;
                self.modal = ActiveModal::HelpGuide;
            }
            UiAction::CycleTheme => {
                self.theme_kind = self.theme_kind.next();
                let mut cfg = AppConfig::load();
                cfg.theme = self.theme_kind;
                let _ = cfg.save();
                self.show_toast(
                    format!("Theme switched to {} (saved)", self.theme_kind.name()),
                    ToastKind::Info,
                );
            }
            UiAction::ToggleCompact => self.compact = !self.compact,
            UiAction::TogglePause => self.paused = !self.paused,
            UiAction::RamToggleCheck => {
                let vis_len = if self.ram.group_mode {
                    toggle_check_group_at(
                        &self.ram.proc_groups,
                        self.ram.selected,
                        &mut self.ram.checked_pids,
                        &mut self.ram.banner,
                    );
                    self.ram.proc_groups.len()
                } else {
                    toggle_check_at(
                        &self.snapshot,
                        &self.ram.proc_indices,
                        self.ram.selected,
                        &mut self.ram.checked_pids,
                        &mut self.ram.banner,
                    );
                    self.ram.proc_indices.len()
                };
                if self.ram.selected + 1 < vis_len {
                    self.ram.selected += 1;
                }
            }
            UiAction::RamSelectAllVisible => {
                let visible_killable: Vec<i32> = self
                    .ram
                    .proc_indices
                    .iter()
                    .map(|&idx| &self.snapshot.top_processes[idx])
                    .filter(|p| !p.is_protected)
                    .map(|p| p.pid)
                    .collect();
                let all_checked = !visible_killable.is_empty()
                    && visible_killable
                        .iter()
                        .all(|pid| self.ram.checked_pids.contains(pid));
                if all_checked {
                    for pid in &visible_killable {
                        self.ram.checked_pids.remove(pid);
                    }
                } else {
                    for pid in &visible_killable {
                        self.ram.checked_pids.insert(*pid);
                    }
                }
            }
            UiAction::RamToggleGroup => {
                self.ram.group_mode = !self.ram.group_mode;
                self.ram.selected = 0;
                self.ram.inspect_target = None;
            }
            UiAction::RamSetPreset(p) => {
                self.ram.filter_preset = p;
                self.ram.selected = 0;
                self.ram.inspect_target = None;
            }
            UiAction::RamInspect => self.open_ram_inspector(),
            UiAction::RamCloseInspect => self.ram.inspect_target = None,
            UiAction::RamSelectRow(idx, clicked_cb) => {
                if idx < self.ram.visible_len() {
                    self.ram.selected = idx;
                    if clicked_cb {
                        if self.ram.group_mode {
                            toggle_check_group_at(
                                &self.ram.proc_groups,
                                idx,
                                &mut self.ram.checked_pids,
                                &mut self.ram.banner,
                            );
                        } else {
                            toggle_check_at(
                                &self.snapshot,
                                &self.ram.proc_indices,
                                idx,
                                &mut self.ram.checked_pids,
                                &mut self.ram.banner,
                            );
                        }
                    }
                }
            }
            UiAction::RamToggleSort => {
                self.ram.sort_mode = match self.ram.sort_mode {
                    SortMode::Memory => SortMode::Cpu,
                    SortMode::Cpu => SortMode::DiskIo,
                    SortMode::DiskIo => SortMode::Growth,
                    SortMode::Growth => SortMode::PidOrTasks,
                    SortMode::PidOrTasks => SortMode::User,
                    SortMode::User => SortMode::Command,
                    SortMode::Command => SortMode::Ports,
                    SortMode::Ports => SortMode::Memory,
                };
                self.ram.sort_asc = matches!(
                    self.ram.sort_mode,
                    SortMode::User | SortMode::Command | SortMode::Ports
                );
                self.ram.selected = 0;
            }
            UiAction::RamSortBy(target) => {
                if self.ram.sort_mode == target {
                    self.ram.sort_asc = !self.ram.sort_asc;
                } else {
                    self.ram.sort_mode = target;
                    self.ram.sort_asc =
                        matches!(target, SortMode::User | SortMode::Command | SortMode::Ports);
                }
                self.ram.selected = 0;
            }
            UiAction::RamStartFilter => self.ram.filtering = true,
            UiAction::RamTerm => self.request_ram_signal_confirm(libc::SIGTERM),
            UiAction::RamKill => self.request_ram_signal_confirm(libc::SIGKILL),
            UiAction::RamFreeze => self.apply_ram_signal_now(libc::SIGSTOP, "FREEZE"),
            UiAction::RamResume => self.apply_ram_signal_now(libc::SIGCONT, "RESUME"),
            UiAction::RamResumeAll => {
                let n = self.collector.ram.resume_all_frozen();
                self.collector.update_in_place(&mut self.snapshot, true);
                self.ram.banner = Some(FreeUpBanner {
                    title: "✓ RESUME COMPLETE".to_string(),
                    detail: format!("Restored {} frozen process(es) via SIGCONT", n),
                    kind: ToastKind::Success,
                });
                self.show_toast(
                    format!("✓ Resumed {} frozen process(es)", n),
                    ToastKind::Success,
                );
            }
            UiAction::RamPurgeCache => {
                let zh = self.lang.is_zh();
                if self.ram.purge_in_progress {
                    self.show_toast(
                        if zh {
                            "正在释放缓存，请稍候...".to_string()
                        } else {
                            "Cache purge already in progress...".to_string()
                        },
                        ToastKind::Info,
                    );
                } else {
                    let is_root = unsafe { libc::geteuid() } == 0;
                    self.ram.purge_in_progress = true;
                    let (title, detail) = if zh {
                        if is_root {
                            (
                                "正在释放 Cache 缓存...".to_string(),
                                "正在执行 /usr/sbin/purge，请稍候".to_string(),
                            )
                        } else {
                            (
                                "等待管理员授权...".to_string(),
                                "请在系统弹窗验证 Touch ID 或密码以执行 purge".to_string(),
                            )
                        }
                    } else if is_root {
                        (
                            "PURGING CACHE...".to_string(),
                            "Running /usr/sbin/purge...".to_string(),
                        )
                    } else {
                        (
                            "AWAITING ADMIN AUTH...".to_string(),
                            "Approve Touch ID / password dialog to run /usr/sbin/purge".to_string(),
                        )
                    };
                    self.ram.banner = Some(FreeUpBanner {
                        title,
                        detail,
                        kind: ToastKind::Info,
                    });
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.ram.purge_rx = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(purge_memory_cache());
                    });
                    self.dirty = true;
                }
            }
            UiAction::DiskSetTab(tab) => {
                self.disk.tab = tab;
                self.disk.active_category = None;
                self.disk.selected = 0;
                self.disk.banner = None;
                self.disk.inspect = None;
                self.disk.checked_paths.clear();
                self.disk.filter.clear();
                self.disk.filtering = false;
                self.disk.rename_target = None;
                self.ensure_active_disk_tab_loaded(false);
            }
            UiAction::DiskOpenCategory(kind) => {
                self.disk.tab = DiskModalTab::Storage;
                self.disk.active_category = Some(kind);
                self.disk.selected = 0;
                self.disk.checked_paths.clear();
                self.disk.filter.clear();
                self.disk.filtering = false;
                self.disk.banner = None;
                self.disk.inspect = None;
            }
            UiAction::DiskCloseCategory => {
                self.disk.active_category = None;
                self.disk.selected = 0;
                self.disk.checked_paths.clear();
                self.disk.filter.clear();
                self.disk.filtering = false;
                self.disk.banner = None;
                self.disk.inspect = None;
            }
            UiAction::DiskOpenCategoryRoot => {
                if let Some(kind) = self.disk.active_category {
                    if let Some(root) = self
                        .disk
                        .categories
                        .iter()
                        .find(|c| c.kind == kind)
                        .and_then(|c| c.root_dir.clone())
                    {
                        let _ = reveal_in_file_manager(std::path::Path::new(&root));
                        self.show_toast(
                            if self.lang.is_zh() { "已在访达中打开目录" } else { "Opened in Finder" },
                            ToastKind::Info,
                        );
                    }
                }
            }
            UiAction::DiskEmptyTrash => {
                let sz = self
                    .disk
                    .categories
                    .iter()
                    .find(|c| c.kind == StorageCategoryKind::Trash)
                    .map(|c| c.size_bytes)
                    .unwrap_or(0);
                self.disk.pending_confirm = Some(DiskConfirmDeleteRequest {
                    kind: DiskDeleteKind::EmptyTrash,
                    paths: vec!["~/.Trash".to_string()],
                    total_bytes: sz,
                    skipped_protected: 0,
                });
            }
            UiAction::DiskRequestCleanJunk => {
                if self.disk.tab != DiskModalTab::SystemJunk {
                    self.disk.tab = DiskModalTab::SystemJunk;
                    self.disk.filter.clear();
                    self.disk.filtering = false;
                    self.disk.selected = 0;
                    self.disk.banner = None;
                    if !self.disk.sys_junk_scanned && !self.disk.sys_junk_scanning {
                        self.disk.sys_junk_prechecked = false;
                        start_system_junk_scan(&self.disk.tx, &mut self.disk.sys_junk_scanning);
                    }
                } else {
                    self.request_system_junk_clean_confirm();
                }
            }
            UiAction::DiskBreadcrumbJump(seg_idx) => {
                let base_path = if self.disk.tab == DiskModalTab::Storage {
                    self.disk.selected_entry().map(|(p, _, _)| p)
                } else {
                    self.disk
                        .selected_entry()
                        .map(|(p, _, _)| p)
                        .or_else(|| Some(self.disk.browse_dir.clone()))
                };
                if let Some(p) = base_path {
                    let target = if seg_idx == 0 {
                        std::env::var("HOME").unwrap_or_else(|_| "/".to_string())
                    } else {
                        let segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
                        let take = seg_idx.min(segs.len());
                        format!("/{}", segs[..take].join("/"))
                    };
                    let tp = std::path::Path::new(&target);
                    let dir = if tp.is_dir() {
                        target
                    } else {
                        tp.parent()
                            .map(|par| par.to_string_lossy().to_string())
                            .unwrap_or_else(|| "/".to_string())
                    };
                    self.disk.active_category = None;
                    self.disk.tab = DiskModalTab::Browser;
                    self.disk.filter.clear();
                    self.disk.filtering = false;
                    self.disk.load_browser_dir(dir);
                }
            }
            UiAction::DiskRescan => {
                self.disk.banner = None;
                self.ensure_active_disk_tab_loaded(true);
            }
            UiAction::DiskSelectRow(idx, clicked_cb) => {
                if idx < self.disk.visible_len() {
                    self.disk.selected = idx;
                    if clicked_cb {
                        self.toggle_disk_check_selected();
                    }
                }
            }
            UiAction::DiskOpenVolume(idx) => {
                if let Some(vol) = self.snapshot.disk.volumes.get(idx).cloned() {
                    self.disk.tab = DiskModalTab::Browser;
                    self.disk.filter.clear();
                    self.disk.filtering = false;
                    self.disk.load_browser_dir(vol.mount_point);
                }
            }
            UiAction::DiskToggleCheck => {
                self.toggle_disk_check_selected();
                let vis_len = self.disk.visible_len();
                if self.disk.selected + 1 < vis_len {
                    self.disk.selected += 1;
                }
            }
            UiAction::DiskSelectAll => self.toggle_disk_select_all(),
            UiAction::DiskCycleSort => {
                let next = self.disk.sort_mode.next();
                self.disk.sort_asc = matches!(next, FileSortMode::Name | FileSortMode::Kind);
                self.disk.sort_mode = next;
                self.disk.selected = 0;
            }
            UiAction::DiskCycleMinSize => {
                let cur_pos = LARGE_MIN_PRESETS
                    .iter()
                    .position(|&b| b == self.disk.large_min_bytes)
                    .unwrap_or(1);
                let next_min = LARGE_MIN_PRESETS[(cur_pos + 1) % LARGE_MIN_PRESETS.len()];
                self.disk.large_min_bytes = next_min;
                if self.disk.tab == DiskModalTab::LargeFiles && !self.disk.large_scanning {
                    start_large_scan(
                        &self.disk.tx,
                        &mut self.disk.large_scanning,
                        std::path::PathBuf::from(&self.disk.large_root),
                        self.disk.large_min_bytes,
                        self.disk.show_hidden,
                    );
                }
                self.show_toast(
                    format!("Large file threshold ≥ {}", format_bytes_short(next_min)),
                    ToastKind::Info,
                );
            }
            UiAction::DiskToggleHidden => {
                self.disk.show_hidden = !self.disk.show_hidden;
                if self.disk.tab == DiskModalTab::Browser {
                    let cur = self.disk.browse_dir.clone();
                    self.disk.load_browser_dir(cur);
                } else if self.disk.tab == DiskModalTab::LargeFiles && !self.disk.large_scanning {
                    start_large_scan(
                        &self.disk.tx,
                        &mut self.disk.large_scanning,
                        std::path::PathBuf::from(&self.disk.large_root),
                        self.disk.large_min_bytes,
                        self.disk.show_hidden,
                    );
                }
            }
            UiAction::DiskStartFilter => {
                self.disk.filtering = true;
            }
            UiAction::DiskStartRename => {
                if let Some((path, _, _)) = self.disk.selected_entry() {
                    if is_protected_delete_target(std::path::Path::new(&path)) {
                        self.disk.banner = Some(FreeUpBanner {
                            title: if self.lang.is_zh() {
                                "受保护路径".to_string()
                            } else {
                                "PROTECTED".to_string()
                            },
                            detail: if self.lang.is_zh() {
                                "系统关键目录不允许重命名".to_string()
                            } else {
                                "Protected system path cannot be renamed".to_string()
                            },
                            kind: ToastKind::Warn,
                        });
                    } else {
                        let base = std::path::Path::new(&path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_string();
                        self.disk.rename_target = Some(path);
                        self.disk.rename_input = base;
                    }
                }
            }
            UiAction::DiskCalcSizes => {
                if self.disk.tab == DiskModalTab::Browser && !self.disk.sizing_busy {
                    let dirs: Vec<String> = self
                        .disk
                        .browse_items
                        .iter()
                        .filter(|it| it.is_dir && !it.is_symlink)
                        .map(|it| it.path.clone())
                        .collect();
                    if !dirs.is_empty() {
                        start_dir_size_calc(
                            &self.disk.tx,
                            &mut self.disk.sizing_busy,
                            self.disk.browse_dir.clone(),
                            dirs,
                        );
                    }
                }
            }
            UiAction::DiskParentDir => {
                if self.disk.tab == DiskModalTab::Browser {
                    if let Some(parent) = std::path::Path::new(&self.disk.browse_dir).parent() {
                        let p_str = parent.to_string_lossy().to_string();
                        if !p_str.is_empty() {
                            self.disk.filter.clear();
                            self.disk.load_browser_dir(p_str);
                        }
                    }
                }
            }
            UiAction::DiskJumpRoot(idx) => {
                let roots = quick_roots();
                if let Some((_, p)) = roots.get(idx) {
                    self.disk.tab = DiskModalTab::Browser;
                    self.disk.filter.clear();
                    self.disk.filtering = false;
                    self.disk.load_browser_dir(p.to_string_lossy().to_string());
                }
            }
            UiAction::DiskOpenOrInspect => self.disk_open_or_inspect(),
            UiAction::DiskBrowseSelected => self.disk_browse_selected(),
            UiAction::DiskCloseInspect => self.disk.inspect = None,
            UiAction::DiskRevealFinder => self.disk_reveal_selected(),
            UiAction::DiskRequestTrash => self.request_disk_delete_confirm(DiskDeleteKind::Trash),
            UiAction::DiskRequestDelete => {
                self.request_disk_delete_confirm(DiskDeleteKind::Permanent)
            }
            UiAction::DiskConfirmOk => self.confirm_disk_delete(),
            UiAction::DiskConfirmCancel => self.disk.pending_confirm = None,
            UiAction::NetRefresh => {
                self.collector.update_in_place(&mut self.snapshot, true);
                match self.net_modal.tab {
                    NetModalTab::Bluetooth => {
                        if !self.net_modal.bt_scanning {
                            start_bluetooth_scan(
                                &self.net_modal.bt_tx,
                                &mut self.net_modal.bt_scanning,
                            );
                        }
                    }
                    NetModalTab::IoDevices => {
                        if !self.net_modal.io_scanning {
                            start_io_scan(&self.net_modal.io_tx, &mut self.net_modal.io_scanning);
                        }
                    }
                    NetModalTab::Topology => {
                        if !self.net_modal.topo_scanning {
                            start_topology_scan(
                                &self.net_modal.topo_tx,
                                &mut self.net_modal.topo_scanning,
                                self.snapshot.net.local_ip.clone(),
                                self.snapshot.net.primary_iface.clone(),
                            );
                        }
                    }
                    NetModalTab::WifiDevices | NetModalTab::Ports => {
                        if !self.net_modal.probing {
                            self.net_modal.last_net_probe = Some(Instant::now());
                            let gw = self.net_modal.wifi.as_ref().and_then(|w| w.gateway_ip.clone());
                            let dns = self
                                .net_modal
                                .wifi
                                .as_ref()
                                .map(|w| w.dns_servers.clone())
                                .unwrap_or_default();
                            start_net_probe(
                                &self.net_modal.probe_tx,
                                &mut self.net_modal.probing,
                                self.snapshot.net.local_ip.clone(),
                                self.snapshot.net.primary_iface.clone(),
                                gw,
                                dns,
                            );
                        }
                        if !self.net_modal.scanning {
                            self.net_modal.last_wifi_poll = Some(Instant::now());
                            self.net_modal.last_sweep_poll = Some(Instant::now());
                            let cached_ssid = self.net_modal.wifi.as_ref().and_then(|w| w.ssid.clone());
                            let cached_mcs = self.net_modal.wifi.as_ref().and_then(|w| w.mcs_index);
                            start_wifi_scan(
                                &self.net_modal.tx,
                                &mut self.net_modal.scanning,
                                self.snapshot.net.local_ip.clone(),
                                self.snapshot.net.primary_iface.clone(),
                                cached_ssid,
                                cached_mcs,
                                true,
                            );
                        }
                    }
                }
            }
            UiAction::NetToggleView => {
                match self.net_modal.tab {
                    NetModalTab::WifiDevices => {
                        self.collector.update_in_place(&mut self.snapshot, true);
                        self.net_modal.tab = NetModalTab::Ports;
                        self.selected_port = 0;
                    }
                    NetModalTab::Ports | NetModalTab::Topology => {
                        self.net_modal.tab = NetModalTab::WifiDevices;
                        if !self.net_modal.scanning && !self.net_modal.scanned {
                            self.net_modal.last_sweep_poll = Some(Instant::now());
                            let cached_ssid = self.net_modal.wifi.as_ref().and_then(|w| w.ssid.clone());
                            let cached_mcs = self.net_modal.wifi.as_ref().and_then(|w| w.mcs_index);
                            start_wifi_scan(
                                &self.net_modal.tx,
                                &mut self.net_modal.scanning,
                                self.snapshot.net.local_ip.clone(),
                                self.snapshot.net.primary_iface.clone(),
                                cached_ssid,
                                cached_mcs,
                                true,
                            );
                        }
                    }
                    _ => {}
                }
            }
            UiAction::NetToggleChartZoom => {
                self.net_modal.chart_expanded = !self.net_modal.chart_expanded;
            }
            UiAction::NetSelectPort(idx) => {
                if idx < self.snapshot.listening_ports.len() {
                    self.selected_port = idx;
                }
            }
            UiAction::NetSelectDevice(idx) => {
                if idx < self.net_modal.devices.len() {
                    self.net_modal.selected_device = idx;
                }
            }
            UiAction::NetSelectTopoNode(idx) => {
                let topo_len = self
                    .net_modal
                    .topology
                    .as_ref()
                    .map(|t| t.nodes.len())
                    .unwrap_or(0);
                if idx < topo_len {
                    self.net_modal.selected_topo = idx;
                }
            }
            UiAction::NetSelectBtDevice(idx) => {
                let bt_len = self
                    .net_modal
                    .bluetooth
                    .as_ref()
                    .map(|b| b.devices.len())
                    .unwrap_or(0);
                if idx < bt_len {
                    self.net_modal.selected_bt = idx;
                }
            }
            UiAction::NetSelectIoDevice(idx) => {
                let io_len = self
                    .net_modal
                    .io_devices
                    .as_ref()
                    .map(|b| b.devices.len())
                    .unwrap_or(0);
                if idx < io_len {
                    let can_mon = self
                        .net_modal
                        .io_devices
                        .as_ref()
                        .and_then(|b| b.devices.get(idx))
                        .map(|d| d.supports_throughput_monitor())
                        .unwrap_or(false);
                    if self.net_modal.selected_io == idx
                        && self.net_modal.io_monitor.is_none()
                        && can_mon
                    {
                        self.open_io_monitor_for(idx);
                    } else {
                        self.net_modal.selected_io = idx;
                    }
                }
            }
            UiAction::IoOpenMonitor => {
                self.open_io_monitor_for(self.net_modal.selected_io);
            }
            UiAction::IoCloseMonitor => {
                self.net_modal.io_monitor = None;
            }
            UiAction::IoResetPeak => {
                if let Some(ref mut mon) = self.net_modal.io_monitor {
                    mon.reset_peaks();
                }
            }
            UiAction::IoToggleLayout => {
                if let Some(ref mut mon) = self.net_modal.io_monitor {
                    mon.toggle_layout();
                }
            }
            UiAction::NetTermPort => self.terminate_selected_port(),
        }
    }

    fn close_modal(&mut self) {
        if self.ram.pending_confirm.is_some() {
            self.ram.pending_confirm = None;
        } else if self.ram.inspect_target.is_some() {
            self.ram.inspect_target = None;
        } else if self.disk.pending_confirm.is_some() {
            self.disk.pending_confirm = None;
        } else if self.disk.inspect.is_some() {
            self.disk.inspect = None;
        } else {
            self.modal = ActiveModal::None;
            self.ram.reset_and_shrink();
            self.disk.reset_and_shrink();
            self.net_modal.reset_and_shrink();
            self.cpu_scroll = 0;
            self.sys_scroll = 0;
            self.help_scroll = 0;

            // Reclaim all transient modal/scan memory immediately upon returning to Dashboard
            self.snapshot.top_processes.clear();
            self.snapshot.top_processes.shrink_to_fit();
            self.snapshot.listening_ports.clear();
            self.snapshot.listening_ports.shrink_to_fit();
            self.collector.ram.release_scan_buffers();
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            unsafe {
                libc::malloc_trim(0);
            }
        }
    }

    fn ensure_active_disk_tab_loaded(&mut self, force: bool) {
        match self.disk.tab {
            DiskModalTab::Storage => {
                if (force || !self.disk.storage_scanned) && !self.disk.storage_scanning {
                    start_storage_scan(
                        &self.disk.tx,
                        &mut self.disk.storage_scanning,
                        self.snapshot.disk.used_bytes,
                    );
                }
            }
            DiskModalTab::DevCache => {
                if (force || !self.disk.scanned) && !self.disk.scanning {
                    start_junk_scan(&self.disk.tx, &mut self.disk.scanning);
                }
            }
            DiskModalTab::LargeFiles => {
                if (force || !self.disk.large_scanned) && !self.disk.large_scanning {
                    start_large_scan(
                        &self.disk.tx,
                        &mut self.disk.large_scanning,
                        std::path::PathBuf::from(&self.disk.large_root),
                        self.disk.large_min_bytes,
                        self.disk.show_hidden,
                    );
                }
            }
            DiskModalTab::SystemFiles => {
                if (force || !self.disk.sys_scanned) && !self.disk.sys_scanning {
                    start_system_scan(&self.disk.tx, &mut self.disk.sys_scanning);
                }
            }
            DiskModalTab::SystemJunk => {
                if (force || !self.disk.sys_junk_scanned) && !self.disk.sys_junk_scanning {
                    self.disk.sys_junk_prechecked = false;
                    start_system_junk_scan(&self.disk.tx, &mut self.disk.sys_junk_scanning);
                }
            }
            DiskModalTab::Browser => {
                if force || !self.disk.browse_loaded {
                    let cur = self.disk.browse_dir.clone();
                    self.disk.load_browser_dir(cur);
                }
            }
        }
    }

    fn toggle_disk_check_selected(&mut self) {
        let Some((path, _, _)) = self.disk.selected_entry() else {
            return;
        };
        if is_protected_delete_target(std::path::Path::new(&path)) {
            self.disk.banner = Some(FreeUpBanner {
                title: if self.lang.is_zh() {
                    "受保护路径".to_string()
                } else {
                    "PROTECTED".to_string()
                },
                detail: if self.lang.is_zh() {
                    "系统核心只读路径不可勾选删除".to_string()
                } else {
                    "Protected system path cannot be selected for deletion".to_string()
                },
                kind: ToastKind::Warn,
            });
            return;
        }
        if !self.disk.checked_paths.remove(&path) {
            self.disk.checked_paths.insert(path);
        }
    }

    fn toggle_disk_select_all(&mut self) {
        let paths: Vec<String> = match self.disk.tab {
            DiskModalTab::Storage => {
                let Some(kind) = self.disk.active_category else {
                    return;
                };
                let Some(cat) = self.disk.categories.iter().find(|c| c.kind == kind) else {
                    return;
                };
                self.disk
                    .category_indices
                    .iter()
                    .filter_map(|&i| cat.items.get(i).map(|it| it.path.clone()))
                    .collect()
            }
            DiskModalTab::DevCache => self
                .disk
                .junk_indices
                .iter()
                .map(|&i| self.disk.dev_junk[i].path.clone())
                .collect(),
            DiskModalTab::LargeFiles => self
                .disk
                .large_indices
                .iter()
                .map(|&i| self.disk.large_files[i].path.clone())
                .collect(),
            DiskModalTab::SystemFiles => self
                .disk
                .sys_indices
                .iter()
                .map(|&i| self.disk.sys_files[i].path.clone())
                .collect(),
            DiskModalTab::SystemJunk => self
                .disk
                .sys_junk_indices
                .iter()
                .map(|&i| self.disk.sys_junk[i].path.clone())
                .collect(),
            DiskModalTab::Browser => self
                .disk
                .browse_indices
                .iter()
                .map(|&i| self.disk.browse_items[i].path.clone())
                .collect::<Vec<_>>(),
        }
        .into_iter()
        .filter(|p| !is_protected_delete_target(std::path::Path::new(p)))
        .collect();

        let all_checked = !paths.is_empty() && paths.iter().all(|p| self.disk.checked_paths.contains(p));
        if all_checked {
            for p in &paths {
                self.disk.checked_paths.remove(p);
            }
        } else {
            for p in paths {
                self.disk.checked_paths.insert(p);
            }
        }
    }

    fn disk_open_or_inspect(&mut self) {
        if self.disk.tab == DiskModalTab::Storage && self.disk.active_category.is_none() {
            if let Some(&kind) = StorageCategoryKind::ALL.get(self.disk.category_selected) {
                self.disk.active_category = Some(kind);
                self.disk.selected = 0;
                self.disk.checked_paths.clear();
                self.disk.filter.clear();
                self.disk.banner = None;
            }
            return;
        }
        let Some((path, _, is_dir)) = self.disk.selected_entry() else {
            return;
        };
        if self.disk.tab == DiskModalTab::Browser && is_dir {
            self.disk.filter.clear();
            self.disk.load_browser_dir(path);
            return;
        }
        match inspect_file(std::path::Path::new(&path)) {
            Ok(info) => self.disk.inspect = Some(info),
            Err(e) => {
                self.disk.banner = Some(FreeUpBanner {
                    title: if self.lang.is_zh() { "无法读取" } else { "ERROR" }.to_string(),
                    detail: e,
                    kind: ToastKind::Warn,
                });
            }
        }
    }

    fn disk_browse_selected(&mut self) {
        let path_opt = self
            .disk
            .inspect
            .as_ref()
            .map(|i| (i.path.clone(), i.is_dir))
            .or_else(|| self.disk.selected_entry().map(|(p, _, d)| (p, d)));
        let Some((path, is_dir)) = path_opt else {
            return;
        };
        let target_dir = if is_dir {
            path
        } else {
            std::path::Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "/".to_string())
        };
        self.disk.inspect = None;
        self.disk.tab = DiskModalTab::Browser;
        self.disk.filter.clear();
        self.disk.filtering = false;
        self.disk.load_browser_dir(target_dir);
    }

    fn disk_reveal_selected(&mut self) {
        let path_opt = self
            .disk
            .inspect
            .as_ref()
            .map(|i| i.path.clone())
            .or_else(|| self.disk.selected_entry().map(|(p, _, _)| p));
        let Some(path) = path_opt else {
            return;
        };
        match reveal_in_file_manager(std::path::Path::new(&path)) {
            Ok(()) => self.show_toast(
                if self.lang.is_zh() {
                    "已在访达/文件管理器中显示"
                } else {
                    "Revealed in file manager"
                },
                ToastKind::Success,
            ),
            Err(e) => {
                self.disk.banner = Some(FreeUpBanner {
                    title: if self.lang.is_zh() { "打开失败" } else { "FAILED" }.to_string(),
                    detail: e,
                    kind: ToastKind::Warn,
                });
            }
        }
    }

    fn request_disk_delete_confirm(&mut self, kind: DiskDeleteKind) {
        let raw_targets: Vec<(String, u64)> = if let Some(ref insp) = self.disk.inspect {
            vec![(insp.path.clone(), insp.size_bytes)]
        } else if !self.disk.checked_paths.is_empty() {
            let mut list = Vec::new();
            for p in &self.disk.checked_paths {
                let sz = self
                    .disk
                    .categories
                    .iter()
                    .flat_map(|c| c.items.iter())
                    .find(|it| &it.path == p)
                    .map(|it| it.size_bytes)
                    .or_else(|| self.disk.dev_junk.iter().find(|j| &j.path == p).map(|j| j.size_bytes))
                    .or_else(|| self.disk.large_files.iter().find(|f| &f.path == p).map(|f| f.size_bytes))
                    .or_else(|| self.disk.sys_files.iter().find(|s| &s.path == p).map(|s| s.size_bytes))
                    .or_else(|| self.disk.sys_junk.iter().find(|j| &j.path == p).map(|j| j.size_bytes))
                    .or_else(|| self.disk.browse_items.iter().find(|b| &b.path == p).map(|b| b.size_bytes))
                    .unwrap_or(0);
                list.push((p.clone(), sz));
            }
            list
        } else if let Some((path, sz, _)) = self.disk.selected_entry() {
            vec![(path, sz)]
        } else {
            return;
        };

        let mut allowed = Vec::new();
        let mut total_bytes = 0u64;
        let mut skipped_protected = 0usize;
        for (p, sz) in raw_targets {
            if is_protected_delete_target(std::path::Path::new(&p)) {
                skipped_protected += 1;
            } else {
                total_bytes = total_bytes.saturating_add(sz);
                allowed.push(p);
            }
        }

        if allowed.is_empty() {
            self.disk.banner = Some(FreeUpBanner {
                title: if self.lang.is_zh() {
                    "已拦截保护路径".to_string()
                } else {
                    "PROTECTED PATH".to_string()
                },
                detail: if self.lang.is_zh() {
                    "系统关键目录/根目录不允许删除，如需清理请进入浏览其内部安全文件".to_string()
                } else {
                    "Core OS/root paths cannot be deleted. Browse inside to manage safe items.".to_string()
                },
                kind: ToastKind::Warn,
            });
            return;
        }

        self.disk.pending_confirm = Some(DiskConfirmDeleteRequest {
            kind,
            paths: allowed,
            total_bytes,
            skipped_protected,
        });
    }

    fn request_system_junk_clean_confirm(&mut self) {
        let mut paths = Vec::new();
        let mut total_bytes = 0u64;
        for it in &self.disk.sys_junk {
            if self.disk.checked_paths.contains(&it.path) {
                paths.push(it.path.clone());
                total_bytes = total_bytes.saturating_add(it.size_bytes);
            }
        }
        if paths.is_empty() {
            if let Some((path, sz, _)) = self.disk.selected_entry() {
                paths.push(path);
                total_bytes = sz;
            } else {
                let zh = self.lang.is_zh();
                self.disk.banner = Some(FreeUpBanner {
                    title: if zh { "无可清理项" } else { "NOTHING SELECTED" }.to_string(),
                    detail: if zh {
                        "请先勾选需要清理的缓存、日志或临时文件".to_string()
                    } else {
                        "Select junk entries to clean first.".to_string()
                    },
                    kind: ToastKind::Warn,
                });
                return;
            }
        }
        self.disk.pending_confirm = Some(DiskConfirmDeleteRequest {
            kind: DiskDeleteKind::CleanSystemJunk,
            paths,
            total_bytes,
            skipped_protected: 0,
        });
    }

    fn confirm_disk_delete(&mut self) {
        let Some(req) = self.disk.pending_confirm.take() else {
            return;
        };
        let zh = self.lang.is_zh();
        if req.kind == DiskDeleteKind::CleanSystemJunk {
            let (removed, freed, skipped, last_err) = clean_system_junk_paths(&req.paths);
            let removed_set: HashSet<String> = removed.iter().cloned().collect();
            self.disk.checked_paths.retain(|p| !removed_set.contains(p));
            self.disk.sys_junk.retain(|j| !removed_set.contains(&j.path));
            let base_msg = if zh {
                format!("已清理 {} 项系统垃圾（释放 {}）", removed.len(), format_storage_size(freed))
            } else {
                format!("Cleaned {} junk item(s) ({})", removed.len(), format_storage_size(freed))
            };
            let detail = if skipped > 0 {
                if zh {
                    format!("{} · 跳过 {} 项占用/受保护项", base_msg, skipped)
                } else {
                    format!("{} · skipped {} busy/protected", base_msg, skipped)
                }
            } else if let Some(err) = last_err {
                format!("{} · {}", base_msg, err)
            } else {
                base_msg
            };
            let kind = if !removed.is_empty() || skipped == 0 {
                ToastKind::Success
            } else {
                ToastKind::Warn
            };
            self.disk.banner = Some(FreeUpBanner {
                title: if matches!(kind, ToastKind::Success) {
                    if zh { "✓ 清理完成" } else { "✓ CLEANED" }
                } else if zh {
                    "清理跳过"
                } else {
                    "SKIPPED"
                }
                .to_string(),
                detail: detail.clone(),
                kind,
            });
            self.show_toast(detail, kind);
            self.disk.sys_junk_prechecked = true;
            start_system_junk_scan(&self.disk.tx, &mut self.disk.sys_junk_scanning);
            return;
        }
        if req.kind == DiskDeleteKind::EmptyTrash {
            match empty_trash() {
                Ok((n, freed)) => {
                    if let Some(tc) = self
                        .disk
                        .categories
                        .iter_mut()
                        .find(|c| c.kind == StorageCategoryKind::Trash)
                    {
                        tc.items.clear();
                        tc.size_bytes = 0;
                    }
                    let detail = if zh {
                        format!("已清空废纸篓 {} 项（释放 {}）", n, format_storage_size(freed))
                    } else {
                        format!("Emptied {} item(s) from Trash ({})", n, format_storage_size(freed))
                    };
                    self.disk.banner = Some(FreeUpBanner {
                        title: if zh { "✓ 已清空" } else { "✓ EMPTIED" }.to_string(),
                        detail: detail.clone(),
                        kind: ToastKind::Success,
                    });
                    self.show_toast(detail, ToastKind::Success);
                }
                Err(e) => {
                    self.disk.banner = Some(FreeUpBanner {
                        title: if zh { "清空失败" } else { "FAILED" }.to_string(),
                        detail: e.clone(),
                        kind: ToastKind::Warn,
                    });
                    self.show_toast(e, ToastKind::Warn);
                }
            }
            return;
        }
        let mut ok_count = 0usize;
        let mut last_err: Option<String> = None;
        let mut removed_set = HashSet::new();

        for p in &req.paths {
            let res = match req.kind {
                DiskDeleteKind::Trash => move_to_trash(std::path::Path::new(p)).map(|_| ()),
                DiskDeleteKind::Permanent
                | DiskDeleteKind::EmptyTrash
                | DiskDeleteKind::CleanSystemJunk => delete_permanently(std::path::Path::new(p)),
            };
            match res {
                Ok(()) => {
                    ok_count += 1;
                    removed_set.insert(p.clone());
                }
                Err(e) => last_err = Some(e),
            }
        }

        if ok_count > 0 {
            self.disk.checked_paths.retain(|p| !removed_set.contains(p));
            self.disk.dev_junk.retain(|j| !removed_set.contains(&j.path));
            self.disk.large_files.retain(|f| !removed_set.contains(&f.path));
            self.disk.browse_items.retain(|b| !removed_set.contains(&b.path));
            for cat in &mut self.disk.categories {
                let before = cat.items.len();
                cat.items.retain(|it| !removed_set.contains(&it.path));
                if cat.items.len() != before && cat.kind != StorageCategoryKind::SystemData {
                    cat.size_bytes = cat.items.iter().map(|i| i.size_bytes).sum();
                }
            }
            if self.disk.tab == DiskModalTab::SystemFiles {
                start_system_scan(&self.disk.tx, &mut self.disk.sys_scanning);
            }
            if self
                .disk
                .inspect
                .as_ref()
                .map(|i| removed_set.contains(&i.path))
                .unwrap_or(false)
            {
                self.disk.inspect = None;
            }
            let detail = match (zh, req.kind) {
                (true, DiskDeleteKind::Trash) => {
                    format!("已移至废纸篓 {} 项 (~{})", ok_count, format_bytes_human(req.total_bytes))
                }
                (true, DiskDeleteKind::Permanent | DiskDeleteKind::EmptyTrash | DiskDeleteKind::CleanSystemJunk) => {
                    format!("已永久删除 {} 项 (~{})", ok_count, format_bytes_human(req.total_bytes))
                }
                (false, DiskDeleteKind::Trash) => {
                    format!("Moved {} item(s) to Trash (~{})", ok_count, format_bytes_human(req.total_bytes))
                }
                (false, DiskDeleteKind::Permanent | DiskDeleteKind::EmptyTrash | DiskDeleteKind::CleanSystemJunk) => {
                    format!("Deleted {} item(s) permanently (~{})", ok_count, format_bytes_human(req.total_bytes))
                }
            };
            let title = if zh { "✓ 操作完成" } else { "✓ DONE" }.to_string();
            self.disk.banner = Some(FreeUpBanner {
                title: title.clone(),
                detail: if let Some(err) = last_err {
                    format!("{} · {}", detail, err)
                } else {
                    detail.clone()
                },
                kind: ToastKind::Success,
            });
            self.show_toast(format!("{} · {}", title, detail), ToastKind::Success);
        } else if let Some(err) = last_err {
            self.disk.banner = Some(FreeUpBanner {
                title: if zh { "操作失败/无权限" } else { "FAILED" }.to_string(),
                detail: err.clone(),
                kind: ToastKind::Warn,
            });
            self.show_toast(err, ToastKind::Warn);
        }
    }

    fn commit_disk_rename(&mut self) {
        let Some(target) = self.disk.rename_target.take() else {
            return;
        };
        let new_name = self.disk.rename_input.trim().to_string();
        self.disk.rename_input.clear();
        match rename_entry(std::path::Path::new(&target), &new_name) {
            Ok(dest) => {
                if self.disk.tab == DiskModalTab::Browser {
                    let cur = self.disk.browse_dir.clone();
                    self.disk.load_browser_dir(cur);
                }
                self.disk.banner = Some(FreeUpBanner {
                    title: if self.lang.is_zh() { "✓ 已重命名" } else { "✓ RENAMED" }.to_string(),
                    detail: dest.file_name().and_then(|n| n.to_str()).unwrap_or(&new_name).to_string(),
                    kind: ToastKind::Success,
                });
            }
            Err(e) => {
                self.disk.banner = Some(FreeUpBanner {
                    title: if self.lang.is_zh() { "重命名失败" } else { "RENAME FAILED" }.to_string(),
                    detail: e,
                    kind: ToastKind::Warn,
                });
            }
        }
    }

    fn current_fan_pct(&self) -> u8 {
        self.snapshot
            .fan
            .fans
            .first()
            .map(|f| {
                let max_r = f.max_rpm.unwrap_or(5500.0).max(1.0);
                ((f.rpm / max_r) * 100.0).round().clamp(20.0, 100.0) as u8
            })
            .unwrap_or(30)
    }

    fn set_fan_mode(&mut self, target: FanControlMode) {
        if target == FanControlMode::Game {
            self.fan.last_proc_check = None;
            self.fan.last_game_pct = None;
            self.fan.last_game_write = None;
            self.fan.update_ema_and_probe(&self.snapshot);
            if let Some(ref proc_name) = self.fan.crossover_proc {
                let (pct, base, ff) =
                    game_curve_components(self.fan.ema_temp_c, self.fan.ema_power_w);
                match self
                    .collector
                    .apply_fan_control_with_target(&self.snapshot, FanControlMode::Game, Some(pct))
                {
                    Ok(msg) => {
                        self.fan.mode = FanControlMode::Game;
                        self.fan.game_engaged = true;
                        self.fan.last_game_pct = Some(pct);
                        self.fan.last_game_write = Some(Instant::now());
                        self.fan.status = Some((
                            format!(
                                "✓ {} · {} (base {}% + FF {}%)",
                                proc_name, msg, base, ff
                            ),
                            ToastKind::Success,
                        ));
                    }
                    Err(e) => {
                        self.fan.status = Some((e, ToastKind::Warn));
                    }
                }
            } else {
                // Armed & watching: keep system Auto until CrossOver/Wine actually launches
                self.collector.restore_fans_auto();
                self.fan.mode = FanControlMode::Game;
                self.fan.game_engaged = false;
                let msg = if self.lang.is_zh() {
                    "已启用 CrossOver 游戏守卫：未检测到 Wine/CrossOver，当前保持系统自动（启动游戏后自动接管）"
                } else {
                    "Game Guard armed: no CrossOver/Wine running, holding system Auto until launch"
                };
                self.fan.status = Some((msg.to_string(), ToastKind::Info));
            }
            return;
        }
        self.fan.game_engaged = false;
        self.fan.last_game_pct = None;
        self.fan.last_game_write = None;
        let ov = matches!(target, FanControlMode::Boost).then_some(self.fan.boost_pct);
        match self
            .collector
            .apply_fan_control_with_target(&self.snapshot, target, ov)
        {
            Ok(msg) => {
                self.fan.mode = target;
                self.fan.status = Some((format!("✓ {}", msg), ToastKind::Success));
            }
            Err(e) => {
                self.fan.status = Some((e, ToastKind::Warn));
            }
        }
    }

    fn open_ram_inspector(&mut self) {
        if self.ram.group_mode {
            if let Some(g) = self.ram.proc_groups.get(self.ram.selected) {
                let top_pid = g
                    .member_indices
                    .iter()
                    .filter_map(|&idx| self.snapshot.top_processes.get(idx))
                    .max_by_key(|p| p.phys_footprint)
                    .map(|p| p.pid);
                let top_pid_info = top_pid.map(inspect_process);
                self.ram.inspect_target = Some(RamInspectTarget::Group {
                    group_name: g.name.clone(),
                    top_pid_info,
                });
            }
        } else if let Some(&real_idx) = self.ram.proc_indices.get(self.ram.selected) {
            let pid = self.snapshot.top_processes[real_idx].pid;
            let info = inspect_process(pid);
            self.ram.inspect_target = Some(RamInspectTarget::Process { pid, info });
        }
    }

    fn request_ram_signal_confirm(&mut self, sig: i32) {
        let (targets, summary) = resolve_ram_signal_targets(
            &self.snapshot,
            &self.ram.proc_indices,
            &self.ram.proc_groups,
            self.ram.group_mode,
            self.ram.selected,
            &self.ram.checked_pids,
            self.ram.inspect_target.as_ref(),
            self.lang,
        );
        if targets.is_empty() {
            return;
        }
        if targets
            .iter()
            .all(|&(pid, _)| self.collector.ram.is_pid_protected(pid))
        {
            self.ram.banner = Some(FreeUpBanner {
                title: if self.lang.is_zh() {
                    "受保护的系统进程".to_string()
                } else {
                    "PROTECTED [SYS]".to_string()
                },
                detail: if self.lang.is_zh() {
                    "系统/终端核心进程不可关闭，以防黑屏或断连".to_string()
                } else {
                    "Protected system/terminal processes cannot be closed".to_string()
                },
                kind: ToastKind::Warn,
            });
        } else {
            let est_bytes = targets.iter().map(|&(_, b)| b).sum();
            self.ram.pending_confirm = Some(ConfirmSignalRequest {
                sig,
                target_summary: summary,
                targets,
                est_bytes,
            });
        }
    }

    fn confirm_ram_signal(&mut self) {
        if let Some(req) = self.ram.pending_confirm.take() {
            let lbl = if req.sig == libc::SIGKILL {
                "SIGKILL"
            } else {
                "SIGTERM"
            };
            apply_batch_signal(
                &mut self.collector,
                &mut self.snapshot,
                req.targets,
                &mut self.ram.checked_pids,
                req.sig,
                lbl,
                self.lang,
                &mut self.session_freed_bytes,
                &mut self.ram.banner,
                &mut self.toast,
            );
            self.ram.inspect_target = None;
        }
    }

    fn apply_ram_signal_now(&mut self, sig: i32, label: &str) {
        let (targets, _) = resolve_ram_signal_targets(
            &self.snapshot,
            &self.ram.proc_indices,
            &self.ram.proc_groups,
            self.ram.group_mode,
            self.ram.selected,
            &self.ram.checked_pids,
            self.ram.inspect_target.as_ref(),
            self.lang,
        );
        apply_batch_signal(
            &mut self.collector,
            &mut self.snapshot,
            targets,
            &mut self.ram.checked_pids,
            sig,
            label,
            self.lang,
            &mut self.session_freed_bytes,
            &mut self.ram.banner,
            &mut self.toast,
        );
    }

    fn open_io_monitor_for(&mut self, idx: usize) {
        let Some(dev) = self
            .net_modal
            .io_devices
            .as_ref()
            .and_then(|s| s.devices.get(idx))
            .cloned()
        else {
            return;
        };
        if !dev.supports_throughput_monitor() {
            let msg = if self.lang.is_zh() {
                format!("「{}」无读写吞吐指标；请选择硬盘、雷电总线或 USB 网卡", dev.name)
            } else {
                format!("'{}' has no throughput counters; pick a drive, TB bus, or USB NIC", dev.name)
            };
            self.show_toast(msg, ToastKind::Info);
            return;
        }
        self.net_modal.io_monitor = Some(IoMonitorTracker::from_device(
            &dev,
            &self.snapshot,
            self.lang,
        ));
    }

    fn terminate_selected_port(&mut self) {
        if let Some(lp) = self.snapshot.listening_ports.get(self.selected_port).cloned() {
            match self.collector.ram.send_signal(lp.pid, libc::SIGTERM) {
                Ok(()) => {
                    std::thread::sleep(Duration::from_millis(120));
                    self.collector.update_in_place(&mut self.snapshot, true);
                    self.show_toast(
                        format!(
                            "✓ Sent SIGTERM to {} (PID {}, port :{})",
                            lp.process_name, lp.pid, lp.port
                        ),
                        ToastKind::Success,
                    );
                }
                Err(e) => {
                    self.show_toast(format!("Blocked/Failed: {}", e), ToastKind::Warn);
                }
            }
        }
    }

    /// Periodic telemetry refresh, live smart-fan curve tick, and threshold alert check.
    fn maybe_tick(&mut self) {
        if self.last_tick.elapsed() < self.tick_rate {
            return;
        }
        self.last_tick = Instant::now();
        if self.paused {
            return;
        }

        self.tick_count = self.tick_count.wrapping_add(1);
        // Only scan processes/sockets when user actually opens Free Up or Net/Ports
        let refresh_procs = matches!(self.modal, ActiveModal::RamFreeUp | ActiveModal::NetDetail);
        let got_shared = self
            .shared_client
            .poll_latest()
            .map(|line| crate::shared::apply_shared_json(&line, &mut self.snapshot))
            .unwrap_or(false);
        if got_shared {
            if refresh_procs {
                self.collector.update_in_place(&mut self.snapshot, true);
            }
        } else if !self.shared_client.is_synced() {
            self.collector
                .update_in_place(&mut self.snapshot, refresh_procs);
        }

        // Refresh EMA thermal/power filters & CrossOver detector when Game mode or Fan modal is active
        if self.fan.mode == FanControlMode::Game || self.modal == ActiveModal::FanControl {
            let (raw_max_t, _) = self.fan.update_ema_and_probe(&self.snapshot);
            if self.fan.mode == FanControlMode::Game {
                let emergency = raw_max_t.map(|t| t >= 92.0).unwrap_or(false);
                if emergency {
                    if let Ok(msg) = self.collector.apply_fan_control_with_target(
                        &self.snapshot,
                        FanControlMode::Game,
                        Some(100),
                    ) {
                        self.fan.game_engaged = true;
                        self.fan.last_game_pct = Some(100);
                        self.fan.last_game_write = Some(Instant::now());
                        if self.modal == ActiveModal::FanControl {
                            self.fan.status = Some((format!("⚠ {}", msg), ToastKind::Warn));
                        }
                    }
                } else if self.fan.crossover_proc.is_some() {
                    let (target_pct, base_pct, ff_pct) =
                        game_curve_components(self.fan.ema_temp_c, self.fan.ema_power_w);
                    let delta_ok = self
                        .fan
                        .last_game_pct
                        .map(|p| (p as i16 - target_pct as i16).abs() >= 3)
                        .unwrap_or(true);
                    let interval_ok = self
                        .fan
                        .last_game_write
                        .map(|t| t.elapsed() >= Duration::from_secs(3))
                        .unwrap_or(true);
                    if !self.fan.game_engaged || (delta_ok && interval_ok) {
                        if let Ok(msg) = self.collector.apply_fan_control_with_target(
                            &self.snapshot,
                            FanControlMode::Game,
                            Some(target_pct),
                        ) {
                            self.fan.game_engaged = true;
                            self.fan.last_game_pct = Some(target_pct);
                            self.fan.last_game_write = Some(Instant::now());
                            if self.modal == ActiveModal::FanControl {
                                self.fan.status = Some((
                                    format!("✓ {} (base {}% + FF {}%)", msg, base_pct, ff_pct),
                                    ToastKind::Success,
                                ));
                            }
                        }
                    }
                } else if self.fan.game_engaged {
                    // CrossOver/Wine exited -> hand fan back to macOS system Auto seamlessly!
                    self.collector.restore_fans_auto();
                    self.fan.game_engaged = false;
                    self.fan.last_game_pct = None;
                    if self.modal == ActiveModal::FanControl {
                        let msg = if self.lang.is_zh() {
                            "CrossOver 已退出，已自动交回系统 Auto 散热控制"
                        } else {
                            "CrossOver exited — restored macOS system Auto fan control"
                        };
                        self.fan.status = Some((msg.to_string(), ToastKind::Info));
                    }
                }
            }
        }

        // Keep Smart/Boost/Manual thermal curve & >=92°C safety override updated live every tick
        if !matches!(self.fan.mode, FanControlMode::Auto | FanControlMode::Game) {
            let ov = matches!(self.fan.mode, FanControlMode::Boost).then_some(self.fan.boost_pct);
            if let Ok(msg) = self
                .collector
                .apply_fan_control_with_target(&self.snapshot, self.fan.mode, ov)
            {
                if self.modal == ActiveModal::FanControl {
                    self.fan.status = Some((format!("✓ {}", msg), ToastKind::Success));
                }
            }
        }

        self.history.push(&self.snapshot);
        if self.modal == ActiveModal::NetDetail
            && self.net_modal.tab == NetModalTab::IoDevices
        {
            if let Some(ref mut mon) = self.net_modal.io_monitor {
                mon.sample_tick(&self.snapshot, self.lang);
            }
        }
        self.dirty = true;

        // Continuous lightweight (~1.2s) background network latency & RF signal probe for live waveforms
        if !self.net_modal.probing
            && self
                .net_modal
                .last_net_probe
                .map(|t| t.elapsed() >= Duration::from_millis(1200))
                .unwrap_or(true)
        {
            self.net_modal.last_net_probe = Some(Instant::now());
            let gw = self.net_modal.wifi.as_ref().and_then(|w| w.gateway_ip.clone());
            let dns = self
                .net_modal
                .wifi
                .as_ref()
                .map(|w| w.dns_servers.clone())
                .unwrap_or_default();
            start_net_probe(
                &self.net_modal.probe_tx,
                &mut self.net_modal.probing,
                self.snapshot.net.local_ip.clone(),
                self.snapshot.net.primary_iface.clone(),
                gw,
                dns,
            );
        }

        // Lightweight periodic background refresh of dashboard peripheral tables
        if !self.net_modal.bt_scanning
            && self
                .net_modal
                .last_bt_poll
                .map(|t| t.elapsed() >= Duration::from_secs(12))
                .unwrap_or(true)
        {
            self.net_modal.last_bt_poll = Some(Instant::now());
            start_bluetooth_scan(&self.net_modal.bt_tx, &mut self.net_modal.bt_scanning);
        }
        if !self.net_modal.io_scanning
            && self
                .net_modal
                .last_io_poll
                .map(|t| t.elapsed() >= Duration::from_secs(12))
                .unwrap_or(true)
        {
            self.net_modal.last_io_poll = Some(Instant::now());
            start_io_scan(&self.net_modal.io_tx, &mut self.net_modal.io_scanning);
        }
        let ip_changed = self.net_modal.last_wifi_ip != self.snapshot.net.local_ip;
        let wifi_poll_interval = if cfg!(target_os = "macos")
            && self.net_modal.scanned
            && self.net_modal.devices.is_empty()
        {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(10)
        };
        if !self.net_modal.scanning
            && (ip_changed
                || self
                    .net_modal
                    .last_wifi_poll
                    .map(|t| t.elapsed() >= wifi_poll_interval)
                    .unwrap_or(true))
        {
            self.net_modal.last_wifi_poll = Some(Instant::now());
            self.net_modal.last_wifi_ip = self.snapshot.net.local_ip.clone();
            let do_sweep = ip_changed
                || self
                    .net_modal
                    .last_sweep_poll
                    .map(|t| t.elapsed() >= Duration::from_secs(60))
                    .unwrap_or(true);
            if do_sweep {
                self.net_modal.last_sweep_poll = Some(Instant::now());
            }
            let cached_ssid = if ip_changed {
                None
            } else {
                self.net_modal.wifi.as_ref().and_then(|w| w.ssid.clone())
            };
            let cached_mcs = if ip_changed {
                None
            } else {
                self.net_modal.wifi.as_ref().and_then(|w| w.mcs_index)
            };
            start_wifi_scan(
                &self.net_modal.tx,
                &mut self.net_modal.scanning,
                self.snapshot.net.local_ip.clone(),
                self.snapshot.net.primary_iface.clone(),
                cached_ssid,
                cached_mcs,
                do_sweep,
            );
        }

        if let Some(alert_msg) = evaluate_alert(
            &self.snapshot,
            self.opts.alert_ram_gb,
            self.opts.alert_temp_c,
        ) {
            let should_notify = self
                .last_alert_notify
                .map(|t| t.elapsed() >= Duration::from_secs(60))
                .unwrap_or(true);
            if should_notify {
                self.last_alert_notify = Some(Instant::now());
                let _ = io::stdout().write_all(b"\x07");
                let _ = io::stdout().flush();
                send_macos_notification("vitals Alert", &alert_msg);
            }
        }
    }
}

pub fn run_tui(opts: TuiOptions) -> io::Result<()> {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
        default_hook(info);
    }));

    let _guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.clear()?;

    let mut app = TuiApp::new(opts);

    while !app.should_quit {
        app.poll_background_updates();
        app.sync_modal_state();
        if app.dirty {
            terminal.draw(|f| app.render(f))?;
            app.dirty = false;
        }
        app.poll_and_handle_events()?;
        app.maybe_tick();
    }

    let frozen_left = app.collector.ram.frozen_pids.len();
    drop(_guard);
    if frozen_left > 0 {
        eprintln!(
            "Note: {} process(es) remain frozen (SIGSTOP). Run `vitals resume --all` to resume.",
            frozen_left
        );
    }
    Ok(())
}

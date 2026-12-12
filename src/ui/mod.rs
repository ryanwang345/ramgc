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

use crate::collectors::ram::inspect_process;
use crate::collectors::SystemCollector;
use crate::config::AppConfig;
use crate::state::{
    DevJunkEntry, FanControlMode, ProcessGroup, SystemSnapshot, TelemetryHistory,
};
use crate::ui::actions::{HitMap, ProcFilterPreset, SortMode, UiAction};
use crate::ui::cards::{render_dashboard, FocusCard, ToastKind};
use crate::ui::i18n::Lang;
use crate::ui::modals::{
    render_cpu_modal, render_disk_modal, render_fan_modal, render_gpu_modal, render_help_modal,
    render_net_modal, render_ram_modal, render_system_modal, ConfirmSignalRequest, FreeUpBanner,
    RamInspectTarget, RamModalContext,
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
    apply_batch_signal, fill_visible_proc_indices, resolve_ram_signal_targets, start_junk_scan,
    toggle_check_at, toggle_check_group_at,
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

/// State owned by the Disk & Dev-Cache Cleaner modal (`[d]`).
struct DiskModalState {
    dev_junk: Vec<DevJunkEntry>,
    table_state: TableState,
    selected: usize,
    scanned: bool,
    scanning: bool,
    tx: mpsc::Sender<Vec<DevJunkEntry>>,
    rx: mpsc::Receiver<Vec<DevJunkEntry>>,
}

impl DiskModalState {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            dev_junk: Vec::new(),
            table_state: TableState::default(),
            selected: 0,
            scanned: false,
            scanning: false,
            tx,
            rx,
        }
    }
}

/// State owned by the Smart Fan & Cooling Control modal (`[v]`).
struct FanUiState {
    mode: FanControlMode,
    manual_pct: u8,
    status: Option<(String, ToastKind)>,
}

impl Default for FanUiState {
    fn default() -> Self {
        Self {
            mode: FanControlMode::Auto,
            manual_pct: 70,
            status: None,
        }
    }
}

/// Top-level interactive TUI session state.
struct TuiApp {
    opts: TuiOptions,
    collector: SystemCollector,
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
        std::thread::sleep(Duration::from_millis(200));
        // Start with zero background process scanning until user opens Free Up or Net/Ports
        let snapshot = collector.sample(false);
        let mut history = TelemetryHistory::new();
        history.push(&snapshot);

        Self {
            tick_rate: Duration::from_millis(opts.interval_ms.max(250)),
            theme_kind: opts.theme,
            lang: opts.lang,
            compact: opts.compact,
            opts,
            collector,
            snapshot,
            history,
            last_tick: Instant::now(),
            tick_count: 0,
            paused: false,
            modal: ActiveModal::None,
            focus: FocusCard::None,
            hits: HitMap::with_capacity(24),
            ram: RamModalState::default(),
            disk: DiskModalState::new(),
            fan: FanUiState::default(),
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
        if let Ok(found) = self.disk.rx.try_recv() {
            self.disk.dev_junk = found;
            self.disk.scanned = true;
            self.disk.scanning = false;
            self.disk.selected = 0;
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
                if self.disk.dev_junk.is_empty() {
                    self.disk.selected = 0;
                    self.disk.table_state.select(None);
                } else {
                    self.disk.selected = self.disk.selected.min(self.disk.dev_junk.len() - 1);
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
        render_dashboard(
            f,
            area,
            &self.snapshot,
            &self.history,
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
                    self.cpu_scroll,
                    self.lang,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::GpuDetail => {
                render_gpu_modal(f, area, &self.snapshot, self.lang, &theme, &mut self.hits);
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
                render_disk_modal(
                    f,
                    area,
                    &self.snapshot,
                    &self.disk.dev_junk,
                    self.disk.scanning,
                    &mut self.disk.table_state,
                    self.lang,
                    &theme,
                    &mut self.hits,
                );
            }
            ActiveModal::NetDetail => {
                render_net_modal(
                    f,
                    area,
                    &self.snapshot,
                    &mut self.net_table_state,
                    self.lang,
                    &theme,
                    toast_ref,
                    &mut self.hits,
                );
            }
            ActiveModal::FanControl => {
                let fs_ref = self.fan.status.as_ref().map(|(s, k)| (s.as_str(), *k));
                render_fan_modal(
                    f,
                    area,
                    &self.snapshot,
                    self.fan.mode,
                    fs_ref,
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
            ActiveModal::FanControl => match code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('v') => {
                    Some(UiAction::CloseModal)
                }
                KeyCode::Char('1') | KeyCode::Char('a') => Some(UiAction::FanSetAuto),
                KeyCode::Char('2') | KeyCode::Char('s') => Some(UiAction::FanSetSmart),
                KeyCode::Char('3') | KeyCode::Char('b') => Some(UiAction::FanSetBoost),
                KeyCode::Char('4') | KeyCode::Char('m') => Some(UiAction::FanSetManual),
                KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Right | KeyCode::Up => {
                    Some(UiAction::FanStepUp)
                }
                KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Left | KeyCode::Down => {
                    Some(UiAction::FanStepDown)
                }
                _ => None,
            },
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
                FocusCard::None => None,
            },
            KeyCode::Char('c') | KeyCode::Char('1') => Some(UiAction::OpenCpu),
            KeyCode::Char('g') | KeyCode::Char('2') => Some(UiAction::OpenGpu),
            KeyCode::Char('f') | KeyCode::Char('3') => Some(UiAction::OpenRam),
            KeyCode::Char('d') | KeyCode::Char('4') => Some(UiAction::OpenDisk),
            KeyCode::Char('n') | KeyCode::Char('5') => Some(UiAction::OpenNet),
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
            _ => None,
        }
    }

    fn key_on_disk_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        match code {
            KeyCode::Esc | KeyCode::Char('q') => Some(UiAction::CloseModal),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                self.disk.selected = self.disk.selected.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !self.disk.dev_junk.is_empty() {
                    self.disk.selected = (self.disk.selected + 1).min(self.disk.dev_junk.len() - 1);
                }
                None
            }
            KeyCode::Char('r') => Some(UiAction::DiskRescan),
            _ => None,
        }
    }

    fn key_on_net_modal(&mut self, code: KeyCode) -> Option<UiAction> {
        match code {
            KeyCode::Esc | KeyCode::Char('q') => Some(UiAction::CloseModal),
            KeyCode::Up | KeyCode::Char('w') => {
                self.selected_port = self.selected_port.saturating_sub(1);
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !self.snapshot.listening_ports.is_empty() {
                    self.selected_port =
                        (self.selected_port + 1).min(self.snapshot.listening_ports.len() - 1);
                }
                None
            }
            KeyCode::Char('r') => Some(UiAction::NetRefresh),
            KeyCode::Char('k') => Some(UiAction::NetTermPort),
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
                    self.selected_port = self.selected_port.saturating_sub(2);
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
                ActiveModal::DiskDetail if !self.disk.dev_junk.is_empty() => {
                    self.disk.selected =
                        (self.disk.selected + 2).min(self.disk.dev_junk.len() - 1);
                    self.dirty = true;
                }
                ActiveModal::NetDetail if !self.snapshot.listening_ports.is_empty() => {
                    self.selected_port =
                        (self.selected_port + 2).min(self.snapshot.listening_ports.len() - 1);
                    self.dirty = true;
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
                if !self.disk.scanned && !self.disk.scanning {
                    start_junk_scan(&self.disk.tx, &mut self.disk.scanning);
                }
            }
            UiAction::OpenNet => {
                self.collector.update_in_place(&mut self.snapshot, true);
                self.modal = ActiveModal::NetDetail;
                self.selected_port = 0;
            }
            UiAction::OpenFan => {
                self.fan.status = None;
                if !matches!(self.fan.mode, FanControlMode::Manual(_)) {
                    self.fan.manual_pct = self.current_fan_pct();
                }
                self.modal = ActiveModal::FanControl;
            }
            UiAction::FanSetAuto => self.set_fan_mode(FanControlMode::Auto),
            UiAction::FanSetSmart => self.set_fan_mode(FanControlMode::Smart),
            UiAction::FanSetBoost => self.set_fan_mode(FanControlMode::Boost),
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
            UiAction::DiskRescan => {
                if !self.disk.scanning {
                    start_junk_scan(&self.disk.tx, &mut self.disk.scanning);
                }
            }
            UiAction::DiskSelectRow(idx) => {
                if idx < self.disk.dev_junk.len() {
                    self.disk.selected = idx;
                }
            }
            UiAction::NetRefresh => {
                self.collector.update_in_place(&mut self.snapshot, true);
            }
            UiAction::NetSelectPort(idx) => {
                if idx < self.snapshot.listening_ports.len() {
                    self.selected_port = idx;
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
        } else {
            self.modal = ActiveModal::None;
            self.ram.reset_and_shrink();
            self.cpu_scroll = 0;
            self.sys_scroll = 0;
            self.help_scroll = 0;

            // Reclaim all transient modal/scan memory immediately upon returning to Dashboard
            self.snapshot.top_processes.clear();
            self.snapshot.top_processes.shrink_to_fit();
            self.snapshot.listening_ports.clear();
            self.snapshot.listening_ports.shrink_to_fit();
            if !self.disk.scanning {
                self.disk.dev_junk.clear();
                self.disk.dev_junk.shrink_to_fit();
                self.disk.scanned = false;
            }
            self.collector.ram.release_scan_buffers();
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            unsafe {
                libc::malloc_trim(0);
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
        match self.collector.apply_fan_control(&self.snapshot, target) {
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
        self.collector
            .update_in_place(&mut self.snapshot, refresh_procs);

        // Keep Smart thermal curve & >=92°C safety override updated live every tick
        if !matches!(self.fan.mode, FanControlMode::Auto) {
            if let Ok(msg) = self
                .collector
                .apply_fan_control(&self.snapshot, self.fan.mode)
            {
                if self.modal == ActiveModal::FanControl {
                    self.fan.status = Some((format!("✓ {}", msg), ToastKind::Success));
                }
            }
        }

        self.history.push(&self.snapshot);
        self.dirty = true;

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

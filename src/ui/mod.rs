pub mod actions;
pub mod cards;
pub mod i18n;
pub mod modals;
pub mod stacked_chart;
pub mod theme;

use crate::collectors::disk::scan_dev_junk;
use crate::collectors::ram::inspect_process;
use crate::collectors::SystemCollector;
use crate::config::AppConfig;
use crate::state::{
    format_gib, DevJunkEntry, FanControlMode, ProcessGroup, SystemSnapshot, TelemetryHistory,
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
    MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::widgets::TableState;
use ratatui::Terminal;
use std::collections::{HashMap, HashSet};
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

pub fn run_tui(opts: TuiOptions) -> io::Result<()> {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
        default_hook(info);
    }));

    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut collector = SystemCollector::with_protected(opts.protected_names.clone());
    std::thread::sleep(Duration::from_millis(200));
    // Start with zero background process scanning until user opens Free Up or Net/Ports
    let mut snapshot = collector.sample(false);
    let mut history = TelemetryHistory::new();
    history.push(&snapshot);

    let tick_rate = Duration::from_millis(opts.interval_ms.max(250));
    let mut last_tick = Instant::now();
    let mut tick_count: u64 = 0;
    let mut paused = false;
    let mut compact = opts.compact;
    let mut modal = ActiveModal::None;
    let mut focus = FocusCard::None;
    let mut theme_kind = opts.theme;
    let mut lang = opts.lang;
    let mut hits = HitMap::with_capacity(24);

    // Lazy zero-byte buffers until user actually opens RAM Free Up modal
    let mut proc_indices: Vec<usize> = Vec::new();
    let mut proc_groups: Vec<ProcessGroup> = Vec::new();
    let mut ram_table_state = TableState::default();
    let mut disk_table_state = TableState::default();
    let mut net_table_state = TableState::default();

    let mut selected_proc: usize = 0;
    let mut selected_port: usize = 0;
    let mut cpu_scroll: u16 = 0;
    let mut sys_scroll: u16 = 0;
    let mut help_scroll: u16 = 0;
    let mut checked_pids: HashSet<i32> = HashSet::new();
    let mut sort_mode = SortMode::Memory;
    let mut sort_asc = false;
    // Default to App Group Mode so beginners recognize familiar apps (Chrome, VS Code, Ollama)
    let mut group_mode = true;
    let mut filter_preset = ProcFilterPreset::All;
    let mut inspect_target: Option<RamInspectTarget> = None;
    let mut pending_confirm: Option<ConfirmSignalRequest> = None;
    let mut filter = String::new();
    let mut filtering = false;
    let mut toast: Option<(String, ToastKind, Instant)> = None;
    let mut ram_banner: Option<FreeUpBanner> = None;
    let mut fan_mode = FanControlMode::Auto;
    let mut fan_manual_pct: u8 = 70;
    let mut fan_status: Option<(String, ToastKind)> = None;
    let mut session_freed_bytes: u64 = 0;
    let mut last_alert_notify: Option<Instant> = None;

    let mut dev_junk: Vec<DevJunkEntry> = Vec::new();
    let mut junk_scanned = false;
    let mut junk_scanning = false;
    let mut junk_selected: usize = 0;
    let (junk_tx, junk_rx) = mpsc::channel::<Vec<DevJunkEntry>>();

    let mut dirty = true;

    loop {
        if let Some((_, _, ts)) = &toast {
            if ts.elapsed() > Duration::from_secs(4) {
                toast = None;
                dirty = true;
            }
        }

        if let Ok(found) = junk_rx.try_recv() {
            dev_junk = found;
            junk_scanned = true;
            junk_scanning = false;
            junk_selected = 0;
            dirty = true;
        }

        // Only compute filtered/sorted indices & groups when RAM modal is open
        if modal == ActiveModal::RamFreeUp {
            fill_visible_proc_indices(
                &snapshot,
                filter_preset,
                sort_mode,
                sort_asc,
                &filter,
                &mut proc_indices,
            );
            if group_mode {
                build_process_groups(&snapshot, &proc_indices, sort_mode, sort_asc, &mut proc_groups);
            } else {
                proc_groups.clear();
            }
            let vis_len = if group_mode {
                proc_groups.len()
            } else {
                proc_indices.len()
            };
            if vis_len == 0 {
                selected_proc = 0;
                ram_table_state.select(None);
            } else {
                selected_proc = selected_proc.min(vis_len - 1);
                ram_table_state.select(Some(selected_proc));
            }
            if !checked_pids.is_empty() {
                checked_pids.retain(|pid| snapshot.top_processes.iter().any(|p| p.pid == *pid));
            }
        } else if modal == ActiveModal::DiskDetail {
            if dev_junk.is_empty() {
                junk_selected = 0;
                disk_table_state.select(None);
            } else {
                junk_selected = junk_selected.min(dev_junk.len() - 1);
                disk_table_state.select(Some(junk_selected));
            }
        } else if modal == ActiveModal::NetDetail {
            if snapshot.listening_ports.is_empty() {
                selected_port = 0;
                net_table_state.select(None);
            } else {
                selected_port = selected_port.min(snapshot.listening_ports.len() - 1);
                net_table_state.select(Some(selected_port));
            }
        }

        if dirty {
            let active_alert = evaluate_alert(&snapshot, opts.alert_ram_gb, opts.alert_temp_c);
            let theme = theme_kind.palette();
            let toast_ref = toast.as_ref().map(|(s, k, _)| (s.as_str(), *k));
            let alert_ref = active_alert.as_deref();
            hits.clear();

            terminal.draw(|f| {
                let area = f.area();
                render_dashboard(
                    f,
                    area,
                    &snapshot,
                    &history,
                    &theme,
                    lang,
                    focus,
                    tick_count,
                    paused,
                    compact,
                    alert_ref,
                    session_freed_bytes,
                    toast_ref,
                    &mut hits,
                );
                match modal {
                    ActiveModal::None => {}
                    ActiveModal::CpuDetail => {
                        render_cpu_modal(f, area, &snapshot, cpu_scroll, lang, &theme, &mut hits);
                    }
                    ActiveModal::GpuDetail => {
                        render_gpu_modal(f, area, &snapshot, lang, &theme, &mut hits);
                    }
                    ActiveModal::RamFreeUp => {
                        let ram_ctx = RamModalContext {
                            proc_indices: &proc_indices,
                            groups: &proc_groups,
                            group_mode,
                            preset: filter_preset,
                            checked_pids: &checked_pids,
                            sort_mode,
                            sort_asc,
                            filter: &filter,
                            filtering,
                            banner: ram_banner.as_ref(),
                            session_freed_bytes,
                            inspect: inspect_target.as_ref(),
                            confirm: pending_confirm.as_ref(),
                            lang,
                        };
                        render_ram_modal(
                            f,
                            area,
                            &snapshot,
                            &mut ram_table_state,
                            &ram_ctx,
                            &theme,
                            &mut hits,
                        );
                    }
                    ActiveModal::DiskDetail => {
                        render_disk_modal(
                            f,
                            area,
                            &snapshot,
                            &dev_junk,
                            junk_scanning,
                            &mut disk_table_state,
                            lang,
                            &theme,
                            &mut hits,
                        );
                    }
                    ActiveModal::NetDetail => {
                        render_net_modal(
                            f,
                            area,
                            &snapshot,
                            &mut net_table_state,
                            lang,
                            &theme,
                            toast_ref,
                            &mut hits,
                        );
                    }
                    ActiveModal::FanControl => {
                        let fs_ref = fan_status.as_ref().map(|(s, k)| (s.as_str(), *k));
                        render_fan_modal(
                            f,
                            area,
                            &snapshot,
                            fan_mode,
                            fs_ref,
                            lang,
                            &theme,
                            &mut hits,
                        );
                    }
                    ActiveModal::SystemInfo => {
                        render_system_modal(f, area, &snapshot, sys_scroll, lang, &theme, &mut hits);
                    }
                    ActiveModal::HelpGuide => {
                        render_help_modal(f, area, help_scroll, lang, &theme, &mut hits);
                    }
                }
            })?;
            dirty = false;
        }

        let timeout = tick_rate
            .checked_sub(last_tick.elapsed())
            .unwrap_or_else(|| Duration::from_millis(50))
            .min(Duration::from_millis(200));

        let mut pending_action: Option<UiAction> = None;

        if event::poll(timeout)? {
            match event::read()? {
                Event::Resize(_, _) => {
                    dirty = true;
                }
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    dirty = true;
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('c')
                    {
                        break;
                    }

                    if filtering && modal == ActiveModal::RamFreeUp {
                        match key.code {
                            KeyCode::Esc | KeyCode::Enter => filtering = false,
                            KeyCode::Backspace => {
                                filter.pop();
                                selected_proc = 0;
                            }
                            KeyCode::Char(c) => {
                                filter.push(c);
                                selected_proc = 0;
                            }
                            _ => {}
                        }
                        continue;
                    }

                    if pending_confirm.is_some() {
                        match key.code {
                            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                                pending_action = Some(UiAction::ConfirmOk);
                            }
                            KeyCode::Char('n')
                            | KeyCode::Char('N')
                            | KeyCode::Esc
                            | KeyCode::Char('q') => {
                                pending_action = Some(UiAction::ConfirmCancel);
                            }
                            _ => {}
                        }
                    } else {
                        match modal {
                            ActiveModal::None => match key.code {
                                KeyCode::Char('q') => pending_action = Some(UiAction::Quit),
                                KeyCode::Char('p') => pending_action = Some(UiAction::TogglePause),
                                KeyCode::Char('m') => pending_action = Some(UiAction::ToggleCompact),
                                KeyCode::Char('t') => pending_action = Some(UiAction::CycleTheme),
                                KeyCode::Char('l') => pending_action = Some(UiAction::ToggleLang),
                                KeyCode::Tab | KeyCode::Down | KeyCode::Right | KeyCode::Char('j') => {
                                    focus = focus.next()
                                }
                                KeyCode::BackTab | KeyCode::Up | KeyCode::Left | KeyCode::Char('k') => {
                                    focus = focus.prev()
                                }
                                KeyCode::Enter => {
                                    pending_action = match focus {
                                        FocusCard::Cpu => Some(UiAction::OpenCpu),
                                        FocusCard::Fan => Some(UiAction::OpenFan),
                                        FocusCard::Gpu => Some(UiAction::OpenGpu),
                                        FocusCard::Ram => Some(UiAction::OpenRam),
                                        FocusCard::Disk => Some(UiAction::OpenDisk),
                                        FocusCard::Net => Some(UiAction::OpenNet),
                                        FocusCard::None => None,
                                    };
                                }
                                KeyCode::Char('c') | KeyCode::Char('1') => {
                                    pending_action = Some(UiAction::OpenCpu)
                                }
                                KeyCode::Char('g') | KeyCode::Char('2') => {
                                    pending_action = Some(UiAction::OpenGpu)
                                }
                                KeyCode::Char('f') | KeyCode::Char('3') => {
                                    pending_action = Some(UiAction::OpenRam)
                                }
                                KeyCode::Char('d') | KeyCode::Char('4') => {
                                    pending_action = Some(UiAction::OpenDisk)
                                }
                                KeyCode::Char('n') | KeyCode::Char('5') => {
                                    pending_action = Some(UiAction::OpenNet)
                                }
                                KeyCode::Char('v') => {
                                    pending_action = Some(UiAction::OpenFan)
                                }
                                KeyCode::Char('o') | KeyCode::Char('7') => {
                                    pending_action = Some(UiAction::OpenSystem)
                                }
                                KeyCode::Char('?') | KeyCode::Char('h') | KeyCode::Char('6') => {
                                    pending_action = Some(UiAction::OpenHelp)
                                }
                                _ => {}
                            },
                            ActiveModal::CpuDetail => match key.code {
                                KeyCode::Esc | KeyCode::Char('q') => {
                                    pending_action = Some(UiAction::CloseModal)
                                }
                                KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                                    cpu_scroll = cpu_scroll.saturating_sub(1);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    let max_s = snapshot.cpu.per_core_pct.len().saturating_sub(1) as u16;
                                    cpu_scroll = (cpu_scroll + 1).min(max_s);
                                }
                                KeyCode::Char('g') => pending_action = Some(UiAction::OpenGpu),
                                KeyCode::Char('f') => pending_action = Some(UiAction::OpenRam),
                                _ => {}
                            },
                            ActiveModal::GpuDetail => match key.code {
                                KeyCode::Esc | KeyCode::Char('q') => {
                                    pending_action = Some(UiAction::CloseModal)
                                }
                                KeyCode::Char('c') => pending_action = Some(UiAction::OpenCpu),
                                KeyCode::Char('f') => pending_action = Some(UiAction::OpenRam),
                                _ => {}
                            },
                            ActiveModal::SystemInfo => match key.code {
                                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('o') => {
                                    pending_action = Some(UiAction::CloseModal)
                                }
                                KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                                    sys_scroll = sys_scroll.saturating_sub(1);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    sys_scroll = (sys_scroll + 1).min(30);
                                }
                                KeyCode::PageUp => sys_scroll = sys_scroll.saturating_sub(6),
                                KeyCode::PageDown => sys_scroll = (sys_scroll + 6).min(30),
                                KeyCode::Char('c') => pending_action = Some(UiAction::OpenCpu),
                                KeyCode::Char('g') => pending_action = Some(UiAction::OpenGpu),
                                KeyCode::Char('f') => pending_action = Some(UiAction::OpenRam),
                                KeyCode::Char('d') => pending_action = Some(UiAction::OpenDisk),
                                KeyCode::Char('n') => pending_action = Some(UiAction::OpenNet),
                                KeyCode::Char('l') => pending_action = Some(UiAction::ToggleLang),
                                _ => {}
                            },
                            ActiveModal::HelpGuide => match key.code {
                                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => {
                                    pending_action = Some(UiAction::CloseModal)
                                }
                                KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                                    help_scroll = help_scroll.saturating_sub(1);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    help_scroll = (help_scroll + 1).min(40);
                                }
                                KeyCode::PageUp => help_scroll = help_scroll.saturating_sub(6),
                                KeyCode::PageDown => help_scroll = (help_scroll + 6).min(40),
                                KeyCode::Char('c') => pending_action = Some(UiAction::OpenCpu),
                                KeyCode::Char('g') => pending_action = Some(UiAction::OpenGpu),
                                KeyCode::Char('f') => pending_action = Some(UiAction::OpenRam),
                                KeyCode::Char('d') => pending_action = Some(UiAction::OpenDisk),
                                KeyCode::Char('n') => pending_action = Some(UiAction::OpenNet),
                                KeyCode::Char('l') => pending_action = Some(UiAction::ToggleLang),
                                _ => {}
                            },
                        ActiveModal::RamFreeUp => {
                            if inspect_target.is_some() {
                                match key.code {
                                    KeyCode::Esc
                                    | KeyCode::Char('q')
                                    | KeyCode::Enter
                                    | KeyCode::Char('i') => {
                                        pending_action = Some(UiAction::RamCloseInspect);
                                    }
                                    KeyCode::Char('k') => pending_action = Some(UiAction::RamTerm),
                                    KeyCode::Char('K') => pending_action = Some(UiAction::RamKill),
                                    KeyCode::Char('z') => pending_action = Some(UiAction::RamFreeze),
                                    KeyCode::Char('r') => pending_action = Some(UiAction::RamResume),
                                    _ => {}
                                }
                            } else {
                                let vis_len = if group_mode {
                                    proc_groups.len()
                                } else {
                                    proc_indices.len()
                                };
                                match key.code {
                                    KeyCode::Esc | KeyCode::Char('q') => {
                                        pending_action = Some(UiAction::CloseModal)
                                    }
                                    KeyCode::Up | KeyCode::Char('w') => {
                                        selected_proc = selected_proc.saturating_sub(1);
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        if vis_len > 0 {
                                            selected_proc = (selected_proc + 1).min(vis_len - 1);
                                        }
                                    }
                                    KeyCode::PageUp => {
                                        selected_proc = selected_proc.saturating_sub(8)
                                    }
                                    KeyCode::PageDown => {
                                        if vis_len > 0 {
                                            selected_proc = (selected_proc + 8).min(vis_len - 1);
                                        }
                                    }
                                    KeyCode::Home => selected_proc = 0,
                                    KeyCode::End => {
                                        if vis_len > 0 {
                                            selected_proc = vis_len - 1;
                                        }
                                    }
                                    KeyCode::Tab => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(filter_preset.next()))
                                    }
                                    KeyCode::BackTab => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(filter_preset.prev()))
                                    }
                                    KeyCode::Char('1') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::All))
                                    }
                                    KeyCode::Char('2') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::Dev))
                                    }
                                    KeyCode::Char('3') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::Ai))
                                    }
                                    KeyCode::Char('4') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::Vm))
                                    }
                                    KeyCode::Char('5') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::Orphan))
                                    }
                                    KeyCode::Char('6') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::Frozen))
                                    }
                                    KeyCode::Char('7') => {
                                        pending_action =
                                            Some(UiAction::RamSetPreset(ProcFilterPreset::Ports))
                                    }
                                    KeyCode::Char(' ') => {
                                        pending_action = Some(UiAction::RamToggleCheck)
                                    }
                                    KeyCode::Char('a') => {
                                        pending_action = Some(UiAction::RamSelectAllVisible)
                                    }
                                    KeyCode::Char('g') => {
                                        pending_action = Some(UiAction::RamToggleGroup)
                                    }
                                    KeyCode::Enter | KeyCode::Char('i') => {
                                        pending_action = Some(UiAction::RamInspect)
                                    }
                                    KeyCode::Char('s') => {
                                        pending_action = Some(UiAction::RamToggleSort)
                                    }
                                    KeyCode::Char('/') => {
                                        pending_action = Some(UiAction::RamStartFilter)
                                    }
                                    KeyCode::Char('k') => pending_action = Some(UiAction::RamTerm),
                                    KeyCode::Char('K') => pending_action = Some(UiAction::RamKill),
                                    KeyCode::Char('z') => pending_action = Some(UiAction::RamFreeze),
                                    KeyCode::Char('r') => pending_action = Some(UiAction::RamResume),
                                    KeyCode::Char('R') => {
                                        pending_action = Some(UiAction::RamResumeAll)
                                    }
                                    _ => {}
                                }
                            }
                        }
                        ActiveModal::DiskDetail => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                pending_action = Some(UiAction::CloseModal)
                            }
                            KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('w') => {
                                junk_selected = junk_selected.saturating_sub(1)
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                if !dev_junk.is_empty() {
                                    junk_selected = (junk_selected + 1).min(dev_junk.len() - 1);
                                }
                            }
                            KeyCode::Char('r') => pending_action = Some(UiAction::DiskRescan),
                            _ => {}
                        },
                        ActiveModal::NetDetail => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                pending_action = Some(UiAction::CloseModal)
                            }
                            KeyCode::Up | KeyCode::Char('w') => {
                                selected_port = selected_port.saturating_sub(1)
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                if !snapshot.listening_ports.is_empty() {
                                    selected_port =
                                        (selected_port + 1).min(snapshot.listening_ports.len() - 1);
                                }
                            }
                            KeyCode::Char('r') => pending_action = Some(UiAction::NetRefresh),
                            KeyCode::Char('k') => pending_action = Some(UiAction::NetTermPort),
                            _ => {}
                        },
                        ActiveModal::FanControl => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('v') => {
                                pending_action = Some(UiAction::CloseModal)
                            }
                            KeyCode::Char('1') | KeyCode::Char('a') => {
                                pending_action = Some(UiAction::FanSetAuto)
                            }
                            KeyCode::Char('2') | KeyCode::Char('s') => {
                                pending_action = Some(UiAction::FanSetSmart)
                            }
                            KeyCode::Char('3') | KeyCode::Char('b') => {
                                pending_action = Some(UiAction::FanSetBoost)
                            }
                            KeyCode::Char('4') | KeyCode::Char('m') => {
                                pending_action = Some(UiAction::FanSetManual)
                            }
                            KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Right | KeyCode::Up => {
                                pending_action = Some(UiAction::FanStepUp)
                            }
                            KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Left | KeyCode::Down => {
                                pending_action = Some(UiAction::FanStepDown)
                            }
                            _ => {}
                        },
                    }
                    }
                }
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::Down(MouseButton::Left) => {
                        if let Some(act) = hits.hit_test(mouse.column, mouse.row) {
                            pending_action = Some(act);
                            dirty = true;
                        }
                    }
                    MouseEventKind::ScrollUp => match modal {
                        ActiveModal::CpuDetail => {
                            cpu_scroll = cpu_scroll.saturating_sub(2);
                            dirty = true;
                        }
                        ActiveModal::SystemInfo => {
                            sys_scroll = sys_scroll.saturating_sub(2);
                            dirty = true;
                        }
                        ActiveModal::HelpGuide => {
                            help_scroll = help_scroll.saturating_sub(2);
                            dirty = true;
                        }
                        ActiveModal::RamFreeUp => {
                            selected_proc = selected_proc.saturating_sub(2);
                            dirty = true;
                        }
                        ActiveModal::DiskDetail => {
                            junk_selected = junk_selected.saturating_sub(2);
                            dirty = true;
                        }
                        ActiveModal::NetDetail => {
                            selected_port = selected_port.saturating_sub(2);
                            dirty = true;
                        }
                        _ => {}
                    },
                    MouseEventKind::ScrollDown => match modal {
                        ActiveModal::CpuDetail => {
                            let max_s = snapshot.cpu.per_core_pct.len().saturating_sub(1) as u16;
                            cpu_scroll = (cpu_scroll + 2).min(max_s);
                            dirty = true;
                        }
                        ActiveModal::SystemInfo => {
                            sys_scroll = (sys_scroll + 2).min(30);
                            dirty = true;
                        }
                        ActiveModal::HelpGuide => {
                            help_scroll = (help_scroll + 2).min(40);
                            dirty = true;
                        }
                        ActiveModal::RamFreeUp if inspect_target.is_none() => {
                            let vis_len = if group_mode {
                                proc_groups.len()
                            } else {
                                proc_indices.len()
                            };
                            if vis_len > 0 {
                                selected_proc = (selected_proc + 2).min(vis_len - 1);
                                dirty = true;
                            }
                        }
                        ActiveModal::DiskDetail if !dev_junk.is_empty() => {
                            junk_selected = (junk_selected + 2).min(dev_junk.len() - 1);
                            dirty = true;
                        }
                        ActiveModal::NetDetail if !snapshot.listening_ports.is_empty() => {
                            selected_port =
                                (selected_port + 2).min(snapshot.listening_ports.len() - 1);
                            dirty = true;
                        }
                        _ => {}
                    },
                    // Ignore MouseEventKind::Moved so idle cursor movement causes zero redraws
                    _ => {}
                },
                _ => {}
            }
        }

        // Unified Action Dispatcher — identical behavior for clicks and keyboard!
        if let Some(action) = pending_action {
            match action {
                UiAction::Quit => break,
                UiAction::CloseModal => {
                    if pending_confirm.is_some() {
                        pending_confirm = None;
                    } else if inspect_target.is_some() {
                        inspect_target = None;
                    } else {
                        modal = ActiveModal::None;
                        filtering = false;
                        filter.clear();
                        filter.shrink_to_fit();
                        filter_preset = ProcFilterPreset::All;
                        checked_pids.clear();
                        checked_pids.shrink_to_fit();
                        ram_banner = None;
                        cpu_scroll = 0;
                        sys_scroll = 0;
                        help_scroll = 0;
                        // Reclaim all transient modal/scan memory immediately upon returning to Dashboard
                        snapshot.top_processes.clear();
                        snapshot.top_processes.shrink_to_fit();
                        snapshot.listening_ports.clear();
                        snapshot.listening_ports.shrink_to_fit();
                        proc_indices.clear();
                        proc_indices.shrink_to_fit();
                        proc_groups.clear();
                        proc_groups.shrink_to_fit();
                        if !junk_scanning {
                            dev_junk.clear();
                            dev_junk.shrink_to_fit();
                            junk_scanned = false;
                        }
                        collector.ram.release_scan_buffers();
                        #[cfg(all(target_os = "linux", target_env = "gnu"))]
                        unsafe {
                            libc::malloc_trim(0);
                        }
                    }
                }
                UiAction::ConfirmCancel => {
                    pending_confirm = None;
                }
                UiAction::ConfirmOk => {
                    if let Some(req) = pending_confirm.take() {
                        let lbl = if req.sig == libc::SIGKILL {
                            "SIGKILL"
                        } else {
                            "SIGTERM"
                        };
                        apply_batch_signal(
                            &mut collector,
                            &mut snapshot,
                            req.targets,
                            &mut checked_pids,
                            req.sig,
                            lbl,
                            lang,
                            &mut session_freed_bytes,
                            &mut ram_banner,
                            &mut toast,
                        );
                        inspect_target = None;
                    }
                }
                UiAction::ToggleLang => {
                    lang = lang.toggle();
                    let mut cfg = AppConfig::load();
                    cfg.lang = lang;
                    let _ = cfg.save();
                    toast = Some((
                        if lang.is_zh() {
                            "已切换为通俗中文界面（已保存配置）".to_string()
                        } else {
                            "Switched to English UI (saved)".to_string()
                        },
                        ToastKind::Info,
                        Instant::now(),
                    ));
                }
                UiAction::OpenCpu => {
                    cpu_scroll = 0;
                    modal = ActiveModal::CpuDetail;
                }
                UiAction::OpenGpu => modal = ActiveModal::GpuDetail,
                UiAction::OpenRam => {
                    collector.update_in_place(&mut snapshot, true);
                    ram_banner = None;
                    inspect_target = None;
                    modal = ActiveModal::RamFreeUp;
                    selected_proc = 0;
                }
                UiAction::OpenDisk => {
                    modal = ActiveModal::DiskDetail;
                    if !junk_scanned && !junk_scanning {
                        start_junk_scan(&junk_tx, &mut junk_scanning);
                    }
                }
                UiAction::OpenNet => {
                    collector.update_in_place(&mut snapshot, true);
                    modal = ActiveModal::NetDetail;
                    selected_port = 0;
                }
                UiAction::OpenFan => {
                    fan_status = None;
                    modal = ActiveModal::FanControl;
                }
                UiAction::FanSetAuto => {
                    match collector.apply_fan_control(&snapshot, FanControlMode::Auto) {
                        Ok(msg) => {
                            fan_mode = FanControlMode::Auto;
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                        Err(e) => {
                            fan_status = Some((e, ToastKind::Warn));
                        }
                    }
                }
                UiAction::FanSetSmart => {
                    match collector.apply_fan_control(&snapshot, FanControlMode::Smart) {
                        Ok(msg) => {
                            fan_mode = FanControlMode::Smart;
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                        Err(e) => {
                            fan_status = Some((e, ToastKind::Warn));
                        }
                    }
                }
                UiAction::FanSetBoost => {
                    match collector.apply_fan_control(&snapshot, FanControlMode::Boost) {
                        Ok(msg) => {
                            fan_mode = FanControlMode::Boost;
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                        Err(e) => {
                            fan_status = Some((e, ToastKind::Warn));
                        }
                    }
                }
                UiAction::FanSetManual => {
                    let target = FanControlMode::Manual(fan_manual_pct);
                    match collector.apply_fan_control(&snapshot, target) {
                        Ok(msg) => {
                            fan_mode = target;
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                        Err(e) => {
                            fan_status = Some((e, ToastKind::Warn));
                        }
                    }
                }
                UiAction::FanStepUp => {
                    fan_manual_pct = (fan_manual_pct.saturating_add(10)).min(100);
                    let target = FanControlMode::Manual(fan_manual_pct);
                    match collector.apply_fan_control(&snapshot, target) {
                        Ok(msg) => {
                            fan_mode = target;
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                        Err(e) => {
                            fan_status = Some((e, ToastKind::Warn));
                        }
                    }
                }
                UiAction::FanStepDown => {
                    fan_manual_pct = fan_manual_pct.saturating_sub(10).max(20);
                    let target = FanControlMode::Manual(fan_manual_pct);
                    match collector.apply_fan_control(&snapshot, target) {
                        Ok(msg) => {
                            fan_mode = target;
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                        Err(e) => {
                            fan_status = Some((e, ToastKind::Warn));
                        }
                    }
                }
                UiAction::OpenSystem => {
                    sys_scroll = 0;
                    modal = ActiveModal::SystemInfo;
                }
                UiAction::OpenHelp => {
                    help_scroll = 0;
                    modal = ActiveModal::HelpGuide;
                }
                UiAction::CycleTheme => {
                    theme_kind = theme_kind.next();
                    let mut cfg = AppConfig::load();
                    cfg.theme = theme_kind;
                    let _ = cfg.save();
                    toast = Some((
                        format!("Theme switched to {} (saved)", theme_kind.name()),
                        ToastKind::Info,
                        Instant::now(),
                    ));
                }
                UiAction::ToggleCompact => compact = !compact,
                UiAction::TogglePause => paused = !paused,
                UiAction::RamToggleCheck => {
                    let vis_len = if group_mode {
                        toggle_check_group_at(
                            &proc_groups,
                            selected_proc,
                            &mut checked_pids,
                            &mut ram_banner,
                        );
                        proc_groups.len()
                    } else {
                        toggle_check_at(
                            &snapshot,
                            &proc_indices,
                            selected_proc,
                            &mut checked_pids,
                            &mut ram_banner,
                        );
                        proc_indices.len()
                    };
                    if selected_proc + 1 < vis_len {
                        selected_proc += 1;
                    }
                }
                UiAction::RamSelectAllVisible => {
                    let visible_killable: Vec<i32> = proc_indices
                        .iter()
                        .map(|&idx| &snapshot.top_processes[idx])
                        .filter(|p| !p.is_protected)
                        .map(|p| p.pid)
                        .collect();
                    let all_checked = !visible_killable.is_empty()
                        && visible_killable.iter().all(|pid| checked_pids.contains(pid));
                    if all_checked {
                        for pid in &visible_killable {
                            checked_pids.remove(pid);
                        }
                    } else {
                        for pid in &visible_killable {
                            checked_pids.insert(*pid);
                        }
                    }
                }
                UiAction::RamToggleGroup => {
                    group_mode = !group_mode;
                    selected_proc = 0;
                    inspect_target = None;
                }
                UiAction::RamSetPreset(p) => {
                    filter_preset = p;
                    selected_proc = 0;
                    inspect_target = None;
                }
                UiAction::RamInspect => {
                    if group_mode {
                        if let Some(g) = proc_groups.get(selected_proc) {
                            let top_pid = g
                                .member_indices
                                .iter()
                                .filter_map(|&idx| snapshot.top_processes.get(idx))
                                .max_by_key(|p| p.phys_footprint)
                                .map(|p| p.pid);
                            let top_pid_info = top_pid.map(inspect_process);
                            inspect_target = Some(RamInspectTarget::Group {
                                group_name: g.name.clone(),
                                top_pid_info,
                            });
                        }
                    } else if let Some(&real_idx) = proc_indices.get(selected_proc) {
                        let pid = snapshot.top_processes[real_idx].pid;
                        let info = inspect_process(pid);
                        inspect_target = Some(RamInspectTarget::Process { pid, info });
                    }
                }
                UiAction::RamCloseInspect => {
                    inspect_target = None;
                }
                UiAction::RamSelectRow(idx, clicked_cb) => {
                    let vis_len = if group_mode {
                        proc_groups.len()
                    } else {
                        proc_indices.len()
                    };
                    if idx < vis_len {
                        selected_proc = idx;
                        if clicked_cb {
                            if group_mode {
                                toggle_check_group_at(
                                    &proc_groups,
                                    idx,
                                    &mut checked_pids,
                                    &mut ram_banner,
                                );
                            } else {
                                toggle_check_at(
                                    &snapshot,
                                    &proc_indices,
                                    idx,
                                    &mut checked_pids,
                                    &mut ram_banner,
                                );
                            }
                        }
                    }
                }
                UiAction::RamToggleSort => {
                    sort_mode = match sort_mode {
                        SortMode::Memory => SortMode::Cpu,
                        SortMode::Cpu => SortMode::DiskIo,
                        SortMode::DiskIo => SortMode::Growth,
                        SortMode::Growth => SortMode::PidOrTasks,
                        SortMode::PidOrTasks => SortMode::User,
                        SortMode::User => SortMode::Command,
                        SortMode::Command => SortMode::Ports,
                        SortMode::Ports => SortMode::Memory,
                    };
                    sort_asc = matches!(sort_mode, SortMode::User | SortMode::Command | SortMode::Ports);
                    selected_proc = 0;
                }
                UiAction::RamSortBy(target) => {
                    if sort_mode == target {
                        sort_asc = !sort_asc;
                    } else {
                        sort_mode = target;
                        sort_asc = matches!(
                            target,
                            SortMode::User | SortMode::Command | SortMode::Ports
                        );
                    }
                    selected_proc = 0;
                }
                UiAction::RamStartFilter => filtering = true,
                UiAction::RamTerm => {
                    let (targets, summary) = resolve_ram_signal_targets(
                        &snapshot,
                        &proc_indices,
                        &proc_groups,
                        group_mode,
                        selected_proc,
                        &checked_pids,
                        inspect_target.as_ref(),
                        lang,
                    );
                    if !targets.is_empty() {
                        if targets.iter().all(|&(pid, _)| collector.ram.is_pid_protected(pid)) {
                            ram_banner = Some(FreeUpBanner {
                                title: if lang.is_zh() {
                                    "受保护的系统进程".to_string()
                                } else {
                                    "PROTECTED [SYS]".to_string()
                                },
                                detail: if lang.is_zh() {
                                    "系统/终端核心进程不可关闭，以防黑屏或断连".to_string()
                                } else {
                                    "Protected system/terminal processes cannot be closed".to_string()
                                },
                                kind: ToastKind::Warn,
                            });
                        } else {
                            let est_bytes = targets.iter().map(|&(_, b)| b).sum();
                            pending_confirm = Some(ConfirmSignalRequest {
                                sig: libc::SIGTERM,
                                target_summary: summary,
                                targets,
                                est_bytes,
                            });
                        }
                    }
                }
                UiAction::RamKill => {
                    let (targets, summary) = resolve_ram_signal_targets(
                        &snapshot,
                        &proc_indices,
                        &proc_groups,
                        group_mode,
                        selected_proc,
                        &checked_pids,
                        inspect_target.as_ref(),
                        lang,
                    );
                    if !targets.is_empty() {
                        if targets.iter().all(|&(pid, _)| collector.ram.is_pid_protected(pid)) {
                            ram_banner = Some(FreeUpBanner {
                                title: if lang.is_zh() {
                                    "受保护的系统进程".to_string()
                                } else {
                                    "PROTECTED [SYS]".to_string()
                                },
                                detail: if lang.is_zh() {
                                    "系统/终端核心进程不可关闭，以防黑屏或断连".to_string()
                                } else {
                                    "Protected system/terminal processes cannot be closed".to_string()
                                },
                                kind: ToastKind::Warn,
                            });
                        } else {
                            let est_bytes = targets.iter().map(|&(_, b)| b).sum();
                            pending_confirm = Some(ConfirmSignalRequest {
                                sig: libc::SIGKILL,
                                target_summary: summary,
                                targets,
                                est_bytes,
                            });
                        }
                    }
                }
                UiAction::RamFreeze => {
                    let (targets, _) = resolve_ram_signal_targets(
                        &snapshot,
                        &proc_indices,
                        &proc_groups,
                        group_mode,
                        selected_proc,
                        &checked_pids,
                        inspect_target.as_ref(),
                        lang,
                    );
                    apply_batch_signal(
                        &mut collector,
                        &mut snapshot,
                        targets,
                        &mut checked_pids,
                        libc::SIGSTOP,
                        "FREEZE",
                        lang,
                        &mut session_freed_bytes,
                        &mut ram_banner,
                        &mut toast,
                    );
                }
                UiAction::RamResume => {
                    let (targets, _) = resolve_ram_signal_targets(
                        &snapshot,
                        &proc_indices,
                        &proc_groups,
                        group_mode,
                        selected_proc,
                        &checked_pids,
                        inspect_target.as_ref(),
                        lang,
                    );
                    apply_batch_signal(
                        &mut collector,
                        &mut snapshot,
                        targets,
                        &mut checked_pids,
                        libc::SIGCONT,
                        "RESUME",
                        lang,
                        &mut session_freed_bytes,
                        &mut ram_banner,
                        &mut toast,
                    );
                }
                UiAction::RamResumeAll => {
                    let n = collector.ram.resume_all_frozen();
                    collector.update_in_place(&mut snapshot, true);
                    ram_banner = Some(FreeUpBanner {
                        title: "✓ RESUME COMPLETE".to_string(),
                        detail: format!("Restored {} frozen process(es) via SIGCONT", n),
                        kind: ToastKind::Success,
                    });
                    toast = Some((
                        format!("✓ Resumed {} frozen process(es)", n),
                        ToastKind::Success,
                        Instant::now(),
                    ));
                }
                UiAction::DiskRescan => {
                    if !junk_scanning {
                        start_junk_scan(&junk_tx, &mut junk_scanning);
                    }
                }
                UiAction::DiskSelectRow(idx) => {
                    if idx < dev_junk.len() {
                        junk_selected = idx;
                    }
                }
                UiAction::NetRefresh => {
                    collector.update_in_place(&mut snapshot, true);
                }
                UiAction::NetSelectPort(idx) => {
                    if idx < snapshot.listening_ports.len() {
                        selected_port = idx;
                    }
                }
                UiAction::NetTermPort => {
                    if let Some(lp) = snapshot.listening_ports.get(selected_port).cloned() {
                        match collector.ram.send_signal(lp.pid, libc::SIGTERM) {
                            Ok(()) => {
                                std::thread::sleep(Duration::from_millis(120));
                                collector.update_in_place(&mut snapshot, true);
                                toast = Some((
                                    format!(
                                        "✓ Sent SIGTERM to {} (PID {}, port :{})",
                                        lp.process_name, lp.pid, lp.port
                                    ),
                                    ToastKind::Success,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                toast = Some((
                                    format!("Blocked/Failed: {}", e),
                                    ToastKind::Warn,
                                    Instant::now(),
                                ));
                            }
                        }
                    }
                }
            }
            dirty = true;
        }

        if last_tick.elapsed() >= tick_rate {
            last_tick = Instant::now();
            if !paused {
                tick_count = tick_count.wrapping_add(1);
                // Only scan processes/sockets when user actually opens Free Up or Net/Ports
                let refresh_procs =
                    matches!(modal, ActiveModal::RamFreeUp | ActiveModal::NetDetail);
                collector.update_in_place(&mut snapshot, refresh_procs);
                // Keep Smart thermal curve & >=92°C safety override updated live every tick
                if !matches!(fan_mode, FanControlMode::Auto) {
                    if let Ok(msg) = collector.apply_fan_control(&snapshot, fan_mode) {
                        if modal == ActiveModal::FanControl {
                            fan_status = Some((format!("✓ {}", msg), ToastKind::Success));
                        }
                    }
                }
                history.push(&snapshot);
                dirty = true;

                if let Some(alert_msg) =
                    evaluate_alert(&snapshot, opts.alert_ram_gb, opts.alert_temp_c)
                {
                    let should_notify = last_alert_notify
                        .map(|t| t.elapsed() >= Duration::from_secs(60))
                        .unwrap_or(true);
                    if should_notify {
                        last_alert_notify = Some(Instant::now());
                        let _ = io::stdout().write_all(b"\x07");
                        let _ = io::stdout().flush();
                        send_macos_notification("vitals Alert", &alert_msg);
                    }
                }
            }
        }
    }

    let frozen_left = collector.ram.frozen_pids.len();
    drop(_guard);
    if frozen_left > 0 {
        eprintln!(
            "Note: {} process(es) remain frozen (SIGSTOP). Run `vitals resume --all` to resume.",
            frozen_left
        );
    }
    Ok(())
}

fn toggle_check_at(
    snap: &SystemSnapshot,
    proc_indices: &[usize],
    vis_idx: usize,
    checked_pids: &mut HashSet<i32>,
    ram_banner: &mut Option<FreeUpBanner>,
) {
    let Some(&real_idx) = proc_indices.get(vis_idx) else {
        return;
    };
    let p = &snap.top_processes[real_idx];
    if !p.is_protected {
        if !checked_pids.remove(&p.pid) {
            checked_pids.insert(p.pid);
        }
    } else {
        *ram_banner = Some(FreeUpBanner {
            title: "PROTECTED [SYS]".to_string(),
            detail: format!(
                "{} (PID {}) is a protected system/terminal process",
                p.name, p.pid
            ),
            kind: ToastKind::Warn,
        });
    }
}

fn toggle_check_group_at(
    groups: &[ProcessGroup],
    vis_idx: usize,
    checked_pids: &mut HashSet<i32>,
    ram_banner: &mut Option<FreeUpBanner>,
) {
    let Some(g) = groups.get(vis_idx) else {
        return;
    };
    if g.is_protected || g.killable_pids.is_empty() {
        *ram_banner = Some(FreeUpBanner {
            title: "PROTECTED [SYS]".to_string(),
            detail: format!(
                "Group {} contains only protected system/terminal processes",
                g.name
            ),
            kind: ToastKind::Warn,
        });
        return;
    }
    let all_checked = g
        .killable_pids
        .iter()
        .all(|pid| checked_pids.contains(pid));
    if all_checked {
        for pid in &g.killable_pids {
            checked_pids.remove(pid);
        }
    } else {
        for pid in &g.killable_pids {
            checked_pids.insert(*pid);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_ram_signal_targets(
    snapshot: &SystemSnapshot,
    proc_indices: &[usize],
    proc_groups: &[ProcessGroup],
    group_mode: bool,
    selected_proc: usize,
    checked_pids: &HashSet<i32>,
    inspect: Option<&RamInspectTarget>,
    lang: Lang,
) -> (Vec<(i32, u64)>, String) {
    let zh = lang.is_zh();
    if let Some(target) = inspect {
        return match target {
            RamInspectTarget::Process { pid, .. } => snapshot
                .top_processes
                .iter()
                .find(|p| p.pid == *pid)
                .map(|p| (vec![(p.pid, p.phys_footprint)], format!("{} (PID {})", p.name, p.pid)))
                .unwrap_or_default(),
            RamInspectTarget::Group { group_name, .. } => proc_groups
                .iter()
                .find(|g| g.name == *group_name)
                .map(|g| {
                    let list: Vec<(i32, u64)> = g
                        .member_indices
                        .iter()
                        .filter_map(|&idx| snapshot.top_processes.get(idx))
                        .filter(|p| !p.is_protected)
                        .map(|p| (p.pid, p.phys_footprint))
                        .collect();
                    let label = if zh {
                        format!("{}（{} 个进程）", g.name, list.len())
                    } else {
                        format!("{} ({} procs)", g.name, list.len())
                    };
                    (list, label)
                })
                .unwrap_or_default(),
        };
    }

    if !checked_pids.is_empty() {
        let list: Vec<(i32, u64)> = snapshot
            .top_processes
            .iter()
            .filter(|p| checked_pids.contains(&p.pid))
            .map(|p| (p.pid, p.phys_footprint))
            .collect();
        let label = if zh {
            format!("已勾选的 {} 个进程", list.len())
        } else {
            format!("{} selected process(es)", list.len())
        };
        return (list, label);
    }

    if group_mode {
        if let Some(g) = proc_groups.get(selected_proc) {
            let killable: Vec<(i32, u64)> = g
                .member_indices
                .iter()
                .filter_map(|&idx| snapshot.top_processes.get(idx))
                .filter(|p| !p.is_protected)
                .map(|p| (p.pid, p.phys_footprint))
                .collect();
            if !killable.is_empty() {
                let label = if zh {
                    format!("{}（{} 个进程）", g.name, killable.len())
                } else {
                    format!("{} ({} procs)", g.name, killable.len())
                };
                return (killable, label);
            }
            if let Some(&idx) = g.member_indices.first() {
                let p = &snapshot.top_processes[idx];
                return (vec![(p.pid, p.phys_footprint)], g.name.clone());
            }
        }
        return (Vec::new(), String::new());
    }

    if let Some(&idx) = proc_indices.get(selected_proc) {
        let p = &snapshot.top_processes[idx];
        (
            vec![(p.pid, p.phys_footprint)],
            format!("{} (PID {})", p.name, p.pid),
        )
    } else {
        (Vec::new(), String::new())
    }
}

pub fn evaluate_alert(
    snap: &SystemSnapshot,
    alert_ram_gb: Option<f64>,
    alert_temp_c: Option<f32>,
) -> Option<String> {
    let mut alerts = Vec::new();
    if let Some(lim_gb) = alert_ram_gb {
        let used_gb = snap.ram.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        if used_gb >= lim_gb {
            alerts.push(format!("RAM {:.1}G >= {:.1}G", used_gb, lim_gb));
        }
    }
    if let Some(lim_c) = alert_temp_c {
        if let Some(cur_c) = snap.cpu.temp_c {
            if cur_c >= lim_c {
                alerts.push(format!("CPU {:.1}°C >= {:.1}°C", cur_c, lim_c));
            }
        }
    }
    if alerts.is_empty() {
        None
    } else {
        Some(alerts.join(" · "))
    }
}

pub fn send_macos_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let safe_title = title.replace('"', "'");
        let safe_body = body.replace('"', "'");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            safe_body, safe_title
        );
        std::thread::spawn(move || {
            let _ = std::process::Command::new("osascript")
                .arg("-e")
                .arg(script)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let t = title.to_string();
            let b = body.to_string();
            std::thread::spawn(move || {
                let _ = std::process::Command::new("notify-send")
                    .arg(&t)
                    .arg(&b)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            });
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (title, body);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_batch_signal(
    collector: &mut SystemCollector,
    snapshot: &mut SystemSnapshot,
    targets: Vec<(i32, u64)>,
    checked_pids: &mut HashSet<i32>,
    sig: i32,
    action_label: &str,
    lang: Lang,
    session_freed_bytes: &mut u64,
    ram_banner: &mut Option<FreeUpBanner>,
    toast: &mut Option<(String, ToastKind, Instant)>,
) {
    if targets.is_empty() {
        return;
    }

    let zh = lang.is_zh();
    let before_ram = snapshot.ram.used_bytes;
    let mut ok_count = 0usize;
    let mut est_bytes = 0u64;
    let mut last_err: Option<String> = None;

    for (pid, footprint) in targets {
        match collector.ram.send_signal(pid, sig) {
            Ok(()) => {
                ok_count += 1;
                est_bytes = est_bytes.saturating_add(footprint);
            }
            Err(e) => last_err = Some(e),
        }
    }
    checked_pids.clear();

    if ok_count > 0 {
        if sig == libc::SIGTERM || sig == libc::SIGKILL {
            std::thread::sleep(Duration::from_millis(200));
        }
        collector.update_in_place(snapshot, true);
        let after_ram = snapshot.ram.used_bytes;
        let actual_drop = before_ram.saturating_sub(after_ram);

        let (title, detail) = match sig {
            libc::SIGTERM | libc::SIGKILL => {
                *session_freed_bytes =
                    session_freed_bytes.saturating_add(actual_drop.max(est_bytes));
                if zh {
                    let delta_str = if actual_drop >= 5 * 1024 * 1024 {
                        format!("已释放 {}", format_gib(actual_drop))
                    } else {
                        format!("预计释放 ~{}", format_gib(est_bytes))
                    };
                    (
                        "✓ 内存清理完成".to_string(),
                        format!(
                            "{} · 已关闭 {} 个进程 · 内存 {} → {}",
                            delta_str,
                            ok_count,
                            format_gib(before_ram),
                            format_gib(after_ram)
                        ),
                    )
                } else {
                    let delta_str = if actual_drop >= 5 * 1024 * 1024 {
                        format!("Reclaimed {} now", format_gib(actual_drop))
                    } else {
                        format!("Targeted ~{}", format_gib(est_bytes))
                    };
                    (
                        "✓ MEMORY FREE UP COMPLETE".to_string(),
                        format!(
                            "{} · {} sent to {} proc(s) · RAM {} → {}",
                            delta_str,
                            action_label,
                            ok_count,
                            format_gib(before_ram),
                            format_gib(after_ram)
                        ),
                    )
                }
            }
            libc::SIGSTOP => {
                *session_freed_bytes = session_freed_bytes.saturating_add(est_bytes);
                if zh {
                    (
                        "✓ 已暂时休眠".to_string(),
                        format!(
                            "已暂停 {} 个进程 (~{}) · 随时按 [R] 可恢复运行",
                            ok_count,
                            format_gib(est_bytes)
                        ),
                    )
                } else {
                    (
                        "✓ PROCESSES FROZEN".to_string(),
                        format!(
                            "Paused {} proc(s) (~{}) · macOS will compress cold pages · Press [R] to resume",
                            ok_count,
                            format_gib(est_bytes)
                        ),
                    )
                }
            }
            _ => {
                if zh {
                    (
                        "✓ 已恢复运行".to_string(),
                        format!("已恢复 {} 个休眠进程", ok_count),
                    )
                } else {
                    (
                        "✓ RESUME COMPLETE".to_string(),
                        format!("Restored {} process(es) via SIGCONT", ok_count),
                    )
                }
            }
        };

        *ram_banner = Some(FreeUpBanner {
            title: title.clone(),
            detail: detail.clone(),
            kind: ToastKind::Success,
        });
        *toast = Some((
            format!("{} · {}", title, detail),
            ToastKind::Success,
            Instant::now(),
        ));
    } else if let Some(err) = last_err {
        *ram_banner = Some(FreeUpBanner {
            title: if zh {
                "操作已拦截".to_string()
            } else {
                "ACTION BLOCKED".to_string()
            },
            detail: err.clone(),
            kind: ToastKind::Warn,
        });
        *toast = Some((
            format!("Blocked/Failed: {}", err),
            ToastKind::Warn,
            Instant::now(),
        ));
    }
}

/// Zero-clone index view into `snap.top_processes` (reuses caller's `out` Vec).
fn fill_visible_proc_indices(
    snap: &SystemSnapshot,
    preset: ProcFilterPreset,
    sort_mode: SortMode,
    sort_asc: bool,
    filter: &str,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim_start_matches(':').to_ascii_lowercase();
    for (idx, p) in snap.top_processes.iter().enumerate() {
        if !preset.matches(p) {
            continue;
        }
        if q.is_empty()
            || p.name.to_ascii_lowercase().contains(&q)
            || p.app_group.to_ascii_lowercase().contains(&q)
            || p.user.to_ascii_lowercase().contains(&q)
            || p.pid.to_string().contains(&q)
            || p.ports.iter().any(|port| port.to_string().contains(&q))
        {
            out.push(idx);
        }
    }

    out.sort_by(|&a, &b| {
        let pa = &snap.top_processes[a];
        let pb = &snap.top_processes[b];
        let ord = match sort_mode {
            SortMode::Memory => pa.phys_footprint.cmp(&pb.phys_footprint),
            SortMode::Cpu => pa
                .cpu_pct
                .partial_cmp(&pb.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortMode::DiskIo => {
                let io_a = pa.disk_read_bps + pa.disk_write_bps;
                let io_b = pb.disk_read_bps + pb.disk_write_bps;
                io_a.partial_cmp(&io_b).unwrap_or(std::cmp::Ordering::Equal)
            }
            SortMode::Growth => pa.mem_delta_bytes.cmp(&pb.mem_delta_bytes),
            SortMode::PidOrTasks => pa.pid.cmp(&pb.pid),
            SortMode::User => pa
                .user
                .to_ascii_lowercase()
                .cmp(&pb.user.to_ascii_lowercase()),
            SortMode::Command => pa
                .name
                .to_ascii_lowercase()
                .cmp(&pb.name.to_ascii_lowercase()),
            SortMode::Ports => {
                let port_a = pa.ports.first().copied().unwrap_or(u16::MAX);
                let port_b = pb.ports.first().copied().unwrap_or(u16::MAX);
                port_a.cmp(&port_b)
            }
        };
        let directed = if sort_asc { ord } else { ord.reverse() };
        directed.then_with(|| pb.phys_footprint.cmp(&pa.phys_footprint))
    });
}

/// Aggregate visible processes into macOS App Family groups (e.g. Chrome + all Renderer/GPU helpers).
pub fn build_process_groups(
    snap: &SystemSnapshot,
    proc_indices: &[usize],
    sort_mode: SortMode,
    sort_asc: bool,
    out: &mut Vec<ProcessGroup>,
) {
    out.clear();
    let mut map: HashMap<&str, usize> = HashMap::with_capacity(32);

    for &idx in proc_indices {
        let p = &snap.top_processes[idx];
        let key = p.app_group.as_str();
        let proc_io = p.disk_read_bps + p.disk_write_bps;
        if let Some(&gi) = map.get(key) {
            let g = &mut out[gi];
            g.member_indices.push(idx);
            g.pids.push(p.pid);
            if !p.user.is_empty() && g.user != p.user && !g.user.ends_with('+') {
                if g.user.is_empty() {
                    g.user = p.user.clone();
                } else {
                    g.user.push('+');
                }
            }
            if !p.is_protected {
                g.killable_pids.push(p.pid);
                g.is_protected = false;
            }
            g.total_footprint = g.total_footprint.saturating_add(p.phys_footprint);
            g.total_cpu_pct += p.cpu_pct;
            g.total_disk_io_bps += proc_io;
            g.total_mem_delta_bytes = g.total_mem_delta_bytes.saturating_add(p.mem_delta_bytes);
            for &port in &p.ports {
                if !g.ports.contains(&port) {
                    g.ports.push(port);
                }
            }
            g.is_dev |= p.is_dev;
            g.is_ai |= p.is_ai;
            g.is_vm |= p.is_vm;
            g.is_orphan |= p.is_orphan;
            g.is_frozen |= p.is_frozen;
        } else {
            let gi = out.len();
            map.insert(key, gi);
            out.push(ProcessGroup {
                name: p.app_group.clone(),
                user: p.user.clone(),
                member_indices: vec![idx],
                pids: vec![p.pid],
                killable_pids: if p.is_protected {
                    Vec::new()
                } else {
                    vec![p.pid]
                },
                total_footprint: p.phys_footprint,
                total_cpu_pct: p.cpu_pct,
                total_disk_io_bps: proc_io,
                total_mem_delta_bytes: p.mem_delta_bytes,
                ports: p.ports.clone(),
                is_dev: p.is_dev,
                is_ai: p.is_ai,
                is_vm: p.is_vm,
                is_orphan: p.is_orphan,
                is_frozen: p.is_frozen,
                is_protected: p.is_protected,
            });
        }
    }

    out.sort_by(|a, b| {
        let ord = match sort_mode {
            SortMode::Memory => a.total_footprint.cmp(&b.total_footprint),
            SortMode::Cpu => a
                .total_cpu_pct
                .partial_cmp(&b.total_cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortMode::DiskIo => a
                .total_disk_io_bps
                .partial_cmp(&b.total_disk_io_bps)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortMode::Growth => a.total_mem_delta_bytes.cmp(&b.total_mem_delta_bytes),
            SortMode::PidOrTasks => a.pids.len().cmp(&b.pids.len()),
            SortMode::User => a
                .user
                .to_ascii_lowercase()
                .cmp(&b.user.to_ascii_lowercase()),
            SortMode::Command => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
            SortMode::Ports => {
                let port_a = a.ports.first().copied().unwrap_or(u16::MAX);
                let port_b = b.ports.first().copied().unwrap_or(u16::MAX);
                port_a.cmp(&port_b)
            }
        };
        let directed = if sort_asc { ord } else { ord.reverse() };
        directed.then_with(|| b.total_footprint.cmp(&a.total_footprint))
    });
}

fn start_junk_scan(tx: &mpsc::Sender<Vec<DevJunkEntry>>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_dev_junk();
        let _ = tx_clone.send(found);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{
        BatteryMetrics, CpuMetrics, DiskMetrics, FanInfo, FanMetrics, GpuMetrics, ListeningPort,
        MemoryPressure, NetInterfaceInfo, NetMetrics, OsInfo, ProcessEntry, RamMetrics,
        ThermalState, VolumeInfo,
    };
    use ratatui::backend::TestBackend;

    fn sample_snapshot() -> SystemSnapshot {
        SystemSnapshot {
            os: OsInfo {
                os_name: "macOS 27.3".to_string(),
                os_build: "Build 26D50".to_string(),
                kernel_version: "Darwin 26.3.0".to_string(),
                arch: "arm64 (Apple Silicon)".to_string(),
                hostname: "nova.local".to_string(),
                model: "Mac16,10".to_string(),
                username: "dev".to_string(),
                shell: "/bin/zsh".to_string(),
                terminal: "iTerm.app".to_string(),
                cpu_summary: "Apple M3 Pro (12 cores: 6P+6E)".to_string(),
                total_ram_bytes: 18 * 1024 * 1024 * 1024,
                boot_time_str: "2026-12-07 06:00:00".to_string(),
                timezone: "EST (UTC-05:00)".to_string(),
            },
            cpu: CpuMetrics {
                chip_name: "Apple M3 Pro".to_string(),
                user_pct: 32.0,
                system_pct: 10.0,
                idle_pct: 58.0,
                temp_c: Some(52.4),
                thermal_state: ThermalState::Nominal,
                core_count: 12,
                p_core_count: Some(6),
                e_core_count: Some(6),
                per_core_pct: vec![12.0, 18.0, 8.0, 24.0, 15.0, 9.0, 64.0, 72.0, 48.0, 55.0, 81.0, 39.0],
                load_avg: [2.14, 1.88, 1.62],
                uptime_secs: 2 * 86400 + 5 * 3600 + 18 * 60,
            },
            gpu: GpuMetrics {
                chip_name: "Apple M3 Pro".to_string(),
                core_count: Some(18),
                die_core_slots: Some(20),
                mgpu_count: Some(2),
                gp_count: Some(2),
                gpu_gen: Some(15),
                metal_plugin: Some("AGXMetalG15X".to_string()),
                core_masks: vec![0x3FF, 0x1FF],
                device_pct: 28.0,
                render_pct: 21.0,
                tiler_pct: 7.0,
                temp_c: Some(49.0),
                in_use_mem_bytes: 1_800_000_000,
                alloc_mem_bytes: 4_200_000_000,
                pb_size_bytes: 64 * 1024 * 1024,
                tiled_scene_bytes: 128 * 1024 * 1024,
                split_scene_count: 0,
                recovery_count: 0,
                last_submit_pid: Some(4821),
            },
            disk: DiskMetrics {
                volume_name: "Macintosh HD".to_string(),
                used_bytes: 285_000_000_000,
                total_bytes: 500_000_000_000,
                read_bytes_per_sec: 1_500_000.0,
                write_bytes_per_sec: 640_000.0,
                ssd_temp_c: Some(41.0),
                ssd_health_pct: Some(98),
                ssd_tbw_tb: Some(18.42),
                smart_status: Some("Verified".to_string()),
                volumes: vec![
                    VolumeInfo {
                        name: "Macintosh HD".to_string(),
                        mount_point: "/System/Volumes/Data".to_string(),
                        fs_type: "apfs".to_string(),
                        used_bytes: 285_000_000_000,
                        total_bytes: 500_000_000_000,
                        is_internal: true,
                    },
                    VolumeInfo {
                        name: "Samsung T9".to_string(),
                        mount_point: "/Volumes/Samsung T9".to_string(),
                        fs_type: "exfat".to_string(),
                        used_bytes: 1_200_000_000_000,
                        total_bytes: 2_000_000_000_000,
                        is_internal: false,
                    },
                ],
            },
            ram: RamMetrics {
                used_bytes: 14_500_000_000,
                total_bytes: 18 * 1024 * 1024 * 1024,
                app_bytes: 8_200_000_000,
                wired_bytes: 3_400_000_000,
                compressed_bytes: 2_900_000_000,
                swap_used_bytes: 1_100_000_000,
                swap_total_bytes: 4 * 1024 * 1024 * 1024,
                pageins_per_sec: 2.0,
                pageouts_per_sec: 0.0,
                decompressions_per_sec: 1.0,
                pressure: MemoryPressure::Normal,
            },
            battery: Some(BatteryMetrics {
                charge_pct: 84.0,
                is_charging: true,
                external_connected: true,
                fully_charged: false,
                power_watts: Some(14.6),
                adapter_watts: Some(67.0),
                health_pct: Some(96.0),
                cycle_count: Some(112),
                temp_c: Some(31.2),
                time_remaining_mins: Some(45),
            }),
            fan: FanMetrics {
                fans: vec![FanInfo {
                    index: 0,
                    rpm: 2150.0,
                    min_rpm: Some(1200.0),
                    max_rpm: Some(5500.0),
                    target_rpm: Some(2200.0),
                    manual_mode: false,
                }],
            },
            net: NetMetrics {
                down_bytes_per_sec: 2_400_000.0,
                up_bytes_per_sec: 320_000.0,
                local_ip: "100.88.12.5".to_string(),
                primary_iface: "en0".to_string(),
                interfaces: vec![
                    NetInterfaceInfo {
                        name: "en0".to_string(),
                        ipv4: Some("192.168.1.42".to_string()),
                        rx_bytes: 12_400_000_000,
                        tx_bytes: 3_100_000_000,
                        is_up: true,
                    },
                    NetInterfaceInfo {
                        name: "utun4".to_string(),
                        ipv4: Some("100.88.12.5".to_string()),
                        rx_bytes: 1_200_000_000,
                        tx_bytes: 420_000_000,
                        is_up: true,
                    },
                ],
            },
            top_processes: vec![
                ProcessEntry {
                    pid: 4821,
                    ppid: 1,
                    user: "dev".to_string(),
                    name: "node".to_string(),
                    app_group: "node".to_string(),
                    phys_footprint: 2_600_000_000,
                    cpu_pct: 14.3,
                    disk_read_bps: 12_500_000.0,
                    disk_write_bps: 4_200_000.0,
                    mem_delta_bytes: 95_000_000,
                    ports: vec![3000, 5173],
                    is_dev: true,
                    is_ai: false,
                    is_vm: false,
                    is_orphan: true,
                    is_frozen: false,
                    is_protected: false,
                },
                ProcessEntry {
                    pid: 5100,
                    ppid: 1,
                    user: "dev".to_string(),
                    name: "ollama_llama_server".to_string(),
                    app_group: "Ollama".to_string(),
                    phys_footprint: 6_400_000_000,
                    cpu_pct: 38.5,
                    disk_read_bps: 500_000.0,
                    disk_write_bps: 100_000.0,
                    mem_delta_bytes: 12_000_000,
                    ports: vec![11434],
                    is_dev: true,
                    is_ai: true,
                    is_vm: false,
                    is_orphan: false,
                    is_frozen: false,
                    is_protected: false,
                },
                ProcessEntry {
                    pid: 6201,
                    ppid: 1,
                    user: "dev".to_string(),
                    name: "Google Chrome".to_string(),
                    app_group: "Google Chrome".to_string(),
                    phys_footprint: 900_000_000,
                    cpu_pct: 5.0,
                    disk_read_bps: 2_000_000.0,
                    disk_write_bps: 1_000_000.0,
                    mem_delta_bytes: 40_000_000,
                    ports: vec![],
                    is_dev: false,
                    is_ai: false,
                    is_vm: false,
                    is_orphan: false,
                    is_frozen: false,
                    is_protected: false,
                },
                ProcessEntry {
                    pid: 6202,
                    ppid: 6201,
                    user: "dev".to_string(),
                    name: "Google Chrome Helper (Renderer)".to_string(),
                    app_group: "Google Chrome".to_string(),
                    phys_footprint: 1_500_000_000,
                    cpu_pct: 8.2,
                    disk_read_bps: 3_000_000.0,
                    disk_write_bps: 2_000_000.0,
                    mem_delta_bytes: 180_000_000,
                    ports: vec![],
                    is_dev: false,
                    is_ai: false,
                    is_vm: false,
                    is_orphan: false,
                    is_frozen: false,
                    is_protected: false,
                },
                ProcessEntry {
                    pid: 7001,
                    ppid: 1,
                    user: "dev".to_string(),
                    name: "OrbStack Helper".to_string(),
                    app_group: "OrbStack".to_string(),
                    phys_footprint: 2_100_000_000,
                    cpu_pct: 3.1,
                    disk_read_bps: 25_000_000.0,
                    disk_write_bps: 18_000_000.0,
                    mem_delta_bytes: -15_000_000,
                    ports: vec![],
                    is_dev: false,
                    is_ai: false,
                    is_vm: true,
                    is_orphan: false,
                    is_frozen: false,
                    is_protected: false,
                },
                ProcessEntry {
                    pid: 312,
                    ppid: 1,
                    user: "_windowserver".to_string(),
                    name: "WindowServer".to_string(),
                    app_group: "WindowServer".to_string(),
                    phys_footprint: 1_100_000_000,
                    cpu_pct: 4.1,
                    disk_read_bps: 0.0,
                    disk_write_bps: 0.0,
                    mem_delta_bytes: 0,
                    ports: vec![],
                    is_dev: false,
                    is_ai: false,
                    is_vm: false,
                    is_orphan: false,
                    is_frozen: false,
                    is_protected: true,
                },
            ],
            listening_ports: vec![
                ListeningPort {
                    port: 3000,
                    bind_addr: "127.0.0.1".to_string(),
                    pid: 4821,
                    process_name: "node".to_string(),
                    phys_footprint: 2_600_000_000,
                    is_dev: true,
                    is_protected: false,
                },
                ListeningPort {
                    port: 5173,
                    bind_addr: "0.0.0.0".to_string(),
                    pid: 4821,
                    process_name: "node".to_string(),
                    phys_footprint: 2_600_000_000,
                    is_dev: true,
                    is_protected: false,
                },
            ],
        }
    }

    fn buffer_to_text(buf: &ratatui::buffer::Buffer) -> String {
        let mut out = String::new();
        for y in 0..buf.area.height {
            let mut x = 0u16;
            while x < buf.area.width {
                let sym = buf[(x, y)].symbol();
                out.push_str(sym);
                let step = crate::ui::actions::display_width(sym).max(1);
                x = x.saturating_add(step);
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn render_mobile_and_desktop_sizes_without_panic() {
        let snap = sample_snapshot();
        let mut history = TelemetryHistory::new();
        for _ in 0..20 {
            history.push(&snap);
        }
        let theme = ThemeKind::Glass.palette();
        let junk = vec![DevJunkEntry {
            path: "/Users/dev/project/node_modules".to_string(),
            kind: "node_modules".to_string(),
            size_bytes: 1_500_000_000,
        }];
        let mut proc_indices = Vec::new();
        fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut proc_indices);
        let mut proc_groups = Vec::new();
        build_process_groups(&snap, &proc_indices, SortMode::Memory, false, &mut proc_groups);
        let checked = HashSet::from([4821]);
        let inspect_sample = RamInspectTarget::Process {
            pid: 4821,
            info: crate::state::ProcessInspectInfo {
                exe_path: "/opt/homebrew/bin/node".to_string(),
                cmdline: "node ./node_modules/.bin/vite --port 5173".to_string(),
                cwd: "/Users/dev/webapp".to_string(),
                uptime_secs: Some(3720),
                thread_count: Some(14),
                open_fds: Some(68),
                disk_read_bytes: 420_000_000,
                disk_write_bytes: 128_000_000,
                wired_bytes: 16_000_000,
            },
        };

        let sizes = [
            (32, 16),
            (38, 34),
            (42, 40),
            (46, 26),
            (54, 38),
            (72, 22),
            (120, 38),
        ];

        for &(w, h) in &sizes {
            for lang in [Lang::Zh, Lang::En] {
                let backend = TestBackend::new(w, h);
                let mut terminal = Terminal::new(backend).unwrap();
                let mut hits = HitMap::with_capacity(64);
                let mut ram_ts = TableState::default().with_selected(Some(0));
                let mut disk_ts = TableState::default().with_selected(Some(0));
                let mut net_ts = TableState::default().with_selected(Some(0));

                // Dashboard (normal + compact)
                for compact in [false, true] {
                    terminal
                        .draw(|f| {
                            render_dashboard(
                                f,
                                f.area(),
                                &snap,
                                &history,
                                &theme,
                                lang,
                                FocusCard::Ram,
                                1,
                                false,
                                compact,
                                None,
                                0,
                                None,
                                &mut hits,
                            );
                        })
                        .unwrap();
                    let rendered = buffer_to_text(terminal.backend().buffer());
                    assert!(rendered.contains("vitals"), "missing header at {}x{}", w, h);
                    if w >= 38 && h >= 14 {
                        assert!(
                            rendered.contains("[q]"),
                            "Quit button clipped at {}x{} ({:?}):\n{}",
                            w,
                            h,
                            lang,
                            rendered
                        );
                    }
                }

                // All 6 modals
                terminal
                    .draw(|f| render_cpu_modal(f, f.area(), &snap, 0, lang, &theme, &mut hits))
                    .unwrap();
                assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

                terminal
                    .draw(|f| render_gpu_modal(f, f.area(), &snap, lang, &theme, &mut hits))
                    .unwrap();
                assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

                // RAM modal: flat mode, group mode, inspector overlay, confirm dialog
                for group_mode in [false, true] {
                    let ram_ctx = RamModalContext {
                        proc_indices: &proc_indices,
                        groups: &proc_groups,
                        group_mode,
                        preset: ProcFilterPreset::All,
                        checked_pids: &checked,
                        sort_mode: SortMode::Memory,
                        sort_asc: false,
                        filter: "",
                        filtering: false,
                        banner: None,
                        session_freed_bytes: 0,
                        inspect: None,
                        confirm: None,
                        lang,
                    };
                    terminal
                        .draw(|f| {
                            render_ram_modal(f, f.area(), &snap, &mut ram_ts, &ram_ctx, &theme, &mut hits)
                        })
                        .unwrap();
                    let ram_text = buffer_to_text(terminal.backend().buffer());
                    if group_mode {
                        assert!(ram_text.contains("Ollama"), "RAM group modal missing Ollama at {}x{}", w, h);
                    } else {
                        assert!(ram_text.contains("ollama"), "RAM flat modal missing ollama at {}x{}", w, h);
                    }
                    assert!(ram_text.contains("[Esc]"), "RAM modal clipped Esc at {}x{} ({:?}):\n{}", w, h, lang, ram_text);
                }

                let confirm_sample = ConfirmSignalRequest {
                    sig: libc::SIGTERM,
                    target_summary: "Google Chrome (2)".to_string(),
                    targets: vec![(6201, 900_000_000), (6202, 1_500_000_000)],
                    est_bytes: 2_400_000_000,
                };
                let insp_ctx = RamModalContext {
                    proc_indices: &proc_indices,
                    groups: &proc_groups,
                    group_mode: false,
                    preset: ProcFilterPreset::All,
                    checked_pids: &checked,
                    sort_mode: SortMode::Memory,
                    sort_asc: false,
                    filter: "",
                    filtering: false,
                    banner: None,
                    session_freed_bytes: 0,
                    inspect: Some(&inspect_sample),
                    confirm: None,
                    lang,
                };
                terminal
                    .draw(|f| {
                        render_ram_modal(f, f.area(), &snap, &mut ram_ts, &insp_ctx, &theme, &mut hits)
                    })
                    .unwrap();
                let insp_text = buffer_to_text(terminal.backend().buffer());
                assert!(insp_text.contains("vite"), "Inspector missing cmdline at {}x{}", w, h);
                assert!(insp_text.contains("[Esc]"), "Inspector missing Back at {}x{}", w, h);

                let conf_ctx = RamModalContext {
                    inspect: None,
                    confirm: Some(&confirm_sample),
                    ..insp_ctx
                };
                terminal
                    .draw(|f| {
                        render_ram_modal(f, f.area(), &snap, &mut ram_ts, &conf_ctx, &theme, &mut hits)
                    })
                    .unwrap();
                let conf_text = buffer_to_text(terminal.backend().buffer());
                assert!(conf_text.contains("Google Chrome"), "Confirm missing target at {}x{}", w, h);

                terminal
                    .draw(|f| {
                        render_disk_modal(
                            f,
                            f.area(),
                            &snap,
                            &junk,
                            false,
                            &mut disk_ts,
                            lang,
                            &theme,
                            &mut hits,
                        )
                    })
                    .unwrap();
                assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

                terminal
                    .draw(|f| {
                        render_net_modal(
                            f,
                            f.area(),
                            &snap,
                            &mut net_ts,
                            lang,
                            &theme,
                            None,
                            &mut hits,
                        )
                    })
                    .unwrap();
                let net_text = buffer_to_text(terminal.backend().buffer());
                assert!(net_text.contains(":3000"), "Net modal missing port at {}x{}", w, h);
                assert!(net_text.contains("[Esc]"), "Net modal clipped Esc at {}x{}", w, h);

                terminal
                    .draw(|f| render_system_modal(f, f.area(), &snap, 0, lang, &theme, &mut hits))
                    .unwrap();
                assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

                terminal
                    .draw(|f| render_help_modal(f, f.area(), 0, lang, &theme, &mut hits))
                    .unwrap();
                assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));
            }
        }
    }

    #[test]
    fn test_app_grouping_presets_and_live_inspect() {
        let snap = sample_snapshot();
        // Verify derive_app_group extracts outermost .app bundle cleanly
        assert_eq!(
            crate::collectors::ram::derive_app_group(
                "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)",
                "Google Chrome Helper (Renderer)"
            ),
            "Google Chrome"
        );
        assert_eq!(
            crate::collectors::ram::derive_app_group("/usr/local/bin/ollama_llama_server", "ollama_llama_server"),
            "Ollama"
        );

        // Verify AI & VM filter presets
        let mut idx = Vec::new();
        fill_visible_proc_indices(&snap, ProcFilterPreset::Ai, SortMode::Memory, false, "", &mut idx);
        assert_eq!(idx.len(), 1);
        assert_eq!(snap.top_processes[idx[0]].name, "ollama_llama_server");

        fill_visible_proc_indices(&snap, ProcFilterPreset::Vm, SortMode::Memory, false, "", &mut idx);
        assert_eq!(idx.len(), 1);
        assert_eq!(snap.top_processes[idx[0]].name, "OrbStack Helper");

        // Verify Chrome grouping merges both Chrome processes
        fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut idx);
        let mut groups = Vec::new();
        build_process_groups(&snap, &idx, SortMode::Memory, false, &mut groups);
        let chrome = groups.iter().find(|g| g.name == "Google Chrome").unwrap();
        assert_eq!(chrome.pids.len(), 2);
        assert_eq!(chrome.total_footprint, 2_400_000_000);

        // Verify live inspect_process on current test process reads exe, cwd, threads & fds
        let me = unsafe { libc::getpid() };
        let info = inspect_process(me);
        assert_ne!(info.exe_path, "-");
        assert_ne!(info.cwd, "-");
        assert_ne!(info.cmdline, "-");
        assert!(info.thread_count.unwrap_or(0) >= 1);

        // Verify multi-column sorting (DiskIo, Growth, PidOrTasks, User, Command, asc/desc)
        fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::DiskIo, false, "", &mut idx);
        assert_eq!(snap.top_processes[idx[0]].name, "OrbStack Helper");
        build_process_groups(&snap, &idx, SortMode::DiskIo, false, &mut groups);
        assert_eq!(groups[0].name, "OrbStack");

        fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Growth, false, "", &mut idx);
        assert_eq!(snap.top_processes[idx[0]].name, "Google Chrome Helper (Renderer)");
        build_process_groups(&snap, &idx, SortMode::Growth, false, &mut groups);
        assert_eq!(groups[0].name, "Google Chrome");
        assert_eq!(groups[0].total_mem_delta_bytes, 220_000_000);

        build_process_groups(&snap, &idx, SortMode::PidOrTasks, false, &mut groups);
        assert_eq!(groups[0].name, "Google Chrome"); // 2 tasks > 1 task

        build_process_groups(&snap, &idx, SortMode::User, true, &mut groups);
        assert_eq!(groups[0].user, "_windowserver"); // '_' sorts before 'd'

        build_process_groups(&snap, &idx, SortMode::Command, true, &mut groups);
        assert_eq!(groups[0].name, "Google Chrome"); // 'G' first alphabetically
    }

    #[test]
    fn preview_mobile_42x40_screens() {
        let snap = sample_snapshot();
        let mut history = TelemetryHistory::new();
        for i in 0..30 {
            let mut s = snap.clone();
            s.cpu.user_pct = 15.0 + (i as f32 * 1.5) % 45.0;
            s.gpu.device_pct = 10.0 + (i as f32 * 2.0) % 35.0;
            s.net.down_bytes_per_sec = ((i % 7) as f64 + 1.0) * 400_000.0;
            history.push(&s);
        }
        let theme = ThemeKind::Glass.palette();
        let mut hits = HitMap::with_capacity(64);
        let backend = TestBackend::new(42, 40);
        let mut terminal = Terminal::new(backend).unwrap();

        let mut proc_indices = Vec::new();
        fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut proc_indices);
        let mut proc_groups = Vec::new();
        build_process_groups(&snap, &proc_indices, SortMode::Memory, false, &mut proc_groups);
        let checked = HashSet::from([4821]);
        let mut ram_ts = TableState::default().with_selected(Some(0));

        let ram_ctx = RamModalContext {
            proc_indices: &proc_indices,
            groups: &proc_groups,
            group_mode: true,
            preset: ProcFilterPreset::All,
            checked_pids: &checked,
            sort_mode: SortMode::Memory,
            sort_asc: false,
            filter: "",
            filtering: false,
            banner: None,
            session_freed_bytes: 0,
            inspect: None,
            confirm: None,
            lang: Lang::Zh,
        };
        terminal
            .draw(|f| {
                render_dashboard(
                    f,
                    f.area(),
                    &snap,
                    &history,
                    &theme,
                    Lang::Zh,
                    FocusCard::Ram,
                    1,
                    false,
                    false,
                    None,
                    0,
                    None,
                    &mut hits,
                )
            })
            .unwrap();
        println!("=== ZH MOBILE DASHBOARD 42x40 ===\n{}", buffer_to_text(terminal.backend().buffer()));

        terminal
            .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &ram_ctx, &theme, &mut hits))
            .unwrap();
        println!("=== ZH MOBILE RAM MODAL 42x40 ===\n{}", buffer_to_text(terminal.backend().buffer()));

        let confirm_sample = ConfirmSignalRequest {
            sig: libc::SIGTERM,
            target_summary: "Google Chrome（2 个进程）".to_string(),
            targets: vec![(6201, 900_000_000), (6202, 1_500_000_000)],
            est_bytes: 2_400_000_000,
        };
        let conf_ctx = RamModalContext {
            confirm: Some(&confirm_sample),
            ..ram_ctx
        };
        terminal
            .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &conf_ctx, &theme, &mut hits))
            .unwrap();
        println!("=== ZH MOBILE CONFIRM DIALOG 42x40 ===\n{}", buffer_to_text(terminal.backend().buffer()));
    }

    #[test]
    fn test_mobile_and_desktop_information_parity() {
        let snap = sample_snapshot();
        let mut history = TelemetryHistory::new();
        for _ in 0..10 {
            history.push(&snap);
        }
        let theme = ThemeKind::Glass.palette();
        let junk = vec![DevJunkEntry {
            path: "/Users/dev/project/node_modules".to_string(),
            kind: "node_modules".to_string(),
            size_bytes: 1_500_000_000,
        }];
        let mut proc_indices = Vec::new();
        fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut proc_indices);
        let mut proc_groups = Vec::new();
        build_process_groups(&snap, &proc_indices, SortMode::Memory, false, &mut proc_groups);
        let checked = HashSet::new();
        let inspect_sample = RamInspectTarget::Process {
            pid: 4821,
            info: crate::state::ProcessInspectInfo {
                exe_path: "/opt/homebrew/bin/node".to_string(),
                cmdline: "node ./node_modules/.bin/vite --port 5173".to_string(),
                cwd: "/Users/dev/webapp".to_string(),
                uptime_secs: Some(3720),
                thread_count: Some(14),
                open_fds: Some(68),
                disk_read_bytes: 420_000_000,
                disk_write_bytes: 128_000_000,
                wired_bytes: 16_000_000,
            },
        };

        let backend = TestBackend::new(42, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut hits = HitMap::with_capacity(64);
        let mut ram_ts = TableState::default().with_selected(Some(0));
        let mut disk_ts = TableState::default().with_selected(Some(0));
        let mut net_ts = TableState::default().with_selected(Some(0));

        // 1. Mobile Dashboard ZH parity — every desktop field present on 42x40!
        terminal
            .draw(|f| {
                render_dashboard(
                    f, f.area(), &snap, &history, &theme, Lang::Zh, FocusCard::Ram, 1, false,
                    false, None, 0, None, &mut hits,
                )
            })
            .unwrap();
        let dash = buffer_to_text(terminal.backend().buffer());
        for needle in [
            "macOS 27.3",
            "arm64",
            "nova.local",
            "2d 5h",
            "Apple M3 Pro",
            "18 核",
            "45m",
            "96%(112c)",
            "虚存",
            "充电中",
            "2个端口",
        ] {
            assert!(dash.contains(needle), "Mobile Dashboard missing '{}':\n{}", needle, dash);
        }
        assert!(
            !dash.contains("2.14 1.88 1.62")
                && !dash.contains("负载")
                && !dash.contains("Load")
                && !dash.contains("[e]导出")
                && !dash.contains("[e]Export")
                && !dash.contains("[e]Snap"),
            "Dashboard should not show Load or Export:\n{}",
            dash
        );

        // 2. Mobile RAM modal ZH parity — ALL 7 filter presets + 2-line rich rows (procs, CPU%, ports, RAM, tag)!
        let ram_ctx = RamModalContext {
            proc_indices: &proc_indices,
            groups: &proc_groups,
            group_mode: true,
            preset: ProcFilterPreset::All,
            checked_pids: &checked,
            sort_mode: SortMode::Memory,
            sort_asc: false,
            filter: "",
            filtering: false,
            banner: None,
            session_freed_bytes: 0,
            inspect: None,
            confirm: None,
            lang: Lang::Zh,
        };
        terminal
            .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &ram_ctx, &theme, &mut hits))
            .unwrap();
        let ram_txt = buffer_to_text(terminal.backend().buffer());
        for chip in ["1·全部:6", "2·开发:2", "3·AI:1", "4·虚机:1", "5·残留:1", "6·休眠:0", "7·端口:2"] {
            assert!(ram_txt.contains(chip), "Mobile RAM modal dropped filter chip '{}':\n{}", chip, ram_txt);
        }
        for needle in [":11434", ":3000,:5173", "38.5%", "14.3%", "2进程", "dev", "用途:", "解1/s", "[↵]详情"] {
            assert!(ram_txt.contains(needle), "Mobile RAM modal missing desktop field '{}':\n{}", needle, ram_txt);
        }

        // 3. Mobile Process Inspector parity (Threads, FDs, Disk Total, EXE, CWD, CMD)
        let insp_ctx = RamModalContext {
            group_mode: false,
            inspect: Some(&inspect_sample),
            ..ram_ctx
        };
        terminal
            .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &insp_ctx, &theme, &mut hits))
            .unwrap();
        let insp_txt = buffer_to_text(terminal.backend().buffer());
        for needle in ["线程:", "句柄(FD):", "磁盘累计:", "路径 ", "目录 ", "命令 "] {
            assert!(insp_txt.contains(needle), "Mobile Inspector missing '{}':\n{}", needle, insp_txt);
        }

        // 4. Mobile CPU modal parity — 2-column grid shows ALL 12 cores (E00..P11) simultaneously!
        terminal
            .draw(|f| render_cpu_modal(f, f.area(), &snap, 0, Lang::Zh, &theme, &mut hits))
            .unwrap();
        let cpu_txt = buffer_to_text(terminal.backend().buffer());
        for needle in ["散热正常", "负载", "E00", "P11", "电池与功耗", "健康", "循环", "预计剩余"] {
            assert!(cpu_txt.contains(needle), "Mobile CPU modal missing '{}':\n{}", needle, cpu_txt);
        }

        // 5. Mobile GPU modal parity — full load avg, GP count, mGPU mask, pipelines & guide
        terminal
            .draw(|f| render_gpu_modal(f, f.area(), &snap, Lang::Zh, &theme, &mut hits))
            .unwrap();
        let gpu_txt = buffer_to_text(terminal.backend().buffer());
        for needle in ["2GP", "2.14 1.88 1.62", "0x3FF", "几何", "显存"] {
            assert!(gpu_txt.contains(needle), "Mobile GPU modal missing '{}':\n{}", needle, gpu_txt);
        }

        // 6. Mobile Disk modal parity — volumes + 2-line dev cache rows (size, type, path) + guide
        terminal
            .draw(|f| render_disk_modal(f, f.area(), &snap, &junk, false, &mut disk_ts, Lang::Zh, &theme, &mut hits))
            .unwrap();
        let disk_txt = buffer_to_text(terminal.backend().buffer());
        for needle in ["Macintosh HD", "Samsung T9", "apfs", "exfat", "[node_modules]", "node_modules", "参数说明"] {
            assert!(disk_txt.contains(needle), "Mobile Disk modal missing '{}':\n{}", needle, disk_txt);
        }

        // 7. Mobile Net modal parity — 2-line interface rows + 2-line port rows (Port, Bind, PID, Process, RAM, Tag)
        terminal
            .draw(|f| render_net_modal(f, f.area(), &snap, &mut net_ts, Lang::Zh, &theme, None, &mut hits))
            .unwrap();
        let net_txt = buffer_to_text(terminal.backend().buffer());
        for needle in ["UP", "127.0.0.1", "0.0.0.0", "LAN", "PID 4821", "[开发]", "参数说明", "绑定地址"] {
            assert!(net_txt.contains(needle), "Mobile Net modal missing '{}':\n{}", needle, net_txt);
        }

        // 8. Mobile OS Info modal parity
        terminal
            .draw(|f| render_system_modal(f, f.area(), &snap, 0, Lang::Zh, &theme, &mut hits))
            .unwrap();
        let sys_txt = buffer_to_text(terminal.backend().buffer());
        for needle in ["macOS 27.3", "Darwin 26.3.0", "arm64", "Mac16,10", "nova.local", "EST"] {
            assert!(sys_txt.contains(needle), "Mobile OS modal missing '{}':\n{}", needle, sys_txt);
        }
    }
}

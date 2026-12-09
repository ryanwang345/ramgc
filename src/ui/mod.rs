pub mod actions;
pub mod cards;
pub mod modals;
pub mod stacked_chart;
pub mod theme;

use crate::collectors::disk::scan_dev_junk;
use crate::collectors::SystemCollector;
use crate::state::{format_gib, DevJunkEntry, SystemSnapshot, TelemetryHistory};
use crate::ui::actions::{HitMap, UiAction};
use crate::ui::cards::{render_dashboard, FocusCard, ToastKind};
use crate::ui::modals::{
    render_cpu_modal, render_disk_modal, render_gpu_modal, render_help_modal, render_net_modal,
    render_ram_modal, FreeUpBanner, SortMode,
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
use std::collections::HashSet;
use std::io::{self, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct TuiOptions {
    pub interval_ms: u64,
    pub theme: ThemeKind,
    pub compact: bool,
    pub alert_ram_gb: Option<f64>,
    pub alert_temp_c: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveModal {
    None,
    CpuDetail,
    GpuDetail,
    RamFreeUp,
    DiskDetail,
    NetDetail,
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

    let mut collector = SystemCollector::new();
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
    let mut hits = HitMap::with_capacity(64);

    // Zero-clone reusable index buffer for RAM Free Up table
    let mut proc_indices: Vec<usize> = Vec::with_capacity(80);
    let mut ram_table_state = TableState::default();
    let mut disk_table_state = TableState::default();
    let mut net_table_state = TableState::default();

    let mut selected_proc: usize = 0;
    let mut selected_port: usize = 0;
    let mut checked_pids: HashSet<i32> = HashSet::new();
    let mut sort_mode = SortMode::Memory;
    let mut filter = String::new();
    let mut filtering = false;
    let mut toast: Option<(String, ToastKind, Instant)> = None;
    let mut ram_banner: Option<FreeUpBanner> = None;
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

        // Only compute filtered/sorted indices & prune checked PIDs when RAM modal is open
        if modal == ActiveModal::RamFreeUp {
            fill_visible_proc_indices(&snapshot, sort_mode, &filter, &mut proc_indices);
            if proc_indices.is_empty() {
                selected_proc = 0;
                ram_table_state.select(None);
            } else {
                selected_proc = selected_proc.min(proc_indices.len() - 1);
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
                        render_cpu_modal(f, area, &snapshot, &theme, &mut hits);
                    }
                    ActiveModal::GpuDetail => {
                        render_gpu_modal(f, area, &snapshot, &theme, &mut hits);
                    }
                    ActiveModal::RamFreeUp => {
                        render_ram_modal(
                            f,
                            area,
                            &snapshot,
                            &proc_indices,
                            &mut ram_table_state,
                            &checked_pids,
                            sort_mode,
                            &filter,
                            filtering,
                            &theme,
                            ram_banner.as_ref(),
                            session_freed_bytes,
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
                            &theme,
                            toast_ref,
                            &mut hits,
                        );
                    }
                    ActiveModal::HelpGuide => {
                        render_help_modal(f, area, &theme, &mut hits);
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

                    match modal {
                        ActiveModal::None => match key.code {
                            KeyCode::Char('q') => pending_action = Some(UiAction::Quit),
                            KeyCode::Char('p') => pending_action = Some(UiAction::TogglePause),
                            KeyCode::Char('m') => pending_action = Some(UiAction::ToggleCompact),
                            KeyCode::Char('t') => pending_action = Some(UiAction::CycleTheme),
                            KeyCode::Tab => focus = focus.next(),
                            KeyCode::BackTab => focus = focus.prev(),
                            KeyCode::Enter => {
                                pending_action = match focus {
                                    FocusCard::Cpu | FocusCard::Fan => Some(UiAction::OpenCpu),
                                    FocusCard::Gpu => Some(UiAction::OpenGpu),
                                    FocusCard::Ram => Some(UiAction::OpenRam),
                                    FocusCard::Disk => Some(UiAction::OpenDisk),
                                    FocusCard::Net => Some(UiAction::OpenNet),
                                    FocusCard::None => None,
                                };
                            }
                            KeyCode::Char('c') => pending_action = Some(UiAction::OpenCpu),
                            KeyCode::Char('g') => pending_action = Some(UiAction::OpenGpu),
                            KeyCode::Char('f') => pending_action = Some(UiAction::OpenRam),
                            KeyCode::Char('d') => pending_action = Some(UiAction::OpenDisk),
                            KeyCode::Char('n') => pending_action = Some(UiAction::OpenNet),
                            KeyCode::Char('?') | KeyCode::Char('h') => {
                                pending_action = Some(UiAction::OpenHelp)
                            }
                            _ => {}
                        },
                        ActiveModal::CpuDetail => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                pending_action = Some(UiAction::CloseModal)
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
                        ActiveModal::HelpGuide => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => {
                                pending_action = Some(UiAction::CloseModal)
                            }
                            KeyCode::Char('c') => pending_action = Some(UiAction::OpenCpu),
                            KeyCode::Char('g') => pending_action = Some(UiAction::OpenGpu),
                            KeyCode::Char('f') => pending_action = Some(UiAction::OpenRam),
                            KeyCode::Char('d') => pending_action = Some(UiAction::OpenDisk),
                            KeyCode::Char('n') => pending_action = Some(UiAction::OpenNet),
                            _ => {}
                        },
                        ActiveModal::RamFreeUp => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                pending_action = Some(UiAction::CloseModal)
                            }
                            KeyCode::Up | KeyCode::Char('w') => {
                                selected_proc = selected_proc.saturating_sub(1);
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                if !proc_indices.is_empty() {
                                    selected_proc =
                                        (selected_proc + 1).min(proc_indices.len() - 1);
                                }
                            }
                            KeyCode::PageUp => selected_proc = selected_proc.saturating_sub(8),
                            KeyCode::PageDown => {
                                if !proc_indices.is_empty() {
                                    selected_proc =
                                        (selected_proc + 8).min(proc_indices.len() - 1);
                                }
                            }
                            KeyCode::Home => selected_proc = 0,
                            KeyCode::End => {
                                if !proc_indices.is_empty() {
                                    selected_proc = proc_indices.len() - 1;
                                }
                            }
                            KeyCode::Char(' ') => pending_action = Some(UiAction::RamToggleCheck),
                            KeyCode::Char('s') => pending_action = Some(UiAction::RamToggleSort),
                            KeyCode::Char('/') => pending_action = Some(UiAction::RamStartFilter),
                            KeyCode::Char('k') => pending_action = Some(UiAction::RamTerm),
                            KeyCode::Char('K') => pending_action = Some(UiAction::RamKill),
                            KeyCode::Char('z') => pending_action = Some(UiAction::RamFreeze),
                            KeyCode::Char('r') => pending_action = Some(UiAction::RamResume),
                            KeyCode::Char('R') => pending_action = Some(UiAction::RamResumeAll),
                            _ => {}
                        },
                        ActiveModal::DiskDetail => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                pending_action = Some(UiAction::CloseModal)
                            }
                            KeyCode::Up => junk_selected = junk_selected.saturating_sub(1),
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
                            KeyCode::Up => selected_port = selected_port.saturating_sub(1),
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
                        ActiveModal::RamFreeUp if !proc_indices.is_empty() => {
                            selected_proc = (selected_proc + 2).min(proc_indices.len() - 1);
                            dirty = true;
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
                    modal = ActiveModal::None;
                    filtering = false;
                    filter.clear();
                    checked_pids.clear();
                    ram_banner = None;
                }
                UiAction::OpenCpu => modal = ActiveModal::CpuDetail,
                UiAction::OpenGpu => modal = ActiveModal::GpuDetail,
                UiAction::OpenRam => {
                    collector.update_in_place(&mut snapshot, true);
                    ram_banner = None;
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
                UiAction::OpenHelp => modal = ActiveModal::HelpGuide,
                UiAction::CycleTheme => {
                    theme_kind = theme_kind.next();
                    toast = Some((
                        format!("Theme switched to {}", theme_kind.name()),
                        ToastKind::Info,
                        Instant::now(),
                    ));
                }
                UiAction::ToggleCompact => compact = !compact,
                UiAction::TogglePause => paused = !paused,
                UiAction::RamToggleCheck => {
                    toggle_check_at(
                        &snapshot,
                        &proc_indices,
                        selected_proc,
                        &mut checked_pids,
                        &mut ram_banner,
                    );
                    if selected_proc + 1 < proc_indices.len() {
                        selected_proc += 1;
                    }
                }
                UiAction::RamSelectRow(idx, clicked_cb) => {
                    if idx < proc_indices.len() {
                        selected_proc = idx;
                        if clicked_cb {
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
                UiAction::RamToggleSort => {
                    sort_mode = match sort_mode {
                        SortMode::Memory => SortMode::Cpu,
                        SortMode::Cpu => SortMode::Memory,
                    };
                }
                UiAction::RamStartFilter => filtering = true,
                UiAction::RamTerm => {
                    apply_batch_signal(
                        &mut collector,
                        &mut snapshot,
                        &proc_indices,
                        selected_proc,
                        &mut checked_pids,
                        libc::SIGTERM,
                        "SIGTERM",
                        &mut session_freed_bytes,
                        &mut ram_banner,
                        &mut toast,
                    );
                }
                UiAction::RamKill => {
                    apply_batch_signal(
                        &mut collector,
                        &mut snapshot,
                        &proc_indices,
                        selected_proc,
                        &mut checked_pids,
                        libc::SIGKILL,
                        "SIGKILL",
                        &mut session_freed_bytes,
                        &mut ram_banner,
                        &mut toast,
                    );
                }
                UiAction::RamFreeze => {
                    apply_batch_signal(
                        &mut collector,
                        &mut snapshot,
                        &proc_indices,
                        selected_proc,
                        &mut checked_pids,
                        libc::SIGSTOP,
                        "FREEZE",
                        &mut session_freed_bytes,
                        &mut ram_banner,
                        &mut toast,
                    );
                }
                UiAction::RamResume => {
                    apply_batch_signal(
                        &mut collector,
                        &mut snapshot,
                        &proc_indices,
                        selected_proc,
                        &mut checked_pids,
                        libc::SIGCONT,
                        "RESUME",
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
                        send_macos_notification("ramgc Alert", &alert_msg);
                    }
                }
            }
        }
    }

    let frozen_left = collector.ram.frozen_pids.len();
    drop(_guard);
    if frozen_left > 0 {
        eprintln!(
            "Note: {} process(es) remain frozen (SIGSTOP). Run `ramgc resume --all` to resume.",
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

#[allow(clippy::too_many_arguments)]
fn apply_batch_signal(
    collector: &mut SystemCollector,
    snapshot: &mut SystemSnapshot,
    proc_indices: &[usize],
    selected_proc: usize,
    checked_pids: &mut HashSet<i32>,
    sig: i32,
    action_label: &str,
    session_freed_bytes: &mut u64,
    ram_banner: &mut Option<FreeUpBanner>,
    toast: &mut Option<(String, ToastKind, Instant)>,
) {
    let targets: Vec<(i32, u64)> = if !checked_pids.is_empty() {
        proc_indices
            .iter()
            .map(|&idx| &snapshot.top_processes[idx])
            .filter(|p| checked_pids.contains(&p.pid))
            .map(|p| (p.pid, p.phys_footprint))
            .collect()
    } else if let Some(&idx) = proc_indices.get(selected_proc) {
        let p = &snapshot.top_processes[idx];
        vec![(p.pid, p.phys_footprint)]
    } else {
        return;
    };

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
            libc::SIGSTOP => {
                *session_freed_bytes = session_freed_bytes.saturating_add(est_bytes);
                (
                    "✓ PROCESSES FROZEN".to_string(),
                    format!(
                        "Paused {} proc(s) (~{}) · macOS will compress cold pages · Press [R] to resume",
                        ok_count,
                        format_gib(est_bytes)
                    ),
                )
            }
            _ => (
                "✓ RESUME COMPLETE".to_string(),
                format!("Restored {} process(es) via SIGCONT", ok_count),
            ),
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
            title: "ACTION BLOCKED".to_string(),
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
    sort_mode: SortMode,
    filter: &str,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim_start_matches(':').to_ascii_lowercase();
    for (idx, p) in snap.top_processes.iter().enumerate() {
        if q.is_empty()
            || p.name.to_ascii_lowercase().contains(&q)
            || p.pid.to_string().contains(&q)
            || p.ports.iter().any(|port| port.to_string().contains(&q))
        {
            out.push(idx);
        }
    }

    match sort_mode {
        SortMode::Memory => out.sort_by(|&a, &b| {
            snap.top_processes[b]
                .phys_footprint
                .cmp(&snap.top_processes[a].phys_footprint)
        }),
        SortMode::Cpu => out.sort_by(|&a, &b| {
            snap.top_processes[b]
                .cpu_pct
                .partial_cmp(&snap.top_processes[a].cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    snap.top_processes[b]
                        .phys_footprint
                        .cmp(&snap.top_processes[a].phys_footprint)
                })
        }),
    }
}

fn start_junk_scan(tx: &mpsc::Sender<Vec<DevJunkEntry>>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_dev_junk();
        let _ = tx_clone.send(found);
    });
}

pub mod cards;
pub mod modals;
pub mod stacked_chart;

use crate::collectors::disk::scan_dev_junk;
use crate::collectors::SystemCollector;
use crate::state::{DevJunkEntry, ProcessEntry, SystemSnapshot, TelemetryHistory};
use crate::ui::cards::{render_dashboard, HitBoxes};
use crate::ui::modals::{render_disk_modal, render_net_modal, render_ram_modal, SortMode};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;
use std::io;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveModal {
    None,
    RamFreeUp,
    DiskDetail,
    NetDetail,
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

pub fn run_tui(interval_ms: u64) -> io::Result<()> {
    // Ensure panic always restores bash/zsh terminal cleanly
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
    // Brief warm-up sleep so first CPU/Disk/Net diff is meaningful
    std::thread::sleep(Duration::from_millis(200));
    let mut snapshot = collector.sample(true);
    let mut history = TelemetryHistory::new();
    history.push(&snapshot);

    let tick_rate = Duration::from_millis(interval_ms.max(250));
    let mut last_tick = Instant::now();
    let mut paused = false;
    let mut modal = ActiveModal::None;
    let mut hits = HitBoxes::default();

    let mut selected_proc: usize = 0;
    let mut sort_mode = SortMode::Memory;
    let mut filter = String::new();
    let mut filtering = false;
    let mut status_msg: Option<(String, Instant)> = None;

    let mut dev_junk: Vec<DevJunkEntry> = Vec::new();
    let mut junk_scanned = false;
    let mut junk_scanning = false;
    let mut junk_selected: usize = 0;
    let (junk_tx, junk_rx) = mpsc::channel::<Vec<DevJunkEntry>>();

    loop {
        // Expire transient status messages after 4s
        if let Some((_, ts)) = &status_msg {
            if ts.elapsed() > Duration::from_secs(4) {
                status_msg = None;
            }
        }

        // Check async disk junk scan results
        if let Ok(found) = junk_rx.try_recv() {
            dev_junk = found;
            junk_scanned = true;
            junk_scanning = false;
            junk_selected = 0;
        }

        let visible_procs = filtered_sorted_procs(&snapshot, sort_mode, &filter);
        if !visible_procs.is_empty() && selected_proc >= visible_procs.len() {
            selected_proc = visible_procs.len() - 1;
        }

        let msg_ref = status_msg.as_ref().map(|(s, _)| s.as_str());
        terminal.draw(|f| {
            let area = f.area();
            hits = render_dashboard(f, area, &snapshot, &history, paused, msg_ref);
            match modal {
                ActiveModal::None => {}
                ActiveModal::RamFreeUp => {
                    render_ram_modal(
                        f,
                        area,
                        &snapshot,
                        &visible_procs,
                        selected_proc,
                        sort_mode,
                        &filter,
                        filtering,
                        msg_ref,
                    );
                }
                ActiveModal::DiskDetail => {
                    render_disk_modal(f, area, &dev_junk, junk_scanning, junk_selected);
                }
                ActiveModal::NetDetail => {
                    render_net_modal(f, area, &snapshot);
                }
            }
        })?;

        let timeout = tick_rate
            .checked_sub(last_tick.elapsed())
            .unwrap_or_else(|| Duration::from_millis(50))
            .min(Duration::from_millis(120));

        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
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
                            KeyCode::Char('q') => break,
                            KeyCode::Char('p') => paused = !paused,
                            KeyCode::Char('f') => {
                                snapshot = collector.sample(true);
                                modal = ActiveModal::RamFreeUp;
                                selected_proc = 0;
                            }
                            KeyCode::Char('d') => {
                                modal = ActiveModal::DiskDetail;
                                if !junk_scanned && !junk_scanning {
                                    start_junk_scan(&junk_tx, &mut junk_scanning);
                                }
                            }
                            KeyCode::Char('n') => modal = ActiveModal::NetDetail,
                            _ => {}
                        },
                        ActiveModal::RamFreeUp => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                modal = ActiveModal::None;
                                filter.clear();
                            }
                            KeyCode::Up | KeyCode::Char('w') => {
                                selected_proc = selected_proc.saturating_sub(1);
                            }
                            KeyCode::Down => {
                                if !visible_procs.is_empty() {
                                    selected_proc = (selected_proc + 1).min(visible_procs.len() - 1);
                                }
                            }
                            KeyCode::Char('s') => {
                                sort_mode = match sort_mode {
                                    SortMode::Memory => SortMode::Score,
                                    SortMode::Score => SortMode::Memory,
                                };
                            }
                            KeyCode::Char('/') => filtering = true,
                            KeyCode::Char('k') => {
                                if let Some(p) = visible_procs.get(selected_proc) {
                                    let res = collector.ram.send_signal(p.pid, libc::SIGTERM);
                                    set_action_status(&mut status_msg, "SIGTERM", p, res);
                                    snapshot = collector.sample(true);
                                }
                            }
                            KeyCode::Char('K') => {
                                if let Some(p) = visible_procs.get(selected_proc) {
                                    let res = collector.ram.send_signal(p.pid, libc::SIGKILL);
                                    set_action_status(&mut status_msg, "SIGKILL", p, res);
                                    snapshot = collector.sample(true);
                                }
                            }
                            KeyCode::Char('z') => {
                                if let Some(p) = visible_procs.get(selected_proc) {
                                    let res = collector.ram.send_signal(p.pid, libc::SIGSTOP);
                                    set_action_status(&mut status_msg, "FREEZE (SIGSTOP)", p, res);
                                    snapshot = collector.sample(true);
                                }
                            }
                            KeyCode::Char('r') => {
                                if let Some(p) = visible_procs.get(selected_proc) {
                                    let res = collector.ram.send_signal(p.pid, libc::SIGCONT);
                                    set_action_status(&mut status_msg, "RESUME (SIGCONT)", p, res);
                                    snapshot = collector.sample(true);
                                }
                            }
                            KeyCode::Char('R') => {
                                let n = collector.ram.resume_all_frozen();
                                status_msg = Some((
                                    format!("Resumed {} frozen process(es)", n),
                                    Instant::now(),
                                ));
                                snapshot = collector.sample(true);
                            }
                            _ => {}
                        },
                        ActiveModal::DiskDetail => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => modal = ActiveModal::None,
                            KeyCode::Up => junk_selected = junk_selected.saturating_sub(1),
                            KeyCode::Down => {
                                if !dev_junk.is_empty() {
                                    junk_selected = (junk_selected + 1).min(dev_junk.len() - 1);
                                }
                            }
                            KeyCode::Char('r') => {
                                if !junk_scanning {
                                    start_junk_scan(&junk_tx, &mut junk_scanning);
                                }
                            }
                            _ => {}
                        },
                        ActiveModal::NetDetail => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => modal = ActiveModal::None,
                            _ => {}
                        },
                    }
                }
                Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                    if modal == ActiveModal::None {
                        if point_in_rect(mouse.column, mouse.row, hits.free_up) {
                            snapshot = collector.sample(true);
                            modal = ActiveModal::RamFreeUp;
                            selected_proc = 0;
                        } else if point_in_rect(mouse.column, mouse.row, hits.disk_detail) {
                            modal = ActiveModal::DiskDetail;
                            if !junk_scanned && !junk_scanning {
                                start_junk_scan(&junk_tx, &mut junk_scanning);
                            }
                        } else if point_in_rect(mouse.column, mouse.row, hits.net_detail) {
                            modal = ActiveModal::NetDetail;
                        }
                    }
                }
                _ => {}
            }
        }

        if last_tick.elapsed() >= tick_rate {
            last_tick = Instant::now();
            if !paused {
                let need_procs = modal == ActiveModal::RamFreeUp;
                snapshot = collector.sample(need_procs);
                history.push(&snapshot);
            }
        }
    }

    // Safety: resume any processes frozen by this session before exiting?
    // Keep them frozen only if user explicitly intended, or print notice after exit.
    let frozen_left = collector.ram.frozen_pids.len();
    drop(_guard);
    if frozen_left > 0 {
        eprintln!(
            "Note: {} process(es) remain frozen (SIGSTOP). Use `kill -CONT <pid>` to resume.",
            frozen_left
        );
    }
    Ok(())
}

fn filtered_sorted_procs(
    snap: &SystemSnapshot,
    sort_mode: SortMode,
    filter: &str,
) -> Vec<ProcessEntry> {
    let q = filter.to_ascii_lowercase();
    let mut list: Vec<ProcessEntry> = snap
        .top_processes
        .iter()
        .filter(|p| {
            q.is_empty()
                || p.name.to_ascii_lowercase().contains(&q)
                || p.path.to_ascii_lowercase().contains(&q)
                || p.pid.to_string().contains(&q)
        })
        .cloned()
        .collect();

    match sort_mode {
        SortMode::Memory => list.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint)),
        SortMode::Score => list.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.phys_footprint.cmp(&a.phys_footprint))
        }),
    }
    list
}

fn start_junk_scan(tx: &mpsc::Sender<Vec<DevJunkEntry>>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_dev_junk();
        let _ = tx_clone.send(found);
    });
}

fn set_action_status(
    status_msg: &mut Option<(String, Instant)>,
    action: &str,
    p: &ProcessEntry,
    res: Result<(), String>,
) {
    let text = match res {
        Ok(()) => format!("Sent {} to {} (PID {})", action, p.name, p.pid),
        Err(e) => format!("Blocked/Failed: {}", e),
    };
    *status_msg = Some((text, Instant::now()));
}

fn point_in_rect(col: u16, row: u16, rect: Rect) -> bool {
    col >= rect.x && col < rect.x + rect.width && row >= rect.y && row < rect.y + rect.height
}

use crate::state::{
    format_gb_decimal, format_gib, format_gib_short, format_minutes, format_rate, format_uptime,
    SystemSnapshot, TelemetryHistory,
};
use crate::ui::actions::{render_button_bar, ActionButton, HitMap, UiAction};
use crate::ui::stacked_chart::{NetSparkline, SegmentedBar, StackedAreaChart};
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;

const FAN_SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusCard {
    None,
    Cpu,
    Gpu,
    Disk,
    Ram,
    Fan,
    Net,
}

impl FocusCard {
    pub fn next(self) -> Self {
        match self {
            FocusCard::None | FocusCard::Net => FocusCard::Cpu,
            FocusCard::Cpu => FocusCard::Gpu,
            FocusCard::Gpu => FocusCard::Disk,
            FocusCard::Disk => FocusCard::Ram,
            FocusCard::Ram => FocusCard::Fan,
            FocusCard::Fan => FocusCard::Net,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            FocusCard::None | FocusCard::Cpu => FocusCard::Net,
            FocusCard::Gpu => FocusCard::Cpu,
            FocusCard::Disk => FocusCard::Gpu,
            FocusCard::Ram => FocusCard::Disk,
            FocusCard::Fan => FocusCard::Ram,
            FocusCard::Net => FocusCard::Fan,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Warn,
}

#[allow(clippy::too_many_arguments)]
pub fn render_dashboard(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    focus: FocusCard,
    tick_count: u64,
    paused: bool,
    force_compact: bool,
    active_alert: Option<&str>,
    session_freed_bytes: u64,
    toast: Option<(&str, ToastKind)>,
    hits: &mut HitMap,
) {
    if theme.app_bg != Color::Reset {
        f.render_widget(Block::default().style(Style::default().bg(theme.app_bg)), area);
    }

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(8),
            Constraint::Length(1),
        ])
        .split(area);

    render_top_bar(f, outer[0], snap, theme, active_alert, hits);

    if force_compact || outer[1].width < 68 || outer[1].height < 18 {
        render_compact_hud(f, outer[1], snap, theme, hits);
        render_footer(f, outer[2], theme, paused, toast, hits);
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .horizontal_margin(1)
        .constraints([
            Constraint::Percentage(46),
            Constraint::Percentage(29),
            Constraint::Percentage(25),
        ])
        .split(outer[1]);

    let row0 = split_two_cols(rows[0]);
    let row1 = split_two_cols(rows[1]);
    let row2 = split_two_cols(rows[2]);

    render_cpu_card(f, row0[0], snap, history, theme, focus == FocusCard::Cpu, hits);
    render_gpu_card(f, row0[1], snap, history, theme, focus == FocusCard::Gpu, hits);
    render_disk_card(f, row1[0], snap, theme, focus == FocusCard::Disk, hits);
    render_ram_card(
        f,
        row1[1],
        snap,
        theme,
        focus == FocusCard::Ram,
        session_freed_bytes,
        hits,
    );
    render_fan_card(
        f,
        row2[0],
        snap,
        theme,
        focus == FocusCard::Fan,
        tick_count,
        hits,
    );
    render_net_card(f, row2[1], snap, history, theme, focus == FocusCard::Net, hits);

    render_footer(f, outer[2], theme, paused, toast, hits);
}

fn render_top_bar(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    active_alert: Option<&str>,
    hits: &mut HitMap,
) {
    let left_str = format!(
        " ramgc  │  Up {}  │  Load {:.2} {:.2} {:.2}",
        format_uptime(snap.cpu.uptime_secs),
        snap.cpu.load_avg[0],
        snap.cpu.load_avg[1],
        snap.cpu.load_avg[2]
    );

    let (right_str, right_style, right_action) = if let Some(alert) = active_alert {
        let act = if alert.contains("RAM") {
            UiAction::OpenRam
        } else {
            UiAction::OpenCpu
        };
        (
            format!("⚠ {} ", alert),
            Style::default()
                .fg(theme.red)
                .add_modifier(Modifier::BOLD),
            act,
        )
    } else if let Some(bat) = &snap.battery {
        let icon = if bat.is_charging {
            "⚡"
        } else if bat.external_connected {
            "🔌"
        } else {
            "🔋"
        };
        let watts = bat
            .power_watts
            .map(|w| format!(" · {:.1}W", w))
            .unwrap_or_default();
        let rem = bat
            .time_remaining_mins
            .filter(|_| !bat.fully_charged)
            .map(|m| format!(" · {}", format_minutes(m)))
            .unwrap_or_default();
        let health = match (bat.health_pct, bat.cycle_count) {
            (Some(h), Some(c)) => format!(" · {:.0}%({}c)", h, c),
            (Some(h), None) => format!(" · {:.0}%", h),
            _ => String::new(),
        };
        let color = if bat.charge_pct <= 15.0 && !bat.is_charging {
            theme.red
        } else if bat.is_charging {
            theme.green
        } else {
            theme.teal
        };
        (
            format!("{} {:.0}%{}{}{} ", icon, bat.charge_pct, watts, rem, health),
            Style::default().fg(color),
            UiAction::OpenCpu,
        )
    } else {
        (
            "AC Power ".to_string(),
            Style::default().fg(theme.text_muted),
            UiAction::OpenNet,
        )
    };

    let right_len = (right_str.chars().count() as u16).min(area.width.saturating_sub(1));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(
        Paragraph::new(Span::styled(left_str, Style::default().fg(theme.text_muted))),
        cols[0],
    );
    f.render_widget(
        Paragraph::new(Span::styled(right_str, right_style)).alignment(Alignment::Right),
        cols[1],
    );
    hits.push(cols[0], UiAction::OpenCpu);
    hits.push(cols[1], right_action);
}

fn render_compact_hud(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let block = Block::default()
        .title(Span::styled(
            format!(" ramgc · {} ", snap.cpu.chip_name),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .split(inner);

    let cpu_total = snap.cpu.user_pct + snap.cpu.system_pct;
    let temp_str = snap
        .cpu
        .temp_c
        .map(|t| format!("  {:.1}°C", t))
        .unwrap_or_default();
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("CPU  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(format!("{:>3.0}%", cpu_total), Style::default().fg(theme.text_primary)),
            Span::styled(
                format!(" (U:{:.0}% S:{:.0}%)", snap.cpu.user_pct, snap.cpu.system_pct),
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(
                temp_str,
                Style::default().fg(
                    snap.cpu
                        .temp_c
                        .map(|t| theme.temp_color(t))
                        .unwrap_or(theme.text_muted),
                ),
            ),
        ])),
        rows[0],
    );
    hits.push(rows[0], UiAction::OpenCpu);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("GPU  ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!(
                    "Dev {:>2.0}%  Ren {:>2.0}%  Til {:>2.0}%",
                    snap.gpu.device_pct, snap.gpu.render_pct, snap.gpu.tiler_pct
                ),
                Style::default().fg(theme.text_primary),
            ),
        ])),
        rows[1],
    );
    hits.push(rows[1], UiAction::OpenGpu);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("RAM  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!(
                    "{} / {}  ({})",
                    format_gib(snap.ram.used_bytes),
                    format_gib(snap.ram.total_bytes),
                    snap.ram.pressure.as_str()
                ),
                Style::default().fg(theme.text_primary),
            ),
        ])),
        rows[2],
    );
    hits.push(rows[2], UiAction::OpenRam);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("DISK ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!(
                    "{} / {}  R:{} W:{}",
                    format_gb_decimal(snap.disk.used_bytes),
                    format_gb_decimal(snap.disk.total_bytes),
                    format_rate(snap.disk.read_bytes_per_sec),
                    format_rate(snap.disk.write_bytes_per_sec)
                ),
                Style::default().fg(theme.text_primary),
            ),
        ])),
        rows[3],
    );
    hits.push(rows[3], UiAction::OpenDisk);

    let fan_text = if snap.fan.fans.is_empty() {
        "No fan".to_string()
    } else {
        format!("{:.0} RPM", snap.fan.fans[0].rpm)
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("FAN  ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(fan_text, Style::default().fg(theme.text_primary)),
        ])),
        rows[4],
    );
    hits.push(rows[4], UiAction::OpenCpu);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("NET  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!(
                    "↓{} ↑{}  {}",
                    format_rate(snap.net.down_bytes_per_sec),
                    format_rate(snap.net.up_bytes_per_sec),
                    snap.net.local_ip
                ),
                Style::default().fg(theme.text_primary),
            ),
        ])),
        rows[5],
    );
    hits.push(rows[5], UiAction::OpenNet);

    if let Some(bat) = &snap.battery {
        let w = bat
            .power_watts
            .map(|v| format!(" · {:.1}W", v))
            .unwrap_or_default();
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("PWR  ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!("{:.0}%{}", bat.charge_pct, w),
                    Style::default().fg(theme.text_primary),
                ),
            ])),
            rows[6],
        );
        hits.push(rows[6], UiAction::OpenCpu);
    }
}

fn split_two_cols(area: Rect) -> [Rect; 2] {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(50),
            Constraint::Length(1),
            Constraint::Percentage(50),
        ])
        .split(area);
    [chunks[0], chunks[2]]
}

fn card_block<'a>(
    title: &'a str,
    right_badge: Option<Span<'a>>,
    theme: &Theme,
    focused: bool,
) -> Block<'a> {
    let border_color = if focused {
        theme.border_focus
    } else {
        theme.border
    };
    let title_color = if focused {
        theme.border_focus
    } else {
        theme.text_primary
    };
    let mut block = Block::default()
        .title(Span::styled(
            format!(" {} ", title),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(1));
    if let Some(badge) = right_badge {
        block = block.title_top(Line::from(badge).alignment(Alignment::Right));
    }
    block
}

fn render_cpu_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenCpu);
    let data = history.cpu_ordered();
    let peak = data
        .iter()
        .map(|&(u, s, _)| u + s)
        .fold(0.0f32, f32::max);
    let badge = Span::styled(
        format!(" Peak {:>3.0}% · Cores> ", peak.round()),
        Style::default().fg(theme.text_muted),
    );
    let block = card_block("CPU", Some(badge), theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(3),
        ])
        .split(inner);

    let (temp_text, temp_color) = match snap.cpu.temp_c {
        Some(t) => (format!("{:.1}°C", t), theme.temp_color(t)),
        None => (format!("{} Cores", snap.cpu.core_count), theme.blue),
    };
    render_split_line(
        f,
        chunks[0],
        &snap.cpu.chip_name,
        Style::default().fg(theme.text_primary),
        &temp_text,
        Style::default().fg(temp_color).add_modifier(Modifier::BOLD),
    );

    f.render_widget(
        StackedAreaChart {
            data: &data,
            colors: [theme.blue, theme.red, theme.chart_bg],
            bg: theme.chart_bg,
            gridline: theme.gridline,
        },
        chunks[1],
    );

    let legend_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(chunks[2]);

    render_legend_row(f, legend_rows[0], theme.blue, "User", snap.cpu.user_pct, theme);
    render_legend_row(f, legend_rows[1], theme.red, "System", snap.cpu.system_pct, theme);
    render_legend_row(f, legend_rows[2], theme.track, "Idle", snap.cpu.idle_pct, theme);
}

fn render_gpu_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenGpu);
    let data = history.gpu_ordered();
    let peak = data.iter().map(|&(d, _, _)| d).fold(0.0f32, f32::max);
    let badge = Span::styled(
        format!(" Peak {:>3.0}% · Detail> ", peak.round()),
        Style::default().fg(theme.text_muted),
    );
    let block = card_block("GPU", Some(badge), theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(3),
        ])
        .split(inner);

    let core_text = match (snap.gpu.core_count, snap.gpu.temp_c) {
        (Some(c), Some(t)) => format!("{} Core · {:.0}°C", c, t),
        (Some(c), None) => format!("{} Core", c),
        (None, Some(t)) => format!("{:.0}°C", t),
        (None, None) => "Apple GPU".to_string(),
    };
    render_split_line(
        f,
        chunks[0],
        &snap.gpu.chip_name,
        Style::default().fg(theme.text_primary),
        &core_text,
        Style::default()
            .fg(theme.text_primary)
            .add_modifier(Modifier::BOLD),
    );

    f.render_widget(
        StackedAreaChart {
            data: &data,
            colors: [theme.blue, theme.red, theme.teal],
            bg: theme.chart_bg,
            gridline: theme.gridline,
        },
        chunks[1],
    );

    let legend_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(chunks[2]);

    render_legend_row(f, legend_rows[0], theme.blue, "Device", snap.gpu.device_pct, theme);
    render_legend_row(f, legend_rows[1], theme.red, "Render", snap.gpu.render_pct, theme);
    render_legend_row(f, legend_rows[2], theme.teal, "Tiler", snap.gpu.tiler_pct, theme);
}

fn render_disk_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenDisk);
    let pct = if snap.disk.total_bytes > 0 {
        (snap.disk.used_bytes as f64 / snap.disk.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    let badge_text = match snap.disk.ssd_temp_c {
        Some(t) => format!(" {:.0}°C · {:.0}% ", t, pct),
        None => format!(" {:.0}% ", pct),
    };
    let badge = Span::styled(badge_text, Style::default().fg(theme.load_color(pct as f32)));
    let block = card_block(&snap.disk.volume_name, Some(badge), theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let left = format!("U:{}", format_gb_decimal(snap.disk.used_bytes));
    let right = format!("T:{}", format_gb_decimal(snap.disk.total_bytes));
    render_split_line(
        f,
        chunks[0],
        &left,
        Style::default().fg(theme.text_primary),
        &right,
        Style::default().fg(theme.text_muted),
    );

    let ratio = (pct / 100.0).clamp(0.0, 1.0);
    f.render_widget(
        SegmentedBar {
            segments: &[(ratio, theme.load_color(pct as f32))],
            track: theme.track,
        },
        chunks[1],
    );

    let rw = format!(
        "R:{:>7}  W:{:>7}",
        format_rate(snap.disk.read_bytes_per_sec),
        format_rate(snap.disk.write_bytes_per_sec)
    );
    render_split_line(
        f,
        chunks[3],
        &rw,
        Style::default().fg(theme.text_muted),
        "Detail>",
        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
    );
}

fn render_ram_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    focused: bool,
    session_freed_bytes: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenRam);
    let swapping = snap.ram.pageouts_per_sec >= 1.0;
    let badge_text = if swapping {
        format!(
            " {} · PO {:.0}/s ",
            snap.ram.pressure.as_str(),
            snap.ram.pageouts_per_sec
        )
    } else {
        format!(" {} ", snap.ram.pressure.as_str())
    };
    let badge_color = if swapping {
        theme.amber
    } else {
        theme.pressure_color(snap.ram.pressure)
    };
    let badge = Span::styled(
        badge_text,
        Style::default()
            .fg(badge_color)
            .add_modifier(Modifier::BOLD),
    );
    let block = card_block("RAM", Some(badge), theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(inner);

    let left = format!("U:{}", format_gib(snap.ram.used_bytes));
    let right = format!("T:{}", format_gib(snap.ram.total_bytes));
    render_split_line(
        f,
        chunks[0],
        &left,
        Style::default()
            .fg(theme.text_primary)
            .add_modifier(Modifier::BOLD),
        &right,
        Style::default().fg(theme.text_muted),
    );

    let total = snap.ram.total_bytes.max(1) as f64;
    f.render_widget(
        SegmentedBar {
            segments: &[
                (snap.ram.app_bytes as f64 / total, theme.blue),
                (snap.ram.wired_bytes as f64 / total, theme.amber),
                (snap.ram.compressed_bytes as f64 / total, theme.teal),
            ],
            track: theme.track,
        },
        chunks[1],
    );

    let breakdown = Line::from(vec![
        Span::styled("■", Style::default().fg(theme.blue)),
        Span::styled(
            format!("App {} ", format_gib_short(snap.ram.app_bytes)),
            Style::default().fg(theme.text_muted),
        ),
        Span::styled("■", Style::default().fg(theme.amber)),
        Span::styled(
            format!("Wire {} ", format_gib_short(snap.ram.wired_bytes)),
            Style::default().fg(theme.text_muted),
        ),
        Span::styled("■", Style::default().fg(theme.teal)),
        Span::styled(
            format!("Comp {}", format_gib_short(snap.ram.compressed_bytes)),
            Style::default().fg(theme.text_muted),
        ),
    ]);
    f.render_widget(Paragraph::new(breakdown), chunks[2]);

    let (status_left, status_style) = if session_freed_bytes > 0 {
        (
            format!("✓ Freed {}", format_gib(session_freed_bytes)),
            Style::default()
                .fg(theme.green)
                .add_modifier(Modifier::BOLD),
        )
    } else if snap.ram.swap_used_bytes > 0 {
        (
            format!("Swap {}", format_gib_short(snap.ram.swap_used_bytes)),
            Style::default().fg(theme.text_muted),
        )
    } else {
        (
            "Swap 0M".to_string(),
            Style::default().fg(theme.text_muted),
        )
    };

    render_split_line(
        f,
        chunks[4],
        &status_left,
        status_style,
        "Free Up",
        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
    );
}

fn render_fan_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    focused: bool,
    tick_count: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenCpu);
    let badge = if snap.fan.fans.is_empty() {
        None
    } else {
        let spinning = snap.fan.fans.iter().any(|fn_i| fn_i.rpm > 10.0);
        let icon = if spinning {
            FAN_SPINNER[(tick_count as usize) % FAN_SPINNER.len()]
        } else {
            "○"
        };
        Some(Span::styled(
            format!(" {} ", icon),
            Style::default().fg(if spinning { theme.teal } else { theme.text_muted }),
        ))
    };
    let block = card_block("FAN", badge, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    if snap.fan.fans.is_empty() {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Min(1),
            ])
            .split(inner);
        f.render_widget(
            Paragraph::new(Span::styled("No fan", Style::default().fg(theme.text_muted)))
                .alignment(Alignment::Center),
            chunks[1],
        );
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .split(inner);

    let fan = &snap.fan.fans[0];
    let max_rpm = fan.max_rpm.unwrap_or(5500.0).max(1000.0);
    let ratio = (fan.rpm as f64 / max_rpm as f64).clamp(0.0, 1.0);
    let left = format!("Fan {}  {:>4.0} RPM", fan.index + 1, fan.rpm);
    let right = format!("{:.0}%", ratio * 100.0);
    render_split_line(
        f,
        rows[0],
        &left,
        Style::default()
            .fg(theme.text_primary)
            .add_modifier(Modifier::BOLD),
        &right,
        Style::default().fg(theme.load_color((ratio * 100.0) as f32)),
    );
    f.render_widget(
        SegmentedBar {
            segments: &[(ratio, theme.teal)],
            track: theme.track,
        },
        rows[1],
    );

    if rows[2].height >= 1 {
        if snap.fan.fans.len() > 1 {
            let f2 = &snap.fan.fans[1];
            let line = Line::from(vec![
                Span::styled(
                    format!("Fan {}  ", f2.index + 1),
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    format!("{:>4.0} RPM", f2.rpm),
                    Style::default().fg(theme.text_primary),
                ),
            ]);
            f.render_widget(Paragraph::new(line), rows[2]);
        } else if let Some(bat) = &snap.battery {
            if let Some(w) = bat.power_watts {
                let state = if bat.is_charging {
                    "Charging"
                } else if bat.external_connected {
                    "AC"
                } else {
                    "Battery"
                };
                let line = Line::from(vec![
                    Span::styled("Power  ", Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{:.1} W", w),
                        Style::default()
                            .fg(theme.amber)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!(" ({})", state), Style::default().fg(theme.text_muted)),
                ]);
                f.render_widget(Paragraph::new(line), rows[2]);
            }
        }
    }
}

fn render_net_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenNet);
    let badge = Span::styled(
        format!(" {} · Ports> ", snap.net.primary_iface),
        Style::default().fg(theme.text_muted),
    );
    let block = card_block("INTERNET", Some(badge), theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let speed_line = Line::from(vec![
        Span::styled(
            "↓ ",
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:<9}", format_rate(snap.net.down_bytes_per_sec)),
            Style::default().fg(theme.text_primary),
        ),
        Span::raw("  "),
        Span::styled(
            "↑ ",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:<9}", format_rate(snap.net.up_bytes_per_sec)),
            Style::default().fg(theme.text_primary),
        ),
    ]);
    f.render_widget(
        Paragraph::new(speed_line).alignment(Alignment::Center),
        chunks[0],
    );

    if chunks[1].height >= 1 {
        let net_data = history.net_ordered();
        f.render_widget(
            NetSparkline {
                data: &net_data,
                down_color: theme.blue,
                up_color: theme.teal,
                bg: theme.chart_bg,
            },
            chunks[1],
        );
    }

    let ip_line = Line::from(vec![
        Span::styled("⇄ ", Style::default().fg(theme.text_muted)),
        Span::styled(
            snap.net.local_ip.as_str(),
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  >", Style::default().fg(theme.blue)),
    ]);
    f.render_widget(
        Paragraph::new(ip_line).alignment(Alignment::Center),
        chunks[2],
    );
}

fn render_legend_row(
    f: &mut Frame,
    area: Rect,
    dot_color: Color,
    label: &str,
    pct: f32,
    theme: &Theme,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(8), Constraint::Length(5)])
        .split(area);

    let left = Line::from(vec![
        Span::styled("■ ", Style::default().fg(dot_color)),
        Span::styled(label, Style::default().fg(theme.text_primary)),
    ]);
    let right = Line::from(Span::styled(
        format!("{:>3.0}%", pct.round()),
        Style::default().fg(theme.text_primary),
    ));

    f.render_widget(Paragraph::new(left), cols[0]);
    f.render_widget(Paragraph::new(right).alignment(Alignment::Right), cols[1]);
}

fn render_split_line(
    f: &mut Frame,
    area: Rect,
    left: &str,
    left_style: Style,
    right: &str,
    right_style: Style,
) {
    let right_len = (right.chars().count() as u16).min(area.width.saturating_sub(1));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(Paragraph::new(Span::styled(left, left_style)), cols[0]);
    f.render_widget(
        Paragraph::new(Span::styled(right, right_style)).alignment(Alignment::Right),
        cols[1],
    );
}

fn render_footer(
    f: &mut Frame,
    area: Rect,
    theme: &Theme,
    paused: bool,
    toast: Option<(&str, ToastKind)>,
    hits: &mut HitMap,
) {
    if let Some((msg, kind)) = toast {
        let color = match kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        f.render_widget(
            Paragraph::new(Span::styled(
                format!(" {}", msg),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            )),
            area,
        );
        return;
    }

    let pause_lbl = if paused { "Resume" } else { "Pause" };
    let buttons = [
        ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
        ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
        ActionButton { key: "[f]", label: "FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
        ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
        ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
        ActionButton { key: "[t]", label: theme.kind.name(), key_color: theme.teal, action: UiAction::CycleTheme },
        ActionButton { key: "[m]", label: "Mini", key_color: theme.blue, action: UiAction::ToggleCompact },
        ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
        ActionButton { key: "[?]", label: "Guide", key_color: theme.amber, action: UiAction::OpenHelp },
        ActionButton { key: "[q]", label: "Quit", key_color: theme.red, action: UiAction::Quit },
    ];
    render_button_bar(f, area, &buttons, theme.text_muted, hits);
}

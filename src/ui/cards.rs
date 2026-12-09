use crate::state::{
    format_gb_decimal, format_gib, format_rate, MemoryPressure, SystemSnapshot, TelemetryHistory,
};
use crate::ui::stacked_chart::{StackedAreaChart, CHART_BG, COLOR_BLUE, COLOR_RED, COLOR_TEAL};
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;

pub const APP_BG: Color = Color::Rgb(18, 18, 20);
pub const CARD_BG: Color = Color::Rgb(28, 28, 32);
pub const CARD_BORDER: Color = Color::Rgb(58, 58, 66);
pub const TEXT_PRIMARY: Color = Color::Rgb(240, 240, 245);
pub const TEXT_MUTED: Color = Color::Rgb(156, 156, 166);
pub const LINK_BLUE: Color = Color::Rgb(66, 158, 255);
pub const BAR_TRACK: Color = Color::Rgb(56, 56, 62);
pub const COLOR_WARN: Color = Color::Rgb(245, 194, 66);

#[derive(Default, Clone, Copy)]
pub struct HitBoxes {
    pub free_up: Rect,
    pub disk_detail: Rect,
    pub net_detail: Rect,
}

pub fn render_dashboard(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    paused: bool,
    status_msg: Option<&str>,
) -> HitBoxes {
    let mut hits = HitBoxes::default();

    // Fill background
    f.render_widget(Block::default().style(Style::default().bg(APP_BG)), area);

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(15), Constraint::Length(1)])
        .split(area);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Percentage(48),
            Constraint::Percentage(27),
            Constraint::Percentage(25),
        ])
        .split(outer[0]);

    let row0 = split_two_cols(rows[0]);
    let row1 = split_two_cols(rows[1]);
    let row2 = split_two_cols(rows[2]);

    render_cpu_card(f, row0[0], snap, history);
    render_gpu_card(f, row0[1], snap, history);
    hits.disk_detail = render_disk_card(f, row1[0], snap);
    hits.free_up = render_ram_card(f, row1[1], snap);
    render_fan_card(f, row2[0], snap);
    hits.net_detail = render_net_card(f, row2[1], snap);

    render_footer(f, outer[1], paused, status_msg);
    hits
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

fn card_block(title: &str) -> Block<'_> {
    Block::default()
        .title(Span::styled(
            format!(" {} ", title),
            Style::default()
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(CARD_BORDER))
        .style(Style::default().bg(CARD_BG))
        .padding(Padding::horizontal(1))
}

fn render_cpu_card(f: &mut Frame, area: Rect, snap: &SystemSnapshot, history: &TelemetryHistory) {
    let block = card_block("CPU");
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

    let temp_text = match snap.cpu.temp_c {
        Some(t) => format!("{:.1}°C", t),
        None => format!("{} Cores", snap.cpu.core_count),
    };
    render_split_line(
        f,
        chunks[0],
        &snap.cpu.chip_name,
        Style::default().fg(TEXT_PRIMARY),
        &temp_text,
        Style::default().fg(LINK_BLUE),
    );

    let data: Vec<(f32, f32, f32)> = history.cpu.iter().map(|&(u, s)| (u, s, 0.0)).collect();
    f.render_widget(
        StackedAreaChart {
            data: &data,
            colors: [COLOR_BLUE, COLOR_RED, CHART_BG],
            bg: CHART_BG,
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

    render_legend_row(f, legend_rows[0], COLOR_BLUE, "User", snap.cpu.user_pct);
    render_legend_row(f, legend_rows[1], COLOR_RED, "System", snap.cpu.system_pct);
    render_legend_row(
        f,
        legend_rows[2],
        Color::Rgb(68, 68, 74),
        "Idle",
        snap.cpu.idle_pct,
    );
}

fn render_gpu_card(f: &mut Frame, area: Rect, snap: &SystemSnapshot, history: &TelemetryHistory) {
    let block = card_block("GPU");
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

    let core_text = match snap.gpu.core_count {
        Some(c) => format!("{} Core", c),
        None => "Apple GPU".to_string(),
    };
    render_split_line(
        f,
        chunks[0],
        &snap.gpu.chip_name,
        Style::default().fg(TEXT_PRIMARY),
        &core_text,
        Style::default().fg(TEXT_PRIMARY),
    );

    let data: Vec<(f32, f32, f32)> = history
        .gpu
        .iter()
        .map(|&(d, r, t)| {
            // Normalize visually when Device/Render/Tiler sum > 100% (each is an independent %)
            let sum = d + r + t;
            if sum > 100.0 {
                let scale = 100.0 / sum;
                (d * scale, r * scale, t * scale)
            } else {
                (d, r, t)
            }
        })
        .collect();

    f.render_widget(
        StackedAreaChart {
            data: &data,
            colors: [COLOR_BLUE, COLOR_RED, COLOR_TEAL],
            bg: CHART_BG,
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

    render_legend_row(f, legend_rows[0], COLOR_BLUE, "Device", snap.gpu.device_pct);
    render_legend_row(f, legend_rows[1], COLOR_RED, "Render", snap.gpu.render_pct);
    render_legend_row(f, legend_rows[2], COLOR_TEAL, "Tiler", snap.gpu.tiler_pct);
}

fn render_disk_card(f: &mut Frame, area: Rect, snap: &SystemSnapshot) -> Rect {
    let block = card_block(&snap.disk.volume_name);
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
        Style::default().fg(TEXT_PRIMARY),
        &right,
        Style::default().fg(TEXT_PRIMARY),
    );

    let ratio = if snap.disk.total_bytes > 0 {
        (snap.disk.used_bytes as f64 / snap.disk.total_bytes as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    render_progress_bar(f, chunks[1], ratio, COLOR_BLUE);

    let rw = format!(
        "R: {}  W: {}",
        format_rate(snap.disk.read_bytes_per_sec),
        format_rate(snap.disk.write_bytes_per_sec)
    );
    render_split_line(
        f,
        chunks[3],
        &rw,
        Style::default().fg(TEXT_MUTED),
        "Detail>",
        Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD),
    );

    chunks[3]
}

fn render_ram_card(f: &mut Frame, area: Rect, snap: &SystemSnapshot) -> Rect {
    let block = card_block("RAM");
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

    let left = format!("U:{}", format_gib(snap.ram.used_bytes));
    let right = format!("T:{}", format_gib(snap.ram.total_bytes));
    render_split_line(
        f,
        chunks[0],
        &left,
        Style::default().fg(TEXT_PRIMARY),
        &right,
        Style::default().fg(TEXT_PRIMARY),
    );

    let ratio = if snap.ram.total_bytes > 0 {
        (snap.ram.used_bytes as f64 / snap.ram.total_bytes as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bar_color = match snap.ram.pressure {
        MemoryPressure::Normal => COLOR_BLUE,
        MemoryPressure::Warn => COLOR_WARN,
        MemoryPressure::Critical => COLOR_RED,
    };
    render_progress_bar(f, chunks[1], ratio, bar_color);

    let pressure_info = if snap.ram.swap_used_bytes > 0 {
        format!(
            "{} · Swap {}",
            snap.ram.pressure.as_str(),
            format_gib(snap.ram.swap_used_bytes)
        )
    } else {
        format!("Pressure: {}", snap.ram.pressure.as_str())
    };
    render_split_line(
        f,
        chunks[3],
        &pressure_info,
        Style::default().fg(TEXT_MUTED),
        "Free Up",
        Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD),
    );

    chunks[3]
}

fn render_fan_card(f: &mut Frame, area: Rect, snap: &SystemSnapshot) {
    let block = card_block("FAN");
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
        let p = Paragraph::new(Line::from(Span::styled(
            "No fan",
            Style::default().fg(TEXT_PRIMARY),
        )))
        .alignment(Alignment::Center);
        f.render_widget(p, chunks[1]);
    } else {
        let mut lines = Vec::new();
        for fan in &snap.fan.fans {
            let max_str = fan
                .max_rpm
                .map(|m| format!(" / {:.0} RPM", m))
                .unwrap_or_default();
            lines.push(Line::from(vec![
                Span::styled(
                    format!("Fan {}  ", fan.index + 1),
                    Style::default().fg(TEXT_MUTED),
                ),
                Span::styled(
                    format!("{:.0} RPM", fan.rpm),
                    Style::default()
                        .fg(TEXT_PRIMARY)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(max_str, Style::default().fg(TEXT_MUTED)),
            ]));
        }
        let p = Paragraph::new(lines).alignment(Alignment::Center);
        f.render_widget(p, inner);
    }
}

fn render_net_card(f: &mut Frame, area: Rect, snap: &SystemSnapshot) -> Rect {
    let block = card_block("INTERNET");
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
        Span::styled("↓ ", Style::default().fg(TEXT_MUTED)),
        Span::styled(
            format_rate(snap.net.down_bytes_per_sec),
            Style::default().fg(TEXT_PRIMARY),
        ),
        Span::raw("     "),
        Span::styled("↑ ", Style::default().fg(TEXT_MUTED)),
        Span::styled(
            format_rate(snap.net.up_bytes_per_sec),
            Style::default().fg(TEXT_PRIMARY),
        ),
    ]);
    f.render_widget(Paragraph::new(speed_line).alignment(Alignment::Center), chunks[0]);

    let ip_line = Line::from(vec![
        Span::styled("⇄ ", Style::default().fg(TEXT_MUTED)),
        Span::styled(
            snap.net.local_ip.as_str(),
            Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  >", Style::default().fg(LINK_BLUE)),
    ]);
    f.render_widget(Paragraph::new(ip_line).alignment(Alignment::Center), chunks[2]);

    inner
}

fn render_legend_row(f: &mut Frame, area: Rect, dot_color: Color, label: &str, pct: f32) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(8), Constraint::Length(6)])
        .split(area);

    let left = Line::from(vec![
        Span::styled("■ ", Style::default().fg(dot_color)),
        Span::styled(label, Style::default().fg(TEXT_PRIMARY)),
    ]);
    let right = Line::from(Span::styled(
        format!("{:.0}%", pct.round()),
        Style::default().fg(TEXT_PRIMARY),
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
    let right_len = (right.chars().count() as u16).min(area.width / 2 + 4);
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

fn render_progress_bar(f: &mut Frame, area: Rect, ratio: f64, color: Color) {
    let width = area.width as usize;
    if width == 0 {
        return;
    }
    let filled = ((width as f64) * ratio).round() as usize;
    let filled = filled.min(width);
    let empty = width - filled;

    let line = Line::from(vec![
        Span::styled("━".repeat(filled), Style::default().fg(color)),
        Span::styled("━".repeat(empty), Style::default().fg(BAR_TRACK)),
    ]);
    f.render_widget(Paragraph::new(line), area);
}

fn render_footer(f: &mut Frame, area: Rect, paused: bool, status_msg: Option<&str>) {
    if let Some(msg) = status_msg {
        let p = Paragraph::new(Line::from(Span::styled(
            format!(" {}", msg),
            Style::default().fg(COLOR_WARN),
        )));
        f.render_widget(p, area);
        return;
    }

    let pause_lbl = if paused { "Resume" } else { "Pause" };
    let line = Line::from(vec![
        Span::styled(" [f]", Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD)),
        Span::styled(" Free Up RAM  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[d]", Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD)),
        Span::styled(" Disk Detail  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[n]", Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD)),
        Span::styled(" Net Detail  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[p]", Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {}  ", pause_lbl), Style::default().fg(TEXT_MUTED)),
        Span::styled("[q]", Style::default().fg(LINK_BLUE).add_modifier(Modifier::BOLD)),
        Span::styled(" Quit", Style::default().fg(TEXT_MUTED)),
    ]);
    f.render_widget(Paragraph::new(line), area);
}

//! Compact single-column HUD mode (`-m` / `[m]`) for narrow panes and split terminals.

use super::FocusCard;
use crate::state::{
    format_gb_decimal, format_gib, format_gib_short, format_rate, format_rate_short,
    format_ssd_watts, format_watts, SystemSnapshot,
};
use crate::ui::actions::{display_width, truncate_to_width, HitMap, UiAction};
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;

pub(super) fn render_compact_hud(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focus: FocusCard,
    hits: &mut HitMap,
) {
    let title = if area.width < 40 {
        if lang.is_zh() { " vitals 极简 ".to_string() } else { " vitals ".to_string() }
    } else {
        format!(
            " vitals · {} ",
            truncate_to_width(&snap.cpu.chip_name, area.width.saturating_sub(14))
        )
    };
    let pad = if area.width < 36 { 0 } else { 1 };
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(pad));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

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

    let narrow = inner.width < 46;
    let show_bar = inner.width >= 34;

    // Row 0: CPU
    let cpu_total = (snap.cpu.user_pct + snap.cpu.system_pct).clamp(0.0, 100.0);
    let cpu_pwr_str = snap
        .cpu
        .power_watts
        .map(|w| format!(" {}", format_watts(w)))
        .unwrap_or_default();
    let temp_str = snap
        .cpu
        .temp_c
        .map(|t| format!(" {:.0}°C", t))
        .unwrap_or_default();
    if show_bar && narrow {
        let val = if inner.width >= 40 {
            format!("{:>3.0}%{}{}", cpu_total, cpu_pwr_str, temp_str)
        } else {
            format!("{:>3.0}%{}", cpu_total, temp_str)
        };
        render_compact_bar_row(
            f,
            rows[0],
            "CPU",
            theme.blue,
            &[
                ((snap.cpu.user_pct / 100.0).clamp(0.0, 1.0) as f64, theme.blue),
                ((snap.cpu.system_pct / 100.0).clamp(0.0, 1.0) as f64, theme.red),
            ],
            &val,
            theme,
            focus == FocusCard::Cpu,
        );
    } else {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "CPU  ",
                    Style::default()
                        .fg(if focus == FocusCard::Cpu { theme.border_focus } else { theme.blue })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{:>3.0}%", cpu_total), Style::default().fg(theme.text_primary)),
                Span::styled(
                    format!(" (U:{:.0}% S:{:.0}%)", snap.cpu.user_pct, snap.cpu.system_pct),
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(cpu_pwr_str, Style::default().fg(theme.amber)),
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
    }
    hits.push(rows[0], UiAction::OpenCpu);

    // Row 1: GPU
    let gpu_pwr_str = snap
        .gpu
        .power_watts
        .map(|w| format!(" {}", format_watts(w)))
        .unwrap_or_default();
    let gpu_temp_str = snap
        .gpu
        .temp_c
        .map(|t| format!(" {:.0}°C", t))
        .unwrap_or_default();
    if show_bar && narrow {
        let val = if inner.width >= 40 && !gpu_pwr_str.is_empty() {
            format!("D{:>2.0}%{}", snap.gpu.device_pct, gpu_pwr_str)
        } else {
            format!("D{:>2.0}% R{:.0}%", snap.gpu.device_pct, snap.gpu.render_pct)
        };
        render_compact_bar_row(
            f,
            rows[1],
            "GPU",
            theme.teal,
            &[((snap.gpu.device_pct / 100.0).clamp(0.0, 1.0) as f64, theme.teal)],
            &val,
            theme,
            focus == FocusCard::Gpu,
        );
    } else {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "GPU  ",
                    Style::default()
                        .fg(if focus == FocusCard::Gpu { theme.border_focus } else { theme.teal })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "Dev {:>2.0}%  Ren {:>2.0}%  Til {:>2.0}%",
                        snap.gpu.device_pct, snap.gpu.render_pct, snap.gpu.tiler_pct
                    ),
                    Style::default().fg(theme.text_primary),
                ),
                Span::styled(gpu_pwr_str, Style::default().fg(theme.amber)),
                Span::styled(
                    gpu_temp_str,
                    Style::default().fg(
                        snap.gpu
                            .temp_c
                            .map(|t| theme.temp_color(t))
                            .unwrap_or(theme.text_muted),
                    ),
                ),
            ])),
            rows[1],
        );
    }
    hits.push(rows[1], UiAction::OpenGpu);

    // Row 2: RAM
    let ram_total = snap.ram.total_bytes.max(1) as f64;
    if show_bar && narrow {
        let val = format!(
            "{}/{}",
            format_gib_short(snap.ram.used_bytes),
            format_gib_short(snap.ram.total_bytes)
        );
        render_compact_bar_row(
            f,
            rows[2],
            "RAM",
            theme.blue,
            &[
                (snap.ram.app_bytes as f64 / ram_total, theme.blue),
                (snap.ram.wired_bytes as f64 / ram_total, theme.amber),
                (snap.ram.compressed_bytes as f64 / ram_total, theme.teal),
            ],
            &val,
            theme,
            focus == FocusCard::Ram,
        );
    } else {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "RAM  ",
                    Style::default()
                        .fg(if focus == FocusCard::Ram { theme.border_focus } else { theme.blue })
                        .add_modifier(Modifier::BOLD),
                ),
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
    }
    hits.push(rows[2], UiAction::OpenRam);

    // Row 3: DISK
    let disk_pct = if snap.disk.total_bytes > 0 {
        (snap.disk.used_bytes as f64 / snap.disk.total_bytes as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if show_bar && narrow {
        let used_gb = snap.disk.used_bytes as f64 / 1_000_000_000.0;
        let total_gb = snap.disk.total_bytes as f64 / 1_000_000_000.0;
        let val = format!("{:.0}G/{:.0}G", used_gb, total_gb);
        render_compact_bar_row(
            f,
            rows[3],
            "DSK",
            theme.blue,
            &[(disk_pct, theme.load_color((disk_pct * 100.0) as f32))],
            &val,
            theme,
            focus == FocusCard::Disk,
        );
    } else {
        let ssd_pwr_str = snap
            .disk
            .ssd_power_watts
            .map(|sw| format!("  {}", format_ssd_watts(sw)))
            .unwrap_or_default();
        let ssd_temp_str = snap
            .disk
            .ssd_temp_c
            .map(|t| format!(" {:.0}°C", t))
            .unwrap_or_default();
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "DISK ",
                    Style::default()
                        .fg(if focus == FocusCard::Disk { theme.border_focus } else { theme.blue })
                        .add_modifier(Modifier::BOLD),
                ),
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
                Span::styled(ssd_pwr_str, Style::default().fg(theme.amber)),
                Span::styled(
                    ssd_temp_str,
                    Style::default().fg(
                        snap.disk
                            .ssd_temp_c
                            .map(|t| theme.temp_color(t))
                            .unwrap_or(theme.text_muted),
                    ),
                ),
            ])),
            rows[3],
        );
    }
    hits.push(rows[3], UiAction::OpenDisk);

    // Row 4: FAN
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

    // Row 5: NET
    let net_text = if narrow {
        format!(
            "↓{} ↑{} {}",
            format_rate_short(snap.net.down_bytes_per_sec),
            format_rate_short(snap.net.up_bytes_per_sec),
            snap.net.local_ip
        )
    } else {
        format!(
            "↓{} ↑{}  {}",
            format_rate(snap.net.down_bytes_per_sec),
            format_rate(snap.net.up_bytes_per_sec),
            snap.net.local_ip
        )
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("NET  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(net_text, Style::default().fg(theme.text_primary)),
        ])),
        rows[5],
    );
    hits.push(rows[5], UiAction::OpenNet);

    // Row 6: PWR
    let total_w = snap
        .system_power_watts
        .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
    if let Some(bat) = &snap.battery {
        let w = total_w
            .map(|v| format!(" · {}", format_watts(v)))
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
    } else if let Some(w) = total_w {
        let label = if lang.is_zh() {
            format!("整机 {} (交流电)", format_watts(w))
        } else {
            format!("Total {} (AC)", format_watts(w))
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("PWR  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(label, Style::default().fg(theme.text_primary)),
            ])),
            rows[6],
        );
        hits.push(rows[6], UiAction::OpenCpu);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_compact_bar_row(
    f: &mut Frame,
    area: Rect,
    label: &str,
    label_color: Color,
    segments: &[(f64, Color)],
    val_text: &str,
    theme: &Theme,
    focused: bool,
) {
    let val_w = (display_width(val_text) + 1).min(area.width.saturating_sub(8));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(4),
            Constraint::Length(val_w),
        ])
        .split(area);
    f.render_widget(
        Paragraph::new(Span::styled(
            format!("{} ", label),
            Style::default()
                .fg(if focused { theme.border_focus } else { label_color })
                .add_modifier(Modifier::BOLD),
        )),
        cols[0],
    );
    f.render_widget(
        SegmentedBar {
            segments,
            track: theme.track,
        },
        cols[1],
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            format!(" {}", val_text),
            Style::default().fg(theme.text_primary),
        ))
        .alignment(Alignment::Right),
        cols[2],
    );
}

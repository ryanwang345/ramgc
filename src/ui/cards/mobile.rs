//! Responsive single-column mobile dashboard (`width < 76`) with 1:1 desktop information parity.

use super::chrome::battery_meta_str;
use super::{
    gpu_fallback_badge, render_split_line, render_split_line_right_spans, render_split_line_widget,
    DashboardPeripherals, FocusCard, FAN_SPINNER,
};
use crate::state::{
    format_fan_watts, format_gb_decimal, format_gib_short, format_rate, format_rate_short,
    format_ssd_watts, format_watts, SystemSnapshot, TelemetryHistory,
};
use crate::ui::actions::{display_width, truncate_to_width, HitMap, UiAction};
use crate::ui::i18n::{pressure_label, Lang};
use crate::ui::stacked_chart::{NetSparkline, SegmentedBar, StackedAreaChart};
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_mobile_dashboard(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    periph: &DashboardPeripherals<'_>,
    theme: &Theme,
    lang: Lang,
    focus: FocusCard,
    tick_count: u64,
    session_freed_bytes: u64,
    hits: &mut HitMap,
) {
    let h = area.height;

    if h >= 28 {
        // 7 single-column mobile cards — 100% parity including Wi-Fi, Bluetooth & I/O!
        let ram_h: u16 = 5;
        let disk_h: u16 = if h >= 38 { 5 } else { 4 };
        let net_h: u16 = if h >= 34 { 5 } else { 4 };
        let fan_h: u16 = if h >= 33 { 5 } else { 4 };
        let periph_h: u16 = 5;
        let fixed_h = ram_h + disk_h + net_h + fan_h + periph_h;
        let rem = h.saturating_sub(fixed_h);
        let cpu_h = (rem / 2).max(4);
        let gpu_h = rem.saturating_sub(cpu_h).max(4);

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(cpu_h),
                Constraint::Length(gpu_h),
                Constraint::Length(ram_h),
                Constraint::Length(disk_h),
                Constraint::Length(net_h),
                Constraint::Length(fan_h),
                Constraint::Min(periph_h),
            ])
            .split(area);

        render_mobile_cpu_card(f, rows[0], snap, history, theme, lang, focus == FocusCard::Cpu, hits);
        render_mobile_gpu_card(f, rows[1], snap, history, theme, lang, focus == FocusCard::Gpu, hits);
        render_mobile_ram_card(
            f,
            rows[2],
            snap,
            theme,
            lang,
            focus == FocusCard::Ram,
            session_freed_bytes,
            hits,
        );
        render_mobile_disk_card(f, rows[3], snap, theme, lang, focus == FocusCard::Disk, hits);
        render_mobile_net_card(f, rows[4], snap, history, theme, lang, focus == FocusCard::Net, hits);
        render_mobile_fan_card(
            f,
            rows[5],
            snap,
            theme,
            lang,
            focus == FocusCard::Fan,
            tick_count,
            hits,
        );
        render_mobile_periph_card(f, rows[6], periph, theme, lang, focus, hits);
    } else if h >= 24 {
        // 6 dedicated single-column mobile cards matching desktop 1:1 data density!
        let ram_h: u16 = 5;
        let disk_h: u16 = if h >= 32 { 5 } else { 4 };
        let net_h: u16 = if h >= 30 { 5 } else { 4 };
        let fan_h: u16 = if h >= 33 { 5 } else { 3 };
        let fixed_h = ram_h + disk_h + net_h + fan_h;
        let rem = h.saturating_sub(fixed_h);
        let cpu_h = (rem / 2).max(4);
        let gpu_h = rem.saturating_sub(cpu_h).max(4);

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(cpu_h),
                Constraint::Length(gpu_h),
                Constraint::Length(ram_h),
                Constraint::Length(disk_h),
                Constraint::Length(net_h),
                Constraint::Min(fan_h),
            ])
            .split(area);

        render_mobile_cpu_card(f, rows[0], snap, history, theme, lang, focus == FocusCard::Cpu, hits);
        render_mobile_gpu_card(f, rows[1], snap, history, theme, lang, focus == FocusCard::Gpu, hits);
        render_mobile_ram_card(
            f,
            rows[2],
            snap,
            theme,
            lang,
            focus == FocusCard::Ram,
            session_freed_bytes,
            hits,
        );
        render_mobile_disk_card(f, rows[3], snap, theme, lang, focus == FocusCard::Disk, hits);
        render_mobile_net_card(f, rows[4], snap, history, theme, lang, focus == FocusCard::Net, hits);
        render_mobile_fan_card(
            f,
            rows[5],
            snap,
            theme,
            lang,
            focus == FocusCard::Fan,
            tick_count,
            hits,
        );
    } else {
        // Short portrait / keyboard-open mode (18..23 rows): 5 crisp cards with SegmentedBars
        let cpu_h = 4u16;
        let gpu_h = 3u16;
        let ram_h = 4u16;
        let disk_h = 4u16;
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(cpu_h),
                Constraint::Length(gpu_h),
                Constraint::Length(ram_h),
                Constraint::Length(disk_h),
                Constraint::Min(3),
            ])
            .split(area);

        render_mobile_cpu_card(f, rows[0], snap, history, theme, lang, focus == FocusCard::Cpu, hits);
        render_mobile_gpu_card(f, rows[1], snap, history, theme, lang, focus == FocusCard::Gpu, hits);
        render_mobile_ram_card(
            f,
            rows[2],
            snap,
            theme,
            lang,
            focus == FocusCard::Ram,
            session_freed_bytes,
            hits,
        );
        render_mobile_disk_card(f, rows[3], snap, theme, lang, focus == FocusCard::Disk, hits);
        render_mobile_net_fan_card(
            f,
            rows[4],
            snap,
            theme,
            lang,
            focus == FocusCard::Net || focus == FocusCard::Fan,
            tick_count,
            hits,
        );
    }
}

fn mobile_card_block<'a>(
    title: &'a str,
    right_badge: Option<Span<'a>>,
    area_width: u16,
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
    let pad = if area_width < 36 { 0 } else { 1 };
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
        .padding(Padding::horizontal(pad));
    if let Some(badge) = right_badge {
        let title_w = display_width(title) + 4;
        let badge_w = badge.width() as u16;
        if title_w + badge_w + 2 <= area_width {
            block = block.title_top(Line::from(badge).alignment(Alignment::Right));
        }
    }
    block
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_cpu_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenCpu);
    let data = history.cpu_ordered();
    let peak = data
        .iter()
        .map(|&(u, s, _)| u + s)
        .fold(0.0f32, f32::max)
        .max(snap.cpu.user_pct + snap.cpu.system_pct);
    let pwr_badge = if area.width >= 38 {
        snap.cpu
            .power_watts
            .map(|w| format!(" · {}", format_watts(w)))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let (badge_text, badge_color) = match snap.cpu.temp_c {
        Some(t) => {
            if lang.is_zh() {
                (
                    format!(" 峰{:.0}%{} · {:.1}°C ", peak.round(), pwr_badge, t),
                    theme.temp_color(t),
                )
            } else {
                (
                    format!(" Pk {:.0}%{} · {:.1}°C ", peak.round(), pwr_badge, t),
                    theme.temp_color(t),
                )
            }
        }
        None => {
            if lang.is_zh() {
                (
                    format!(" 峰{:.0}%{} · {}核 ", peak.round(), pwr_badge, snap.cpu.core_count),
                    theme.blue,
                )
            } else {
                (
                    format!(" Pk {:.0}%{} · {}C ", peak.round(), pwr_badge, snap.cpu.core_count),
                    theme.blue,
                )
            }
        }
    };
    let badge = Span::styled(
        badge_text,
        Style::default()
            .fg(badge_color)
            .add_modifier(Modifier::BOLD),
    );
    let title = if lang.is_zh() { "CPU 处理器" } else { "CPU" };
    let block = mobile_card_block(title, Some(badge), area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let (u_lbl, s_lbl, i_lbl, cta) = if lang.is_zh() {
        ("软件", "系统", "闲", "看核心>")
    } else {
        ("U:", "S:", "I:", "Cores>")
    };

    if inner.height >= 4 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(2),
                Constraint::Length(1),
            ])
            .split(inner);
        let (temp_text, temp_color) = match snap.cpu.temp_c {
            Some(t) => (format!("{:.1}°C", t), theme.temp_color(t)),
            None => (format!("{}C", snap.cpu.core_count), theme.blue),
        };
        let mut cpu_right_spans = Vec::with_capacity(3);
        let mut cpu_right_w = 0u16;
        if let Some(w) = snap.cpu.power_watts {
            if chunks[0].width >= 26 {
                let p_txt = format_watts(w);
                cpu_right_w += display_width(&p_txt) + 3;
                cpu_right_spans.push(Span::styled(
                    p_txt,
                    Style::default()
                        .fg(theme.amber)
                        .add_modifier(Modifier::BOLD),
                ));
                cpu_right_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
            }
        }
        cpu_right_w += display_width(&temp_text);
        cpu_right_spans.push(Span::styled(
            temp_text,
            Style::default().fg(temp_color).add_modifier(Modifier::BOLD),
        ));
        render_split_line_right_spans(
            f,
            chunks[0],
            &snap.cpu.chip_name,
            Style::default().fg(theme.text_primary),
            Line::from(cpu_right_spans),
            cpu_right_w,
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
        let legend = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{:.0}% ", u_lbl, snap.cpu.user_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.red)),
            Span::styled(
                format!("{}{:.0}% ", s_lbl, snap.cpu.system_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.track)),
            Span::styled(
                format!("{}{:.0}%", i_lbl, snap.cpu.idle_pct),
                Style::default().fg(theme.text_muted),
            ),
        ]);
        let right_lbl = if inner.width >= 36 { cta } else { ">" };
        render_split_line_widget(
            f,
            chunks[2],
            legend,
            right_lbl,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
    } else if inner.height >= 3 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(1)])
            .split(inner);
        f.render_widget(
            StackedAreaChart {
                data: &data,
                colors: [theme.blue, theme.red, theme.chart_bg],
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            chunks[0],
        );
        let legend = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{:.0}% ", u_lbl, snap.cpu.user_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.red)),
            Span::styled(
                format!("{}{:.0}% ", s_lbl, snap.cpu.system_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.track)),
            Span::styled(
                format!("{}{:.0}%", i_lbl, snap.cpu.idle_pct),
                Style::default().fg(theme.text_muted),
            ),
        ]);
        let right_lbl = if inner.width >= 36 { cta } else { ">" };
        render_split_line_widget(
            f,
            chunks[1],
            legend,
            right_lbl,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
    } else if inner.height == 2 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(inner);
        f.render_widget(
            SegmentedBar {
                segments: &[
                    ((snap.cpu.user_pct / 100.0).clamp(0.0, 1.0) as f64, theme.blue),
                    ((snap.cpu.system_pct / 100.0).clamp(0.0, 1.0) as f64, theme.red),
                ],
                track: theme.track,
            },
            chunks[0],
        );
        let legend = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{:.0}% ", u_lbl, snap.cpu.user_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.red)),
            Span::styled(
                format!("{}{:.0}%", s_lbl, snap.cpu.system_pct),
                Style::default().fg(theme.text_primary),
            ),
        ]);
        render_split_line_widget(
            f,
            chunks[1],
            legend,
            cta,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
    } else {
        f.render_widget(
            SegmentedBar {
                segments: &[
                    ((snap.cpu.user_pct / 100.0).clamp(0.0, 1.0) as f64, theme.blue),
                    ((snap.cpu.system_pct / 100.0).clamp(0.0, 1.0) as f64, theme.red),
                ],
                track: theme.track,
            },
            inner,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_gpu_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenGpu);
    let data = history.gpu_ordered();
    let peak = data
        .iter()
        .map(|&(d, _, _)| d)
        .fold(0.0f32, f32::max)
        .max(snap.gpu.device_pct);
    let gpu_pwr_badge = if area.width >= 38 {
        snap.gpu
            .power_watts
            .map(|w| format!(" · {}", format_watts(w)))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let badge_text = match snap.gpu.temp_c {
        Some(t) => {
            if lang.is_zh() {
                format!(" 峰{:.0}%{} · {:.0}°C ", peak.round(), gpu_pwr_badge, t)
            } else {
                format!(" Pk {:.0}%{} · {:.0}°C ", peak.round(), gpu_pwr_badge, t)
            }
        }
        None => {
            if lang.is_zh() {
                format!(" 峰{:.0}%{} ", peak.round(), gpu_pwr_badge)
            } else {
                format!(" Pk {:.0}%{} ", peak.round(), gpu_pwr_badge)
            }
        }
    };
    let badge = Span::styled(
        badge_text,
        Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
    );
    let title = if lang.is_zh() { "GPU 显卡" } else { "GPU" };
    let block = mobile_card_block(title, Some(badge), area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let (d_lbl, r_lbl, t_lbl, cta) = if lang.is_zh() {
        ("总", "渲染", "几何", "详情>")
    } else {
        ("D:", "R:", "T:", "Detail>")
    };

    if inner.height >= 4 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(2),
                Constraint::Length(1),
            ])
            .split(inner);
        let mut gpu_parts: Vec<(String, Style)> = Vec::with_capacity(3);
        if let Some(c) = snap.gpu.core_count {
            let c_txt = if lang.is_zh() {
                format!("{} 核", c)
            } else if chunks[0].width < 32 {
                format!("{}C", c)
            } else {
                format!("{} Core", c)
            };
            gpu_parts.push((
                c_txt,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if let Some(w) = snap.gpu.power_watts {
            if chunks[0].width >= 28 {
                gpu_parts.push((
                    format_watts(w),
                    Style::default()
                        .fg(theme.amber)
                        .add_modifier(Modifier::BOLD),
                ));
            }
        }
        if let Some(t) = snap.gpu.temp_c {
            gpu_parts.push((
                format!("{:.0}°C", t),
                Style::default()
                    .fg(theme.temp_color(t))
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if gpu_parts.is_empty() {
            gpu_parts.push((
                gpu_fallback_badge(snap, lang),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        let mut gpu_right_spans = Vec::with_capacity(gpu_parts.len() * 2);
        let mut gpu_right_w = 0u16;
        for (idx, (txt, st)) in gpu_parts.into_iter().enumerate() {
            if idx > 0 {
                gpu_right_w += 3;
                gpu_right_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
            }
            gpu_right_w += display_width(&txt);
            gpu_right_spans.push(Span::styled(txt, st));
        }
        render_split_line_right_spans(
            f,
            chunks[0],
            &snap.gpu.chip_name,
            Style::default().fg(theme.text_primary),
            Line::from(gpu_right_spans),
            gpu_right_w,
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
        let legend = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{:.0}% ", d_lbl, snap.gpu.device_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.red)),
            Span::styled(
                format!("{}{:.0}% ", r_lbl, snap.gpu.render_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.teal)),
            Span::styled(
                format!("{}{:.0}%", t_lbl, snap.gpu.tiler_pct),
                Style::default().fg(theme.text_primary),
            ),
        ]);
        let right_lbl = if inner.width >= 36 { cta } else { ">" };
        render_split_line_widget(
            f,
            chunks[2],
            legend,
            right_lbl,
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        );
    } else if inner.height >= 3 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(1)])
            .split(inner);
        f.render_widget(
            StackedAreaChart {
                data: &data,
                colors: [theme.blue, theme.red, theme.teal],
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            chunks[0],
        );
        let legend = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{:.0}% ", d_lbl, snap.gpu.device_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.red)),
            Span::styled(
                format!("{}{:.0}% ", r_lbl, snap.gpu.render_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.teal)),
            Span::styled(
                format!("{}{:.0}%", t_lbl, snap.gpu.tiler_pct),
                Style::default().fg(theme.text_primary),
            ),
        ]);
        let right_lbl = if inner.width >= 36 { cta } else { ">" };
        render_split_line_widget(
            f,
            chunks[1],
            legend,
            right_lbl,
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        );
    } else if inner.height == 2 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(inner);
        f.render_widget(
            SegmentedBar {
                segments: &[((snap.gpu.device_pct / 100.0).clamp(0.0, 1.0) as f64, theme.teal)],
                track: theme.track,
            },
            chunks[0],
        );
        let legend = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{:.0}% ", d_lbl, snap.gpu.device_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.red)),
            Span::styled(
                format!("{}{:.0}% ", r_lbl, snap.gpu.render_pct),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("■", Style::default().fg(theme.teal)),
            Span::styled(
                format!("{}{:.0}%", t_lbl, snap.gpu.tiler_pct),
                Style::default().fg(theme.text_primary),
            ),
        ]);
        render_split_line_widget(
            f,
            chunks[1],
            legend,
            ">",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        );
    } else {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(6), Constraint::Length(14)])
            .split(inner);
        f.render_widget(
            SegmentedBar {
                segments: &[((snap.gpu.device_pct / 100.0).clamp(0.0, 1.0) as f64, theme.teal)],
                track: theme.track,
            },
            cols[0],
        );
        f.render_widget(
            Paragraph::new(Span::styled(
                format!(" R:{:.0}% T:{:.0}%", snap.gpu.render_pct, snap.gpu.tiler_pct),
                Style::default().fg(theme.text_muted),
            ))
            .alignment(Alignment::Right),
            cols[1],
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_ram_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    session_freed_bytes: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenRam);
    let swapping = snap.ram.pageouts_per_sec >= 1.0;
    let p_lbl = pressure_label(snap.ram.pressure, lang);
    let badge_text = if swapping {
        if lang.is_zh() {
            format!(" {} · 借硬盘中 ", p_lbl)
        } else {
            format!(" {} · PO{:.0} ", p_lbl, snap.ram.pageouts_per_sec)
        }
    } else {
        format!(" {} ", p_lbl)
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
    let title = if lang.is_zh() { "RAM 内存" } else { "RAM" };
    let block = mobile_card_block(title, Some(badge), area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let total = snap.ram.total_bytes.max(1) as f64;
    let used_str = if lang.is_zh() {
        format!(
            "已用 {} / {}",
            format_gib_short(snap.ram.used_bytes),
            format_gib_short(snap.ram.total_bytes)
        )
    } else {
        format!(
            "{} / {}",
            format_gib_short(snap.ram.used_bytes),
            format_gib_short(snap.ram.total_bytes)
        )
    };
    let (right_action_str, right_style) = if session_freed_bytes > 0 {
        (
            if lang.is_zh() {
                format!("✓已释{}", format_gib_short(session_freed_bytes))
            } else {
                format!("✓{}", format_gib_short(session_freed_bytes))
            },
            Style::default()
                .fg(theme.green)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        (
            if lang.is_zh() {
                "清理内存>".to_string()
            } else {
                "FreeUp>".to_string()
            },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        )
    };

    if inner.height >= 3 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(inner);

        render_split_line(
            f,
            chunks[0],
            &used_str,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
            &right_action_str,
            right_style,
        );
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
        let (a_l, w_l, c_l, sw_l) = if lang.is_zh() {
            ("软件", "系统", "压缩", "虚存")
        } else {
            ("A:", "W:", "C:", "Sw:")
        };
        let breakdown = Line::from(vec![
            Span::styled("■", Style::default().fg(theme.blue)),
            Span::styled(
                format!("{}{} ", a_l, format_gib_short(snap.ram.app_bytes)),
                Style::default().fg(theme.text_muted),
            ),
            Span::styled("■", Style::default().fg(theme.amber)),
            Span::styled(
                format!("{}{} ", w_l, format_gib_short(snap.ram.wired_bytes)),
                Style::default().fg(theme.text_muted),
            ),
            Span::styled("■", Style::default().fg(theme.teal)),
            Span::styled(
                format!("{}{}", c_l, format_gib_short(snap.ram.compressed_bytes)),
                Style::default().fg(theme.text_muted),
            ),
        ]);
        let swap_str = if inner.width >= 34 {
            format!("{}{}", sw_l, format_gib_short(snap.ram.swap_used_bytes))
        } else {
            String::new()
        };
        if swap_str.is_empty() {
            f.render_widget(Paragraph::new(breakdown), chunks[2]);
        } else {
            let sw_c = if snap.ram.swap_used_bytes > 0 {
                theme.red
            } else {
                theme.text_muted
            };
            render_split_line_widget(
                f,
                chunks[2],
                breakdown,
                &swap_str,
                Style::default().fg(sw_c),
            );
        }
    } else if inner.height == 2 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(inner);
        render_split_line(
            f,
            chunks[0],
            &used_str,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
            &right_action_str,
            right_style,
        );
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
    } else {
        render_split_line(
            f,
            inner,
            &used_str,
            Style::default().fg(theme.text_primary),
            &right_action_str,
            right_style,
        );
    }
}

fn render_mobile_disk_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenDisk);
    let pct = if snap.disk.total_bytes > 0 {
        (snap.disk.used_bytes as f64 / snap.disk.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    let cta = if lang.is_zh() { "管文件>" } else { "Files>" };
    let ssd_w_prefix = if area.width >= 38 {
        snap.disk
            .ssd_power_watts
            .map(|sw| format!("{} · ", format_ssd_watts(sw)))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let badge_text = match snap.disk.ssd_temp_c {
        Some(t) => format!(" {}{:.0}°C · {:.0}% ", ssd_w_prefix, t, pct),
        None => format!(" {}{:.0}% ", ssd_w_prefix, pct),
    };
    let badge = Span::styled(
        badge_text,
        Style::default()
            .fg(theme.load_color(pct as f32))
            .add_modifier(Modifier::BOLD),
    );
    let title = if lang.is_zh() {
        if area.width >= 48 {
            format!("硬盘 · {}", truncate_to_width(&snap.disk.volume_name, 12))
        } else {
            "硬盘空间".to_string()
        }
    } else {
        truncate_to_width(&snap.disk.volume_name, 14)
    };
    let block = mobile_card_block(&title, Some(badge), area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let ratio = (pct / 100.0).clamp(0.0, 1.0);
    let used_gb = snap.disk.used_bytes as f64 / 1_000_000_000.0;
    let total_gb = snap.disk.total_bytes as f64 / 1_000_000_000.0;
    let cap_str = format!("{:.0}G/{:.0}G", used_gb, total_gb);
    let rw_line = Line::from(vec![
        Span::styled(
            format!("{} ", cap_str),
            Style::default().fg(theme.text_primary),
        ),
        Span::styled(
            if lang.is_zh() {
                format!(
                    "读{} 写{}",
                    format_rate_short(snap.disk.read_bytes_per_sec),
                    format_rate_short(snap.disk.write_bytes_per_sec)
                )
            } else {
                format!(
                    "R:{} W:{}",
                    format_rate_short(snap.disk.read_bytes_per_sec),
                    format_rate_short(snap.disk.write_bytes_per_sec)
                )
            },
            Style::default().fg(theme.text_muted),
        ),
    ]);

    if inner.height >= 3 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(inner);
        let left = if lang.is_zh() {
            format!("已用 {}", format_gb_decimal(snap.disk.used_bytes))
        } else {
            format!("U:{}", format_gb_decimal(snap.disk.used_bytes))
        };
        let right = if lang.is_zh() {
            format!("共 {}", format_gb_decimal(snap.disk.total_bytes))
        } else {
            format!("T:{}", format_gb_decimal(snap.disk.total_bytes))
        };
        render_split_line(
            f,
            chunks[0],
            &left,
            Style::default().fg(theme.text_primary),
            &right,
            Style::default().fg(theme.text_muted),
        );
        f.render_widget(
            SegmentedBar {
                segments: &[(ratio, theme.load_color(pct as f32))],
                track: theme.track,
            },
            chunks[1],
        );
        let rw_only = if lang.is_zh() {
            format!(
                "读 {} 写 {}",
                format_rate(snap.disk.read_bytes_per_sec),
                format_rate(snap.disk.write_bytes_per_sec)
            )
        } else {
            format!(
                "R:{} W:{}",
                format_rate(snap.disk.read_bytes_per_sec),
                format_rate(snap.disk.write_bytes_per_sec)
            )
        };
        render_split_line(
            f,
            chunks[2],
            &rw_only,
            Style::default().fg(theme.text_muted),
            if inner.width >= 34 { cta } else { ">" },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
    } else if inner.height >= 2 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(inner);
        f.render_widget(
            SegmentedBar {
                segments: &[(ratio, theme.load_color(pct as f32))],
                track: theme.track,
            },
            chunks[0],
        );
        render_split_line_widget(
            f,
            chunks[1],
            rw_line,
            if inner.width >= 34 { cta } else { ">" },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
    } else {
        render_split_line_widget(
            f,
            inner,
            rw_line,
            ">",
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_net_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenNet);
    let ports_cta = if lang.is_zh() { "端口>" } else { "Ports>" };
    let badge_text = if area.height >= 5 {
        format!(" {} ", snap.net.primary_iface)
    } else {
        format!(" {} · {} ", snap.net.primary_iface, ports_cta)
    };
    let badge = Span::styled(badge_text, Style::default().fg(theme.text_muted));
    let title = if lang.is_zh() { "网络" } else { "NET" };
    let block = mobile_card_block(title, Some(badge), area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let speed_line = Line::from(vec![
        Span::styled("↓", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("{} ", format_rate_short(snap.net.down_bytes_per_sec)),
            Style::default().fg(theme.text_primary),
        ),
        Span::styled("↑", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
        Span::styled(
            format_rate_short(snap.net.up_bytes_per_sec),
            Style::default().fg(theme.text_primary),
        ),
    ]);

    if inner.height >= 3 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(inner);
        let p_cnt = if lang.is_zh() {
            format!("{}个端口", snap.listening_ports.len())
        } else {
            format!("{}p", snap.listening_ports.len())
        };
        render_split_line_widget(
            f,
            chunks[0],
            speed_line,
            &p_cnt,
            Style::default().fg(theme.text_muted),
        );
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
        render_split_line(
            f,
            chunks[2],
            &format!("⇄ {}", snap.net.local_ip),
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            ports_cta,
            Style::default().fg(theme.blue),
        );
    } else if inner.height == 2 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Length(1)])
            .split(inner);
        render_split_line_widget(
            f,
            chunks[0],
            speed_line,
            snap.net.local_ip.as_str(),
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        );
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
    } else {
        render_split_line_widget(
            f,
            inner,
            speed_line,
            snap.net.local_ip.as_str(),
            Style::default().fg(theme.blue),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_fan_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    tick_count: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenFan);
    let total_w = snap
        .system_power_watts
        .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
    let badge = if let Some(bat) = &snap.battery {
        let w = total_w
            .map(|pw| format!(" {}", format_watts(pw)))
            .unwrap_or_default();
        Some(Span::styled(
            format!(" {:.0}%{} ", bat.charge_pct, w),
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        ))
    } else {
        total_w.map(|pw| {
            Span::styled(
                format!(" {} ", format_watts(pw)),
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            )
        })
    };
    let title = if lang.is_zh() { "风扇/电源" } else { "FAN/PWR" };
    let block = mobile_card_block(title, badge, area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    if snap.fan.fans.is_empty() {
        let right = total_w
            .map(format_watts)
            .unwrap_or_else(|| if lang.is_zh() { "插电中".to_string() } else { "AC".to_string() });
        render_split_line(
            f,
            inner,
            if lang.is_zh() { "无风扇 (静音)" } else { "No fan (Silent)" },
            Style::default().fg(theme.text_muted),
            &right,
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        );
    } else {
        let fan = &snap.fan.fans[0];
        let spinning = fan.rpm > 10.0;
        let icon = if spinning {
            FAN_SPINNER[(tick_count as usize) % FAN_SPINNER.len()]
        } else {
            "○"
        };
        let max_rpm = fan.max_rpm.unwrap_or(5500.0).max(1000.0);
        let ratio = (fan.rpm as f64 / max_rpm as f64).clamp(0.0, 1.0);
        let pct = (ratio * 100.0) as f32;
        if inner.height >= 3 {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Length(1),
                ])
                .split(inner);
            let left = Line::from(vec![
                Span::styled(
                    format!("{} ", icon),
                    Style::default().fg(if spinning { theme.teal } else { theme.text_muted }),
                ),
                Span::styled(
                    if lang.is_zh() {
                        format!("风扇 {} {:>4.0} 转/分", fan.index + 1, fan.rpm)
                    } else {
                        format!("Fan {} {:>4.0} RPM", fan.index + 1, fan.rpm)
                    },
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            let right_s = if let Some(w) = fan.power_watts {
                format!("{} {:.0}%", format_fan_watts(w, fan.power_is_estimated), pct)
            } else {
                format!("{:.0}%", pct)
            };
            render_split_line_widget(
                f,
                rows[0],
                left,
                &right_s,
                Style::default().fg(theme.load_color(pct)),
            );
            f.render_widget(
                SegmentedBar {
                    segments: &[(ratio, theme.teal)],
                    track: theme.track,
                },
                rows[1],
            );
            if snap.fan.fans.len() > 1 {
                let f2 = &snap.fan.fans[1];
                let line = Line::from(vec![
                    Span::styled(
                        if lang.is_zh() {
                            format!("风扇 {}  ", f2.index + 1)
                        } else {
                            format!("Fan {}  ", f2.index + 1)
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                    Span::styled(
                        format!("{:>4.0} RPM", f2.rpm),
                        Style::default().fg(theme.text_primary),
                    ),
                ]);
                f.render_widget(Paragraph::new(line), rows[2]);
            } else if let Some(bat) = &snap.battery {
                if let Some(w) = total_w {
                    let state = if bat.is_charging {
                        if lang.is_zh() { "充电中" } else { "Charging" }
                    } else if bat.external_connected {
                        if lang.is_zh() { "插电中" } else { "AC" }
                    } else if lang.is_zh() {
                        "用电池"
                    } else {
                        "Battery"
                    };
                    let line = Line::from(vec![
                        Span::styled(
                            format_watts(w),
                            Style::default()
                                .fg(theme.amber)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!(" ({})", state), Style::default().fg(theme.text_muted)),
                    ]);
                    let bat_meta = battery_meta_str(snap);
                    if bat_meta.is_empty() {
                        f.render_widget(Paragraph::new(line), rows[2]);
                    } else {
                        render_split_line_widget(
                            f,
                            rows[2],
                            line,
                            &bat_meta,
                            Style::default().fg(theme.text_muted),
                        );
                    }
                }
            } else if let Some(w) = total_w {
                let line = Line::from(vec![
                    Span::styled(
                        if lang.is_zh() { "整机功耗 " } else { "Total Power " },
                        Style::default().fg(theme.text_muted),
                    ),
                    Span::styled(
                        format_watts(w),
                        Style::default()
                            .fg(theme.amber)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        if lang.is_zh() { " (交流电)" } else { " (AC)" },
                        Style::default().fg(theme.text_muted),
                    ),
                ]);
                f.render_widget(Paragraph::new(line), rows[2]);
            }
        } else {
            let rpm_str = if snap.fan.fans.len() > 1 {
                format!("F1:{:.0} F2:{:.0}", fan.rpm, snap.fan.fans[1].rpm)
            } else if lang.is_zh() {
                format!("风扇1 {:.0} 转/分", fan.rpm)
            } else {
                format!("Fan1 {:.0} RPM", fan.rpm)
            };
            let left = Line::from(vec![
                Span::styled(
                    format!("{} ", icon),
                    Style::default().fg(if spinning { theme.teal } else { theme.text_muted }),
                ),
                Span::styled(
                    rpm_str,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            let right = if let Some(w) = total_w {
                format!("{:.0}% · {}", pct, format_watts(w))
            } else {
                format!("{:.0}%", pct)
            };
            render_split_line_widget(
                f,
                inner,
                left,
                &right,
                Style::default().fg(theme.load_color(pct)),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_net_fan_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    tick_count: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenNet);
    let badge = Span::styled(
        format!(" {} ", snap.net.local_ip),
        Style::default().fg(theme.blue),
    );
    let title = if lang.is_zh() { "网络/风扇" } else { "NET/FAN" };
    let block = mobile_card_block(title, Some(badge), area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let speed_line = Line::from(vec![
        Span::styled("↓", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("{} ", format_rate_short(snap.net.down_bytes_per_sec)),
            Style::default().fg(theme.text_primary),
        ),
        Span::styled("↑", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
        Span::styled(
            format_rate_short(snap.net.up_bytes_per_sec),
            Style::default().fg(theme.text_primary),
        ),
    ]);
    let fan_str = if snap.fan.fans.is_empty() {
        snap.system_power_watts
            .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts))
            .map(format_watts)
            .unwrap_or_else(|| if lang.is_zh() { "静音".to_string() } else { "Silent".to_string() })
    } else {
        let fan = &snap.fan.fans[0];
        let icon = if fan.rpm > 10.0 {
            FAN_SPINNER[(tick_count as usize) % FAN_SPINNER.len()]
        } else {
            "○"
        };
        format!("{} {:.0}RPM", icon, fan.rpm)
    };
    render_split_line_widget(
        f,
        inner,
        speed_line,
        &fan_str,
        Style::default().fg(theme.teal),
    );
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_periph_card(
    f: &mut Frame,
    area: Rect,
    periph: &DashboardPeripherals<'_>,
    theme: &Theme,
    lang: Lang,
    focus: FocusCard,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let focused = matches!(focus, FocusCard::Wifi | FocusCard::Bluetooth | FocusCard::Io);
    let title = if zh { "Wi-Fi / 蓝牙 / I/O" } else { "Wi-Fi / BT / I/O" };
    let block = mobile_card_block(title, None, area.width, theme, focused);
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
            Constraint::Min(1),
        ])
        .split(inner);

    // Row 0: Wi-Fi
    let wifi_line = if let Some(w) = periph.wifi {
        let dot_c = if w.connected { theme.green } else { theme.red };
        let sig = w.signal_dbm.map(|s| format!("{}dBm", s)).unwrap_or_else(|| "…".to_string());
        let rate = w.tx_rate_mbps.map(|v| format!(" {}M", v)).unwrap_or_default();
        Line::from(vec![
            Span::styled("WiFi ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(if w.connected { "● " } else { "○ " }, Style::default().fg(dot_c)),
            Span::styled(
                truncate_to_width(&format!("{}{}", sig, rate), rows[0].width.saturating_sub(14)),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(
                w.channel
                    .as_deref()
                    .and_then(|c| c.split(" (").next())
                    .map(|c| format!(" ch{}", c))
                    .unwrap_or_default(),
                Style::default().fg(theme.text_muted),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled("WiFi ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(
                if periph.scanning_wifi { if zh { "读取中…" } else { "Loading…" } } else { "-" },
                Style::default().fg(theme.text_muted),
            ),
        ])
    };
    f.render_widget(Paragraph::new(wifi_line), rows[0]);
    hits.push(rows[0], UiAction::OpenWifi);

    // Row 1: Bluetooth
    let bt_line = if let Some(bt) = periph.bluetooth {
        let conn = bt.devices.iter().filter(|d| d.connected).count();
        let near = bt.devices.iter().filter(|d| !d.connected && d.rssi_dbm.is_some()).count();
        Line::from(vec![
            Span::styled(if zh { "蓝牙 " } else { "BT   " }, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                if zh {
                    format!("{}/{} 已连 · {} 附近", conn, bt.devices.len(), near)
                } else {
                    format!("{}/{} conn · {} near", conn, bt.devices.len(), near)
                },
                Style::default().fg(theme.green),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(if zh { "蓝牙 " } else { "BT   " }, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                if periph.scanning_bt { if zh { "扫描中…" } else { "Scanning…" } } else { "-" },
                Style::default().fg(theme.text_muted),
            ),
        ])
    };
    f.render_widget(Paragraph::new(bt_line), rows[1]);
    hits.push(rows[1], UiAction::OpenBluetooth);

    // Row 2: I/O
    if rows[2].height >= 1 {
        let io_line = if let Some(io) = periph.io_devices {
            let act = io.devices.iter().filter(|d| d.connected).count();
            let first = io
                .devices
                .iter()
                .find(|d| d.connected)
                .map(|d| format!(" · {}", truncate_to_width(&d.name, rows[2].width.saturating_sub(18))))
                .unwrap_or_default();
            Line::from(vec![
                Span::styled("I/O  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!("{}/{}{}", act, io.devices.len(), first),
                    Style::default().fg(theme.text_primary),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled("I/O  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(
                    if periph.scanning_io { if zh { "扫描中…" } else { "Scanning…" } } else { "-" },
                    Style::default().fg(theme.text_muted),
                ),
            ])
        };
        f.render_widget(Paragraph::new(io_line), rows[2]);
        hits.push(rows[2], UiAction::OpenIo);
    }
}

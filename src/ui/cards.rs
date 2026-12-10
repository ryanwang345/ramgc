use crate::state::{
    format_gb_decimal, format_gib, format_gib_short, format_minutes, format_rate,
    format_rate_short, format_uptime, SystemSnapshot, TelemetryHistory,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton, HitMap,
    UiAction,
};
use crate::ui::i18n::{diagnose_health, pressure_label, HealthLevel, Lang};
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
    lang: Lang,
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

    let is_narrow = area.width < 68;
    let max_footer_rows = if area.height >= 24 {
        4
    } else if area.height >= 16 {
        3
    } else {
        2
    };
    let footer_h = if area.width < 94 && area.height >= 12 {
        let btns = mobile_footer_buttons(theme, paused, lang);
        button_bar_rows(area.width, &btns).min(max_footer_rows)
    } else {
        1
    };
    let show_health = area.height >= 20 && !force_compact;

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(if show_health { 1 } else { 0 }),
            Constraint::Min(8),
            Constraint::Length(footer_h),
        ])
        .split(area);

    render_top_bar(f, outer[0], snap, theme, lang, active_alert, hits);
    if show_health {
        render_health_banner(f, outer[1], snap, theme, lang, hits);
    }

    let body = outer[2];
    let footer = outer[3];

    if force_compact || body.height < 18 || body.width < 30 {
        render_compact_hud(f, body, snap, theme, lang, focus, hits);
        render_footer(f, footer, theme, lang, paused, toast, hits);
        return;
    }

    if is_narrow {
        render_mobile_dashboard(
            f,
            body,
            snap,
            history,
            theme,
            lang,
            focus,
            tick_count,
            session_freed_bytes,
            hits,
        );
        render_footer(f, footer, theme, lang, paused, toast, hits);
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
        .split(body);

    let row0 = split_two_cols(rows[0]);
    let row1 = split_two_cols(rows[1]);
    let row2 = split_two_cols(rows[2]);

    render_cpu_card(f, row0[0], snap, history, theme, lang, focus == FocusCard::Cpu, hits);
    render_gpu_card(f, row0[1], snap, history, theme, lang, focus == FocusCard::Gpu, hits);
    render_disk_card(f, row1[0], snap, theme, lang, focus == FocusCard::Disk, hits);
    render_ram_card(
        f,
        row1[1],
        snap,
        theme,
        lang,
        focus == FocusCard::Ram,
        session_freed_bytes,
        hits,
    );
    render_fan_card(
        f,
        row2[0],
        snap,
        theme,
        lang,
        focus == FocusCard::Fan,
        tick_count,
        hits,
    );
    render_net_card(f, row2[1], snap, history, theme, lang, focus == FocusCard::Net, hits);

    render_footer(f, footer, theme, lang, paused, toast, hits);
}

fn short_kernel_label(kernel: &str) -> String {
    let mut parts = kernel.split_whitespace();
    let sys = parts.next().unwrap_or(kernel);
    if let Some(rel) = parts.next() {
        // Strip verbose Linux build/git suffixes (e.g. "7.2.12-orbstack-00394-gbecdd61" -> "7.2.12")
        let clean_rel = rel.split('-').next().unwrap_or(rel);
        format!("{} {}", sys, clean_rel)
    } else {
        sys.to_string()
    }
}

fn gpu_fallback_badge(snap: &SystemSnapshot, lang: Lang) -> String {
    if snap.gpu.chip_name.contains("Headless") {
        if lang.is_zh() {
            "无独显".to_string()
        } else {
            "No GPU".to_string()
        }
    } else if snap.gpu.chip_name.contains("Apple") {
        "Apple GPU".to_string()
    } else {
        "GPU".to_string()
    }
}

fn battery_meta_str(snap: &SystemSnapshot) -> String {
    let Some(bat) = &snap.battery else {
        return String::new();
    };
    let rem = bat
        .time_remaining_mins
        .filter(|_| !bat.fully_charged)
        .map(format_minutes)
        .unwrap_or_default();
    let hlth = match (bat.health_pct, bat.cycle_count) {
        (Some(h), Some(c)) => format!("{:.0}%({}c)", h, c),
        (Some(h), None) => format!("{:.0}%", h),
        _ => String::new(),
    };
    match (rem.is_empty(), hlth.is_empty()) {
        (false, false) => format!("{} · {}", rem, hlth),
        (false, true) => rem,
        (true, false) => hlth,
        (true, true) => String::new(),
    }
}

fn render_health_banner(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let narrow = area.width < 68;
    let (msg, level, action) = diagnose_health(snap, narrow, lang);
    let (icon, color) = match level {
        HealthLevel::Good => ("●", theme.green),
        HealthLevel::Warn => ("▲", theme.amber),
        HealthLevel::Hot => ("!", theme.red),
    };
    let mut left_spans = vec![
        Span::styled(
            format!(" {} ", icon),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            msg.as_str(),
            Style::default()
                .fg(if level == HealthLevel::Good {
                    theme.text_muted
                } else {
                    color
                })
                .add_modifier(if level == HealthLevel::Good {
                    Modifier::empty()
                } else {
                    Modifier::BOLD
                }),
        ),
    ];
    if narrow && level == HealthLevel::Good {
        let up = format_uptime(snap.cpu.uptime_secs);
        let up_text = if lang.is_zh() {
            format!(" · {}", up)
        } else {
            format!(" · Up {}", up)
        };
        left_spans.push(Span::styled(up_text, Style::default().fg(theme.text_muted)));
    }
    let left_line = Line::from(left_spans);

    let (right_text, right_style, right_action) = if narrow {
        (
            format!("{} ", snap.os.hostname),
            Style::default().fg(theme.teal),
            UiAction::OpenSystem,
        )
    } else {
        let bat_meta = battery_meta_str(snap);
        if !bat_meta.is_empty() {
            (
                format!("{} ", bat_meta),
                Style::default().fg(theme.text_muted),
                UiAction::OpenCpu,
            )
        } else if area.width < 84 {
            (
                format!("{} ", snap.os.hostname),
                Style::default().fg(theme.teal),
                UiAction::OpenSystem,
            )
        } else {
            (String::new(), Style::default().fg(theme.text_muted), action)
        }
    };

    if right_text.is_empty() {
        f.render_widget(Paragraph::new(left_line), area);
        hits.push(area, action);
    } else {
        let right_len = display_width(&right_text).min(area.width / 2);
        let avail_left = area.width.saturating_sub(right_len + 4);
        let safe_left = if narrow && level == HealthLevel::Good {
            left_line
        } else {
            Line::from(vec![
                Span::styled(
                    format!(" {} ", icon),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_to_width(&msg, avail_left),
                    Style::default()
                        .fg(if level == HealthLevel::Good {
                            theme.text_muted
                        } else {
                            color
                        })
                        .add_modifier(if level == HealthLevel::Good {
                            Modifier::empty()
                        } else {
                            Modifier::BOLD
                        }),
                ),
            ])
        };
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(1), Constraint::Length(right_len)])
            .split(area);
        f.render_widget(Paragraph::new(safe_left), cols[0]);
        f.render_widget(
            Paragraph::new(Span::styled(right_text, right_style)).alignment(Alignment::Right),
            cols[1],
        );
        hits.push(cols[0], action);
        hits.push(cols[1], right_action);
    }
}

fn render_top_bar(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    active_alert: Option<&str>,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let w = area.width;
    let os = &snap.os;
    let short_arch = os
        .arch
        .split_whitespace()
        .next()
        .unwrap_or(os.arch.as_str());
    let short_kernel = short_kernel_label(&os.kernel_version);
    let uptime = format_uptime(snap.cpu.uptime_secs);

    // Build right-aligned metadata: Alert OR [Host ·] Uptime · Power
    let (right_line, right_w, right_action): (Line<'static>, u16, UiAction) =
        if let Some(alert) = active_alert {
            let act = if alert.contains("RAM") {
                UiAction::OpenRam
            } else {
                UiAction::OpenCpu
            };
            let max_alert = w.saturating_sub(14);
            let txt = format!("! {} ", truncate_to_width(alert, max_alert));
            let rw = display_width(&txt);
            (
                Line::from(Span::styled(
                    txt,
                    Style::default().fg(theme.red).add_modifier(Modifier::BOLD),
                )),
                rw,
                act,
            )
        } else if w < 68 {
            if let Some(bat) = &snap.battery {
                let color = if bat.charge_pct <= 15.0 && !bat.is_charging {
                    theme.red
                } else if bat.is_charging {
                    theme.green
                } else {
                    theme.teal
                };
                let icon = if bat.is_charging {
                    "⚡"
                } else if bat.external_connected {
                    "🔌"
                } else {
                    "🔋"
                };
                let watts = bat
                    .power_watts
                    .map(|pw| format!(" {:.1}W", pw))
                    .unwrap_or_default();
                let txt = format!("{}{:.0}%{} ", icon, bat.charge_pct, watts);
                let rw = display_width(&txt);
                (
                    Line::from(Span::styled(
                        txt,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    )),
                    rw,
                    UiAction::OpenCpu,
                )
            } else {
                let txt = if lang.is_zh() {
                    "插电 ".to_string()
                } else {
                    "AC ".to_string()
                };
                let rw = display_width(&txt);
                (
                    Line::from(Span::styled(txt, Style::default().fg(theme.text_muted))),
                    rw,
                    UiAction::OpenSystem,
                )
            }
        } else {
            let show_host = w >= 84 || snap.battery.is_none();
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut rw: u16 = 0;

            if show_host {
                let h = os.hostname.clone();
                rw += display_width(&h);
                spans.push(Span::styled(h, Style::default().fg(theme.teal)));
                spans.push(Span::styled(" | ", Style::default().fg(theme.text_muted)));
                rw += 3;
            }

            let up_str = if lang.is_zh() {
                if w >= 96 {
                    format!("已开机 {}", uptime)
                } else {
                    uptime
                }
            } else if w >= 96 {
                format!("Uptime {}", uptime)
            } else {
                format!("Up {}", uptime)
            };
            rw += display_width(&up_str);
            spans.push(Span::styled(up_str, Style::default().fg(theme.text_muted)));

            spans.push(Span::styled(" | ", Style::default().fg(theme.text_muted)));
            rw += 3;

            let act = if let Some(bat) = &snap.battery {
                let color = if bat.charge_pct <= 15.0 && !bat.is_charging {
                    theme.red
                } else if bat.is_charging {
                    theme.green
                } else {
                    theme.teal
                };
                let icon = if bat.is_charging {
                    "⚡"
                } else if bat.external_connected {
                    "🔌"
                } else {
                    "🔋"
                };
                let watts = bat
                    .power_watts
                    .map(|pw| format!(" {:.1}W", pw))
                    .unwrap_or_default();
                let pwr = format!("{} {:.0}%{} ", icon, bat.charge_pct, watts);
                rw += display_width(&pwr);
                spans.push(Span::styled(
                    pwr,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ));
                UiAction::OpenCpu
            } else {
                let pwr = if w >= 96 {
                    if lang.is_zh() {
                        "交流电源 ".to_string()
                    } else {
                        "AC Power ".to_string()
                    }
                } else if lang.is_zh() {
                    "插电 ".to_string()
                } else {
                    "AC ".to_string()
                };
                rw += display_width(&pwr);
                spans.push(Span::styled(pwr, Style::default().fg(theme.text_muted)));
                UiAction::OpenSystem
            };

            (Line::from(spans), rw, act)
        };

    let right_len = right_w.saturating_add(1).min(w.saturating_sub(8));
    let avail_left = w.saturating_sub(right_len + 1);

    let left_line = if w < 36 {
        Line::from(Span::styled(
            " vitals",
            Style::default()
                .fg(theme.blue)
                .add_modifier(Modifier::BOLD),
        ))
    } else if w < 68 {
        let arch_suffix = format!(" | {}", short_arch);
        let fixed_w = display_width(" vitals | ") + display_width(&arch_suffix);
        if avail_left > fixed_w + 4 {
            let os_max = avail_left.saturating_sub(fixed_w);
            Line::from(vec![
                Span::styled(
                    " vitals",
                    Style::default()
                        .fg(theme.blue)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" | ", Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&os.os_name, os_max),
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(arch_suffix, Style::default().fg(theme.text_muted)),
            ])
        } else {
            let os_max = avail_left.saturating_sub(display_width(" vitals | "));
            Line::from(vec![
                Span::styled(
                    " vitals",
                    Style::default()
                        .fg(theme.blue)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" | ", Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&os.os_name, os_max),
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
            ])
        }
    } else {
        let suffix = if w >= 78 {
            format!(" | {} | {}", short_kernel, short_arch)
        } else {
            format!(" | {}", short_arch)
        };
        let fixed_w = display_width(" vitals | ") + display_width(&suffix);
        let os_max = avail_left.saturating_sub(fixed_w).max(6);
        Line::from(vec![
            Span::styled(
                " vitals",
                Style::default()
                    .fg(theme.blue)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" | ", Style::default().fg(theme.text_muted)),
            Span::styled(
                truncate_to_width(&os.os_name, os_max),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(suffix, Style::default().fg(theme.text_muted)),
        ])
    };

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(Paragraph::new(left_line), cols[0]);
    f.render_widget(Paragraph::new(right_line).alignment(Alignment::Right), cols[1]);
    hits.push(cols[0], UiAction::OpenSystem);
    hits.push(cols[1], right_action);
}

#[allow(clippy::too_many_arguments)]
fn render_mobile_dashboard(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focus: FocusCard,
    tick_count: u64,
    session_freed_bytes: u64,
    hits: &mut HitMap,
) {
    let h = area.height;

    if h >= 24 {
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
    let (badge_text, badge_color) = match snap.cpu.temp_c {
        Some(t) => {
            if lang.is_zh() {
                (format!(" 峰{:.0}% · {:.1}°C ", peak.round(), t), theme.temp_color(t))
            } else {
                (format!(" Pk {:.0}% · {:.1}°C ", peak.round(), t), theme.temp_color(t))
            }
        }
        None => {
            if lang.is_zh() {
                (format!(" 峰{:.0}% · {}核 ", peak.round(), snap.cpu.core_count), theme.blue)
            } else {
                (format!(" Pk {:.0}% · {}C ", peak.round(), snap.cpu.core_count), theme.blue)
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
    let badge_text = match snap.gpu.temp_c {
        Some(t) => {
            if lang.is_zh() {
                format!(" 峰{:.0}% · {:.0}°C ", peak.round(), t)
            } else {
                format!(" Pk {:.0}% · {:.0}°C ", peak.round(), t)
            }
        }
        None => {
            if lang.is_zh() {
                format!(" 峰{:.0}% ", peak.round())
            } else {
                format!(" Pk {:.0}% ", peak.round())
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
        let core_text = match (snap.gpu.core_count, snap.gpu.temp_c) {
            (Some(c), Some(t)) => {
                if lang.is_zh() {
                    format!("{} 核 · {:.0}°C", c, t)
                } else {
                    format!("{} Core · {:.0}°C", c, t)
                }
            }
            (Some(c), None) => {
                if lang.is_zh() {
                    format!("{} 核", c)
                } else {
                    format!("{} Core", c)
                }
            }
            (None, Some(t)) => format!("{:.0}°C", t),
            (None, None) => gpu_fallback_badge(snap, lang),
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
    let cta = if lang.is_zh() { "查缓存>" } else { "Detail>" };
    let badge_text = match snap.disk.ssd_temp_c {
        Some(t) => format!(" {:.0}°C · {:.0}% ", t, pct),
        None => format!(" {:.0}% ", pct),
    };
    let badge = Span::styled(
        badge_text,
        Style::default()
            .fg(theme.load_color(pct as f32))
            .add_modifier(Modifier::BOLD),
    );
    let title = if lang.is_zh() {
        if area.width >= 40 {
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
    let badge = if let Some(bat) = &snap.battery {
        let w = bat
            .power_watts
            .map(|pw| format!(" {:.1}W", pw))
            .unwrap_or_default();
        Some(Span::styled(
            format!(" {:.0}%{} ", bat.charge_pct, w),
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        ))
    } else {
        None
    };
    let title = if lang.is_zh() { "风扇/电源" } else { "FAN/PWR" };
    let block = mobile_card_block(title, badge, area.width, theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    if snap.fan.fans.is_empty() {
        let right = snap
            .battery
            .as_ref()
            .and_then(|b| b.power_watts.map(|w| format!("{:.1}W", w)))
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
            render_split_line_widget(
                f,
                rows[0],
                left,
                &format!("{:.0}%", pct),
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
                if let Some(w) = bat.power_watts {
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
                            format!("{:.1}W", w),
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
            let right = if let Some(bat) = &snap.battery {
                if let Some(w) = bat.power_watts {
                    format!("{:.0}% · {:.1}W", pct, w)
                } else {
                    format!("{:.0}%", pct)
                }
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
        snap.battery
            .as_ref()
            .and_then(|b| b.power_watts.map(|w| format!("{:.1}W", w)))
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

fn render_compact_hud(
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
    let temp_str = snap
        .cpu
        .temp_c
        .map(|t| format!(" {:.0}°C", t))
        .unwrap_or_default();
    if show_bar && narrow {
        let val = format!("{:>3.0}%{}", cpu_total, temp_str);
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
    if show_bar && narrow {
        let val = format!("D{:>2.0}% R{:.0}%", snap.gpu.device_pct, snap.gpu.render_pct);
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

#[allow(clippy::too_many_arguments)]
fn render_cpu_card(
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
        .fold(0.0f32, f32::max);
    let badge = Span::styled(
        if lang.is_zh() {
            format!(" 峰值 {:>3.0}% · 看核心> ", peak.round())
        } else {
            format!(" Peak {:>3.0}% · Cores> ", peak.round())
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if lang.is_zh() { "CPU 处理器" } else { "CPU" },
        Some(badge),
        theme,
        focused,
    );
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
        None => (
            if lang.is_zh() {
                format!("{} 核", snap.cpu.core_count)
            } else {
                format!("{} Cores", snap.cpu.core_count)
            },
            theme.blue,
        ),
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

    let (l_u, l_s, l_i) = if lang.is_zh() {
        ("软件占用", "系统占用", "空闲")
    } else {
        ("User", "Sys", "Idle")
    };
    render_legend_row(f, legend_rows[0], theme.blue, l_u, snap.cpu.user_pct, theme);
    render_legend_row(f, legend_rows[1], theme.red, l_s, snap.cpu.system_pct, theme);
    render_legend_row(f, legend_rows[2], theme.track, l_i, snap.cpu.idle_pct, theme);
}

#[allow(clippy::too_many_arguments)]
fn render_gpu_card(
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
    let peak = data.iter().map(|&(d, _, _)| d).fold(0.0f32, f32::max);
    let badge = Span::styled(
        if lang.is_zh() {
            format!(" 峰值 {:>3.0}% · 看详情> ", peak.round())
        } else {
            format!(" Peak {:>3.0}% · Detail> ", peak.round())
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if lang.is_zh() { "GPU 显卡" } else { "GPU" },
        Some(badge),
        theme,
        focused,
    );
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
        (Some(c), Some(t)) => {
            if lang.is_zh() {
                format!("{} 核 · {:.0}°C", c, t)
            } else {
                format!("{} Core · {:.0}°C", c, t)
            }
        }
        (Some(c), None) => {
            if lang.is_zh() {
                format!("{} 核", c)
            } else {
                format!("{} Core", c)
            }
        }
        (None, Some(t)) => format!("{:.0}°C", t),
        (None, None) => gpu_fallback_badge(snap, lang),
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

    let (l_d, l_r, l_t) = if lang.is_zh() {
        ("总负载", "画面与AI渲染", "几何图形")
    } else {
        ("Device", "Render", "Tiler")
    };
    render_legend_row(f, legend_rows[0], theme.blue, l_d, snap.gpu.device_pct, theme);
    render_legend_row(f, legend_rows[1], theme.red, l_r, snap.gpu.render_pct, theme);
    render_legend_row(f, legend_rows[2], theme.teal, l_t, snap.gpu.tiler_pct, theme);
}

fn render_disk_card(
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
    let badge_text = match snap.disk.ssd_temp_c {
        Some(t) => format!(" {:.0}°C · {:.0}% ", t, pct),
        None => format!(" {:.0}% ", pct),
    };
    let badge = Span::styled(badge_text, Style::default().fg(theme.load_color(pct as f32)));
    let title = if lang.is_zh() {
        "硬盘空间"
    } else {
        snap.disk.volume_name.as_str()
    };
    let block = card_block(title, Some(badge), theme, focused);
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

    let ratio = (pct / 100.0).clamp(0.0, 1.0);
    f.render_widget(
        SegmentedBar {
            segments: &[(ratio, theme.load_color(pct as f32))],
            track: theme.track,
        },
        chunks[1],
    );

    let rw = if lang.is_zh() {
        format!(
            "读 {:>7} 写 {:>7}",
            format_rate(snap.disk.read_bytes_per_sec),
            format_rate(snap.disk.write_bytes_per_sec)
        )
    } else {
        format!(
            "R:{:>7}  W:{:>7}",
            format_rate(snap.disk.read_bytes_per_sec),
            format_rate(snap.disk.write_bytes_per_sec)
        )
    };
    render_split_line(
        f,
        chunks[3],
        &rw,
        Style::default().fg(theme.text_muted),
        if lang.is_zh() { "查缓存>" } else { "Detail>" },
        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
    );
}

#[allow(clippy::too_many_arguments)]
fn render_ram_card(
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
            format!(" {} · PO {:.0}/s ", p_lbl, snap.ram.pageouts_per_sec)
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
    let block = card_block(
        if lang.is_zh() { "Mem 内存" } else { "Mem" },
        Some(badge),
        theme,
        focused,
    );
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

    let left = if lang.is_zh() {
        format!("已用 {}", format_gib(snap.ram.used_bytes))
    } else {
        format!("U:{}", format_gib(snap.ram.used_bytes))
    };
    let right = if lang.is_zh() {
        format!("共 {}", format_gib(snap.ram.total_bytes))
    } else {
        format!("T:{}", format_gib(snap.ram.total_bytes))
    };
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

    let (a_l, w_l, c_l) = if lang.is_zh() {
        ("软件", "系统", "压缩")
    } else {
        ("App ", "Wire ", "Comp ")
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
    f.render_widget(Paragraph::new(breakdown), chunks[2]);

    let (status_left, status_style) = if session_freed_bytes > 0 {
        (
            if lang.is_zh() {
                format!("✓ 已释放 {}", format_gib(session_freed_bytes))
            } else {
                format!("✓ Freed {}", format_gib(session_freed_bytes))
            },
            Style::default()
                .fg(theme.green)
                .add_modifier(Modifier::BOLD),
        )
    } else if snap.ram.swap_used_bytes > 0 {
        (
            if lang.is_zh() {
                format!("Swp(虚存) {}", format_gib_short(snap.ram.swap_used_bytes))
            } else {
                format!("Swp {}", format_gib_short(snap.ram.swap_used_bytes))
            },
            Style::default().fg(theme.text_muted),
        )
    } else {
        (
            if lang.is_zh() {
                "Swp(虚存) 0M".to_string()
            } else {
                "Swp 0M".to_string()
            },
            Style::default().fg(theme.text_muted),
        )
    };

    render_split_line(
        f,
        chunks[4],
        &status_left,
        status_style,
        if lang.is_zh() { "清理内存>" } else { "Free Up" },
        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
    );
}

#[allow(clippy::too_many_arguments)]
fn render_fan_card(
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
    let badge = if snap.fan.fans.is_empty() {
        None
    } else {
        let spinning = snap.fan.fans.iter().any(|fn_i| fn_i.rpm > 10.0);
        let manual = snap.fan.fans.iter().any(|fn_i| fn_i.manual_mode);
        let icon = if spinning {
            FAN_SPINNER[(tick_count as usize) % FAN_SPINNER.len()]
        } else {
            "○"
        };
        let cta = if lang.is_zh() {
            if manual { "手动 · 调速>" } else { "调速>" }
        } else if manual {
            "Manual · Control>"
        } else {
            "Control>"
        };
        Some(Span::styled(
            format!(" {} {} ", icon, cta),
            Style::default().fg(if manual {
                theme.amber
            } else if spinning {
                theme.teal
            } else {
                theme.blue
            }),
        ))
    };
    let block = card_block(
        if lang.is_zh() { "风扇与电源" } else { "FAN" },
        badge,
        theme,
        focused,
    );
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
            Paragraph::new(Span::styled(
                if lang.is_zh() { "无风扇（静音机身）" } else { "No fan" },
                Style::default().fg(theme.text_muted),
            ))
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
    let left = if lang.is_zh() {
        format!("风扇 {}  {:>4.0} 转/分", fan.index + 1, fan.rpm)
    } else {
        format!("Fan {}  {:>4.0} RPM", fan.index + 1, fan.rpm)
    };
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
            if let Some(w) = bat.power_watts {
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
                        if lang.is_zh() { "整机功耗 " } else { "Power  " },
                        Style::default().fg(theme.text_muted),
                    ),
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

#[allow(clippy::too_many_arguments)]
fn render_net_card(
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
    let badge = Span::styled(
        if lang.is_zh() {
            format!(" {} · 看端口> ", snap.net.primary_iface)
        } else {
            format!(" {} · Ports> ", snap.net.primary_iface)
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if lang.is_zh() { "网络与端口" } else { "INTERNET" },
        Some(badge),
        theme,
        focused,
    );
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
    if area.width == 0 || area.height == 0 {
        return;
    }
    let right_len = display_width(right).min(area.width.saturating_sub(1));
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

fn render_split_line_widget(
    f: &mut Frame,
    area: Rect,
    left: Line<'_>,
    right: &str,
    right_style: Style,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let right_len = display_width(right).min(area.width.saturating_sub(1));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(Paragraph::new(left), cols[0]);
    f.render_widget(
        Paragraph::new(Span::styled(right, right_style)).alignment(Alignment::Right),
        cols[1],
    );
}

fn mobile_footer_buttons(theme: &Theme, paused: bool, lang: Lang) -> [ActionButton<'static>; 12] {
    if lang.is_zh() {
        let pause_lbl = if paused { "继续" } else { "暂停" };
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[o]", label: "系统", key_color: theme.teal, action: UiAction::OpenSystem },
            ActionButton { key: "[l]", label: "EN", key_color: theme.green, action: UiAction::ToggleLang },
            ActionButton { key: "[t]", label: "主题", key_color: theme.teal, action: UiAction::CycleTheme },
            ActionButton { key: "[m]", label: "极简", key_color: theme.blue, action: UiAction::ToggleCompact },
            ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
            ActionButton { key: "[?]", label: "说明", key_color: theme.amber, action: UiAction::OpenHelp },
            ActionButton { key: "[q]", label: "退出", key_color: theme.red, action: UiAction::Quit },
        ]
    } else {
        let pause_lbl = if paused { "Run" } else { "Pause" };
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[o]", label: "OS", key_color: theme.teal, action: UiAction::OpenSystem },
            ActionButton { key: "[l]", label: "中文", key_color: theme.green, action: UiAction::ToggleLang },
            ActionButton { key: "[t]", label: "Theme", key_color: theme.teal, action: UiAction::CycleTheme },
            ActionButton { key: "[m]", label: "Mini", key_color: theme.blue, action: UiAction::ToggleCompact },
            ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
            ActionButton { key: "[?]", label: "Help", key_color: theme.amber, action: UiAction::OpenHelp },
            ActionButton { key: "[q]", label: "Quit", key_color: theme.red, action: UiAction::Quit },
        ]
    }
}

fn render_footer(
    f: &mut Frame,
    area: Rect,
    theme: &Theme,
    lang: Lang,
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
            ))
            .wrap(ratatui::widgets::Wrap { trim: true }),
            area,
        );
        return;
    }

    if area.width < 94 {
        let buttons = mobile_footer_buttons(theme, paused, lang);
        render_button_bar(f, area, &buttons, theme.text_muted, hits);
        return;
    }

    if lang.is_zh() {
        let pause_lbl = if paused { "继续" } else { "暂停" };
        let buttons = [
            ActionButton { key: "[c]", label: "处理器", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "显卡", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "清理内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[o]", label: "系统", key_color: theme.teal, action: UiAction::OpenSystem },
            ActionButton { key: "[l]", label: "EN", key_color: theme.green, action: UiAction::ToggleLang },
            ActionButton { key: "[t]", label: "主题", key_color: theme.teal, action: UiAction::CycleTheme },
            ActionButton { key: "[m]", label: "极简", key_color: theme.blue, action: UiAction::ToggleCompact },
            ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
            ActionButton { key: "[?]", label: "说明", key_color: theme.amber, action: UiAction::OpenHelp },
            ActionButton { key: "[q]", label: "退出", key_color: theme.red, action: UiAction::Quit },
        ];
        render_button_bar(f, area, &buttons, theme.text_muted, hits);
    } else {
        let pause_lbl = if paused { "Resume" } else { "Pause" };
        let buttons = [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[o]", label: "OS", key_color: theme.teal, action: UiAction::OpenSystem },
            ActionButton { key: "[l]", label: "中文", key_color: theme.green, action: UiAction::ToggleLang },
            ActionButton { key: "[t]", label: theme.kind.name(), key_color: theme.teal, action: UiAction::CycleTheme },
            ActionButton { key: "[m]", label: "Mini", key_color: theme.blue, action: UiAction::ToggleCompact },
            ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
            ActionButton { key: "[?]", label: "Guide", key_color: theme.amber, action: UiAction::OpenHelp },
            ActionButton { key: "[q]", label: "Quit", key_color: theme.red, action: UiAction::Quit },
        ];
        render_button_bar(f, area, &buttons, theme.text_muted, hits);
    }
}

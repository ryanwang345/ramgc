//! Dashboard header, health status banner, and responsive bottom action bar.

use super::ToastKind;
use crate::state::{format_minutes, format_uptime, format_watts, SystemSnapshot};
use crate::ui::actions::{
    display_width, render_button_bar, truncate_to_width, ActionButton, HitMap, UiAction,
};
use crate::ui::i18n::{diagnose_health, HealthLevel, Lang};
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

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


pub(super) fn battery_meta_str(snap: &SystemSnapshot) -> String {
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

pub(super) fn render_health_banner(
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
        let clk = format_local_clock(if area.width >= 48 { ClockFmt::ShortDateSec } else { ClockFmt::ShortDateHm });
        let sep = if area.width < 46 { " " } else { " · " };
        let txt = if clk.is_empty() {
            format!("{} ", snap.os.hostname)
        } else {
            format!("{}{}{} ", clk, sep, snap.os.hostname)
        };
        (
            txt,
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
        let right_len = display_width(&right_text).min(area.width.saturating_sub(17));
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

#[derive(Clone, Copy)]
enum ClockFmt {
    FullDateSec,
    ShortDateSec,
    ShortDateHm,
}

/// Format current local date & wall-clock time via `localtime_r` (zero subprocesses).
fn format_local_clock(fmt: ClockFmt) -> String {
    unsafe {
        let now: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return String::new();
        }
        let year = tm.tm_year + 1900;
        let mon = tm.tm_mon + 1;
        match fmt {
            ClockFmt::FullDateSec => {
                format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", year, mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
            }
            ClockFmt::ShortDateSec => {
                format!("{:02}-{:02} {:02}:{:02}:{:02}", mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
            }
            ClockFmt::ShortDateHm => {
                format!("{:02}-{:02} {:02}:{:02}", mon, tm.tm_mday, tm.tm_hour, tm.tm_min)
            }
        }
    }
}

pub(super) fn render_top_bar(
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
                let watts = snap
                    .system_power_watts
                    .or(bat.power_watts)
                    .map(|pw| format!(" {}", format_watts(pw)))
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
            } else if let Some(pw) = snap.system_power_watts {
                let txt = format!("⚡{} ", format_watts(pw));
                let rw = display_width(&txt);
                (
                    Line::from(Span::styled(
                        txt,
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    rw,
                    UiAction::OpenCpu,
                )
            } else {
                let txt = if lang.is_zh() { "插电 " } else { "AC " };
                let rw = display_width(&txt);
                (
                    Line::from(Span::styled(txt, Style::default().fg(theme.text_muted))),
                    rw,
                    UiAction::OpenSystem,
                )
            }
        } else {
            let show_host = w >= 96 || (w >= 86 && snap.battery.is_none());
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut rw: u16 = 0;

            let clk = format_local_clock(if w >= 108 { ClockFmt::FullDateSec } else { ClockFmt::ShortDateSec });
            if !clk.is_empty() {
                rw += display_width(&clk) + 3;
                spans.push(Span::styled(
                    clk,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(" | ", Style::default().fg(theme.text_muted)));
            }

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
                let watts = snap
                    .system_power_watts
                    .or(bat.power_watts)
                    .map(|pw| format!(" {}", format_watts(pw)))
                    .unwrap_or_default();
                let pwr = format!("{} {:.0}%{} ", icon, bat.charge_pct, watts);
                rw += display_width(&pwr);
                spans.push(Span::styled(
                    pwr,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ));
                UiAction::OpenCpu
            } else if let Some(pw) = snap.system_power_watts {
                let w_str = format_watts(pw);
                let pwr = if w >= 96 {
                    if lang.is_zh() {
                        format!("⚡ 总功耗 {} ", w_str)
                    } else {
                        format!("⚡ Total {} ", w_str)
                    }
                } else {
                    format!("⚡ {} ", w_str)
                };
                rw += display_width(&pwr);
                spans.push(Span::styled(
                    pwr,
                    Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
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

    let right_len = if w < 68 {
        right_w
    } else {
        right_w.saturating_add(1)
    }
    .min(w.saturating_sub(8));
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

pub(super) fn desktop_footer_buttons(
    theme: &Theme,
    paused: bool,
    lang: Lang,
) -> [ActionButton<'static>; 14] {
    if lang.is_zh() {
        let pause_lbl = if paused { "继续" } else { "暂停" };
        [
            ActionButton { key: "[c]", label: "处理器", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "显卡", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "清理内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[b]", label: "蓝牙", key_color: theme.teal, action: UiAction::OpenBluetooth },
            ActionButton { key: "[i]", label: "I/O", key_color: theme.teal, action: UiAction::OpenIo },
            ActionButton { key: "[o]", label: "系统", key_color: theme.teal, action: UiAction::OpenSystem },
            ActionButton { key: "[l]", label: "EN", key_color: theme.green, action: UiAction::ToggleLang },
            ActionButton { key: "[t]", label: "主题", key_color: theme.teal, action: UiAction::CycleTheme },
            ActionButton { key: "[m]", label: "极简", key_color: theme.blue, action: UiAction::ToggleCompact },
            ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
            ActionButton { key: "[?]", label: "说明", key_color: theme.amber, action: UiAction::OpenHelp },
            ActionButton { key: "[q]", label: "退出", key_color: theme.red, action: UiAction::Quit },
        ]
    } else {
        let pause_lbl = if paused { "Resume" } else { "Pause" };
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[b]", label: "BT", key_color: theme.teal, action: UiAction::OpenBluetooth },
            ActionButton { key: "[i]", label: "I/O", key_color: theme.teal, action: UiAction::OpenIo },
            ActionButton { key: "[o]", label: "OS", key_color: theme.teal, action: UiAction::OpenSystem },
            ActionButton { key: "[l]", label: "中文", key_color: theme.green, action: UiAction::ToggleLang },
            ActionButton { key: "[t]", label: theme.kind.name(), key_color: theme.teal, action: UiAction::CycleTheme },
            ActionButton { key: "[m]", label: "Mini", key_color: theme.blue, action: UiAction::ToggleCompact },
            ActionButton { key: "[p]", label: pause_lbl, key_color: theme.blue, action: UiAction::TogglePause },
            ActionButton { key: "[?]", label: "Guide", key_color: theme.amber, action: UiAction::OpenHelp },
            ActionButton { key: "[q]", label: "Quit", key_color: theme.red, action: UiAction::Quit },
        ]
    }
}

pub(super) fn mobile_footer_buttons(theme: &Theme, paused: bool, lang: Lang) -> [ActionButton<'static>; 14] {
    if lang.is_zh() {
        let pause_lbl = if paused { "继续" } else { "暂停" };
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[b]", label: "蓝牙", key_color: theme.teal, action: UiAction::OpenBluetooth },
            ActionButton { key: "[i]", label: "I/O", key_color: theme.teal, action: UiAction::OpenIo },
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
            ActionButton { key: "[b]", label: "BT", key_color: theme.teal, action: UiAction::OpenBluetooth },
            ActionButton { key: "[i]", label: "I/O", key_color: theme.teal, action: UiAction::OpenIo },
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

pub(super) fn render_footer(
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

    let buttons = desktop_footer_buttons(theme, paused, lang);
    render_button_bar(f, area, &buttons, theme.text_muted, hits);
}

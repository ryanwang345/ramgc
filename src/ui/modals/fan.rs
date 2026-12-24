//! Interactive Smart Fan & Cooling Control modal (`[v]` or click FAN card).

use super::{modal_frame, modal_rect};
use crate::state::{
    format_fan_watts, format_ssd_watts, format_watts, FanControlMode, SystemSnapshot,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, ActionButton, HitMap, UiAction,
};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

/// Interactive Smart Fan & Cooling Control modal (`[v]` or click FAN card):
/// Supports Auto, Smart thermal curve, 100% Boost, and 10%-step Manual speed adjustment,
/// with automatic thermal safety (>=92°C) and auto-restore to system control on exit.
#[allow(clippy::too_many_arguments)]
pub fn render_fan_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    fan_mode: FanControlMode,
    fan_status: Option<(&str, ToastKind)>,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(84, 78, area);
    let narrow = popup.width < 60;
    let title = if zh {
        if narrow {
            format!(" 智能风扇 · {} ", fan_mode.label(true))
        } else {
            format!(" 智能风扇与散热控制 · 当前模式: {} ", fan_mode.label(true))
        }
    } else if narrow {
        format!(" Fan · {} ", fan_mode.label(false))
    } else {
        format!(" Smart Fan & Cooling Control · Mode: {} ", fan_mode.label(false))
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[1]", label: "系统自动", key_color: theme.green, action: UiAction::FanSetAuto },
            ActionButton { key: "[2]", label: "智能温控", key_color: theme.teal, action: UiAction::FanSetSmart },
            ActionButton { key: "[3]", label: "一键强冷", key_color: theme.red, action: UiAction::FanSetBoost },
            ActionButton { key: "[4]", label: "手动", key_color: theme.amber, action: UiAction::FanSetManual },
            ActionButton { key: "[-]", label: "-10%", key_color: theme.blue, action: UiAction::FanStepDown },
            ActionButton { key: "[+]", label: "+10%", key_color: theme.blue, action: UiAction::FanStepUp },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[1]", label: "Auto", key_color: theme.green, action: UiAction::FanSetAuto },
            ActionButton { key: "[2]", label: "Smart", key_color: theme.teal, action: UiAction::FanSetSmart },
            ActionButton { key: "[3]", label: "Boost", key_color: theme.red, action: UiAction::FanSetBoost },
            ActionButton { key: "[4]", label: "Manual", key_color: theme.amber, action: UiAction::FanSetManual },
            ActionButton { key: "[-]", label: "-10%", key_color: theme.blue, action: UiAction::FanStepDown },
            ActionButton { key: "[+]", label: "+10%", key_color: theme.blue, action: UiAction::FanStepUp },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 2).max(1));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Temps & thermal state
            Constraint::Min(5),    // Fans + gauge bars
            Constraint::Length(3), // Smart curve & permission status
            Constraint::Length(bar_h),
        ])
        .split(inner);

    // 1. Live thermal summary
    let fmt_t = |o: Option<f32>| -> String {
        o.map(|t| format!("{:.1}°C", t))
            .unwrap_or_else(|| "N/A".to_string())
    };
    let max_t = match (snap.cpu.temp_c, snap.gpu.temp_c) {
        (Some(c), Some(g)) => Some(c.max(g)),
        (Some(c), None) => Some(c),
        (None, Some(g)) => Some(g),
        (None, None) => None,
    };
    let max_t_col = max_t.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted);
    let mut therm_spans = vec![
        Span::styled("CPU ", Style::default().fg(theme.text_muted)),
        Span::styled(
            fmt_t(snap.cpu.temp_c),
            Style::default()
                .fg(snap.cpu.temp_c.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  GPU ", Style::default().fg(theme.text_muted)),
        Span::styled(
            fmt_t(snap.gpu.temp_c),
            Style::default()
                .fg(snap.gpu.temp_c.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  SSD ", Style::default().fg(theme.text_muted)),
        Span::styled(fmt_t(snap.disk.ssd_temp_c), Style::default().fg(theme.text_primary)),
    ];
    if let Some(sw) = snap.disk.ssd_power_watts {
        therm_spans.push(Span::styled(
            format!(" ({})", format_ssd_watts(sw)),
            Style::default().fg(theme.amber),
        ));
    }
    if let Some((fw, est)) = snap.fan.total_power_watts() {
        therm_spans.push(Span::styled(
            if zh { "  ·  风扇 " } else { "  ·  Fan " },
            Style::default().fg(theme.text_muted),
        ));
        therm_spans.push(Span::styled(
            format_fan_watts(fw, est),
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(tw) = snap
        .system_power_watts
        .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts))
    {
        therm_spans.push(Span::styled(
            if zh { "  ·  整机功耗 " } else { "  ·  Total Power " },
            Style::default().fg(theme.text_muted),
        ));
        therm_spans.push(Span::styled(
            format_watts(tw),
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ));
    }
    let therm_line = Line::from(therm_spans);
    let mode_line = Line::from(vec![
        Span::styled(
            if zh { "当前散热模式: " } else { "Active Mode: " },
            Style::default().fg(theme.text_muted),
        ),
        Span::styled(
            fan_mode.label(zh),
            Style::default()
                .fg(match fan_mode {
                    FanControlMode::Auto => theme.green,
                    FanControlMode::Smart => theme.teal,
                    FanControlMode::Boost => theme.red,
                    FanControlMode::Manual(_) => theme.amber,
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if zh {
                format!("  ·  散热状态: {}", snap.cpu.thermal_state.as_str())
            } else {
                format!("  ·  Thermal: {}", snap.cpu.thermal_state.as_str())
            },
            Style::default().fg(max_t_col),
        ),
    ]);
    f.render_widget(Paragraph::new(vec![therm_line, mode_line]), chunks[0]);

    // 2. Physical fans & live RPM bars
    let fan_block = Block::default()
        .title(Span::styled(
            if zh { " 物理风扇状态 " } else { " Physical Fans " },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let fan_inner = fan_block.inner(chunks[1]);
    f.render_widget(fan_block, chunks[1]);

    if snap.fan.fans.is_empty() {
        f.render_widget(
            Paragraph::new(Span::styled(
                if zh {
                    "未检测到物理风扇（无风扇机型或虚拟机环境）"
                } else {
                    "No physical fan detected (fanless Mac or VM)"
                },
                Style::default().fg(theme.text_muted),
            ))
            .alignment(Alignment::Center),
            fan_inner,
        );
    } else {
        let mut constraints = Vec::new();
        for _ in &snap.fan.fans {
            constraints.push(Constraint::Length(1));
            constraints.push(Constraint::Length(1));
        }
        constraints.push(Constraint::Min(0));
        let frows = Layout::default()
            .direction(Direction::Vertical)
            .constraints(constraints)
            .split(fan_inner);

        for (i, fan) in snap.fan.fans.iter().enumerate() {
            let r_label = frows[i * 2];
            let r_bar = frows[i * 2 + 1];
            let max_r = fan.max_rpm.unwrap_or(5500.0).max(1000.0);
            let min_r = fan.min_rpm.unwrap_or(0.0);
            let ratio = (fan.rpm as f64 / max_r as f64).clamp(0.0, 1.0);
            let pct = (ratio * 100.0) as f32;
            let tg = fan
                .target_rpm
                .map(|t| {
                    if zh {
                        format!(" · 目标 {:.0}", t)
                    } else {
                        format!(" · Tgt {:.0}", t)
                    }
                })
                .unwrap_or_default();
            let pwr_tag = fan
                .power_watts
                .map(|w| format!(" · {}", format_fan_watts(w, fan.power_is_estimated)))
                .unwrap_or_default();
            let duty_tag = fan
                .duty_pct
                .filter(|_| !narrow)
                .map(|d| format!(" · PWM {:.1}%", d))
                .unwrap_or_default();
            let left_s = if zh {
                format!("风扇 {}  {:.0} RPM{}{}{}", fan.index + 1, fan.rpm, tg, duty_tag, pwr_tag)
            } else {
                format!("Fan {}  {:.0} RPM{}{}{}", fan.index + 1, fan.rpm, tg, duty_tag, pwr_tag)
            };
            let right_s = if narrow {
                format!("{:.0}%", pct)
            } else {
                format!("{:.0}% ({:.0}~{:.0} RPM)", pct, min_r, max_r)
            };
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Min(10), Constraint::Length(display_width(&right_s))])
                .split(r_label);
            f.render_widget(
                Paragraph::new(Span::styled(
                    left_s,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                )),
                cols[0],
            );
            f.render_widget(
                Paragraph::new(Span::styled(right_s, Style::default().fg(theme.teal)))
                    .alignment(Alignment::Right),
                cols[1],
            );
            f.render_widget(
                SegmentedBar {
                    segments: &[(
                        ratio,
                        if fan.manual_mode {
                            theme.amber
                        } else {
                            theme.teal
                        },
                    )],
                    track: theme.track,
                },
                r_bar,
            );
        }
    }

    // 3. Smart curve explanation + permission / status feedback
    let is_root = unsafe { libc::geteuid() == 0 };
    let status_line = if let Some((msg, kind)) = fan_status {
        let col = match kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        Line::from(Span::styled(
            msg,
            Style::default().fg(col).add_modifier(Modifier::BOLD),
        ))
    } else if !is_root {
        Line::from(Span::styled(
            if zh {
                "提示: 写入硬件风扇转速需管理员权限，请用 `sudo vitals` 启动（退出时自动恢复系统控制）"
            } else {
                "Note: Writing SMC/PWM fan speed requires root — run `sudo vitals` (auto-restores Auto on exit)"
            },
            Style::default().fg(theme.amber),
        ))
    } else {
        Line::from(Span::styled(
            if zh {
                "✓ 已具备管理员权限，可直接点击下方模式或按 [1-4] / [-/+] 实时调节转速"
            } else {
                "✓ Root privileges active — click a mode below or press [1-4] / [-/+] to adjust fan RPM"
            },
            Style::default().fg(theme.green),
        ))
    };
    let has_est_fan_pwr = snap.fan.fans.iter().any(|f| f.power_watts.is_some() && f.power_is_estimated);
    let curve_line = Line::from(Span::styled(
        if zh {
            if has_est_fan_pwr {
                "智能曲线: <48°C→25% · 48~80°C 线性加速 · ≥92°C 强冷  │  风扇 ~W 按真实 PWM 占空比与转速立方律估算"
            } else {
                "智能温控曲线: <48°C→25% · 48~80°C 线性加速 · ≥80°C→100% 满速 · ≥92°C 硬件强制满速保护"
            }
        } else if has_est_fan_pwr {
            "Smart: <48°C→25% · 48-80°C ramp · ≥92°C max  │  ~W = estimated from real PWM duty & RPM³ law"
        } else {
            "Smart Curve: <48°C→25% · 48-80°C linear ramp · ≥80°C→100% max · ≥92°C safety override"
        },
        Style::default().fg(theme.text_muted),
    ));
    f.render_widget(
        Paragraph::new(vec![status_line, curve_line]).wrap(Wrap { trim: true }),
        chunks[2],
    );

    render_button_bar(f, chunks[3], &btns, theme.text_muted, hits);
}

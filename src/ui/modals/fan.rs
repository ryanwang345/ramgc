//! Interactive Fan & Thermal Control Console (`[v]` or click FAN card).
//!
//! Crystal-clear 2x2 Dashboard + Plain-Language Summary:
//! - Top modal-border conclusion badge (`● 凉爽静音 · 余量 53°C`)
//! - Clean segmented mode bar (`自动 · 静音 · 手动 · 游戏 · 强冷`) + inline `[−] 20% [+]`
//! - 4 separate, unmistakable Braille history charts in a spacious 2x2 grid:
//!     * Top-Left:     CPU 温度 (°C)      — blue filled area
//!     * Top-Right:    GPU 温度 (°C)      — teal filled area
//!     * Bottom-Left:  综合温度 (°C)      — amber filled area (65% hotter + 35% cooler)
//!     * Bottom-Right: 风扇转速 (% / RPM) — green filled area (red in Boost)
//! - Bottom "一句话看懂当前散热" plain-language card (zero confusing jargon or brackets)
//! - Collapsible `[d]` engineering telemetry strip & localized 1-line footer

use super::{modal_frame, modal_rect};
use crate::collectors::combined_soc_temp_c;
use crate::state::{
    format_fan_watts, format_watts, FanControlMode, FanGameTelemetry, SystemSnapshot,
    TelemetryHistory, HISTORY_LEN,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton, HitMap,
    UiAction,
};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

const BRAILLE_MAP: [[u8; 4]; 2] = [
    [0x01, 0x02, 0x04, 0x40],
    [0x08, 0x10, 0x20, 0x80],
];

const SAFETY_TEMP_C: f32 = 92.0;

fn mode_accent(fan_mode: FanControlMode, theme: &Theme) -> Color {
    match fan_mode {
        FanControlMode::Auto => theme.green,
        FanControlMode::Game => theme.blue,
        FanControlMode::Boost => theme.red,
        FanControlMode::Manual(_) => theme.amber,
    }
}

fn acoustic_label(pct: f32, zh: bool) -> &'static str {
    if pct <= 25.0 {
        if zh { "几乎无声" } else { "Whisper" }
    } else if pct <= 45.0 {
        if zh { "很安静" } else { "Quiet" }
    } else if pct <= 65.0 {
        if zh { "轻微风声" } else { "Balanced" }
    } else if pct <= 85.0 {
        if zh { "明显风声" } else { "Audible" }
    } else if zh {
        "全速散热"
    } else {
        "Max"
    }
}

fn fmt_time_ago(secs: u64) -> String {
    if secs == 0 {
        "0s".to_string()
    } else if secs >= 120 && secs % 60 == 0 {
        format!("-{}m", secs / 60)
    } else if secs >= 120 {
        format!("-{}m{}s", secs / 60, secs % 60)
    } else {
        format!("-{}s", secs)
    }
}

fn raw_max_temp(snap: &SystemSnapshot) -> Option<f32> {
    match (snap.cpu.temp_c, snap.gpu.temp_c) {
        (Some(c), Some(g)) => Some(c.max(g)),
        (Some(c), None) => Some(c),
        (None, Some(g)) => Some(g),
        (None, None) => None,
    }
}

fn avg_fan_metrics(snap: &SystemSnapshot) -> (f32, f32, Option<f32>, Option<f32>) {
    if snap.fan.fans.is_empty() {
        return (0.0, 0.0, None, None);
    }
    let mut sum_rpm = 0.0f32;
    let mut sum_pct = 0.0f32;
    let mut sum_duty = 0.0f32;
    let mut n_duty = 0usize;
    let mut sum_tgt = 0.0f32;
    let mut n_tgt = 0usize;
    for f in &snap.fan.fans {
        let max_r = f.max_rpm.unwrap_or(5500.0).max(1000.0);
        sum_rpm += f.rpm;
        sum_pct += ((f.rpm / max_r) * 100.0).clamp(0.0, 100.0);
        if let Some(d) = f.duty_pct {
            sum_duty += d;
            n_duty += 1;
        }
        if let Some(tr) = f.target_rpm {
            sum_tgt += tr;
            n_tgt += 1;
        }
    }
    let n = snap.fan.fans.len() as f32;
    (
        sum_rpm / n,
        sum_pct / n,
        (n_duty > 0).then(|| sum_duty / n_duty as f32),
        (n_tgt > 0).then(|| sum_tgt / n_tgt as f32),
    )
}

fn round_temp_scale(peak: f32, min_v: f32) -> (f32, f32, f32) {
    if peak <= 0.0 {
        (30.0, 65.0, 100.0)
    } else if peak <= 52.0 && min_v >= 18.0 {
        (20.0, 40.0, 60.0)
    } else if peak <= 72.0 && min_v >= 28.0 {
        (30.0, 55.0, 80.0)
    } else if peak <= 95.0 {
        (30.0, 65.0, 100.0)
    } else {
        (30.0, 75.0, 120.0)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_fan_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    tick_ms: u64,
    fan_mode: FanControlMode,
    boost_pct: u8,
    confirm_boost: Option<u8>,
    fan_status: Option<(&str, ToastKind)>,
    game_telem: Option<&FanGameTelemetry>,
    show_details: bool,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(86, 84, area);
    let narrow = popup.width < 64;
    let title = if zh {
        " 风扇与散热控制 "
    } else {
        " Fan & Thermal Control "
    };
    let inner = modal_frame(f, popup, title.to_string(), theme, hits);
    if inner.width == 0 || inner.height < 8 {
        return;
    }

    if !narrow {
        let (badge_txt, badge_col) = conclusion_badge(snap, zh, theme);
        let padded = format!(" {} ", badge_txt);
        let bw = display_width(&padded);
        let title_end = popup.x + 2 + display_width(title) + 2;
        let close_start = popup.x + popup.width.saturating_sub(7);
        if close_start >= title_end + bw {
            let bx = close_start - bw;
            f.render_widget(
                Paragraph::new(Span::styled(
                    padded,
                    Style::default()
                        .fg(badge_col)
                        .bg(theme.modal_bg)
                        .add_modifier(Modifier::BOLD),
                )),
                Rect { x: bx, y: popup.y, width: bw, height: 1 },
            );
        }
    }

    if narrow {
        render_fan_modal_mobile(
            f,
            inner,
            snap,
            fan_mode,
            fan_status,
            game_telem,
            show_details,
            zh,
            theme,
            hits,
        );
        if let Some(choice) = confirm_boost {
            render_boost_confirm_overlay(f, popup, choice, zh, theme, hits);
        }
        return;
    }

    let details_h = if show_details && inner.height >= 14 { 1u16 } else { 0u16 };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),         // 0: Segmented mode pills with [1]-[5] keys + stepper
            Constraint::Length(1),         // 1: Breathing room
            Constraint::Min(12),           // 2: Full-height 2x2 separate charts (CPU, GPU, Combined, Fan)
            Constraint::Length(1),         // 3: Breathing room
            Constraint::Length(details_h), // 4: Optional [d] diagnostics strip
            Constraint::Length(1),         // 5: Localized 1-line footer
        ])
        .split(inner);

    render_segmented_mode_bar(f, chunks[0], fan_mode, boost_pct, game_telem, zh, theme, hits);
    render_2x2_charts(f, chunks[2], snap, history, tick_ms, fan_mode, game_telem, zh, theme);

    if details_h > 0 {
        render_engineering_strip(f, chunks[4], snap, game_telem, zh, theme);
    }

    render_minimal_footer(f, chunks[5], fan_mode, fan_status, show_details, zh, theme, hits);

    if let Some(choice) = confirm_boost {
        render_boost_confirm_overlay(f, popup, choice, zh, theme, hits);
    }
}

fn conclusion_badge(snap: &SystemSnapshot, zh: bool, theme: &Theme) -> (String, Color) {
    let raw_t = raw_max_temp(snap).unwrap_or(0.0);
    let comb_t = combined_soc_temp_c(snap.cpu.temp_c, snap.gpu.temp_c).unwrap_or(0.0);
    let (_, fan_pct, _, _) = avg_fan_metrics(snap);
    let headroom = (SAFETY_TEMP_C - raw_t).max(0.0);
    if raw_t >= SAFETY_TEMP_C {
        (
            if zh { "● 临界高温 · 强制全冷".into() } else { "● Critical · Max Cool".into() },
            theme.red,
        )
    } else if comb_t >= 78.0 || raw_t >= 84.0 {
        (
            if zh {
                format!("● 偏热 · 余量 {:.0}°C", headroom)
            } else {
                format!("● Warm · {:.0}°C margin", headroom)
            },
            theme.amber,
        )
    } else if fan_pct <= 40.0 && comb_t < 60.0 {
        (
            if zh {
                format!("● 凉爽静音 · 余量 {:.0}°C", headroom)
            } else {
                format!("● Cool & Quiet · {:.0}°C", headroom)
            },
            theme.green,
        )
    } else {
        (
            if zh {
                format!("● 温和正常 · 余量 {:.0}°C", headroom)
            } else {
                format!("● Normal · {:.0}°C", headroom)
            },
            theme.teal,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_segmented_mode_bar(
    f: &mut Frame,
    area: Rect,
    fan_mode: FanControlMode,
    boost_pct: u8,
    game_telem: Option<&FanGameTelemetry>,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let manual_lbl = match fan_mode {
        FanControlMode::Manual(p) if zh => format!("手动 {}%", p),
        FanControlMode::Manual(p) => format!("Manual {}%", p),
        _ if zh => "手动".to_string(),
        _ => "Manual".to_string(),
    };
    let boost_lbl = match fan_mode {
        FanControlMode::Boost if zh => format!("强冷 {}%", boost_pct),
        FanControlMode::Boost => format!("Boost {}%", boost_pct),
        _ if zh => "强冷".to_string(),
        _ => "Boost".to_string(),
    };
    let pills: [(FanControlMode, &str, String, Color, UiAction); 4] = if zh {
        [
            (FanControlMode::Auto, "[1]", "自动".into(), theme.green, UiAction::FanSetAuto),
            (FanControlMode::Game, "[2]", "游戏".into(), theme.blue, UiAction::FanSetGame),
            (FanControlMode::Boost, "[3]", boost_lbl, theme.red, UiAction::FanSetBoost),
            (FanControlMode::Manual(0), "[4]", manual_lbl, theme.amber, UiAction::FanSetManual),
        ]
    } else {
        [
            (FanControlMode::Auto, "[1]", "Auto".into(), theme.green, UiAction::FanSetAuto),
            (FanControlMode::Game, "[2]", "Game".into(), theme.blue, UiAction::FanSetGame),
            (FanControlMode::Boost, "[3]", boost_lbl, theme.red, UiAction::FanSetBoost),
            (FanControlMode::Manual(0), "[4]", manual_lbl, theme.amber, UiAction::FanSetManual),
        ]
    };

    let mut x = area.x;
    let y = area.y;
    let right_limit = area.x + area.width;

    for (mode_kind, key, lbl, col, action) in &pills {
        let active = match (mode_kind, fan_mode) {
            (FanControlMode::Manual(_), FanControlMode::Manual(_)) => true,
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(&b),
        };
        let text = if active {
            format!(" ● {} {} ", key, lbl)
        } else {
            format!(" {} {} ", key, lbl)
        };
        let w = display_width(&text);
        if x + w > right_limit {
            break;
        }
        let rect = Rect { x, y, width: w, height: 1 };
        if active {
            f.render_widget(
                Paragraph::new(Span::styled(
                    text,
                    Style::default().fg(Color::Black).bg(*col).add_modifier(Modifier::BOLD),
                )),
                rect,
            );
        } else {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!(" {} ", key), Style::default().fg(*col).bg(theme.track).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("{} ", lbl), Style::default().fg(theme.text_primary).bg(theme.track)),
                ])),
                rect,
            );
        }
        hits.push(rect, *action);
        x = x.saturating_add(w + 2);
    }

    // Optional Game status badge right next to pills when Game mode is active
    if fan_mode == FanControlMode::Game {
        let engaged = game_telem.map(|g| g.engaged).unwrap_or(false);
        let b_txt = if engaged {
            if zh { "● 接管中" } else { "● Engaged" }
        } else if zh {
            "○ 待命·自动"
        } else {
            "○ Armed·Auto"
        };
        let bw = display_width(b_txt);
        if x + bw + 2 <= right_limit {
            let col = if engaged { theme.blue } else { theme.amber };
            f.render_widget(
                Paragraph::new(Span::styled(b_txt, Style::default().fg(col).add_modifier(Modifier::BOLD))),
                Rect { x, y, width: bw, height: 1 },
            );
            x = x.saturating_add(bw + 2);
        }
    }

    // Always-visible clickable `[-]` / `[+]` manual stepper on the right side (with clean symmetry!)
    let (dec_s, inc_s) = match fan_mode {
        FanControlMode::Manual(_) if right_limit >= x + 32 => {
            if zh { (" [-] 减速-10% ", " [+] 加速+10% ") } else { (" [-] -10% ", " [+] +10% ") }
        }
        _ if right_limit >= x + 30 => {
            if zh { (" [-] 手动-10% ", " [+] 手动+10% ") } else { (" [-] Manual- ", " [+] Manual+ ") }
        }
        _ => ("[-]", "[+]"),
    };
    let val_s = match fan_mode {
        FanControlMode::Manual(p) => format!(" {}% ", p),
        _ => " ".to_string(),
    };
    let dw = display_width(dec_s);
    let vw = display_width(&val_s);
    let iw = display_width(inc_s);
    let total_w = dw + vw + iw;
    let sx = if right_limit >= x + total_w + 2 { right_limit - total_w } else { x };
    if sx + total_w <= right_limit {
        let dec_r = Rect { x: sx, y, width: dw, height: 1 };
        f.render_widget(
            Paragraph::new(Span::styled(
                dec_s,
                Style::default().fg(theme.blue).bg(theme.track).add_modifier(Modifier::BOLD),
            )),
            dec_r,
        );
        hits.push(dec_r, UiAction::FanStepDown);
        if let FanControlMode::Manual(_) = fan_mode {
            f.render_widget(
                Paragraph::new(Span::styled(val_s, Style::default().fg(theme.amber).add_modifier(Modifier::BOLD))),
                Rect { x: sx + dw, y, width: vw, height: 1 },
            );
        }
        let inc_r = Rect { x: sx + dw + vw, y, width: iw, height: 1 };
        f.render_widget(
            Paragraph::new(Span::styled(
                inc_s,
                Style::default().fg(theme.amber).bg(theme.track).add_modifier(Modifier::BOLD),
            )),
            inc_r,
        );
        hits.push(inc_r, UiAction::FanStepUp);
    }
}

/// 2x2 grid of 4 completely independent real-time Braille charts:
/// CPU Temp · GPU Temp · Combined Temp · Fan Speed.
#[allow(clippy::too_many_arguments)]
fn render_2x2_charts(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    tick_ms: u64,
    fan_mode: FanControlMode,
    game_telem: Option<&FanGameTelemetry>,
    zh: bool,
    theme: &Theme,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(area);
    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[0]);
    let bot_cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(rows[1]);

    let thermal = history.thermal_ordered();
    let fan_hist = history.fan_pct_ordered();
    let total_secs = ((HISTORY_LEN.saturating_sub(1) as u64) * tick_ms.max(250) + 500) / 1000;

    let mut cpu_arr = [0.0f32; HISTORY_LEN];
    let mut gpu_arr = [0.0f32; HISTORY_LEN];
    let mut comb_arr = [0.0f32; HISTORY_LEN];
    let mut cpu_pk = 0.0f32;
    let mut cpu_mn = f32::MAX;
    let mut gpu_pk = 0.0f32;
    let mut gpu_mn = f32::MAX;
    let mut comb_pk = 0.0f32;
    let mut comb_mn = f32::MAX;
    let mut fan_pk = 0.0f32;

    for i in 0..HISTORY_LEN {
        let (c, g, cb) = thermal[i];
        cpu_arr[i] = c;
        gpu_arr[i] = g;
        comb_arr[i] = cb;
        if c > 0.0 { cpu_pk = cpu_pk.max(c); cpu_mn = cpu_mn.min(c); }
        if g > 0.0 { gpu_pk = gpu_pk.max(g); gpu_mn = gpu_mn.min(g); }
        if cb > 0.0 { comb_pk = comb_pk.max(cb); comb_mn = comb_mn.min(cb); }
        if fan_hist[i] > fan_pk { fan_pk = fan_hist[i]; }
    }
    if let Some(c) = snap.cpu.temp_c { cpu_pk = cpu_pk.max(c); cpu_mn = cpu_mn.min(c); }
    if let Some(g) = snap.gpu.temp_c { gpu_pk = gpu_pk.max(g); gpu_mn = gpu_mn.min(g); }
    let comb_now = combined_soc_temp_c(snap.cpu.temp_c, snap.gpu.temp_c);
    if let Some(cb) = comb_now { comb_pk = comb_pk.max(cb); comb_mn = comb_mn.min(cb); }

    let (avg_rpm, avg_pct, _, _) = avg_fan_metrics(snap);
    fan_pk = fan_pk.max(avg_pct);
    let raw_t = raw_max_temp(snap).unwrap_or(0.0);
    let headroom = (SAFETY_TEMP_C - raw_t).max(0.0);
    let noise_lbl = acoustic_label(avg_pct, zh);

    // 1. Top-Left: CPU 温度
    let (c_min, c_mid, c_max) = round_temp_scale(cpu_pk, cpu_mn);
    let cpu_badge = snap.cpu.temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "N/A".into());
    let cpu_foot = if zh {
        format!(
            "当前 {} · 最高 {:.1}°C · 功耗 {}",
            snap.cpu.temp_c.map(|t| format!("{:.1}°", t)).unwrap_or_else(|| "-".into()),
            cpu_pk,
            snap.cpu.power_watts.map(format_watts).unwrap_or_else(|| "-".into())
        )
    } else {
        format!(
            "Now {} · Peak {:.1}°C · {}",
            snap.cpu.temp_c.map(|t| format!("{:.1}°", t)).unwrap_or_else(|| "-".into()),
            cpu_pk,
            snap.cpu.power_watts.map(format_watts).unwrap_or_else(|| "-".into())
        )
    };
    render_single_area_chart(
        f,
        top_cols[0],
        if zh { " CPU 温度 " } else { " CPU Temp " },
        &cpu_badge,
        &cpu_arr,
        c_min,
        c_mid,
        c_max,
        "°",
        false,
        total_secs,
        &cpu_foot,
        zh,
        theme.blue,
        theme,
    );

    // 2. Top-Right: GPU 温度
    let (g_min, g_mid, g_max) = round_temp_scale(gpu_pk, gpu_mn);
    let gpu_badge = snap.gpu.temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "N/A".into());
    let gpu_foot = if zh {
        format!(
            "当前 {} · 最高 {:.1}°C · 功耗 {}",
            snap.gpu.temp_c.map(|t| format!("{:.1}°", t)).unwrap_or_else(|| "-".into()),
            gpu_pk,
            snap.gpu.power_watts.map(format_watts).unwrap_or_else(|| "-".into())
        )
    } else {
        format!(
            "Now {} · Peak {:.1}°C · {}",
            snap.gpu.temp_c.map(|t| format!("{:.1}°", t)).unwrap_or_else(|| "-".into()),
            gpu_pk,
            snap.gpu.power_watts.map(format_watts).unwrap_or_else(|| "-".into())
        )
    };
    render_single_area_chart(
        f,
        top_cols[1],
        if zh { " GPU 温度 " } else { " GPU Temp " },
        &gpu_badge,
        &gpu_arr,
        g_min,
        g_mid,
        g_max,
        "°",
        false,
        total_secs,
        &gpu_foot,
        zh,
        theme.teal,
        theme,
    );

    // 3. Bottom-Left: 综合温度（控风扇依据）
    let (cb_min, cb_mid, cb_max) = round_temp_scale(comb_pk, comb_mn);
    let comb_badge = comb_now.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "N/A".into());
    let comb_col = if raw_t >= SAFETY_TEMP_C { theme.red } else { theme.amber };
    let comb_foot = if fan_mode == FanControlMode::Game {
        if let Some(gt) = game_telem {
            let proc_tag = gt
                .crossover_proc
                .as_deref()
                .map(|p| format!(" · {}", p))
                .unwrap_or_default();
            if zh {
                format!(
                    "EMA {} · {} · FF +{}%{}",
                    gt.ema_temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into()),
                    gt.ema_power_w.map(|w| format!("{:.1}W", w)).unwrap_or_else(|| "-".into()),
                    gt.power_ff_pct,
                    proc_tag,
                )
            } else {
                format!(
                    "EMA {} · {} · FF +{}%{}",
                    gt.ema_temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into()),
                    gt.ema_power_w.map(|w| format!("{:.1}W", w)).unwrap_or_else(|| "-".into()),
                    gt.power_ff_pct,
                    proc_tag,
                )
            }
        } else if zh {
            format!("65%较热 + 35%较冷 · 余量 {:.0}°C", headroom)
        } else {
            format!("65% hot + 35% cool · {:.0}°C margin", headroom)
        }
    } else if zh {
        format!("65%较热 + 35%较冷 · 距 92°C 还有 {:.0}°C", headroom)
    } else {
        format!("65% hot + 35% cool · {:.0}°C to 92°C max", headroom)
    };
    render_single_area_chart(
        f,
        bot_cols[0],
        if zh { " 综合温度（控风扇依据） " } else { " Combined Temp " },
        &comb_badge,
        &comb_arr,
        cb_min,
        cb_mid,
        cb_max,
        "°",
        true,
        total_secs,
        &comb_foot,
        zh,
        comb_col,
        theme,
    );

    // 4. Bottom-Right: 风扇转速
    let fan_col = if matches!(fan_mode, FanControlMode::Boost) || avg_pct >= 85.0 {
        theme.red
    } else {
        theme.green
    };
    let fan_badge = if snap.fan.fans.is_empty() {
        if zh { "无风扇".into() } else { "Fanless".into() }
    } else {
        format!("{:.0} RPM", avg_rpm)
    };
    let pwr_tag = snap
        .fan
        .total_power_watts()
        .map(|(w, e)| format!(" · {}", format_fan_watts(w, e)))
        .unwrap_or_default();
    let manual_hint = if matches!(fan_mode, FanControlMode::Manual(_)) {
        if zh { " · [-]减少 / [+]增加" } else { " · [-]/[+] ±10%" }
    } else if zh {
        " · [-]/[+] 直接手动"
    } else {
        " · [-]/[+] manual ±10%"
    };
    let fan_foot = if snap.fan.fans.is_empty() {
        if zh { "当前机型无物理风扇".into() } else { "No physical fan detected".into() }
    } else if zh {
        format!("{:.0}% · 最高 {:.0}% · {}{}{}", avg_pct, fan_pk, noise_lbl, pwr_tag, manual_hint)
    } else {
        format!("{:.0}% · Peak {:.0}% · {}{}{}", avg_pct, fan_pk, noise_lbl, pwr_tag, manual_hint)
    };
    render_single_area_chart(
        f,
        bot_cols[1],
        if zh { " 风扇转速 " } else { " Fan Speed " },
        &fan_badge,
        &fan_hist,
        0.0,
        50.0,
        100.0,
        "%",
        false,
        total_secs,
        &fan_foot,
        zh,
        fan_col,
        theme,
    );
}

/// Reusable high-resolution single-series Braille filled area chart card.
#[allow(clippy::too_many_arguments)]
fn render_single_area_chart(
    f: &mut Frame,
    area: Rect,
    title: &str,
    live_badge: &str,
    data: &[f32; HISTORY_LEN],
    y_min: f32,
    y_mid: f32,
    y_max: f32,
    unit: &str,
    highlight_safety: bool,
    total_secs: u64,
    footer_txt: &str,
    zh: bool,
    accent: Color,
    theme: &Theme,
) {
    let block = Block::default()
        .title_top(
            Line::from(Span::styled(
                truncate_to_width(title, area.width.saturating_sub(display_width(live_badge) + 5)),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ))
            .alignment(Alignment::Left),
        )
        .title_top(
            Line::from(Span::styled(
                format!(" {} ", live_badge),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ))
            .alignment(Alignment::Right),
        )
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.chart_bg))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width < 16 || inner.height < 4 {
        return;
    }

    let show_footer = inner.height >= 5;
    let footer_h = u16::from(show_footer);
    let plot_h = inner.height.saturating_sub(1 + footer_h).max(2);
    let y_w = 5u16; // "100%│" or " 60°│"
    let plot_w = inner.width.saturating_sub(y_w).max(8);
    let plot_x = inner.x + y_w;
    let plot_y = inner.y;

    let span = (y_max - y_min).max(1.0);
    let mid_row = ((((y_max - y_mid) / span) * plot_h.saturating_sub(1) as f32).round() as u16)
        .min(plot_h.saturating_sub(1));
    for r in 0..plot_h {
        let lbl = if r == 0 {
            format!("{:>3.0}{}", y_max, unit)
        } else if r + 1 == plot_h {
            format!("{:>3.0}{}", y_min, unit)
        } else if plot_h >= 4 && r == mid_row {
            format!("{:>3.0}{}", y_mid, unit)
        } else {
            "    ".to_string()
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(lbl, Style::default().fg(theme.text_muted)),
                Span::styled("│", Style::default().fg(theme.border)),
            ])),
            Rect { x: inner.x, y: plot_y + r, width: y_w, height: 1 },
        );
    }

    let px_w = (plot_w as usize) * 2;
    let px_h = (plot_h as usize) * 4;
    let n = HISTORY_LEN;
    let first_valid = data.iter().position(|&v| if unit == "%" { v >= 0.0 } else { v > 0.0 });
    let start_col = first_valid
        .filter(|&fv| fv > 0 && fv < n)
        .map(|fv| (((fv as f32) / (n - 1) as f32) * (plot_w.saturating_sub(1)) as f32).round() as usize);

    let y_px = |val: f32| -> usize {
        let norm = ((val - y_min) / span).clamp(0.0, 1.0);
        ((1.0 - norm) * px_h.saturating_sub(1) as f32).round() as usize
    };
    let safety_px = (highlight_safety && SAFETY_TEMP_C >= y_min && SAFETY_TEMP_C <= y_max)
        .then(|| y_px(SAFETY_TEMP_C));

    let mut top_ys: Vec<Option<usize>> = vec![None; px_w];
    let mut is_hot: Vec<bool> = vec![false; px_w];
    for px in 0..px_w {
        let pos = if px_w <= 1 { (n - 1) as f32 } else { (px as f32 * (n - 1) as f32) / (px_w - 1) as f32 };
        let i0 = (pos.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let frac = pos - i0 as f32;
        let ok = |v: f32| if unit == "%" { v >= 0.0 } else { v > 0.0 };
        let v0 = data[i0];
        let v1 = data[i1];
        if ok(v0) || (ok(v1) && frac >= 0.5) {
            let v = if ok(v0) && ok(v1) {
                v0 + (v1 - v0) * frac
            } else if ok(v0) {
                v0
            } else {
                v1
            };
            top_ys[px] = Some(y_px(v));
            is_hot[px] = highlight_safety && v >= SAFETY_TEMP_C;
        }
    }

    let buf = f.buffer_mut();
    for cy in 0..(plot_h as usize) {
        for cx in 0..(plot_w as usize) {
            let mut mask = 0u8;
            let mut has_data = false;
            let mut has_hot = false;
            let mut has_warn = false;
            for dx in 0..2 {
                let px = cx * 2 + dx;
                let cur = top_ys[px];
                for dy in 0..4 {
                    let py = cy * 4 + dy;
                    let in_area = cur.map(|c| py >= c).unwrap_or(false);
                    let on_warn = !in_area && safety_px.map(|sr| py == sr && (px % 3 == 0)).unwrap_or(false);
                    if in_area || on_warn {
                        mask |= BRAILLE_MAP[dx][dy];
                        if in_area {
                            has_data = true;
                            if is_hot[px] {
                                has_hot = true;
                            }
                        } else {
                            has_warn = true;
                        }
                    }
                }
            }
            if let Some(cell) = buf.cell_mut((plot_x + cx as u16, plot_y + cy as u16)) {
                if mask == 0 {
                    if start_col == Some(cx) {
                        cell.set_char('┆').set_fg(theme.border).set_bg(theme.chart_bg);
                    } else if plot_h >= 4 && cy == mid_row as usize && cx % 2 == 0 {
                        cell.set_char('·').set_fg(theme.gridline).set_bg(theme.chart_bg);
                    } else {
                        cell.set_char(' ').set_bg(theme.chart_bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    let col = if has_hot || (has_warn && !has_data) {
                        theme.red
                    } else {
                        accent
                    };
                    cell.set_char(ch).set_fg(col).set_bg(theme.chart_bg);
                }
            }
        }
    }

    // X-axis (exact single-width '─' math)
    let ax_y = plot_y + plot_h;
    let pw = plot_w as usize;
    let mut ax = vec!['─'; pw];
    let now_lbl = if zh { "现在" } else { "Now" };
    let now_w = display_width(now_lbl) as usize;
    let start_lbl = fmt_time_ago(total_secs.max(1));
    let mid_lbl = fmt_time_ago((total_secs / 2).max(1));
    let max_tick_end = pw.saturating_sub(now_w + 1);
    let place = |ax_buf: &mut [char], pos: usize, s: &str| {
        let len = s.chars().count();
        if len == 0 || len > max_tick_end {
            return;
        }
        let p = pos.min(max_tick_end.saturating_sub(len));
        for (i, ch) in s.chars().enumerate() {
            ax_buf[p + i] = ch;
        }
    };
    place(&mut ax, 0, &start_lbl);
    if pw >= 26 {
        place(&mut ax, pw / 2 - mid_lbl.len() / 2, &mid_lbl);
    }
    let ax_line: String = if pw > now_w + start_lbl.len() + 2 {
        let prefix: String = ax.into_iter().take(pw - now_w).collect();
        format!("    └{}{}", prefix, now_lbl)
    } else {
        format!("    └{}", ax.into_iter().collect::<String>())
    };
    f.render_widget(
        Paragraph::new(Span::styled(truncate_to_width(&ax_line, inner.width), Style::default().fg(theme.border))),
        Rect { x: inner.x, y: ax_y, width: inner.width, height: 1 },
    );

    if show_footer {
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate_to_width(footer_txt, inner.width),
                Style::default().fg(theme.text_muted),
            )),
            Rect { x: inner.x, y: ax_y + 1, width: inner.width, height: 1 },
        );
    }
}

fn render_engineering_strip(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    game_telem: Option<&FanGameTelemetry>,
    zh: bool,
    theme: &Theme,
) {
    let (_, _, duty, tgt_rpm) = avg_fan_metrics(snap);
    let raw_t = game_telem.and_then(|g| g.raw_max_temp_c).map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into());
    let ema_t = game_telem.and_then(|g| g.ema_temp_c).map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into());
    let raw_w = game_telem.and_then(|g| g.raw_power_w).map(|w| format!("{:.1}", w)).unwrap_or_else(|| "-".into());
    let ema_w = game_telem.and_then(|g| g.ema_power_w).map(|w| format!("{:.1}W", w)).unwrap_or_else(|| "-".into());
    let ff = game_telem.map(|g| g.power_ff_pct).unwrap_or(0);
    let tgt_p = game_telem.map(|g| g.target_pct).unwrap_or(20);
    let pwm_s = duty.map(|d| format!("{:.1}%", d)).unwrap_or_else(|| "-".into());
    let trpm_s = tgt_rpm.map(|r| format!("{:.0}", r)).unwrap_or_else(|| "-".into());
    let proc_s = game_telem.and_then(|g| g.crossover_proc.as_deref()).unwrap_or("-");
    let txt = if zh {
        format!(
            " 工程参数 · 峰 {} · EMA {} · 功耗 {} (实{}) · FF +{}% · 目标 {}% ({} RPM) · PWM {} · 死区±3%/≥3s · 进程 {}",
            raw_t, ema_t, ema_w, raw_w, ff, tgt_p, trpm_s, pwm_s, proc_s
        )
    } else {
        format!(
            " Telemetry · Pk {} · EMA {} · Pwr {} (r{}) · FF +{}% · Tgt {}% ({} RPM) · PWM {} · Hyst ±3%/≥3s · Proc {}",
            raw_t, ema_t, ema_w, raw_w, ff, tgt_p, trpm_s, pwm_s, proc_s
        )
    };
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate_to_width(&txt, area.width),
            Style::default().fg(theme.text_muted).bg(theme.track),
        )),
        area,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_minimal_footer(
    f: &mut Frame,
    area: Rect,
    fan_mode: FanControlMode,
    fan_status: Option<(&str, ToastKind)>,
    show_details: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let right_btns = if zh {
        [
            ActionButton {
                key: "[d]",
                label: if show_details { "收起参数" } else { "工程参数" },
                key_color: theme.teal,
                action: UiAction::FanToggleDetails,
            },
            ActionButton {
                key: "[Esc]",
                label: "关闭",
                key_color: theme.blue,
                action: UiAction::CloseModal,
            },
        ]
    } else {
        [
            ActionButton {
                key: "[d]",
                label: if show_details { "Hide Diag" } else { "Diagnostics" },
                key_color: theme.teal,
                action: UiAction::FanToggleDetails,
            },
            ActionButton {
                key: "[Esc]",
                label: "Close",
                key_color: theme.blue,
                action: UiAction::CloseModal,
            },
        ]
    };
    let right_w: u16 = right_btns
        .iter()
        .map(|b| display_width(b.key) + display_width(b.label) + 1)
        .sum::<u16>()
        + 1;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(10), Constraint::Length(right_w.min(area.width))])
        .split(area);

    let is_root = unsafe { libc::geteuid() == 0 };
    let is_routine_en = fan_status
        .map(|(m, k)| {
            matches!(k, ToastKind::Success)
                && (m.contains("->") || m.contains("Restored system Auto"))
        })
        .unwrap_or(false);
    let (msg, col) = if let Some((m, kind)) = fan_status.filter(|_| !(zh && is_routine_en)) {
        let c = match kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        (m.to_string(), c)
    } else if !is_root {
        (
            if zh {
                "提示: 调速需管理员权限（请用 sudo vitals 启动 · 退出自动恢复）"
            } else {
                "Note: Fan write requires sudo vitals (auto-restores Auto on exit)"
            }
            .to_string(),
            theme.amber,
        )
    } else if zh {
        let mode_s = match fan_mode {
            FanControlMode::Auto => "已交回 macOS 系统自动控制",
            _ => "已接管散热控制 · 退出自动恢复",
        };
        (format!("✓ 管理员权限就绪 · {}", mode_s), theme.green)
    } else {
        ("✓ Root active · auto-restores system Auto on exit".to_string(), theme.green)
    };
    f.render_widget(
        Paragraph::new(Span::styled(truncate_to_width(&msg, cols[0].width), Style::default().fg(col))),
        cols[0],
    );
    render_button_bar(f, cols[1], &right_btns, theme.text_muted, hits);
}

#[allow(clippy::too_many_arguments)]
fn render_fan_modal_mobile(
    f: &mut Frame,
    inner: Rect,
    snap: &SystemSnapshot,
    fan_mode: FanControlMode,
    fan_status: Option<(&str, ToastKind)>,
    game_telem: Option<&FanGameTelemetry>,
    show_details: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let btns = if zh {
        [
            ActionButton { key: "[1]", label: "自动", key_color: theme.green, action: UiAction::FanSetAuto },
            ActionButton { key: "[2]", label: "游戏", key_color: theme.blue, action: UiAction::FanSetGame },
            ActionButton { key: "[3]", label: "强冷", key_color: theme.red, action: UiAction::FanSetBoost },
            ActionButton { key: "[4]", label: "手动", key_color: theme.amber, action: UiAction::FanSetManual },
            ActionButton { key: "[-]", label: "-10%", key_color: theme.blue, action: UiAction::FanStepDown },
            ActionButton { key: "[+]", label: "+10%", key_color: theme.amber, action: UiAction::FanStepUp },
            ActionButton { key: "[d]", label: if show_details { "收起" } else { "参数" }, key_color: theme.teal, action: UiAction::FanToggleDetails },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[1]", label: "Auto", key_color: theme.green, action: UiAction::FanSetAuto },
            ActionButton { key: "[2]", label: "Game", key_color: theme.blue, action: UiAction::FanSetGame },
            ActionButton { key: "[3]", label: "Boost", key_color: theme.red, action: UiAction::FanSetBoost },
            ActionButton { key: "[4]", label: "Manual", key_color: theme.amber, action: UiAction::FanSetManual },
            ActionButton { key: "[-]", label: "-10%", key_color: theme.blue, action: UiAction::FanStepDown },
            ActionButton { key: "[+]", label: "+10%", key_color: theme.amber, action: UiAction::FanStepUp },
            ActionButton { key: "[d]", label: if show_details { "Hide" } else { "Diag" }, key_color: theme.teal, action: UiAction::FanToggleDetails },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 2).max(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(if show_details { 2 } else { 1 }),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    let comb_t = combined_soc_temp_c(snap.cpu.temp_c, snap.gpu.temp_c);
    let temp_col = comb_t.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted);
    let l1 = Line::from(vec![
        Span::styled(fan_mode.label(zh), Style::default().fg(mode_accent(fan_mode, theme)).add_modifier(Modifier::BOLD)),
        Span::styled(" · ", Style::default().fg(theme.text_muted)),
        Span::styled(
            if zh {
                format!("综合 {}", comb_t.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "N/A".into()))
            } else {
                format!("Comb {}", comb_t.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "N/A".into()))
            },
            Style::default().fg(temp_col).add_modifier(Modifier::BOLD),
        ),
    ]);
    let l2 = Line::from(Span::styled(
        truncate_to_width(
            &format!(
                "CPU {} · GPU {}",
                snap.cpu.temp_c.map(|t| format!("{:.1}°", t)).unwrap_or_else(|| "-".into()),
                snap.gpu.temp_c.map(|t| format!("{:.1}°", t)).unwrap_or_else(|| "-".into()),
            ),
            chunks[0].width,
        ),
        Style::default().fg(theme.text_muted),
    ));
    f.render_widget(Paragraph::new(vec![l1, l2]), chunks[0]);

    let (avg_rpm, avg_pct, _, _) = avg_fan_metrics(snap);
    let noise_lbl = acoustic_label(avg_pct, zh);
    let b = Block::default()
        .title(Span::styled(if zh { " 风扇状态 " } else { " Fan " }, Style::default().fg(theme.green).add_modifier(Modifier::BOLD)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.card_bg));
    let bi = b.inner(chunks[1]);
    f.render_widget(b, chunks[1]);
    if bi.height >= 1 {
        let s = if snap.fan.fans.is_empty() {
            if zh { "无物理风扇".into() } else { "No physical fan".into() }
        } else {
            format!("{:.0} RPM · {:.0}% ({})", avg_rpm, avg_pct, noise_lbl)
        };
        f.render_widget(
            Paragraph::new(Span::styled(truncate_to_width(&s, bi.width), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD))),
            Rect { height: 1, ..bi },
        );
    }
    if bi.height >= 2 && !snap.fan.fans.is_empty() {
        f.render_widget(
            SegmentedBar { segments: &[((avg_pct / 100.0).clamp(0.0, 1.0) as f64, theme.green)], track: theme.track },
            Rect { y: bi.y + 1, height: 1, ..bi },
        );
    }

    if let Some((m, kind)) = fan_status {
        let c = match kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        f.render_widget(
            Paragraph::new(Span::styled(truncate_to_width(m, chunks[2].width), Style::default().fg(c))),
            Rect { height: 1, ..chunks[2] },
        );
    } else if show_details {
        render_engineering_strip(f, Rect { height: 1, ..chunks[2] }, snap, game_telem, zh, theme);
    }
    render_button_bar(f, chunks[3], &btns, theme.text_muted, hits);
}

/// Centered Boost Confirmation dialog letting the user pick 70% / 80% (default) / 90% / 100%.
fn render_boost_confirm_overlay(
    f: &mut Frame,
    parent: Rect,
    selected_pct: u8,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let w = 56u16.min(parent.width.saturating_sub(2)).max(28);
    let h = if w < 44 { 11u16 } else { 10u16 }.min(parent.height.saturating_sub(2)).max(7);
    let x = parent.x + (parent.width.saturating_sub(w)) / 2;
    let y = parent.y + (parent.height.saturating_sub(h)) / 2;
    let dlg = Rect { x, y, width: w, height: h };

    // Trap clicks cleanly inside the confirmation dialog
    hits.clear();
    hits.modal_bounds = Some(parent);
    f.render_widget(Clear, dlg);

    let title = if zh { " 确认开启强冷模式？ " } else { " Confirm Boost Mode? " };
    let block = Block::default()
        .title(Span::styled(
            truncate_to_width(title, w.saturating_sub(4)),
            Style::default().fg(theme.red).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.red))
        .style(Style::default().bg(theme.modal_bg))
        .padding(Padding::horizontal(1));
    let inner = block.inner(dlg);
    f.render_widget(block, dlg);
    if inner.width < 12 || inner.height < 4 {
        return;
    }

    let prompt = if zh {
        "高转速会明显增加噪音，请选择强冷目标转速："
    } else {
        "High RPM increases noise. Select target Boost speed:"
    };
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate_to_width(prompt, inner.width),
            Style::default().fg(theme.text_primary),
        )),
        Rect { x: inner.x, y: inner.y, width: inner.width, height: 1 },
    );

    // 4 clickable speed choices: 70% (default), 80%, 90%, 100%
    let choices: [(u8, &str, &str); 4] = [
        (70, "[1] 70%(默认)", "[1] 70%(Def)"),
        (80, "[2] 80%", "[2] 80%"),
        (90, "[3] 90%", "[3] 90%"),
        (100, "[4] 100%", "[4] 100%"),
    ];
    let choice_y = inner.y + 2;
    if choice_y < inner.y + inner.height {
        let mut cx = inner.x;
        let mut cy = choice_y;
        let limit_x = inner.x + inner.width;
        for (pct, z_lbl, e_lbl) in choices {
            let active = pct == selected_pct;
            let raw = if zh { z_lbl } else { e_lbl };
            let txt = if active { format!(" ● {} ", raw) } else { format!(" {} ", raw) };
            let cw = display_width(&txt).min(inner.width);
            if cx + cw > limit_x && cx > inner.x {
                cx = inner.x;
                cy += 1;
            }
            if cy >= inner.y + inner.height {
                break;
            }
            let r = Rect { x: cx, y: cy, width: cw, height: 1 };
            let style = if active {
                Style::default()
                    .fg(Color::Black)
                    .bg(theme.red)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text_primary).bg(theme.track)
            };
            f.render_widget(Paragraph::new(Span::styled(txt, style)), r);
            hits.push(r, UiAction::FanBoostPick(pct));
            cx = cx.saturating_add(cw + 1);
        }

        let note_y = cy + 2;
        if note_y < inner.y + inner.height.saturating_sub(1) {
            let note = if zh {
                "提示：任意芯片超过 92°C 时仍会自动满速 100% 保护。"
            } else {
                "Note: ≥92°C on either die still forces 100% protection."
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate_to_width(note, inner.width),
                    Style::default().fg(theme.text_muted),
                )),
                Rect { x: inner.x, y: note_y, width: inner.width, height: 1 },
            );
        }
    }

    let btn_y = inner.y + inner.height.saturating_sub(1);
    let confirm_lbl = if zh {
        format!("确认开启 {}%", selected_pct)
    } else {
        format!("Enable {}%", selected_pct)
    };
    let btns = [
        ActionButton {
            key: "[Enter]",
            label: &confirm_lbl,
            key_color: theme.red,
            action: UiAction::FanBoostConfirm,
        },
        ActionButton {
            key: "[Esc]",
            label: if zh { "取消" } else { "Cancel" },
            key_color: theme.blue,
            action: UiAction::FanBoostCancel,
        },
    ];
    render_button_bar(
        f,
        Rect { x: inner.x, y: btn_y, width: inner.width, height: 1 },
        &btns,
        theme.text_muted,
        hits,
    );
}

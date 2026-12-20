//! CPU per-core live utilization, battery/power telemetry, and parameter guide modal.

use super::{modal_frame, modal_rect};
use crate::state::{format_minutes, format_uptime, SystemSnapshot, ThermalState};
use crate::ui::actions::{button_bar_rows, render_button_bar, ActionButton, HitMap, UiAction};
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

/// CPU Per-Core live utilization, Battery/Power telemetry & Parameter Guide
pub fn render_cpu_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    scroll: u16,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(90, 88, area);
    let narrow = popup.width < 64;
    let title = if zh {
        if narrow {
            format!(" 处理器与电量 · {} ", snap.cpu.chip_name)
        } else {
            format!(" CPU 处理器核心状态与电池功耗 · {} ", snap.cpu.chip_name)
        }
    } else if narrow {
        format!(" CPU · {} ", snap.cpu.chip_name)
    } else {
        format!(" CPU Per-Core & Power Telemetry · {} ", snap.cpu.chip_name)
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 4 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[g]", label: "看显卡", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "清理内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else if narrow {
        [
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[g]", label: "GPU Detail", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let has_bat = snap.battery.is_some();
    let has_pwr = snap.system_power_watts.is_some()
        || snap.cpu.power_watts.is_some()
        || snap.gpu.power_watts.is_some();
    let bat_h = if has_bat {
        if narrow {
            if inner.height >= 16 { 5 } else { 4 }
        } else {
            4
        }
    } else if has_pwr {
        if narrow { 4 } else { 3 }
    } else {
        0
    };
    let show_guide = if narrow { inner.height >= 24 } else { inner.height >= 18 };
    let guide_h = if !show_guide {
        0
    } else if narrow {
        6
    } else {
        6
    };
    let hdr_h = if narrow { 2 } else { 2 };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(hdr_h),
            Constraint::Min(4),
            Constraint::Length(bat_h),
            Constraint::Length(guide_h),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    let pe_info = match (snap.cpu.p_core_count, snap.cpu.e_core_count) {
        (Some(p), Some(e)) => format!("{}c ({}P+{}E)", snap.cpu.core_count, p, e),
        _ => format!("{} cores", snap.cpu.core_count),
    };
    let temp_str = snap
        .cpu
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let temp_color = snap
        .cpu
        .temp_c
        .map(|t| theme.temp_color(t))
        .unwrap_or(theme.text_muted);
    let (therm_lbl, therm_color) = match snap.cpu.thermal_state {
        ThermalState::Nominal => (if zh { "散热正常" } else { "Nominal" }, theme.green),
        ThermalState::Fair => (if zh { "轻度升温" } else { "Fair" }, theme.amber),
        ThermalState::Serious => (if zh { "高温降频" } else { "Serious" }, theme.amber),
        ThermalState::Critical => (if zh { "严重过热" } else { "Critical" }, theme.red),
    };

    if narrow {
        let sep = if chunks[0].width >= 38 { " · " } else { " " };
        let mut l1_spans = vec![Span::styled(
            pe_info,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(w) = snap.cpu.power_watts {
            l1_spans.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
            l1_spans.push(Span::styled(
                format!("{:.1}W", w),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        l1_spans.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
        l1_spans.push(Span::styled(
            temp_str,
            Style::default()
                .fg(temp_color)
                .add_modifier(Modifier::BOLD),
        ));
        l1_spans.push(Span::styled(" ", Style::default().fg(theme.text_muted)));
        l1_spans.push(Span::styled(
            therm_lbl,
            Style::default()
                .fg(therm_color)
                .add_modifier(Modifier::BOLD),
        ));
        let l1 = Line::from(l1_spans);
        let l2 = Line::from(vec![
            Span::styled(
                if zh { "负载 " } else { "Load " },
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(
                format!(
                    "{:.2} {:.2} {:.2}",
                    snap.cpu.load_avg[0], snap.cpu.load_avg[1], snap.cpu.load_avg[2]
                ),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(
                if zh {
                    format!(" · 已开机 {}", format_uptime(snap.cpu.uptime_secs))
                } else {
                    format!(" · Up {}", format_uptime(snap.cpu.uptime_secs))
                },
                Style::default().fg(theme.text_muted),
            ),
        ]);
        f.render_widget(Paragraph::new(vec![l1, l2]), chunks[0]);
    } else {
        let mut hdr_spans = vec![Span::styled(
            pe_info,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(w) = snap.cpu.power_watts {
            hdr_spans.push(Span::styled(
                if zh { "  │  功耗 " } else { "  │  Power " },
                Style::default().fg(theme.text_muted),
            ));
            hdr_spans.push(Span::styled(
                format!("{:.1}W", w),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        hdr_spans.extend([
            Span::styled(
                if zh { "  │  温度 " } else { "  │  Temp " },
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(
                temp_str,
                Style::default()
                    .fg(temp_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" [", Style::default().fg(theme.text_muted)),
            Span::styled(
                therm_lbl,
                Style::default()
                    .fg(therm_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("]", Style::default().fg(theme.text_muted)),
            Span::styled(
                if zh {
                    format!(
                        "  │  负载 {:.2} / {:.2} / {:.2}  │  已开机 {}",
                        snap.cpu.load_avg[0],
                        snap.cpu.load_avg[1],
                        snap.cpu.load_avg[2],
                        format_uptime(snap.cpu.uptime_secs)
                    )
                } else {
                    format!(
                        "  │  Load {:.2} / {:.2} / {:.2}  │  Up {}",
                        snap.cpu.load_avg[0],
                        snap.cpu.load_avg[1],
                        snap.cpu.load_avg[2],
                        format_uptime(snap.cpu.uptime_secs)
                    )
                },
                Style::default().fg(theme.text_muted),
            ),
        ]);
        let hdr = Line::from(hdr_spans);
        f.render_widget(Paragraph::new(hdr), chunks[0]);
    }

    let cores = &snap.cpu.per_core_pct;
    // Use 2-column per-core grid down to 34 cols so all 15+ cores display simultaneously like desktop!
    let single_col = inner.width < 34;
    if single_col {
        let start = (scroll as usize).min(cores.len().saturating_sub(1));
        for (row_off, (idx, &pct)) in cores.iter().enumerate().skip(start).enumerate() {
            let row_i = row_off as u16;
            if row_i >= chunks[1].height {
                break;
            }
            let line_rect = Rect::new(chunks[1].x, chunks[1].y + row_i, chunks[1].width, 1);
            let parts = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Length(4),
                    Constraint::Min(4),
                    Constraint::Length(5),
                ])
                .split(line_rect);
            let kind_tag = match snap.cpu.e_core_count {
                Some(e) if idx < e => "E",
                Some(_) => "P",
                None => "C",
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    format!("{}{:02}", kind_tag, idx),
                    Style::default().fg(theme.text_muted),
                )),
                parts[0],
            );
            f.render_widget(
                SegmentedBar {
                    segments: &[((pct as f64 / 100.0).clamp(0.0, 1.0), theme.load_color(pct))],
                    track: theme.track,
                },
                parts[1],
            );
            f.render_widget(
                Paragraph::new(Span::styled(
                    format!(" {:>3.0}%", pct.round()),
                    Style::default().fg(theme.text_primary),
                )),
                parts[2],
            );
        }
    } else {
        let half = (cores.len() + 1) / 2;
        let gap = if inner.width < 60 { 1 } else { 2 };
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(49),
                Constraint::Length(gap),
                Constraint::Percentage(49),
            ])
            .split(chunks[1]);

        let lbl_w = if inner.width < 60 { 4 } else { 6 };
        let pct_w = if inner.width < 60 { 5 } else { 6 };

        for (idx, &pct) in cores.iter().enumerate() {
            let (col_rect, row_i) = if idx < half {
                (cols[0], idx as u16)
            } else {
                (cols[2], (idx - half) as u16)
            };
            if row_i >= col_rect.height {
                continue;
            }
            let line_rect = Rect::new(col_rect.x, col_rect.y + row_i, col_rect.width, 1);
            let parts = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Length(lbl_w),
                    Constraint::Min(4),
                    Constraint::Length(pct_w),
                ])
                .split(line_rect);

            let kind_tag = match snap.cpu.e_core_count {
                Some(e) if idx < e => "E",
                Some(_) => "P",
                None => "C",
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    format!("{}{:02} ", kind_tag, idx),
                    Style::default().fg(theme.text_muted),
                )),
                parts[0],
            );
            f.render_widget(
                SegmentedBar {
                    segments: &[((pct as f64 / 100.0).clamp(0.0, 1.0), theme.load_color(pct))],
                    track: theme.track,
                },
                parts[1],
            );
            f.render_widget(
                Paragraph::new(Span::styled(
                    format!(" {:>3.0}%", pct.round()),
                    Style::default().fg(theme.text_primary),
                )),
                parts[2],
            );
        }
    }

    if let Some(bat) = &snap.battery {
        if chunks[2].height >= 3 {
            let bat_block = Block::default()
                .title(Span::styled(
                    if zh { " 电池与功耗 " } else { " Battery & Power " },
                    Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border))
                .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
            let bat_inner = bat_block.inner(chunks[2]);
            f.render_widget(bat_block, chunks[2]);

            let state = if bat.fully_charged {
                if zh { "已充满" } else { "Full" }
            } else if bat.is_charging {
                if zh { "充电中" } else { "Charging" }
            } else if bat.external_connected {
                if zh { "插电中" } else { "AC" }
            } else if zh {
                "用电池"
            } else {
                "Battery"
            };
            let total_opt = snap.system_power_watts.or(bat.power_watts);
            let sys_w = total_opt
                .map(|w| format!("{:.1}W", w))
                .unwrap_or_else(|| "N/A".to_string());
            let breakdown = match (total_opt, snap.cpu.power_watts, snap.gpu.power_watts) {
                (Some(tw), Some(cw), Some(gw)) if !narrow => {
                    let other = (tw - cw - gw).max(0.0);
                    if zh {
                        format!(" (CPU {:.1}W · GPU {:.1}W · 其它 {:.1}W)", cw, gw, other)
                    } else {
                        format!(" (CPU {:.1}W · GPU {:.1}W · Other {:.1}W)", cw, gw, other)
                    }
                }
                _ => String::new(),
            };
            let adp_w = bat
                .adapter_watts
                .map(|w| {
                    if zh {
                        format!(" / 电源{:.0}W", w)
                    } else {
                        format!(" / Adp {:.0}W", w)
                    }
                })
                .unwrap_or_default();
            let health = bat
                .health_pct
                .map(|h| format!("{:.0}%", h))
                .unwrap_or_else(|| "N/A".to_string());
            let cyc = bat
                .cycle_count
                .map(|c| format!("{}", c))
                .unwrap_or_else(|| "N/A".to_string());
            let btemp = bat
                .temp_c
                .map(|t| format!("{:.1}°C", t))
                .unwrap_or_else(|| "N/A".to_string());
            let rem = bat
                .time_remaining_mins
                .map(format_minutes)
                .unwrap_or_else(|| "-".to_string());

            if narrow {
                let l1 = Line::from(vec![
                    Span::styled(
                        format!("{:.0}% ({}) ", bat.charge_pct, state),
                        Style::default()
                            .fg(theme.green)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{}{}", sys_w, adp_w),
                        Style::default()
                            .fg(theme.amber)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]);
                let l2 = Line::from(vec![
                    Span::styled(if zh { "健康 " } else { "Hlth " }, Style::default().fg(theme.text_muted)),
                    Span::styled(health, Style::default().fg(theme.text_primary)),
                    Span::styled(if zh { " · 循环 " } else { " · Cyc " }, Style::default().fg(theme.text_muted)),
                    Span::styled(cyc, Style::default().fg(theme.text_primary)),
                    Span::styled(" · ", Style::default().fg(theme.text_muted)),
                    Span::styled(btemp, Style::default().fg(theme.text_primary)),
                ]);
                let l3 = Line::from(vec![
                    Span::styled(if zh { "预计剩余: " } else { "Remaining: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(rem, Style::default().fg(theme.text_primary)),
                ]);
                f.render_widget(Paragraph::new(vec![l1, l2, l3]), bat_inner);
            } else {
                let l1 = Line::from(vec![
                    Span::styled(if zh { "电量: " } else { "Charge: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{:.0}% ({})", bat.charge_pct, state),
                        Style::default()
                            .fg(theme.green)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(if zh { "  │  整机功耗: " } else { "  │  Total Power: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{}{}", sys_w, adp_w),
                        Style::default()
                            .fg(theme.amber)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(breakdown, Style::default().fg(theme.text_muted)),
                ]);
                let l2 = Line::from(vec![
                    Span::styled(if zh { "健康度: " } else { "Health: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(health, Style::default().fg(theme.text_primary)),
                    Span::styled(if zh { "  │  循环: " } else { "  │  Cycles: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(cyc, Style::default().fg(theme.text_primary)),
                    Span::styled(if zh { "  │  温度: " } else { "  │  Temp: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(btemp, Style::default().fg(theme.text_primary)),
                    Span::styled(if zh { "  │  预计剩余: " } else { "  │  Remaining: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(rem, Style::default().fg(theme.text_primary)),
                ]);
                f.render_widget(Paragraph::new(vec![l1, l2]), bat_inner);
            }
        }
    } else if has_pwr && chunks[2].height >= 3 {
        let pwr_block = Block::default()
            .title(Span::styled(
                if zh { " 整机与芯片功耗 " } else { " System & Silicon Power " },
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let pwr_inner = pwr_block.inner(chunks[2]);
        f.render_widget(pwr_block, chunks[2]);

        let tot_s = snap
            .system_power_watts
            .map(|w| format!("{:.1}W", w))
            .unwrap_or_else(|| "N/A".to_string());
        let cpu_s = snap
            .cpu
            .power_watts
            .map(|w| format!("{:.1}W", w))
            .unwrap_or_else(|| "N/A".to_string());
        let gpu_s = snap
            .gpu
            .power_watts
            .map(|w| format!("{:.1}W", w))
            .unwrap_or_else(|| "N/A".to_string());
        let other_s = match (
            snap.system_power_watts,
            snap.cpu.power_watts,
            snap.gpu.power_watts,
        ) {
            (Some(tw), Some(cw), Some(gw)) => format!("{:.1}W", (tw - cw - gw).max(0.0)),
            _ => "-".to_string(),
        };

        if narrow {
            let l1 = Line::from(vec![
                Span::styled(
                    if zh { "整机总功耗: " } else { "Total (AC): " },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    tot_s,
                    Style::default()
                        .fg(theme.amber)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            let l2 = Line::from(vec![
                Span::styled("CPU ", Style::default().fg(theme.text_muted)),
                Span::styled(cpu_s, Style::default().fg(theme.text_primary)),
                Span::styled(" · GPU ", Style::default().fg(theme.text_muted)),
                Span::styled(gpu_s, Style::default().fg(theme.text_primary)),
                Span::styled(
                    if zh { " · 其它 " } else { " · Other " },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(other_s, Style::default().fg(theme.text_muted)),
            ]);
            f.render_widget(Paragraph::new(vec![l1, l2]), pwr_inner);
        } else {
            let line = Line::from(vec![
                Span::styled(
                    if zh { "整机总功耗: " } else { "Total Power: " },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    tot_s,
                    Style::default()
                        .fg(theme.amber)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if zh { " (交流电源)  │  CPU: " } else { " (AC)  │  CPU: " },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    cpu_s,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  │  GPU: ", Style::default().fg(theme.text_muted)),
                Span::styled(
                    gpu_s,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if zh {
                        "  │  内存/外设: "
                    } else {
                        "  │  Other (DRAM/IO): "
                    },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(other_s, Style::default().fg(theme.text_primary)),
            ]);
            f.render_widget(Paragraph::new(line), pwr_inner);
        }
    }

    if chunks[3].height >= 3 {
        let guide_block = Block::default()
            .title(Span::styled(
                if zh { " 大白话说明 " } else { " Parameter Guide " },
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let guide_inner = guide_block.inner(chunks[3]);
        f.render_widget(guide_block, chunks[3]);

        let guide = if zh {
            if narrow {
                vec![
                    Line::from(vec![
                        Span::styled("P/E核 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled("P核跑重任务，E核省电跑后台", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("软/系 ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                        Span::styled("软件运算 vs 系统调度，余为空闲", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("负载  ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                        Span::styled("1/5/15m排队数，超核心数易卡", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("温/耗 ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                        Span::styled("<65°C凉爽 >82°C偏热 · 整机瓦数", Style::default().fg(theme.text_muted)),
                    ]),
                ]
            } else {
                vec![
                    Line::from(vec![
                        Span::styled("P 核 / E 核 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled("P 核是性能核（跑大软件/编译），E 核是省电核（处理日常后台，更续航）", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("软件 / 系统 ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                        Span::styled("软件占用 = 你打开的程序在运算；系统占用 = macOS 底层调度；空闲 = 剩余算力", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("系统负载    ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                        Span::styled("1/5/15 分钟内排队等待处理的任务数，持续高于 CPU 核心数时电脑会明显变卡", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("温度 / 功耗 ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                        Span::styled("芯片实时温度（<65°C 正常，>82°C 偏热）与整机实时耗电瓦数", Style::default().fg(theme.text_muted)),
                    ]),
                ]
            }
        } else if narrow {
            vec![
                Line::from(vec![
                    Span::styled("P/E  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled("Perf vs Efficiency cores", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("U/S  ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                    Span::styled("App code vs XNU kernel %", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("Load ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled("1/5/15m queue (>cores = busy)", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("T/W  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                    Span::styled("Die temp & live power watts", Style::default().fg(theme.text_muted)),
                ]),
            ]
        } else {
            vec![
                Line::from(vec![
                    Span::styled("P / E Cores ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Performance cores (compute bursts) vs Efficiency cores (low-power background tasks)",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("User / Sys  ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Application code execution vs macOS XNU kernel & driver syscalls; Idle = unused cycles",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Load Avg    ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "1m / 5m / 15m average runnable tasks (values above core count indicate CPU saturation)",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Temp / Pwr  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "SoC die temperature (IOHID/SMC) & real-time system wattage (Battery/PowerTelemetry)",
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        };
        f.render_widget(Paragraph::new(guide).wrap(Wrap { trim: true }), guide_inner);
    }

    render_button_bar(f, chunks[4], &btns, theme.text_muted, hits);
}

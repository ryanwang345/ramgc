//! CPU per-core live utilization, battery/power telemetry, and parameter guide modal.

use super::{modal_frame, modal_rect};
use crate::state::{
    calc_other_watts_precise, format_minutes, format_ssd_watts, format_uptime, format_watts,
    SystemSnapshot, TelemetryHistory, ThermalState, HISTORY_LEN,
};
use crate::ui::actions::{button_bar_rows, render_button_bar, ActionButton, HitMap, UiAction};
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::CoreHistoryChart;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

/// Choose balanced grid columns (like Windows Task Manager "Logical processors" view).
fn pick_core_grid_cols(core_count: usize, avail_w: u16) -> usize {
    if core_count <= 1 || avail_w < 24 {
        return 1;
    }
    if avail_w >= 86 {
        if core_count % 5 == 0 && core_count >= 10 {
            5
        } else if core_count >= 17 {
            6
        } else if core_count >= 12 {
            4
        } else if core_count >= 6 {
            4
        } else {
            core_count.min(4)
        }
    } else if avail_w >= 66 {
        if core_count % 5 == 0 && avail_w >= 75 {
            5
        } else {
            4.min(core_count)
        }
    } else if avail_w >= 46 {
        3.min(core_count)
    } else {
        2.min(core_count)
    }
}

/// CPU Per-Core Windows Task Manager-style history grid, Power telemetry & Parameter Guide
#[allow(clippy::too_many_arguments)]
pub fn render_cpu_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    scroll: u16,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(94, 92, area);
    let narrow = popup.width < 64;
    let title = if zh {
        if narrow {
            format!(" 处理器历史 · {} ", snap.cpu.chip_name)
        } else {
            format!(" CPU 核心历史曲线与电池功耗 · {} ", snap.cpu.chip_name)
        }
    } else if narrow {
        format!(" CPU History · {} ", snap.cpu.chip_name)
    } else {
        format!(" CPU Per-Core History & Power · {} ", snap.cpu.chip_name)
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
    let show_guide = if narrow { inner.height >= 26 } else { inner.height >= 24 };
    let guide_h = if !show_guide {
        0
    } else {
        6
    };
    let hdr_h = if narrow { 2 } else { 1 };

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
        (Some(p), Some(e)) => {
            if narrow && inner.width < 38 {
                format!("{}c({}P+{}E)", snap.cpu.core_count, p, e)
            } else {
                format!("{}c ({}P+{}E)", snap.cpu.core_count, p, e)
            }
        }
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
                format_watts(w),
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
        let compact_hdr = inner.width < 94;
        let sep = if compact_hdr { " · " } else { "  │  " };
        let mut hdr_spans = vec![Span::styled(
            pe_info,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(w) = snap.cpu.power_watts {
            hdr_spans.push(Span::styled(
                if compact_hdr {
                    sep.to_string()
                } else if zh {
                    format!("{}功耗 ", sep)
                } else {
                    format!("{}Power ", sep)
                },
                Style::default().fg(theme.text_muted),
            ));
            hdr_spans.push(Span::styled(
                format_watts(w),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        hdr_spans.extend([
            Span::styled(
                if compact_hdr {
                    sep.to_string()
                } else if zh {
                    format!("{}温度 ", sep)
                } else {
                    format!("{}Temp ", sep)
                },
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
                if compact_hdr {
                    format!(
                        "{}{} {:.2}/{:.2}/{:.2}{}{}",
                        sep,
                        if zh { "负载" } else { "Load" },
                        snap.cpu.load_avg[0],
                        snap.cpu.load_avg[1],
                        snap.cpu.load_avg[2],
                        sep,
                        format_uptime(snap.cpu.uptime_secs)
                    )
                } else if zh {
                    format!(
                        "{}负载 {:.2} / {:.2} / {:.2}{}已开机 {}",
                        sep,
                        snap.cpu.load_avg[0],
                        snap.cpu.load_avg[1],
                        snap.cpu.load_avg[2],
                        sep,
                        format_uptime(snap.cpu.uptime_secs)
                    )
                } else {
                    format!(
                        "{}Load {:.2} / {:.2} / {:.2}{}Up {}",
                        sep,
                        snap.cpu.load_avg[0],
                        snap.cpu.load_avg[1],
                        snap.cpu.load_avg[2],
                        sep,
                        format_uptime(snap.cpu.uptime_secs)
                    )
                },
                Style::default().fg(theme.text_muted),
            ),
        ]);
        let hdr = Line::from(hdr_spans);
        f.render_widget(Paragraph::new(hdr).wrap(Wrap { trim: true }), chunks[0]);
    }

    // Windows Task Manager-style per-core history graph grid
    let cores = &snap.cpu.per_core_pct;
    let grid_area = chunks[1];
    if !cores.is_empty() && grid_area.height > 0 && grid_area.width > 0 {
        let cols = pick_core_grid_cols(cores.len(), grid_area.width);
        let total_rows = (cores.len() + cols - 1) / cols;
        let bordered_h = if grid_area.height >= (total_rows as u16) * 5 {
            5u16
        } else if grid_area.height >= (total_rows as u16) * 4 {
            4u16
        } else if grid_area.height >= (total_rows as u16) * 3 {
            3u16
        } else if grid_area.height >= (total_rows as u16) * 2 {
            2u16
        } else {
            1u16
        };
        let use_border = bordered_h >= 3;
        let vis_rows = (grid_area.height / bordered_h).max(1) as usize;
        let max_scroll = total_rows.saturating_sub(vis_rows);
        let start_row = (scroll as usize).min(max_scroll);

        let col_gap: u16 = if cols > 1 && grid_area.width >= (cols as u16) * 12 { 1 } else { 0 };
        let usable_w = grid_area.width.saturating_sub(col_gap * (cols as u16 - 1));
        let base_col_w = usable_w / cols as u16;
        let rem_w = usable_w % cols as u16;

        let mut core_buf = [0.0f32; HISTORY_LEN];

        for vis_r in 0..vis_rows {
            let gr = start_row + vis_r;
            if gr >= total_rows {
                break;
            }
            let ty = grid_area.y + (vis_r as u16) * bordered_h;
            let mut tx = grid_area.x;
            for gc in 0..cols {
                let idx = gr * cols + gc;
                let tw = base_col_w + if (gc as u16) < rem_w { 1 } else { 0 };
                if idx >= cores.len() || tw == 0 {
                    tx = tx.saturating_add(tw + col_gap);
                    continue;
                }
                let tile_rect = Rect::new(tx, ty, tw, bordered_h);
                let pct = cores[idx];
                history.copy_core_ordered(idx, pct, &mut core_buf);

                let (is_p, kind_tag) = match snap.cpu.e_core_count {
                    Some(e) if idx < e => (false, "E"),
                    Some(_) => (true, "P"),
                    None => (true, "C"),
                };
                let core_label = format!("{}{:02}", kind_tag, idx);
                let graph_fg = if pct >= 85.0 {
                    theme.red
                } else if pct >= 60.0 {
                    theme.amber
                } else if is_p {
                    theme.blue
                } else {
                    theme.teal
                };
                let border_fg: Color = if pct >= 85.0 {
                    theme.red
                } else if pct >= 60.0 {
                    theme.amber
                } else if is_p && pct >= 20.0 {
                    theme.blue
                } else {
                    theme.border
                };
                let pct_fg = if pct >= 85.0 {
                    theme.red
                } else if pct >= 60.0 {
                    theme.amber
                } else if pct >= 1.0 {
                    theme.text_primary
                } else {
                    theme.text_muted
                };

                if use_border {
                    let block = Block::default()
                        .title_top(
                            Line::from(Span::styled(
                                format!(" {} ", core_label),
                                Style::default()
                                    .fg(if is_p { theme.blue } else { theme.teal })
                                    .add_modifier(Modifier::BOLD),
                            ))
                            .alignment(Alignment::Left),
                        )
                        .title_top(
                            Line::from(Span::styled(
                                format!(" {:>2.0}% ", pct.round()),
                                Style::default()
                                    .fg(pct_fg)
                                    .add_modifier(Modifier::BOLD),
                            ))
                            .alignment(Alignment::Right),
                        )
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(Style::default().fg(border_fg))
                        .style(Style::default().bg(theme.chart_bg));
                    let chart_inner = block.inner(tile_rect);
                    f.render_widget(block, tile_rect);
                    f.render_widget(
                        CoreHistoryChart {
                            data: &core_buf,
                            fg: graph_fg,
                            bg: theme.chart_bg,
                            gridline: theme.gridline,
                        },
                        chart_inner,
                    );
                } else {
                    // Ultra-compact borderless history tile (tiny terminal heights)
                    let label_rect = Rect::new(tile_rect.x, tile_rect.y, tile_rect.width, 1);
                    let pct_s = format!("{:>3.0}%", pct.round());
                    let pad = tile_rect
                        .width
                        .saturating_sub(core_label.len() as u16 + pct_s.len() as u16)
                        as usize;
                    f.render_widget(
                        Paragraph::new(Line::from(vec![
                            Span::styled(
                                core_label,
                                Style::default()
                                    .fg(if is_p { theme.blue } else { theme.teal })
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::raw(" ".repeat(pad)),
                            Span::styled(pct_s, Style::default().fg(pct_fg)),
                        ])),
                        label_rect,
                    );
                    if tile_rect.height >= 2 {
                        let chart_rect =
                            Rect::new(tile_rect.x, tile_rect.y + 1, tile_rect.width, 1);
                        f.render_widget(
                            CoreHistoryChart {
                                data: &core_buf,
                                fg: graph_fg,
                                bg: theme.chart_bg,
                                gridline: theme.gridline,
                            },
                            chart_rect,
                        );
                    }
                }
                tx = tx.saturating_add(tw + col_gap);
            }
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
                .map(format_watts)
                .unwrap_or_else(|| "N/A".to_string());
            let breakdown = match (total_opt, snap.cpu.power_watts, snap.gpu.power_watts) {
                (Some(tw), Some(cw), Some(gw)) if !narrow => {
                    let sw = snap.disk.ssd_power_watts.unwrap_or(0.0);
                    let other = calc_other_watts_precise(tw, cw, gw, sw);
                    if let Some(ssd_w) = snap.disk.ssd_power_watts {
                        if zh {
                            format!(
                                " (CPU {} · GPU {} · SSD {} · 其它 {})",
                                format_watts(cw),
                                format_watts(gw),
                                format_ssd_watts(ssd_w),
                                format_watts(other)
                            )
                        } else {
                            format!(
                                " (CPU {} · GPU {} · SSD {} · Other {})",
                                format_watts(cw),
                                format_watts(gw),
                                format_ssd_watts(ssd_w),
                                format_watts(other)
                            )
                        }
                    } else if zh {
                        format!(
                            " (CPU {} · GPU {} · 其它 {})",
                            format_watts(cw),
                            format_watts(gw),
                            format_watts(other)
                        )
                    } else {
                        format!(
                            " (CPU {} · GPU {} · Other {})",
                            format_watts(cw),
                            format_watts(gw),
                            format_watts(other)
                        )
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
            .map(format_watts)
            .unwrap_or_else(|| "N/A".to_string());
        let cpu_s = snap
            .cpu
            .power_watts
            .map(format_watts)
            .unwrap_or_else(|| "N/A".to_string());
        let gpu_s = snap
            .gpu
            .power_watts
            .map(format_watts)
            .unwrap_or_else(|| "N/A".to_string());
        let other_s = match (
            snap.system_power_watts,
            snap.cpu.power_watts,
            snap.gpu.power_watts,
        ) {
            (Some(tw), Some(cw), Some(gw)) => {
                let sw = snap.disk.ssd_power_watts.unwrap_or(0.0);
                format_watts(calc_other_watts_precise(tw, cw, gw, sw))
            }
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
            let mut l2_spans = vec![
                Span::styled("CPU ", Style::default().fg(theme.text_muted)),
                Span::styled(cpu_s, Style::default().fg(theme.text_primary)),
                Span::styled(" · GPU ", Style::default().fg(theme.text_muted)),
                Span::styled(gpu_s, Style::default().fg(theme.text_primary)),
            ];
            if let Some(sw) = snap.disk.ssd_power_watts {
                l2_spans.push(Span::styled(" · SSD ", Style::default().fg(theme.text_muted)));
                l2_spans.push(Span::styled(
                    format_ssd_watts(sw),
                    Style::default().fg(theme.text_primary),
                ));
            } else {
                l2_spans.push(Span::styled(
                    if zh { " · 其它 " } else { " · Other " },
                    Style::default().fg(theme.text_muted),
                ));
                l2_spans.push(Span::styled(other_s, Style::default().fg(theme.text_muted)));
            }
            let l2 = Line::from(l2_spans);
            f.render_widget(Paragraph::new(vec![l1, l2]), pwr_inner);
        } else {
            let compact_pwr = pwr_inner.width < 88;
            let sep = if compact_pwr { " · " } else { "  │  " };
            let mut spans = vec![
                Span::styled(
                    if compact_pwr {
                        if zh { "总功耗 " } else { "Total " }
                    } else if zh {
                        "整机总功耗: "
                    } else {
                        "Total Power: "
                    },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    tot_s,
                    Style::default()
                        .fg(theme.amber)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if compact_pwr {
                        format!("{}CPU ", sep)
                    } else if zh {
                        format!(" (交流电源){}CPU: ", sep)
                    } else {
                        format!(" (AC){}CPU: ", sep)
                    },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    cpu_s,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if compact_pwr { format!("{}GPU ", sep) } else { format!("{}GPU: ", sep) },
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    gpu_s,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
            ];
            if let Some(sw) = snap.disk.ssd_power_watts {
                spans.push(Span::styled(
                    if compact_pwr { format!("{}SSD ", sep) } else { format!("{}SSD: ", sep) },
                    Style::default().fg(theme.text_muted),
                ));
                spans.push(Span::styled(
                    format_ssd_watts(sw),
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            spans.push(Span::styled(
                if compact_pwr {
                    if zh { format!("{}其它 ", sep) } else { format!("{}Other ", sep) }
                } else if zh {
                    format!("{}内存/外设: ", sep)
                } else {
                    format!("{}Other (DRAM/IO): ", sep)
                },
                Style::default().fg(theme.text_muted),
            ));
            spans.push(Span::styled(other_s, Style::default().fg(theme.text_primary)));
            f.render_widget(Paragraph::new(Line::from(spans)).wrap(Wrap { trim: true }), pwr_inner);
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

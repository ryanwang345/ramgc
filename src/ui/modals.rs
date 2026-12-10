use crate::state::{
    format_gib, format_gib_short, format_minutes, format_ports_compact, format_rate_short,
    format_signed_bytes_short, format_uptime, DevJunkEntry, FanControlMode, ProcessGroup,
    ProcessInspectInfo, SystemSnapshot, ThermalState,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton, HitMap,
    ProcFilterPreset, SortMode, UiAction,
};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::{explain_process, preset_label, Lang};
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, Padding, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::Frame;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct FreeUpBanner {
    pub title: String,
    pub detail: String,
    pub kind: ToastKind,
}

pub fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

/// On mobile/narrow terminals (`width < 68` or `height < 22`), use a full-screen sheet so zero
/// columns are wasted on margins/drop-shadows. On desktop, show a centered floating dialog.
pub fn modal_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    if area.width < 68 || area.height < 22 {
        area
    } else {
        centered_rect(percent_x, percent_y, area)
    }
}

/// Build an elevated modal frame with:
/// 1. Full-screen dimmed backdrop scrim (when floating on desktop)
/// 2. Crisp 1-cell drop shadow around the right/bottom edges (when floating)
/// 3. Distinct elevated `theme.modal_bg` surface + bright focus border + clickable `[×]`
/// 4. Safe title truncation so `[×]` never overlaps on narrow mobile screens
fn modal_frame(
    f: &mut Frame,
    popup: Rect,
    title: String,
    theme: &Theme,
    hits: &mut HitMap,
) -> Rect {
    let full = f.area();
    let is_fullscreen = popup == full;
    if !is_fullscreen {
        let buf = f.buffer_mut();
        // Dim the entire dashboard behind the modal so the dialog pops immediately
        for y in full.y..full.y + full.height {
            for x in full.x..full.x + full.width {
                let cell = &mut buf[(x, y)];
                cell.set_bg(theme.scrim_bg)
                    .set_fg(theme.scrim_fg)
                    .set_style(Style::default().remove_modifier(Modifier::BOLD));
            }
        }
        // 1-cell drop shadow along right and bottom borders of the modal
        let sh_right = popup.x.saturating_add(popup.width);
        let sh_bottom = popup.y.saturating_add(popup.height);
        if sh_right < full.x + full.width {
            for y in (popup.y + 1)..sh_bottom.min(full.y + full.height) {
                buf[(sh_right, y)].set_char(' ').set_bg(theme.shadow_bg);
            }
        }
        if sh_bottom < full.y + full.height {
            let max_x = (sh_right + 1).min(full.x + full.width);
            for x in (popup.x + 2).min(max_x)..max_x {
                buf[(x, sh_bottom)].set_char(' ').set_bg(theme.shadow_bg);
            }
        }
    }

    f.render_widget(Clear, popup);
    // Clear underlying dashboard hitboxes so clicks only target this modal or close backdrop
    hits.clear();
    hits.modal_bounds = Some(popup);

    let close_badge = Span::styled(
        " [×] ",
        Style::default()
            .fg(theme.red)
            .add_modifier(Modifier::BOLD),
    );
    let max_title_w = popup.width.saturating_sub(9);
    let safe_title = if display_width(&title) > max_title_w {
        format!(" {} ", truncate_to_width(title.trim(), max_title_w.saturating_sub(2)))
    } else {
        title
    };
    let pad = if popup.width < 46 { 0 } else { 1 };
    let block = Block::default()
        .title(Span::styled(
            safe_title,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .title_top(Line::from(close_badge).alignment(Alignment::Right))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        .style(Style::default().bg(theme.modal_bg))
        .padding(Padding::horizontal(pad));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    // Top-right `[×]` hitbox on the modal border row (generous tap target on mobile)
    let close_w = 6u16.min(popup.width);
    hits.push(
        Rect::new(
            popup.x + popup.width.saturating_sub(close_w),
            popup.y,
            close_w,
            1,
        ),
        UiAction::CloseModal,
    );
    inner
}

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
    let bat_h = if !has_bat {
        0
    } else if narrow {
        if inner.height >= 16 { 5 } else { 4 }
    } else {
        4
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
        let l1 = Line::from(vec![
            Span::styled(
                pe_info,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", Style::default().fg(theme.text_muted)),
            Span::styled(
                temp_str,
                Style::default()
                    .fg(temp_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default().fg(theme.text_muted)),
            Span::styled(
                therm_lbl,
                Style::default()
                    .fg(therm_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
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
        let hdr = Line::from(vec![
            Span::styled(
                pe_info,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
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
            let sys_w = bat
                .power_watts
                .map(|w| format!("{:.1}W", w))
                .unwrap_or_else(|| "N/A".to_string());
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
                    Span::styled(if zh { "  │  功耗: " } else { "  │  Power: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{}{}", sys_w, adp_w),
                        Style::default()
                            .fg(theme.amber)
                            .add_modifier(Modifier::BOLD),
                    ),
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

/// GPU Pipeline, Unified Memory, mGPU Topology & Parameter Guide
pub fn render_gpu_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(90, 88, area);
    let narrow = popup.width < 64;
    let g = &snap.gpu;
    let arch = match (&g.metal_plugin, g.gpu_gen) {
        (Some(p), Some(gen)) => format!("{} · Gen {}", p, gen),
        (Some(p), None) => p.clone(),
        (None, Some(gen)) => format!("Apple GPU Gen {}", gen),
        (None, None) => "Apple GPU".to_string(),
    };
    let title = if zh {
        if narrow {
            format!(" GPU 显卡 · {} ", g.chip_name)
        } else {
            format!(" GPU 显卡与显存详情 · {} ({}) ", g.chip_name, arch)
        }
    } else if narrow {
        format!(" GPU · {} ", g.chip_name)
    } else {
        format!(" GPU Telemetry & Architecture · {} ({}) ", g.chip_name, arch)
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 4 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[c]", label: "处理器", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[f]", label: "清理内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else if narrow {
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[f]", label: "RAM", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[c]", label: "CPU Detail", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let has_masks = !g.core_masks.is_empty();
    let pipe_h = if narrow { 8 } else { 7 };
    let topo_h = if has_masks {
        if narrow { 5 } else { 5 }
    } else {
        3
    };
    let show_guide = if narrow { inner.height >= 23 } else { inner.height >= 18 };

    let hdr_h = if narrow { 3 } else { 2 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(hdr_h),
            Constraint::Length(pipe_h),
            Constraint::Length(topo_h),
            Constraint::Min(if show_guide { 4 } else { 0 }),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    let core_summary = match (g.core_count, g.mgpu_count, g.die_core_slots, g.gp_count) {
        (Some(c), Some(m), Some(s), Some(gp)) => {
            if narrow {
                format!("{}C ({}mGPU/{}s · {}GP)", c, m, s, gp)
            } else {
                format!("{} Cores ({} mGPU / {} die slots · {} GP)", c, m, s, gp)
            }
        }
        (Some(c), _, _, _) => format!("{} Cores", c),
        _ => "Apple GPU".to_string(),
    };
    let temp_str = g
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let temp_color = g
        .temp_c
        .map(|t| theme.temp_color(t))
        .unwrap_or(theme.text_muted);

    if narrow {
        let l1 = Line::from(vec![
            Span::styled(
                core_summary,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", Style::default().fg(theme.text_muted)),
            Span::styled(
                temp_str,
                Style::default()
                    .fg(temp_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        let l2 = Line::from(Span::styled(arch, Style::default().fg(theme.text_muted)));
        let l3 = Line::from(Span::styled(
            if zh {
                format!(
                    "负载 {:.2} {:.2} {:.2} · 已开机 {}",
                    snap.cpu.load_avg[0],
                    snap.cpu.load_avg[1],
                    snap.cpu.load_avg[2],
                    format_uptime(snap.cpu.uptime_secs)
                )
            } else {
                format!(
                    "Load {:.2} {:.2} {:.2} · Up {}",
                    snap.cpu.load_avg[0],
                    snap.cpu.load_avg[1],
                    snap.cpu.load_avg[2],
                    format_uptime(snap.cpu.uptime_secs)
                )
            },
            Style::default().fg(theme.text_muted),
        ));
        f.render_widget(Paragraph::new(vec![l1, l2, l3]), chunks[0]);
    } else {
        let hdr = Line::from(vec![
            Span::styled(
                core_summary,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  │  Temp ", Style::default().fg(theme.text_muted)),
            Span::styled(
                temp_str,
                Style::default()
                    .fg(temp_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "  │  Load {:.2} / {:.2} / {:.2}  │  Up {}",
                    snap.cpu.load_avg[0],
                    snap.cpu.load_avg[1],
                    snap.cpu.load_avg[2],
                    format_uptime(snap.cpu.uptime_secs)
                ),
                Style::default().fg(theme.text_muted),
            ),
        ]);
        f.render_widget(Paragraph::new(hdr), chunks[0]);
    }

    let pipe_block = Block::default()
        .title(Span::styled(
            if zh {
                if narrow {
                    " 渲染管线与显存 "
                } else {
                    " 显卡执行管线与统一显存 "
                }
            } else if narrow {
                " Pipelines & Memory "
            } else {
                " Execution Pipelines & Unified Memory "
            },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let pipe_inner = pipe_block.inner(chunks[1]);
    f.render_widget(pipe_block, chunks[1]);

    let p_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .split(pipe_inner);

    let (lbl_dev, lbl_ren, lbl_til, lbl_mem) = match (zh, narrow) {
        (true, true) => ("总载 ", "渲染 ", "几何 ", "显存 "),
        (true, false) => ("总负载   ", "渲染计算 ", "几何分块 ", "统一显存 "),
        (false, true) => ("Dev ", "Ren ", "Til ", "Mem "),
        (false, false) => ("Device   ", "Renderer ", "Tiler    ", "GPU Mem  "),
    };
    render_bar_metric_row(
        f,
        p_rows[0],
        lbl_dev,
        g.device_pct as f64 / 100.0,
        theme.blue,
        &format!("{:>3.0}%", g.device_pct.round()),
        theme,
    );
    render_bar_metric_row(
        f,
        p_rows[1],
        lbl_ren,
        g.render_pct as f64 / 100.0,
        theme.red,
        &format!("{:>3.0}%", g.render_pct.round()),
        theme,
    );
    render_bar_metric_row(
        f,
        p_rows[2],
        lbl_til,
        g.tiler_pct as f64 / 100.0,
        theme.teal,
        &format!("{:>3.0}%", g.tiler_pct.round()),
        theme,
    );

    let mem_denom = g.alloc_mem_bytes.max(g.in_use_mem_bytes).max(1) as f64;
    let mem_ratio = (g.in_use_mem_bytes as f64 / mem_denom).clamp(0.0, 1.0);
    let mem_val = if narrow {
        format!(
            "{}/{}",
            format_gib_short(g.in_use_mem_bytes),
            format_gib_short(g.alloc_mem_bytes)
        )
    } else {
        format!(
            "{} / {}",
            format_gib(g.in_use_mem_bytes),
            format_gib(g.alloc_mem_bytes)
        )
    };
    render_bar_metric_row(f, p_rows[3], lbl_mem, mem_ratio, theme.amber, &mem_val, theme);

    let submit_str = match g.last_submit_pid {
        Some(pid) => {
            if let Some(p) = snap.top_processes.iter().find(|p| p.pid == pid) {
                if narrow {
                    format!("{}({})", truncate_to_width(&p.name, 10), pid)
                } else {
                    format!("{} (PID {})", p.name, pid)
                }
            } else {
                format!("PID {}", pid)
            }
        }
        None => "-".to_string(),
    };
    if narrow {
        let c1 = Line::from(vec![
            Span::styled("PB ", Style::default().fg(theme.text_muted)),
            Span::styled(format_gib_short(g.pb_size_bytes), Style::default().fg(theme.text_primary)),
            Span::styled(" · Tile ", Style::default().fg(theme.text_muted)),
            Span::styled(format_gib_short(g.tiled_scene_bytes), Style::default().fg(theme.text_primary)),
            Span::styled(" · Spl ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{}", g.split_scene_count),
                Style::default().fg(if g.split_scene_count > 0 { theme.amber } else { theme.green }),
            ),
        ]);
        let c2 = Line::from(vec![
            Span::styled("Rec ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{}", g.recovery_count),
                Style::default().fg(if g.recovery_count > 0 { theme.red } else { theme.green }),
            ),
            Span::styled(" · Last ", Style::default().fg(theme.text_muted)),
            Span::styled(submit_str, Style::default().fg(theme.blue)),
        ]);
        f.render_widget(Paragraph::new(vec![c1, c2]), p_rows[4]);
    } else {
        let counters = Line::from(vec![
            Span::styled("PB ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format_gib(g.pb_size_bytes),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("  │  TiledScene ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format_gib(g.tiled_scene_bytes),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("  │  SplitScene ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{}", g.split_scene_count),
                Style::default().fg(if g.split_scene_count > 0 {
                    theme.amber
                } else {
                    theme.green
                }),
            ),
            Span::styled("  │  Recovery ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{}", g.recovery_count),
                Style::default().fg(if g.recovery_count > 0 {
                    theme.red
                } else {
                    theme.green
                }),
            ),
            Span::styled("  │  Last: ", Style::default().fg(theme.text_muted)),
            Span::styled(submit_str, Style::default().fg(theme.blue)),
        ]);
        f.render_widget(Paragraph::new(counters), p_rows[4]);
    }

    let topo_block = Block::default()
        .title(Span::styled(
            if zh {
                if narrow {
                    " 核心拓扑 (同构SIMD) "
                } else {
                    " 核心拓扑 (同构 SIMD · 无大小核之分) "
                }
            } else if narrow {
                " Core Topology "
            } else {
                " Core Topology (Homogeneous SIMD · No P/E Split) "
            },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let topo_inner = topo_block.inner(chunks[2]);
    f.render_widget(topo_block, chunks[2]);

    let mut topo_lines: Vec<Line> = Vec::new();
    if has_masks {
        let slots_per_mgpu = g
            .die_core_slots
            .map(|s| (s as usize / g.core_masks.len().max(1)).max(1))
            .unwrap_or(10)
            .min(32);
        for (i, &mask) in g.core_masks.iter().enumerate() {
            let mut spans = vec![Span::styled(
                if narrow {
                    format!("m{} ", i)
                } else {
                    format!("mGPU {}  ", i)
                },
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            )];
            let mut active_cnt = 0usize;
            for bit in 0..slots_per_mgpu {
                let sym = if narrow { "■" } else { "■ " };
                let off = if narrow { "□" } else { "□ " };
                if ((mask >> bit) & 1) != 0 {
                    active_cnt += 1;
                    spans.push(Span::styled(sym, Style::default().fg(theme.teal)));
                } else {
                    spans.push(Span::styled(off, Style::default().fg(theme.track)));
                }
            }
            spans.push(Span::styled(
                if narrow {
                    format!(" {}/{} 0x{:X}", active_cnt, slots_per_mgpu, mask)
                } else {
                    format!(" ({}/{} active · mask 0x{:X})", active_cnt, slots_per_mgpu, mask)
                },
                Style::default().fg(theme.text_muted),
            ));
            topo_lines.push(Line::from(spans));
        }
    }
    topo_lines.push(Line::from(Span::styled(
        if narrow {
            "Homogeneous SIMD cores (no P/E split)."
        } else {
            "Apple GPU cores are homogeneous (no P/E split); macOS reports pipeline utilization rather than per-core %."
        },
        Style::default().fg(theme.text_muted),
    )));
    f.render_widget(Paragraph::new(topo_lines).wrap(Wrap { trim: true }), topo_inner);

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

        let guide_lines = if zh {
            if narrow {
                vec![
                    Line::from(vec![
                        Span::styled("总负载 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled("显卡整体繁忙度（日常<10%）", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("渲染   ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                        Span::styled("视频/游戏/本地AI大模型计算", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("几何   ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                        Span::styled("3D图形与界面分块预处理", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("显存   ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                        Span::styled("与内存共享，AI模型占大头", Style::default().fg(theme.text_muted)),
                    ]),
                ]
            } else {
                vec![
                    Line::from(vec![
                        Span::styled("Device 总负载 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled("显卡整体忙碌比例（平时桌面浏览通常低于 10%）", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("Renderer 渲染 ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                        Span::styled("画面着色、视频剪辑导出、以及本地 AI 大模型推理（Ollama/MLX）主要跑这里", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("Tiler 几何    ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                        Span::styled("3D 图形与窗口界面分块预处理", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("GPU Mem 显存  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                        Span::styled("苹果芯片显存与系统内存共享，跑大模型时显存高会直接挤占可用内存", Style::default().fg(theme.text_muted)),
                    ]),
                ]
            }
        } else if narrow {
            vec![
                Line::from(vec![
                    Span::styled("Dev ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled("Overall GPU busy ratio", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("Ren ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                    Span::styled("Shaders & Metal Compute/AI", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("Til ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled("Geometry & TBDR binning", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("Mem ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                    Span::styled("In-Use / Alloc unified pool", Style::default().fg(theme.text_muted)),
                ]),
            ]
        } else {
            vec![
                Line::from(vec![
                    Span::styled("Device   ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Overall GPU busy ratio across all hardware execution pipelines",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Renderer ", Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Fragment shaders & Metal Compute workload (AI/LLM inference, video encode)",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Tiler    ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Vertex/geometry transform & Tile-Based Deferred Rendering (TBDR) binning",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("GPU Mem  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "In-Use active GPU memory vs driver Allocated unified memory pool (shared w/ RAM)",
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("PB/Split ", Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Tiler Parameter Buffer; SplitScene > 0 = PB overflow; Recovery > 0 = GPU hang reset",
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        };
        f.render_widget(Paragraph::new(guide_lines).wrap(Wrap { trim: true }), guide_inner);
    }

    render_button_bar(f, chunks[4], &btns, theme.text_muted, hits);
}

fn render_bar_metric_row(
    f: &mut Frame,
    area: Rect,
    label: &str,
    ratio: f64,
    color: Color,
    val_text: &str,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let lbl_w = display_width(label).max(4);
    let val_w = (display_width(val_text) + 1).max(5);
    let parts = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(lbl_w),
            Constraint::Min(4),
            Constraint::Length(val_w),
        ])
        .split(area);
    f.render_widget(
        Paragraph::new(Span::styled(label, Style::default().fg(theme.text_muted))),
        parts[0],
    );
    f.render_widget(
        SegmentedBar {
            segments: &[(ratio.clamp(0.0, 1.0), color)],
            track: theme.track,
        },
        parts[1],
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            format!(" {}", val_text),
            Style::default().fg(theme.text_primary),
        )),
        parts[2],
    );
}

#[derive(Debug, Clone)]
pub struct ConfirmSignalRequest {
    pub sig: i32,
    pub target_summary: String,
    pub targets: Vec<(i32, u64)>,
    pub est_bytes: u64,
}

#[derive(Debug, Clone)]
pub enum RamInspectTarget {
    Process {
        pid: i32,
        info: ProcessInspectInfo,
    },
    Group {
        group_name: String,
        top_pid_info: Option<ProcessInspectInfo>,
    },
}

pub struct RamModalContext<'a> {
    pub proc_indices: &'a [usize],
    pub groups: &'a [ProcessGroup],
    pub group_mode: bool,
    pub preset: ProcFilterPreset,
    pub checked_pids: &'a HashSet<i32>,
    pub sort_mode: SortMode,
    pub sort_asc: bool,
    pub filter: &'a str,
    pub filtering: bool,
    pub banner: Option<&'a FreeUpBanner>,
    pub session_freed_bytes: u64,
    pub inspect: Option<&'a RamInspectTarget>,
    pub confirm: Option<&'a ConfirmSignalRequest>,
    pub lang: Lang,
}

#[allow(clippy::too_many_arguments)]
fn format_proc_tags(
    is_protected: bool,
    is_frozen: bool,
    is_ai: bool,
    is_vm: bool,
    is_orphan: bool,
    is_dev: bool,
    compact: bool,
    lang: Lang,
    theme: &Theme,
) -> (String, Color) {
    let tag_color = if is_protected {
        theme.text_muted
    } else if is_frozen {
        theme.blue
    } else if is_ai {
        theme.teal
    } else if is_vm {
        theme.amber
    } else if is_orphan {
        theme.red
    } else if is_dev {
        theme.amber
    } else {
        theme.text_muted
    };

    if compact {
        let lbl = if lang.is_zh() {
            if is_protected {
                "系统"
            } else if is_frozen {
                "休眠"
            } else if is_ai {
                "AI"
            } else if is_vm {
                "虚机"
            } else if is_orphan {
                "残留"
            } else if is_dev {
                "开发"
            } else {
                ""
            }
        } else if is_protected {
            "SYS"
        } else if is_frozen {
            "FRZ"
        } else if is_ai {
            "AI"
        } else if is_vm {
            "VM"
        } else if is_orphan {
            "ORP"
        } else if is_dev {
            "DEV"
        } else {
            ""
        };
        return (lbl.to_string(), tag_color);
    }

    let mut tags = Vec::new();
    if lang.is_zh() {
        if is_protected { tags.push("[系统]"); }
        if is_frozen { tags.push("[已休眠]"); }
        if is_ai { tags.push("[AI]"); }
        if is_vm { tags.push("[虚机]"); }
        if is_orphan { tags.push("[后台残留]"); } else if is_dev && !is_ai && !is_vm { tags.push("[开发]"); }
    } else {
        if is_protected { tags.push("[SYS]"); }
        if is_frozen { tags.push("[FROZEN]"); }
        if is_ai { tags.push("[AI]"); }
        if is_vm { tags.push("[VM]"); }
        if is_orphan { tags.push("[ORPHAN]"); } else if is_dev && !is_ai && !is_vm { tags.push("[DEV]"); }
    }
    (tags.join(" "), tag_color)
}

/// Right-align a string to exact terminal display column width (CJK-safe, never overflows).
fn pad_right_aligned(s: &str, target_w: u16) -> String {
    let w = display_width(s);
    if w >= target_w {
        truncate_to_width(s, target_w)
    } else {
        format!("{}{}", " ".repeat((target_w - w) as usize), s)
    }
}

/// Build wrapped rows of ALL 7 filter preset chips so mobile and desktop always display the exact
/// same filter categories (never dropping AI/VM/Orphan/Frozen/Ports on narrow screens).
fn pack_filter_chips(
    width: u16,
    snap: &SystemSnapshot,
    narrow: bool,
    lang: Lang,
) -> Vec<Vec<(ProcFilterPreset, usize, String, u16)>> {
    if width == 0 {
        return Vec::new();
    }
    let right_limit = if width >= 24 { width - 1 } else { width };
    let mut rows: Vec<Vec<(ProcFilterPreset, usize, String, u16)>> = Vec::new();
    let mut cur_row: Vec<(ProcFilterPreset, usize, String, u16)> = Vec::new();
    let mut col = 0u16;

    for (idx, &preset) in ProcFilterPreset::ALL.iter().enumerate() {
        let count = snap.top_processes.iter().filter(|p| preset.matches(p)).count();
        let name = preset_label(preset, narrow, lang);
        let lbl = if narrow {
            format!("{}·{}:{}", idx + 1, name, count)
        } else {
            format!(" {}·{}({}) ", idx + 1, name, count)
        };
        let chip_w = display_width(&lbl).min(right_limit.max(1));

        if !cur_row.is_empty() && col + chip_w > right_limit {
            rows.push(std::mem::take(&mut cur_row));
            col = 0;
        }
        cur_row.push((preset, count, lbl, chip_w));
        col = col.saturating_add(chip_w);
        if col < right_limit {
            col += 1;
        }
    }
    if !cur_row.is_empty() {
        rows.push(cur_row);
    }
    rows
}

fn filter_chips_rows(width: u16, snap: &SystemSnapshot, narrow: bool, lang: Lang) -> u16 {
    (pack_filter_chips(width, snap, narrow, lang).len() as u16).max(1)
}

#[allow(clippy::too_many_arguments)]
fn render_filter_chips(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    active: ProcFilterPreset,
    narrow: bool,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let packed = pack_filter_chips(area.width, snap, narrow, lang);
    let max_rows = area.height as usize;
    let mut lines: Vec<Line<'_>> = Vec::with_capacity(packed.len().min(max_rows));

    for (row_idx, row) in packed.into_iter().take(max_rows).enumerate() {
        let y = area.y + row_idx as u16;
        let mut spans: Vec<Span<'_>> = Vec::with_capacity(row.len() * 2);
        let mut cursor_x = area.x;
        let max_x = area.x + area.width;

        for (i, (preset, count, lbl, chip_w)) in row.into_iter().enumerate() {
            if i > 0 && cursor_x < max_x {
                spans.push(Span::raw(" "));
                cursor_x += 1;
            }
            let is_active = preset == active;
            let style = if is_active {
                Style::default()
                    .fg(theme.app_bg.into_chip_fg())
                    .bg(theme.blue)
                    .add_modifier(Modifier::BOLD)
            } else if count > 0 {
                let fg = match preset {
                    ProcFilterPreset::Ai => theme.teal,
                    ProcFilterPreset::Vm => theme.amber,
                    ProcFilterPreset::Orphan => theme.red,
                    ProcFilterPreset::Frozen => theme.blue,
                    _ => theme.text_primary,
                };
                Style::default().fg(fg).bg(theme.card_bg)
            } else {
                Style::default().fg(theme.text_muted).bg(theme.card_bg)
            };

            hits.push(
                Rect::new(cursor_x, y, chip_w, 1),
                UiAction::RamSetPreset(preset),
            );
            spans.push(Span::styled(lbl, style));
            cursor_x = cursor_x.saturating_add(chip_w);
        }
        lines.push(Line::from(spans));
    }

    f.render_widget(Paragraph::new(lines), area);
}

trait ChipFgExt {
    fn into_chip_fg(self) -> Color;
}

impl ChipFgExt for Color {
    fn into_chip_fg(self) -> Color {
        match self {
            Color::Reset => Color::Rgb(14, 16, 22),
            other => other,
        }
    }
}

pub fn render_ram_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    table_state: &mut TableState,
    ctx: &RamModalContext<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let popup = modal_rect(94, 90, area);
    let narrow = popup.width < 60;
    let medium = popup.width < 84;
    let lang = ctx.lang;
    let zh = lang.is_zh();
    let view_tag = if zh {
        if ctx.group_mode { "按软件" } else { "逐个" }
    } else if ctx.group_mode {
        "Grp"
    } else {
        "Proc"
    };
    let arrow = if ctx.sort_asc { "▲" } else { "▼" };
    let sort_base = match (zh, narrow, ctx.sort_mode) {
        (true, true, SortMode::Memory) => "RES",
        (true, true, SortMode::Cpu) => "CPU%",
        (true, true, SortMode::DiskIo) => "I/O",
        (true, true, SortMode::Growth) => "ΔRES",
        (true, true, SortMode::PidOrTasks) => if ctx.group_mode { "Tasks" } else { "PID" },
        (true, true, SortMode::User) => "USER",
        (true, true, SortMode::Command) => "Cmd",
        (true, true, SortMode::Ports) => "PORTS",
        (true, false, SortMode::Memory) => "按RES",
        (true, false, SortMode::Cpu) => "按CPU%",
        (true, false, SortMode::DiskIo) => "按I/O",
        (true, false, SortMode::Growth) => "按ΔRES",
        (true, false, SortMode::PidOrTasks) => if ctx.group_mode { "按Tasks" } else { "按PID" },
        (true, false, SortMode::User) => "按USER",
        (true, false, SortMode::Command) => "按Command",
        (true, false, SortMode::Ports) => "按PORTS",
        (false, true, SortMode::Memory) => "RES",
        (false, true, SortMode::Cpu) => "CPU",
        (false, true, SortMode::DiskIo) => "I/O",
        (false, true, SortMode::Growth) => "ΔRES",
        (false, true, SortMode::PidOrTasks) => if ctx.group_mode { "Tasks" } else { "PID" },
        (false, true, SortMode::User) => "USER",
        (false, true, SortMode::Command) => "Cmd",
        (false, true, SortMode::Ports) => "Port",
        (false, false, SortMode::Memory) => "Sort: RES",
        (false, false, SortMode::Cpu) => "Sort: CPU%",
        (false, false, SortMode::DiskIo) => "Sort: I/O",
        (false, false, SortMode::Growth) => "Sort: ΔRES",
        (false, false, SortMode::PidOrTasks) => if ctx.group_mode { "Sort: Tasks" } else { "Sort: PID" },
        (false, false, SortMode::User) => "Sort: USER",
        (false, false, SortMode::Command) => "Sort: Command",
        (false, false, SortMode::Ports) => "Sort: PORTS",
    };
    let sort_lbl = format!("{}{}", sort_base, arrow);

    let checked_bytes: u64 = snap
        .top_processes
        .iter()
        .filter(|p| ctx.checked_pids.contains(&p.pid))
        .map(|p| p.phys_footprint)
        .sum();
    let session_tag = if ctx.session_freed_bytes > 0 {
        if zh {
            format!(" · 已释放{}", format_gib_short(ctx.session_freed_bytes))
        } else if narrow {
            format!(" · -{}", format_gib_short(ctx.session_freed_bytes))
        } else {
            format!(" · Freed: {}", format_gib(ctx.session_freed_bytes))
        }
    } else {
        String::new()
    };
    let title = if zh {
        if !ctx.checked_pids.is_empty() {
            format!(
                " 清理内存 · 已选{}个 (~{}) ",
                ctx.checked_pids.len(),
                format_gib_short(checked_bytes)
            )
        } else if narrow {
            format!(" 清理内存 ({}·{}){} ", view_tag, sort_lbl, session_tag)
        } else {
            format!(
                " 内存清理与软件管理 · {} ({}){} ",
                if ctx.group_mode { "按软件合并" } else { "全部进程" },
                sort_lbl,
                session_tag
            )
        }
    } else if narrow {
        if ctx.checked_pids.is_empty() {
            format!(" RAM {} ({}){} ", view_tag, sort_lbl, session_tag)
        } else {
            format!(
                " RAM · {} sel (~{}) ",
                ctx.checked_pids.len(),
                format_gib_short(checked_bytes)
            )
        }
    } else if ctx.checked_pids.is_empty() {
        format!(
            " RAM Free Up · {} ({}){} ",
            if ctx.group_mode { "App Groups" } else { "Processes" },
            sort_lbl,
            session_tag
        )
    } else {
        format!(
            " RAM Free Up · {} Selected (~{}) ({}){} ",
            ctx.checked_pids.len(),
            format_gib(checked_bytes),
            sort_lbl,
            session_tag
        )
    };

    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 7 {
        return;
    }

    let btns: Vec<ActionButton<'_>> = if zh {
        if inner.width < 92 {
            // Complete 2-char Chinese words matching all 12 desktop actions (zero cut-off via pack_button_rows)
            let g_lbl = if ctx.group_mode { "单看" } else { "合并" };
            vec![
                ActionButton { key: "[k]", label: "关闭", key_color: theme.amber, action: UiAction::RamTerm },
                ActionButton { key: "[K]", label: "强关", key_color: theme.red, action: UiAction::RamKill },
                ActionButton { key: "[z]", label: "休眠", key_color: theme.blue, action: UiAction::RamFreeze },
                ActionButton { key: "[r]", label: "恢复", key_color: theme.teal, action: UiAction::RamResume },
                ActionButton { key: "[a]", label: "全选", key_color: theme.green, action: UiAction::RamSelectAllVisible },
                ActionButton { key: "[g]", label: g_lbl, key_color: theme.teal, action: UiAction::RamToggleGroup },
                ActionButton { key: "[↵]", label: "详情", key_color: theme.blue, action: UiAction::RamInspect },
                ActionButton { key: "[s]", label: "排序", key_color: theme.blue, action: UiAction::RamToggleSort },
                ActionButton { key: "[/]", label: "搜索", key_color: theme.blue, action: UiAction::RamStartFilter },
                ActionButton { key: "[Spc]", label: "勾选", key_color: theme.green, action: UiAction::RamToggleCheck },
                ActionButton { key: "[R]", label: "全复", key_color: theme.teal, action: UiAction::RamResumeAll },
                ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
            ]
        } else {
            let g_lbl = if ctx.group_mode { "逐个看" } else { "按软件合" };
            vec![
                ActionButton { key: "[Spc]", label: "勾选", key_color: theme.green, action: UiAction::RamToggleCheck },
                ActionButton { key: "[a]", label: "全选", key_color: theme.green, action: UiAction::RamSelectAllVisible },
                ActionButton { key: "[g]", label: g_lbl, key_color: theme.teal, action: UiAction::RamToggleGroup },
                ActionButton { key: "[↵]", label: "看用途", key_color: theme.blue, action: UiAction::RamInspect },
                ActionButton { key: "[k]", label: "安全关闭", key_color: theme.amber, action: UiAction::RamTerm },
                ActionButton { key: "[K]", label: "强制结束", key_color: theme.red, action: UiAction::RamKill },
                ActionButton { key: "[z]", label: "休眠", key_color: theme.blue, action: UiAction::RamFreeze },
                ActionButton { key: "[r]", label: "恢复", key_color: theme.teal, action: UiAction::RamResume },
                ActionButton { key: "[R]", label: "全恢复", key_color: theme.teal, action: UiAction::RamResumeAll },
                ActionButton { key: "[s]", label: "排序", key_color: theme.blue, action: UiAction::RamToggleSort },
                ActionButton { key: "[/]", label: "搜索", key_color: theme.blue, action: UiAction::RamStartFilter },
                ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
            ]
        }
    } else if inner.width < 86 {
        let g_lbl = if ctx.group_mode { "Flat" } else { "Group" };
        vec![
            ActionButton { key: "[k]", label: "Close", key_color: theme.amber, action: UiAction::RamTerm },
            ActionButton { key: "[K]", label: "Kill", key_color: theme.red, action: UiAction::RamKill },
            ActionButton { key: "[z]", label: "Freeze", key_color: theme.blue, action: UiAction::RamFreeze },
            ActionButton { key: "[r]", label: "Resume", key_color: theme.teal, action: UiAction::RamResume },
            ActionButton { key: "[a]", label: "All", key_color: theme.green, action: UiAction::RamSelectAllVisible },
            ActionButton { key: "[g]", label: g_lbl, key_color: theme.teal, action: UiAction::RamToggleGroup },
            ActionButton { key: "[↵]", label: "Info", key_color: theme.blue, action: UiAction::RamInspect },
            ActionButton { key: "[s]", label: "Sort", key_color: theme.blue, action: UiAction::RamToggleSort },
            ActionButton { key: "[/]", label: "Filter", key_color: theme.blue, action: UiAction::RamStartFilter },
            ActionButton { key: "[Spc]", label: "Check", key_color: theme.green, action: UiAction::RamToggleCheck },
            ActionButton { key: "[R]", label: "ResAll", key_color: theme.teal, action: UiAction::RamResumeAll },
            ActionButton { key: "[Esc]", label: "Back", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        let g_lbl = if ctx.group_mode { "Flat" } else { "Group" };
        vec![
            ActionButton { key: "[Spc]", label: "Check", key_color: theme.green, action: UiAction::RamToggleCheck },
            ActionButton { key: "[a]", label: "All", key_color: theme.green, action: UiAction::RamSelectAllVisible },
            ActionButton { key: "[g]", label: g_lbl, key_color: theme.teal, action: UiAction::RamToggleGroup },
            ActionButton { key: "[↵]", label: "Inspect", key_color: theme.blue, action: UiAction::RamInspect },
            ActionButton { key: "[k]", label: "Close", key_color: theme.amber, action: UiAction::RamTerm },
            ActionButton { key: "[K]", label: "Force", key_color: theme.red, action: UiAction::RamKill },
            ActionButton { key: "[z]", label: "Freeze", key_color: theme.blue, action: UiAction::RamFreeze },
            ActionButton { key: "[r]", label: "Resume", key_color: theme.teal, action: UiAction::RamResume },
            ActionButton { key: "[R]", label: "ResAll", key_color: theme.teal, action: UiAction::RamResumeAll },
            ActionButton { key: "[s]", label: "Sort", key_color: theme.blue, action: UiAction::RamToggleSort },
            ActionButton { key: "[/]", label: "Filter", key_color: theme.blue, action: UiAction::RamStartFilter },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_rows = button_bar_rows(inner.width, &btns).min((inner.height / 2).max(2));
    let summary_h = if inner.width < 90 { 2 } else { 1 };
    let chips_h = filter_chips_rows(inner.width, snap, narrow, lang).min(if inner.height < 16 { 1 } else { 3 });
    let banner_h = if inner.height < 22 { 1 } else { 3 };
    let info_h = if inner.height >= 20 { 2 } else { 1 };
    let bar_h = bar_rows;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(summary_h),
            Constraint::Length(1),
            Constraint::Length(chips_h),
            Constraint::Length(banner_h),
            Constraint::Min(4),
            Constraint::Length(info_h),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    let po_color = if snap.ram.pageouts_per_sec >= 10.0 {
        theme.red
    } else if snap.ram.pageouts_per_sec >= 1.0 {
        theme.amber
    } else {
        theme.green
    };

    if inner.width < 90 {
        let s1 = Line::from(vec![
            Span::styled("Mem ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!(
                    "{}/{}",
                    format_gib_short(snap.ram.used_bytes),
                    format_gib_short(snap.ram.total_bytes)
                ),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(if zh { " · 虚存 " } else { " · Swp " }, Style::default().fg(theme.text_muted)),
            Span::styled(
                format_gib_short(snap.ram.swap_used_bytes),
                Style::default().fg(theme.red),
            ),
            Span::styled(if zh { " · 换页 " } else { " · PO " }, Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{:.0}/s", snap.ram.pageouts_per_sec),
                Style::default().fg(po_color),
            ),
        ]);
        let s2 = Line::from(vec![
            Span::styled(if zh { "■软件 " } else { "■A " }, Style::default().fg(theme.blue)),
            Span::styled(
                format!("{} ", format_gib_short(snap.ram.app_bytes)),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(if zh { "■系统 " } else { "■W " }, Style::default().fg(theme.amber)),
            Span::styled(
                format!("{} ", format_gib_short(snap.ram.wired_bytes)),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(if zh { "■压缩 " } else { "■C " }, Style::default().fg(theme.teal)),
            Span::styled(
                format!("{} ", format_gib_short(snap.ram.compressed_bytes)),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(if zh { "解" } else { "D:" }, Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{:.0}/s", snap.ram.decompressions_per_sec),
                Style::default().fg(theme.text_muted),
            ),
        ]);
        f.render_widget(Paragraph::new(vec![s1, s2]), chunks[0]);
    } else if zh {
        let summary = Line::from(vec![
            Span::styled("Mem ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!(
                    "{}/{}",
                    format_gib(snap.ram.used_bytes),
                    format_gib(snap.ram.total_bytes)
                ),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ■软件 ", Style::default().fg(theme.blue)),
            Span::styled(format_gib(snap.ram.app_bytes), Style::default().fg(theme.text_primary)),
            Span::styled(" ■系统 ", Style::default().fg(theme.amber)),
            Span::styled(format_gib(snap.ram.wired_bytes), Style::default().fg(theme.text_primary)),
            Span::styled(" ■压缩 ", Style::default().fg(theme.teal)),
            Span::styled(format_gib(snap.ram.compressed_bytes), Style::default().fg(theme.text_primary)),
            Span::styled(" │ Swp ", Style::default().fg(theme.text_muted)),
            Span::styled(format_gib(snap.ram.swap_used_bytes), Style::default().fg(theme.red)),
            Span::styled(" │ Tasks ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", snap.top_processes.len()), Style::default().fg(theme.text_primary)),
            Span::styled(" │ 换页 ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{:.0}/s", snap.ram.pageouts_per_sec), Style::default().fg(po_color)),
        ]);
        f.render_widget(Paragraph::new(summary), chunks[0]);
    } else {
        let summary = Line::from(vec![
            Span::styled("Mem ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!(
                    "{}/{}",
                    format_gib(snap.ram.used_bytes),
                    format_gib(snap.ram.total_bytes)
                ),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ■App ", Style::default().fg(theme.blue)),
            Span::styled(
                format_gib(snap.ram.app_bytes),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(" ■Wire ", Style::default().fg(theme.amber)),
            Span::styled(
                format_gib(snap.ram.wired_bytes),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(" ■Comp ", Style::default().fg(theme.teal)),
            Span::styled(
                format_gib(snap.ram.compressed_bytes),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(" │ Swp ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format_gib(snap.ram.swap_used_bytes),
                Style::default().fg(theme.red),
            ),
            Span::styled(" │ Tasks ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{}", snap.top_processes.len()),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(" │ PO ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{:.0}/s", snap.ram.pageouts_per_sec),
                Style::default().fg(po_color),
            ),
        ]);
        f.render_widget(Paragraph::new(summary), chunks[0]);
    }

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

    // Quick filter preset chips row (clickable + 1..7 / Tab)
    render_filter_chips(f, chunks[2], snap, ctx.preset, narrow, lang, theme, hits);

    // Status Banner
    let banner_rect = chunks[3];
    let compact_banner = banner_rect.height < 3;
    if ctx.filtering || !ctx.filter.is_empty() {
        let prompt = if zh {
            if narrow { "搜索: " } else { "搜索软件 / 用户 / PID / 端口: " }
        } else if narrow {
            "Filter: "
        } else {
            "Filter (/ name, user, pid, or port): "
        };
        let line = Line::from(vec![
            Span::styled(prompt, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                if ctx.filtering {
                    format!("{}▏", ctx.filter)
                } else {
                    ctx.filter.to_string()
                },
                Style::default().fg(theme.text_primary),
            ),
        ]);
        if compact_banner {
            f.render_widget(Paragraph::new(line), banner_rect);
        } else {
            let filter_box = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.blue))
                .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
            let filter_inner = filter_box.inner(banner_rect);
            f.render_widget(filter_box, banner_rect);
            f.render_widget(Paragraph::new(line), filter_inner);
        }
        hits.push(banner_rect, UiAction::RamStartFilter);
    } else if let Some(res) = ctx.banner {
        let (border_c, bg_c, title_c) = match res.kind {
            ToastKind::Success => (theme.green, Color::Rgb(20, 48, 32), theme.green),
            ToastKind::Warn => (theme.amber, Color::Rgb(52, 42, 18), theme.amber),
            ToastKind::Info => (theme.blue, Color::Rgb(22, 36, 56), theme.blue),
        };
        let line = Line::from(vec![
            Span::styled(
                &res.title,
                Style::default().fg(title_c).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(&res.detail, Style::default().fg(theme.text_primary)),
        ]);
        if compact_banner {
            f.render_widget(Paragraph::new(line).style(Style::default().bg(bg_c)), banner_rect);
        } else {
            let res_box = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(border_c))
                .style(Style::default().bg(bg_c))
                .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
            let res_inner = res_box.inner(banner_rect);
            f.render_widget(res_box, banner_rect);
            f.render_widget(Paragraph::new(line), res_inner);
        }
    } else {
        let mut root_bytes: u64 = 0;
        let mut root_procs: usize = 0;
        for p in &snap.top_processes {
            if p.user == "root" {
                root_bytes = root_bytes.saturating_add(p.phys_footprint);
                root_procs += 1;
            }
        }
        let info_line = if !ctx.checked_pids.is_empty() {
            if zh {
                if narrow {
                    Line::from(vec![
                        Span::styled(
                            format!("已选{}个 (~{}) ", ctx.checked_pids.len(), format_gib_short(checked_bytes)),
                            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled("· [k]关闭 [z]休眠", Style::default().fg(theme.text_primary)),
                    ])
                } else {
                    Line::from(vec![
                        Span::styled(
                            format!("已勾选 {} 个进程（约可释放 {}） ", ctx.checked_pids.len(), format_gib(checked_bytes)),
                            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled("· 点 [k] 安全关闭（有二次确认）或 [z] 暂时休眠", Style::default().fg(theme.text_primary)),
                    ])
                }
            } else if narrow {
                Line::from(vec![
                    Span::styled(
                        format!(
                            "{} sel (~{}) ",
                            ctx.checked_pids.len(),
                            format_gib_short(checked_bytes)
                        ),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("· [k]Close [z]Frz", Style::default().fg(theme.text_primary)),
                ])
            } else {
                Line::from(vec![
                    Span::styled(
                        format!(
                            "{} process(es) selected (~{}) ",
                            ctx.checked_pids.len(),
                            format_gib(checked_bytes)
                        ),
                        Style::default()
                            .fg(theme.blue)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        "· Click/press [k] Safe Close (asks confirm) or [z] Freeze",
                        Style::default().fg(theme.text_primary),
                    ),
                ])
            }
        } else if zh {
            if narrow {
                if root_procs > 0 {
                    Line::from(vec![
                        Span::styled(
                            format!("root {}({}程) ", format_gib_short(root_bytes), root_procs),
                            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled("· [Spc]选 [k]关 [↵]详", Style::default().fg(theme.text_muted)),
                    ])
                } else {
                    Line::from(vec![
                        Span::styled("提示 ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                        Span::styled("[Spc]勾选 [k]关闭 [↵]详情", Style::default().fg(theme.text_muted)),
                    ])
                }
            } else if root_procs > 0 {
                Line::from(vec![
                    Span::styled(
                        format!("root 占用 {}（{}个进程） ", format_gib(root_bytes), root_procs),
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        "· 按[/]搜root · [Space]勾选 [k]安全关闭 [z]休眠 · 带[系统]受保护",
                        Style::default().fg(theme.text_muted),
                    ),
                ])
            } else {
                Line::from(vec![
                    Span::styled("操作提示 ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "· ① 点[Space]勾选想关的软件 ② 按[k]安全关闭(会二次确认)或[z]休眠 · [↵]看用途 · 带[系统]受保护",
                        Style::default().fg(theme.text_muted),
                    ),
                ])
            }
        } else if narrow {
            if root_procs > 0 {
                Line::from(vec![
                    Span::styled(
                        format!("root {}({}p) ", format_gib_short(root_bytes), root_procs),
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("· [Spc]Sel [k]Close", Style::default().fg(theme.text_muted)),
                ])
            } else {
                Line::from(vec![
                    Span::styled(
                        if ctx.group_mode { "Group " } else { "Flat " },
                        Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("· [Spc]Sel [k]Close [↵]Info", Style::default().fg(theme.text_muted)),
                ])
            }
        } else if root_procs > 0 {
            Line::from(vec![
                Span::styled(
                    format!("root RAM {} ({} procs) ", format_gib(root_bytes), root_procs),
                    Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "· [/] filter root · [1-7/Tab] presets · [g] group · [k] Safe Close · [z] Freeze",
                    Style::default().fg(theme.text_muted),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled(
                    if ctx.group_mode {
                        "App Group Mode "
                    } else {
                        "Manual Control "
                    },
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "· [1-7/Tab] filter · [g] group · [Enter] what is this? · [k] Safe Close · [z] Freeze",
                    Style::default().fg(theme.text_muted),
                ),
            ])
        };
        if compact_banner {
            f.render_widget(Paragraph::new(info_line), banner_rect);
        } else {
            let info_box = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(if !ctx.checked_pids.is_empty() {
                    theme.blue
                } else {
                    theme.border
                }))
                .style(Style::default().bg(theme.card_bg))
                .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
            let info_inner = info_box.inner(banner_rect);
            f.render_widget(info_box, banner_rect);
            f.render_widget(Paragraph::new(info_line), info_inner);
        }
    }

    let table_area = chunks[4];
    let header_h: u16 = if narrow { 1 } else { 2 };
    let total_visible_rows = if ctx.group_mode {
        ctx.groups.len()
    } else {
        ctx.proc_indices.len()
    };

    if ctx.group_mode {
        render_ram_group_table(
            f,
            table_area,
            snap.ram.total_bytes,
            ctx.groups,
            ctx.checked_pids,
            ctx.sort_mode,
            ctx.sort_asc,
            table_state,
            narrow,
            medium,
            lang,
            theme,
            hits,
        );
    } else {
        render_ram_flat_table(
            f,
            table_area,
            snap,
            ctx.proc_indices,
            ctx.checked_pids,
            ctx.sort_mode,
            ctx.sort_asc,
            table_state,
            narrow,
            medium,
            lang,
            theme,
            hits,
        );
    }

    // Register clickable table rows & checkbox column using the post-render scroll offset
    let offset = table_state.offset();
    let row_h: u16 = if narrow { 2 } else { 1 };
    if table_area.height > header_h {
        let visible_rows = ((table_area.height - header_h) / row_h) as usize;
        let cb_w = if narrow { 5u16 } else { 7u16 }.min(table_area.width);
        for row_off in 0..visible_rows {
            let vis_idx = offset + row_off;
            if vis_idx >= total_visible_rows {
                break;
            }
            let y = table_area.y + header_h + (row_off as u16) * row_h;
            hits.push(
                Rect::new(table_area.x, y, table_area.width, row_h),
                UiAction::RamSelectRow(vis_idx, false),
            );
            hits.push(
                Rect::new(table_area.x, y, cb_w, row_h),
                UiAction::RamSelectRow(vis_idx, true),
            );
        }
    }

    // Bottom plain-language Inspector strip (identical info on desktop and mobile!)
    if medium {
        let max_exp = chunks[5].width.saturating_sub(if zh { 6 } else { 6 });
        let (explain_line, detail_line) = if ctx.group_mode {
            if let Some(g) = table_state.selected().and_then(|s| ctx.groups.get(s)) {
                let explain = explain_process(
                    &g.name,
                    &g.name,
                    g.is_protected,
                    g.is_ai,
                    g.is_vm,
                    g.is_orphan,
                    g.is_dev,
                    lang,
                );
                let ports = format_ports_compact(&g.ports);
                let extra_part = if ctx.sort_mode == SortMode::DiskIo || g.total_disk_io_bps >= 1024.0 {
                    format!(" · IO {}", format_rate_short(g.total_disk_io_bps))
                } else if ctx.sort_mode == SortMode::Growth && g.total_mem_delta_bytes.abs() >= 1024 * 1024 {
                    format!(" · Δ{}", format_signed_bytes_short(g.total_mem_delta_bytes))
                } else if !ports.is_empty() {
                    format!(" · {}", ports)
                } else {
                    String::new()
                };
                let l1 = Line::from(vec![
                    Span::styled(
                        if zh { "用途: " } else { "Info: " },
                        Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        truncate_to_width(explain, max_exp),
                        Style::default().fg(theme.text_primary),
                    ),
                ]);
                let l2 = Line::from(vec![
                    Span::styled("▶ ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if zh {
                            format!(
                                "{}个 · {} · {:.0}%",
                                g.pids.len(),
                                format_gib_short(g.total_footprint),
                                g.total_cpu_pct
                            )
                        } else {
                            format!(
                                "{}p · {} · {:.0}%",
                                g.pids.len(),
                                format_gib_short(g.total_footprint),
                                g.total_cpu_pct
                            )
                        },
                        Style::default().fg(theme.text_primary),
                    ),
                    Span::styled(extra_part, Style::default().fg(theme.teal)),
                    Span::styled(
                        if zh { " [↵详情]" } else { " [↵Info]" },
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    ),
                ]);
                (Some(l1), l2)
            } else {
                (
                    None,
                    Line::from(Span::styled(
                        if zh { "当前分类下没有软件" } else { "No matching groups" },
                        Style::default().fg(theme.text_muted),
                    )),
                )
            }
        } else if let Some(sel) = table_state
            .selected()
            .and_then(|s| ctx.proc_indices.get(s))
            .map(|&idx| &snap.top_processes[idx])
        {
            let explain = explain_process(
                &sel.name,
                &sel.app_group,
                sel.is_protected,
                sel.is_ai,
                sel.is_vm,
                sel.is_orphan,
                sel.is_dev,
                lang,
            );
            let ports = format_ports_compact(&sel.ports);
            let io_bps = sel.disk_read_bps + sel.disk_write_bps;
            let extra_part = if ctx.sort_mode == SortMode::DiskIo || io_bps >= 1024.0 {
                format!(" · IO {}", format_rate_short(io_bps))
            } else if ctx.sort_mode == SortMode::Growth && sel.mem_delta_bytes.abs() >= 1024 * 1024 {
                format!(" · Δ{}", format_signed_bytes_short(sel.mem_delta_bytes))
            } else if !ports.is_empty() {
                format!(" · {}", ports)
            } else {
                String::new()
            };
            let l1 = Line::from(vec![
                Span::styled(
                    if zh { "用途: " } else { "Info: " },
                    Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_to_width(explain, max_exp),
                    Style::default().fg(theme.text_primary),
                ),
            ]);
            let l2 = Line::from(vec![
                Span::styled("▶ ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!(
                        "PID {} · {} · {:.0}%",
                        sel.pid,
                        format_gib_short(sel.phys_footprint),
                        sel.cpu_pct
                    ),
                    Style::default().fg(theme.text_primary),
                ),
                Span::styled(extra_part, Style::default().fg(theme.teal)),
                Span::styled(
                    if zh { " [↵详情]" } else { " [↵Info]" },
                    Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                ),
            ]);
            (Some(l1), l2)
        } else {
            (
                None,
                Line::from(Span::styled(
                    if zh { "当前分类下没有进程" } else { "No matching processes" },
                    Style::default().fg(theme.text_muted),
                )),
            )
        };
        if chunks[5].height >= 2 {
            let mut out_lines = Vec::with_capacity(2);
            if let Some(el) = explain_line {
                out_lines.push(el);
            }
            out_lines.push(detail_line);
            f.render_widget(Paragraph::new(out_lines), chunks[5]);
        } else {
            f.render_widget(Paragraph::new(detail_line), chunks[5]);
        }
        hits.push(chunks[5], UiAction::RamInspect);
    } else {
        let (sel_desc, sel_explain) = if ctx.group_mode {
            match table_state.selected().and_then(|s| ctx.groups.get(s)) {
                Some(g) => {
                    let explain = explain_process(
                        &g.name,
                        &g.name,
                        g.is_protected,
                        g.is_ai,
                        g.is_vm,
                        g.is_orphan,
                        g.is_dev,
                        lang,
                    );
                    let io_s = if g.total_disk_io_bps >= 1024.0 {
                        format!(" · I/O {}/s", format_rate_short(g.total_disk_io_bps))
                    } else {
                        String::new()
                    };
                    let delta_s = if g.total_mem_delta_bytes.abs() >= 1024 * 1024 {
                        format!(" · Δ{}", format_signed_bytes_short(g.total_mem_delta_bytes))
                    } else {
                        String::new()
                    };
                    let desc = if zh {
                        format!(
                            "{}（{}个进程，{}{}）{}· 按 [Enter] 看明细与位置",
                            g.name,
                            g.pids.len(),
                            format_gib(g.total_footprint),
                            delta_s,
                            io_s
                        )
                    } else {
                        format!(
                            "{} ({} procs, RAM {}{}){} · [Enter] details & cwd",
                            g.name,
                            g.pids.len(),
                            format_gib(g.total_footprint),
                            delta_s,
                            io_s
                        )
                    };
                    (desc, explain)
                }
                None => (
                    if zh { "无匹配项".to_string() } else { "No match".to_string() },
                    "",
                ),
            }
        } else {
            match table_state
                .selected()
                .and_then(|s| ctx.proc_indices.get(s))
                .map(|&idx| &snap.top_processes[idx])
            {
                Some(p) => {
                    let explain = explain_process(
                        &p.name,
                        &p.app_group,
                        p.is_protected,
                        p.is_ai,
                        p.is_vm,
                        p.is_orphan,
                        p.is_dev,
                        lang,
                    );
                    let io_bps = p.disk_read_bps + p.disk_write_bps;
                    let io_s = if io_bps >= 1024.0 {
                        format!(" · I/O {}/s", format_rate_short(io_bps))
                    } else {
                        String::new()
                    };
                    let delta_s = if p.mem_delta_bytes.abs() >= 1024 * 1024 {
                        format!(" · Δ{}", format_signed_bytes_short(p.mem_delta_bytes))
                    } else {
                        String::new()
                    };
                    let desc = if zh {
                        format!(
                            "{}（PID {}，{}{}）{}· 按 [Enter] 看路径、线程与文件句柄",
                            p.name,
                            p.pid,
                            format_gib(p.phys_footprint),
                            delta_s,
                            io_s
                        )
                    } else {
                        format!(
                            "{} (PID {}, RAM {}{}){} · [Enter] threads, FDs & cmd",
                            p.name,
                            p.pid,
                            format_gib(p.phys_footprint),
                            delta_s,
                            io_s
                        )
                    };
                    (desc, explain)
                }
                None => (
                    if zh { "无匹配项".to_string() } else { "No match".to_string() },
                    "",
                ),
            }
        };
        let guide_lines = vec![
            Line::from(vec![
                Span::styled(
                    if zh { "这是什么: " } else { "What is it: " },
                    Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
                ),
                Span::styled(sel_explain, Style::default().fg(theme.text_primary)),
            ]),
            Line::from(vec![
                Span::styled(
                    if zh { "当前选中: " } else { "Selected:   " },
                    Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                ),
                Span::styled(sel_desc, Style::default().fg(theme.text_muted)),
            ]),
        ];
        f.render_widget(Paragraph::new(guide_lines), chunks[5]);
        hits.push(chunks[5], UiAction::RamInspect);
    }

    render_button_bar(f, chunks[6], &btns, theme.text_muted, hits);

    if let Some(target) = ctx.inspect {
        render_proc_inspector(f, area, snap, ctx.groups, target, lang, theme, hits);
    }
    if let Some(req) = ctx.confirm {
        render_confirm_dialog(f, area, req, lang, theme, hits);
    }
}

fn user_style(user: &str, theme: &Theme) -> Style {
    if user == "root" || user == "root+" {
        Style::default().fg(theme.amber)
    } else if user.starts_with('_') || user.starts_with("systemd") || user == "daemon" {
        Style::default().fg(theme.text_muted)
    } else {
        Style::default().fg(theme.teal)
    }
}

fn sort_hdr_cell(label: &str, active: bool, sort_asc: bool, theme: &Theme) -> Cell<'static> {
    if active {
        let arrow = if sort_asc { "▲" } else { "▼" };
        Cell::from(format!("{}{}", label, arrow)).style(
            Style::default()
                .fg(theme.blue)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Cell::from(label.to_string()).style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        )
    }
}

/// Register clickable column-header hitboxes aligned with ratatui's `Table` column layout.
fn register_table_header_hits(
    table_area: Rect,
    highlight_sym_w: u16,
    col_spacing: u16,
    constraints: &[Constraint],
    actions: &[Option<UiAction>],
    hits: &mut HitMap,
) {
    if table_area.height == 0 || table_area.width <= highlight_sym_w {
        return;
    }
    let hdr_rect = Rect::new(
        table_area.x + highlight_sym_w,
        table_area.y,
        table_area.width - highlight_sym_w,
        1,
    );
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(col_spacing)
        .constraints(constraints)
        .split(hdr_rect);
    for (col_rect, act) in cols.iter().zip(actions.iter()) {
        if let Some(a) = act {
            hits.push(*col_rect, *a);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_ram_flat_table(
    f: &mut Frame,
    table_area: Rect,
    snap: &SystemSnapshot,
    proc_indices: &[usize],
    checked_pids: &HashSet<i32>,
    sort_mode: SortMode,
    sort_asc: bool,
    table_state: &mut TableState,
    narrow: bool,
    medium: bool,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let total_ram = snap.ram.total_bytes.max(1) as f64;
    let metric_sort = match sort_mode {
        SortMode::DiskIo => SortMode::DiskIo,
        SortMode::Growth => SortMode::Growth,
        _ => SortMode::Cpu,
    };
    if narrow {
        let sub_hdr = match (zh, sort_mode) {
            (true, SortMode::DiskIo) => "进程·USER / PID·I/O·端口",
            (true, SortMode::Growth) => "进程·USER / PID·ΔRES·端口",
            (true, _) => "进程·USER / PID·CPU%·端口",
            (false, SortMode::DiskIo) => "Command·USER / PID·I/O",
            (false, SortMode::Growth) => "Command·USER / PID·ΔRES",
            (false, _) => "Command·USER / PID·CPU%",
        };
        let header = Row::new(vec![
            sort_hdr_cell(if zh { "选" } else { "Sel" }, false, sort_asc, theme),
            sort_hdr_cell(
                sub_hdr,
                matches!(sort_mode, SortMode::Command | SortMode::User | SortMode::PidOrTasks),
                sort_asc,
                theme,
            ),
            sort_hdr_cell(
                if zh { "RES/类" } else { "RES/%" },
                sort_mode == SortMode::Memory,
                sort_asc,
                theme,
            ),
        ]);
        let rows: Vec<Row> = proc_indices
            .iter()
            .map(|&idx| {
                let p = &snap.top_processes[idx];
                let checked = checked_pids.contains(&p.pid);
                let sel_cell = if p.is_protected {
                    Cell::from(" · ").style(Style::default().fg(theme.text_muted))
                } else if checked {
                    Cell::from("[✓]")
                        .style(Style::default().fg(theme.green).add_modifier(Modifier::BOLD))
                } else {
                    Cell::from("[ ]").style(Style::default().fg(theme.text_muted))
                };
                let (tag_str, tag_color) = format_proc_tags(
                    p.is_protected,
                    p.is_frozen,
                    p.is_ai,
                    p.is_vm,
                    p.is_orphan,
                    p.is_dev,
                    true,
                    lang,
                    theme,
                );
                let io_bps = p.disk_read_bps + p.disk_write_bps;
                let ports = format_ports_compact(&p.ports);
                let metric_span = match sort_mode {
                    SortMode::DiskIo => Span::styled(
                        format!(" · IO {}", format_rate_short(io_bps)),
                        Style::default().fg(if io_bps >= 5_000_000.0 {
                            theme.amber
                        } else if io_bps >= 1024.0 {
                            theme.teal
                        } else {
                            theme.text_muted
                        }),
                    ),
                    SortMode::Growth => Span::styled(
                        format!(" · Δ{}", format_signed_bytes_short(p.mem_delta_bytes)),
                        Style::default().fg(if p.mem_delta_bytes >= 50 * 1024 * 1024 {
                            theme.red
                        } else if p.mem_delta_bytes >= 5 * 1024 * 1024 {
                            theme.amber
                        } else if p.mem_delta_bytes <= -5 * 1024 * 1024 {
                            theme.green
                        } else {
                            theme.text_muted
                        }),
                    ),
                    _ => Span::styled(
                        format!(" · {:.1}%", p.cpu_pct),
                        Style::default().fg(theme.text_muted),
                    ),
                };
                let mut sub_spans = vec![
                    Span::styled(format!("PID {}", p.pid), Style::default().fg(theme.text_muted)),
                    metric_span,
                ];
                if !ports.is_empty() {
                    sub_spans.push(Span::styled(
                        format!(" · {}", ports),
                        Style::default().fg(theme.teal),
                    ));
                }
                let name_cell = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(p.name.as_str(), Style::default().fg(theme.text_primary)),
                        Span::styled(" · ", Style::default().fg(theme.text_muted)),
                        Span::styled(truncate_to_width(&p.user, 10), user_style(&p.user, theme)),
                    ]),
                    Line::from(sub_spans),
                ]));
                let mem_pct = (p.phys_footprint as f64 / total_ram) * 100.0;
                let right_line2 = if tag_str.is_empty() {
                    Line::from(Span::styled(
                        pad_right_aligned(&format!("{:.1}%", mem_pct), 7),
                        Style::default().fg(theme.text_muted),
                    ))
                } else {
                    Line::from(Span::styled(
                        pad_right_aligned(&tag_str, 7),
                        Style::default().fg(tag_color),
                    ))
                };
                let ram_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        pad_right_aligned(&format_gib_short(p.phys_footprint), 7),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    )),
                    right_line2,
                ]));
                Row::new(vec![sel_cell, name_cell, ram_cell]).height(2)
            })
            .collect();

        let constraints = [
            Constraint::Length(3),
            Constraint::Min(14),
            Constraint::Length(7),
        ];
        register_table_header_hits(
            table_area,
            1,
            1,
            &constraints,
            &[
                Some(UiAction::RamSelectAllVisible),
                Some(UiAction::RamSortBy(SortMode::Command)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
            ],
            hits,
        );
        let table = Table::new(rows, constraints)
        .header(header)
        .column_spacing(1)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶");
        f.render_stateful_widget(table, table_area, table_state);
    } else if medium {
        let metric_hdr = match (zh, sort_mode) {
            (true, SortMode::DiskIo) => "I/O",
            (true, SortMode::Growth) => "ΔRES",
            (true, _) => "CPU%",
            (false, SortMode::DiskIo) => "I/O",
            (false, SortMode::Growth) => "ΔRES",
            (false, _) => "CPU%",
        };
        let header = Row::new(vec![
            sort_hdr_cell(if zh { "选" } else { "Sel" }, false, sort_asc, theme),
            sort_hdr_cell("PID", sort_mode == SortMode::PidOrTasks, sort_asc, theme),
            sort_hdr_cell("USER", sort_mode == SortMode::User, sort_asc, theme),
            sort_hdr_cell("Command", sort_mode == SortMode::Command, sort_asc, theme),
            sort_hdr_cell("RES", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell("MEM%", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell(metric_hdr, sort_mode == metric_sort, sort_asc, theme),
        ])
        .bottom_margin(1);
        let rows: Vec<Row> = proc_indices
            .iter()
            .map(|&idx| {
                let p = &snap.top_processes[idx];
                let checked = checked_pids.contains(&p.pid);
                let sel_cell = if p.is_protected {
                    Cell::from(" · ").style(Style::default().fg(theme.text_muted))
                } else if checked {
                    Cell::from("[✓]")
                        .style(Style::default().fg(theme.green).add_modifier(Modifier::BOLD))
                } else {
                    Cell::from("[ ]").style(Style::default().fg(theme.text_muted))
                };
                let metric_cell = match sort_mode {
                    SortMode::DiskIo => {
                        let io_bps = p.disk_read_bps + p.disk_write_bps;
                        Cell::from(format!("{:>7}", format_rate_short(io_bps)))
                            .style(Style::default().fg(if io_bps >= 1024.0 { theme.teal } else { theme.text_muted }))
                    }
                    SortMode::Growth => {
                        let col = if p.mem_delta_bytes >= 50 * 1024 * 1024 {
                            theme.red
                        } else if p.mem_delta_bytes >= 5 * 1024 * 1024 {
                            theme.amber
                        } else if p.mem_delta_bytes <= -5 * 1024 * 1024 {
                            theme.green
                        } else {
                            theme.text_muted
                        };
                        Cell::from(format!("{:>7}", format_signed_bytes_short(p.mem_delta_bytes)))
                            .style(Style::default().fg(col))
                    }
                    _ => Cell::from(format!("{:>6.1}%", p.cpu_pct))
                        .style(Style::default().fg(theme.text_muted)),
                };
                let mem_pct = (p.phys_footprint as f64 / total_ram) * 100.0;
                Row::new(vec![
                    sel_cell,
                    Cell::from(format!("{:>6}", p.pid)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(truncate_to_width(&p.user, 9)).style(user_style(&p.user, theme)),
                    Cell::from(p.name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(format!("{:>7}", format_gib_short(p.phys_footprint)))
                        .style(Style::default().fg(theme.blue)),
                    Cell::from(format!("{:>5.1}%", mem_pct))
                        .style(Style::default().fg(if mem_pct >= 10.0 { theme.amber } else { theme.text_muted })),
                    metric_cell,
                ])
            })
            .collect();

        let constraints = [
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(9),
            Constraint::Min(12),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(7),
        ];
        register_table_header_hits(
            table_area,
            2,
            1,
            &constraints,
            &[
                Some(UiAction::RamSelectAllVisible),
                Some(UiAction::RamSortBy(SortMode::PidOrTasks)),
                Some(UiAction::RamSortBy(SortMode::User)),
                Some(UiAction::RamSortBy(SortMode::Command)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(metric_sort)),
            ],
            hits,
        );
        let table = Table::new(rows, constraints)
        .header(header)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, table_state);
    } else {
        let metric_hdr = match (zh, sort_mode) {
            (true, SortMode::DiskIo) => "I/O",
            (true, SortMode::Growth) => "ΔRES",
            (true, _) => "CPU%",
            (false, SortMode::DiskIo) => "I/O",
            (false, SortMode::Growth) => "ΔRES",
            (false, _) => "CPU%",
        };
        let header = Row::new(vec![
            sort_hdr_cell(if zh { "选" } else { "Sel" }, false, sort_asc, theme),
            sort_hdr_cell("PID", sort_mode == SortMode::PidOrTasks, sort_asc, theme),
            sort_hdr_cell("USER", sort_mode == SortMode::User, sort_asc, theme),
            sort_hdr_cell("Command", sort_mode == SortMode::Command, sort_asc, theme),
            sort_hdr_cell("PORTS", sort_mode == SortMode::Ports, sort_asc, theme),
            sort_hdr_cell("RES", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell("MEM%", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell(metric_hdr, sort_mode == metric_sort, sort_asc, theme),
            sort_hdr_cell(if zh { "标签" } else { "Tags" }, false, sort_asc, theme),
        ])
        .bottom_margin(1);

        let rows: Vec<Row> = proc_indices
            .iter()
            .map(|&idx| {
                let p = &snap.top_processes[idx];
                let checked = checked_pids.contains(&p.pid);
                let sel_cell = if p.is_protected {
                    Cell::from(" · ").style(Style::default().fg(theme.text_muted))
                } else if checked {
                    Cell::from("[✓]")
                        .style(Style::default().fg(theme.green).add_modifier(Modifier::BOLD))
                } else {
                    Cell::from("[ ]").style(Style::default().fg(theme.text_muted))
                };
                let port_str = format_ports_compact(&p.ports);
                let (tag_str, tag_color) = format_proc_tags(
                    p.is_protected,
                    p.is_frozen,
                    p.is_ai,
                    p.is_vm,
                    p.is_orphan,
                    p.is_dev,
                    false,
                    lang,
                    theme,
                );
                let metric_cell = match sort_mode {
                    SortMode::DiskIo => {
                        let io_bps = p.disk_read_bps + p.disk_write_bps;
                        let col = if io_bps >= 5_000_000.0 {
                            theme.amber
                        } else if io_bps >= 1024.0 {
                            theme.teal
                        } else {
                            theme.text_muted
                        };
                        Cell::from(format!("{:>8}", format_rate_short(io_bps)))
                            .style(Style::default().fg(col))
                    }
                    SortMode::Growth => {
                        let col = if p.mem_delta_bytes >= 50 * 1024 * 1024 {
                            theme.red
                        } else if p.mem_delta_bytes >= 5 * 1024 * 1024 {
                            theme.amber
                        } else if p.mem_delta_bytes <= -5 * 1024 * 1024 {
                            theme.green
                        } else {
                            theme.text_muted
                        };
                        Cell::from(format!("{:>8}", format_signed_bytes_short(p.mem_delta_bytes)))
                            .style(Style::default().fg(col))
                    }
                    _ => Cell::from(format!("{:>7.1}%", p.cpu_pct))
                        .style(Style::default().fg(theme.text_muted)),
                };
                let mem_pct = (p.phys_footprint as f64 / total_ram) * 100.0;
                Row::new(vec![
                    sel_cell,
                    Cell::from(format!("{:>6}", p.pid)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(truncate_to_width(&p.user, 10)).style(user_style(&p.user, theme)),
                    Cell::from(p.name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(port_str).style(Style::default().fg(theme.teal)),
                    Cell::from(format!("{:>8}", format_gib(p.phys_footprint)))
                        .style(Style::default().fg(theme.blue)),
                    Cell::from(format!("{:>5.1}%", mem_pct))
                        .style(Style::default().fg(if mem_pct >= 10.0 { theme.amber } else { theme.text_muted })),
                    metric_cell,
                    Cell::from(tag_str).style(Style::default().fg(tag_color)),
                ])
            })
            .collect();

        let constraints = [
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(10),
            Constraint::Min(14),
            Constraint::Length(12),
            Constraint::Length(8),
            Constraint::Length(6),
            Constraint::Length(8),
            Constraint::Length(12),
        ];
        register_table_header_hits(
            table_area,
            2,
            1,
            &constraints,
            &[
                Some(UiAction::RamSelectAllVisible),
                Some(UiAction::RamSortBy(SortMode::PidOrTasks)),
                Some(UiAction::RamSortBy(SortMode::User)),
                Some(UiAction::RamSortBy(SortMode::Command)),
                Some(UiAction::RamSortBy(SortMode::Ports)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(metric_sort)),
                None,
            ],
            hits,
        );
        let table = Table::new(rows, constraints)
        .header(header)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, table_state);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_ram_group_table(
    f: &mut Frame,
    table_area: Rect,
    total_ram_bytes: u64,
    groups: &[ProcessGroup],
    checked_pids: &HashSet<i32>,
    sort_mode: SortMode,
    sort_asc: bool,
    table_state: &mut TableState,
    narrow: bool,
    medium: bool,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let total_ram = total_ram_bytes.max(1) as f64;
    let metric_sort = match sort_mode {
        SortMode::DiskIo => SortMode::DiskIo,
        SortMode::Growth => SortMode::Growth,
        _ => SortMode::Cpu,
    };
    let group_sel_cell = |g: &ProcessGroup| -> Cell<'static> {
        if g.is_protected || g.killable_pids.is_empty() {
            Cell::from(" · ").style(Style::default().fg(theme.text_muted))
        } else {
            let chk_cnt = g
                .killable_pids
                .iter()
                .filter(|pid| checked_pids.contains(pid))
                .count();
            if chk_cnt == g.killable_pids.len() {
                Cell::from("[✓]")
                    .style(Style::default().fg(theme.green).add_modifier(Modifier::BOLD))
            } else if chk_cnt > 0 {
                Cell::from("[~]")
                    .style(Style::default().fg(theme.amber).add_modifier(Modifier::BOLD))
            } else {
                Cell::from("[ ]").style(Style::default().fg(theme.text_muted))
            }
        }
    };

    if narrow {
        let sub_hdr = match (zh, sort_mode) {
            (true, SortMode::DiskIo) => "软件·USER / 进程·I/O·端口",
            (true, SortMode::Growth) => "软件·USER / 进程·ΔRES·端口",
            (true, _) => "软件·USER / 进程·CPU%·端口",
            (false, SortMode::DiskIo) => "Command·USER / Tasks·I/O",
            (false, SortMode::Growth) => "Command·USER / Tasks·ΔRES",
            (false, _) => "Command·USER / Tasks·CPU%",
        };
        let header = Row::new(vec![
            sort_hdr_cell(if zh { "选" } else { "Sel" }, false, sort_asc, theme),
            sort_hdr_cell(
                sub_hdr,
                matches!(sort_mode, SortMode::Command | SortMode::User | SortMode::PidOrTasks),
                sort_asc,
                theme,
            ),
            sort_hdr_cell(
                if zh { "RES/类" } else { "RES/%" },
                sort_mode == SortMode::Memory,
                sort_asc,
                theme,
            ),
        ]);
        let rows: Vec<Row> = groups
            .iter()
            .map(|g| {
                let (tag_str, tag_color) = format_proc_tags(
                    g.is_protected,
                    g.is_frozen,
                    g.is_ai,
                    g.is_vm,
                    g.is_orphan,
                    g.is_dev,
                    true,
                    lang,
                    theme,
                );
                let ports = format_ports_compact(&g.ports);
                let metric_span = match sort_mode {
                    SortMode::DiskIo => Span::styled(
                        format!(" · IO {}", format_rate_short(g.total_disk_io_bps)),
                        Style::default().fg(if g.total_disk_io_bps >= 5_000_000.0 {
                            theme.amber
                        } else if g.total_disk_io_bps >= 1024.0 {
                            theme.teal
                        } else {
                            theme.text_muted
                        }),
                    ),
                    SortMode::Growth => Span::styled(
                        format!(" · Δ{}", format_signed_bytes_short(g.total_mem_delta_bytes)),
                        Style::default().fg(if g.total_mem_delta_bytes >= 50 * 1024 * 1024 {
                            theme.red
                        } else if g.total_mem_delta_bytes >= 5 * 1024 * 1024 {
                            theme.amber
                        } else if g.total_mem_delta_bytes <= -5 * 1024 * 1024 {
                            theme.green
                        } else {
                            theme.text_muted
                        }),
                    ),
                    _ => Span::styled(
                        format!(" · {:.1}%", g.total_cpu_pct),
                        Style::default().fg(theme.text_muted),
                    ),
                };
                let mut sub_spans = vec![
                    Span::styled(
                        if zh {
                            format!("{}进程", g.pids.len())
                        } else {
                            format!("{}p", g.pids.len())
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                    metric_span,
                ];
                if !ports.is_empty() {
                    sub_spans.push(Span::styled(
                        format!(" · {}", ports),
                        Style::default().fg(theme.teal),
                    ));
                }
                let name_cell = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(g.name.as_str(), Style::default().fg(theme.text_primary)),
                        Span::styled(" · ", Style::default().fg(theme.text_muted)),
                        Span::styled(truncate_to_width(&g.user, 10), user_style(&g.user, theme)),
                    ]),
                    Line::from(sub_spans),
                ]));
                let mem_pct = (g.total_footprint as f64 / total_ram) * 100.0;
                let right_line2 = if tag_str.is_empty() {
                    Line::from(Span::styled(
                        pad_right_aligned(&format!("{:.1}%", mem_pct), 7),
                        Style::default().fg(theme.text_muted),
                    ))
                } else {
                    Line::from(Span::styled(
                        pad_right_aligned(&tag_str, 7),
                        Style::default().fg(tag_color),
                    ))
                };
                let ram_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        pad_right_aligned(&format_gib_short(g.total_footprint), 7),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    )),
                    right_line2,
                ]));
                Row::new(vec![group_sel_cell(g), name_cell, ram_cell]).height(2)
            })
            .collect();

        let constraints = [
            Constraint::Length(3),
            Constraint::Min(14),
            Constraint::Length(7),
        ];
        register_table_header_hits(
            table_area,
            1,
            1,
            &constraints,
            &[
                Some(UiAction::RamSelectAllVisible),
                Some(UiAction::RamSortBy(SortMode::Command)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
            ],
            hits,
        );
        let table = Table::new(rows, constraints)
        .header(header)
        .column_spacing(1)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶");
        f.render_stateful_widget(table, table_area, table_state);
    } else if medium {
        let metric_hdr = match (zh, sort_mode) {
            (true, SortMode::DiskIo) => "I/O",
            (true, SortMode::Growth) => "ΔRES",
            (true, _) => "CPU%",
            (false, SortMode::DiskIo) => "I/O",
            (false, SortMode::Growth) => "ΔRES",
            (false, _) => "CPU%",
        };
        let header = Row::new(vec![
            sort_hdr_cell(if zh { "选" } else { "Sel" }, false, sort_asc, theme),
            sort_hdr_cell("Tasks", sort_mode == SortMode::PidOrTasks, sort_asc, theme),
            sort_hdr_cell("USER", sort_mode == SortMode::User, sort_asc, theme),
            sort_hdr_cell("Command", sort_mode == SortMode::Command, sort_asc, theme),
            sort_hdr_cell("RES", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell("MEM%", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell(metric_hdr, sort_mode == metric_sort, sort_asc, theme),
        ])
        .bottom_margin(1);
        let rows: Vec<Row> = groups
            .iter()
            .map(|g| {
                let metric_cell = match sort_mode {
                    SortMode::DiskIo => Cell::from(format!("{:>7}", format_rate_short(g.total_disk_io_bps)))
                        .style(Style::default().fg(if g.total_disk_io_bps >= 1024.0 { theme.teal } else { theme.text_muted })),
                    SortMode::Growth => {
                        let col = if g.total_mem_delta_bytes >= 50 * 1024 * 1024 {
                            theme.red
                        } else if g.total_mem_delta_bytes >= 5 * 1024 * 1024 {
                            theme.amber
                        } else if g.total_mem_delta_bytes <= -5 * 1024 * 1024 {
                            theme.green
                        } else {
                            theme.text_muted
                        };
                        Cell::from(format!("{:>7}", format_signed_bytes_short(g.total_mem_delta_bytes)))
                            .style(Style::default().fg(col))
                    }
                    _ => Cell::from(format!("{:>6.1}%", g.total_cpu_pct))
                        .style(Style::default().fg(theme.text_muted)),
                };
                let mem_pct = (g.total_footprint as f64 / total_ram) * 100.0;
                Row::new(vec![
                    group_sel_cell(g),
                    Cell::from(format!("{:>4}p", g.pids.len()))
                        .style(Style::default().fg(theme.teal)),
                    Cell::from(truncate_to_width(&g.user, 9)).style(user_style(&g.user, theme)),
                    Cell::from(g.name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(format!("{:>7}", format_gib_short(g.total_footprint)))
                        .style(Style::default().fg(theme.blue)),
                    Cell::from(format!("{:>5.1}%", mem_pct))
                        .style(Style::default().fg(if mem_pct >= 10.0 { theme.amber } else { theme.text_muted })),
                    metric_cell,
                ])
            })
            .collect();
        let constraints = [
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(9),
            Constraint::Min(12),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(7),
        ];
        register_table_header_hits(
            table_area,
            2,
            1,
            &constraints,
            &[
                Some(UiAction::RamSelectAllVisible),
                Some(UiAction::RamSortBy(SortMode::PidOrTasks)),
                Some(UiAction::RamSortBy(SortMode::User)),
                Some(UiAction::RamSortBy(SortMode::Command)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(metric_sort)),
            ],
            hits,
        );
        let table = Table::new(rows, constraints)
        .header(header)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, table_state);
    } else {
        let metric_hdr = match (zh, sort_mode) {
            (true, SortMode::DiskIo) => "I/O",
            (true, SortMode::Growth) => "ΔRES",
            (true, _) => "CPU%",
            (false, SortMode::DiskIo) => "I/O",
            (false, SortMode::Growth) => "ΔRES",
            (false, _) => "CPU%",
        };
        let header = Row::new(vec![
            sort_hdr_cell(if zh { "选" } else { "Sel" }, false, sort_asc, theme),
            sort_hdr_cell("Tasks", sort_mode == SortMode::PidOrTasks, sort_asc, theme),
            sort_hdr_cell("USER", sort_mode == SortMode::User, sort_asc, theme),
            sort_hdr_cell("Command", sort_mode == SortMode::Command, sort_asc, theme),
            sort_hdr_cell("PORTS", sort_mode == SortMode::Ports, sort_asc, theme),
            sort_hdr_cell("RES", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell("MEM%", sort_mode == SortMode::Memory, sort_asc, theme),
            sort_hdr_cell(metric_hdr, sort_mode == metric_sort, sort_asc, theme),
            sort_hdr_cell(if zh { "标签" } else { "Tags" }, false, sort_asc, theme),
        ])
        .bottom_margin(1);
        let rows: Vec<Row> = groups
            .iter()
            .map(|g| {
                let port_str = format_ports_compact(&g.ports);
                let (tag_str, tag_color) = format_proc_tags(
                    g.is_protected,
                    g.is_frozen,
                    g.is_ai,
                    g.is_vm,
                    g.is_orphan,
                    g.is_dev,
                    false,
                    lang,
                    theme,
                );
                let metric_cell = match sort_mode {
                    SortMode::DiskIo => {
                        let col = if g.total_disk_io_bps >= 5_000_000.0 {
                            theme.amber
                        } else if g.total_disk_io_bps >= 1024.0 {
                            theme.teal
                        } else {
                            theme.text_muted
                        };
                        Cell::from(format!("{:>8}", format_rate_short(g.total_disk_io_bps)))
                            .style(Style::default().fg(col))
                    }
                    SortMode::Growth => {
                        let col = if g.total_mem_delta_bytes >= 50 * 1024 * 1024 {
                            theme.red
                        } else if g.total_mem_delta_bytes >= 5 * 1024 * 1024 {
                            theme.amber
                        } else if g.total_mem_delta_bytes <= -5 * 1024 * 1024 {
                            theme.green
                        } else {
                            theme.text_muted
                        };
                        Cell::from(format!("{:>8}", format_signed_bytes_short(g.total_mem_delta_bytes)))
                            .style(Style::default().fg(col))
                    }
                    _ => Cell::from(format!("{:>7.1}%", g.total_cpu_pct))
                        .style(Style::default().fg(theme.text_muted)),
                };
                let mem_pct = (g.total_footprint as f64 / total_ram) * 100.0;
                Row::new(vec![
                    group_sel_cell(g),
                    Cell::from(format!("{:>4}p", g.pids.len()))
                        .style(Style::default().fg(theme.teal)),
                    Cell::from(truncate_to_width(&g.user, 10)).style(user_style(&g.user, theme)),
                    Cell::from(g.name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(port_str).style(Style::default().fg(theme.teal)),
                    Cell::from(format!("{:>8}", format_gib(g.total_footprint)))
                        .style(Style::default().fg(theme.blue)),
                    Cell::from(format!("{:>5.1}%", mem_pct))
                        .style(Style::default().fg(if mem_pct >= 10.0 { theme.amber } else { theme.text_muted })),
                    metric_cell,
                    Cell::from(tag_str).style(Style::default().fg(tag_color)),
                ])
            })
            .collect();
        let constraints = [
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(10),
            Constraint::Min(14),
            Constraint::Length(12),
            Constraint::Length(8),
            Constraint::Length(6),
            Constraint::Length(8),
            Constraint::Length(12),
        ];
        register_table_header_hits(
            table_area,
            2,
            1,
            &constraints,
            &[
                Some(UiAction::RamSelectAllVisible),
                Some(UiAction::RamSortBy(SortMode::PidOrTasks)),
                Some(UiAction::RamSortBy(SortMode::User)),
                Some(UiAction::RamSortBy(SortMode::Command)),
                Some(UiAction::RamSortBy(SortMode::Ports)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(SortMode::Memory)),
                Some(UiAction::RamSortBy(metric_sort)),
                None,
            ],
            hits,
        );
        let table = Table::new(rows, constraints)
        .header(header)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, table_state);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_proc_inspector(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    groups: &[ProcessGroup],
    target: &RamInspectTarget,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(82, 76, area);
    let narrow = popup.width < 60;
    let title = match target {
        RamInspectTarget::Process { pid, .. } => {
            if let Some(p) = snap.top_processes.iter().find(|p| p.pid == *pid) {
                if zh {
                    format!(" 软件详情 · {} (PID {}) ", p.name, p.pid)
                } else {
                    format!(" Inspect · {} (PID {}) ", p.name, p.pid)
                }
            } else {
                format!(" PID {} ", pid)
            }
        }
        RamInspectTarget::Group { group_name, .. } => {
            if zh {
                format!(" 软件详情 · {} ", group_name)
            } else {
                format!(" Group Inspect · {} ", group_name)
            }
        }
    };

    let inner = modal_frame(f, popup, title, theme, hits);
    let close_w = 6u16.min(popup.width);
    hits.push(
        Rect::new(
            popup.x + popup.width.saturating_sub(close_w),
            popup.y,
            close_w,
            1,
        ),
        UiAction::RamCloseInspect,
    );
    if inner.width == 0 || inner.height < 5 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[k]", label: "安全关闭", key_color: theme.amber, action: UiAction::RamTerm },
            ActionButton { key: "[K]", label: "强关", key_color: theme.red, action: UiAction::RamKill },
            ActionButton { key: "[z]", label: "休眠", key_color: theme.blue, action: UiAction::RamFreeze },
            ActionButton { key: "[r]", label: "恢复", key_color: theme.teal, action: UiAction::RamResume },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::RamCloseInspect },
        ]
    } else {
        [
            ActionButton { key: "[k]", label: "Close", key_color: theme.amber, action: UiAction::RamTerm },
            ActionButton { key: "[K]", label: "Force", key_color: theme.red, action: UiAction::RamKill },
            ActionButton { key: "[z]", label: "Freeze", key_color: theme.blue, action: UiAction::RamFreeze },
            ActionButton { key: "[r]", label: "Resume", key_color: theme.teal, action: UiAction::RamResume },
            ActionButton { key: "[Esc]", label: "Back", key_color: theme.blue, action: UiAction::RamCloseInspect },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(bar_h)])
        .split(inner);

    let micro_v = chunks[0].height <= 12;
    let compact_v = chunks[0].height < 18;
    match target {
        RamInspectTarget::Process { pid, info } => {
            let mut lines: Vec<Line> = Vec::new();
            if let Some(p) = snap.top_processes.iter().find(|p| p.pid == *pid) {
                let (tags, tag_c) = format_proc_tags(
                    p.is_protected,
                    p.is_frozen,
                    p.is_ai,
                    p.is_vm,
                    p.is_orphan,
                    p.is_dev,
                    false,
                    lang,
                    theme,
                );
                let explain = explain_process(
                    &p.name,
                    &p.app_group,
                    p.is_protected,
                    p.is_ai,
                    p.is_vm,
                    p.is_orphan,
                    p.is_dev,
                    lang,
                );
                let up_str = info
                    .uptime_secs
                    .map(format_uptime)
                    .unwrap_or_else(|| "-".to_string());
                lines.push(Line::from(vec![
                    Span::styled(
                        if zh { "这是什么: " } else { "What is it: " },
                        Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(explain, Style::default().fg(theme.text_primary)),
                ]));
                if !micro_v {
                    if !compact_v {
                        lines.push(Line::from(""));
                    }
                    lines.push(Line::from(vec![
                        Span::styled(if zh { "所属软件: " } else { "App: " }, Style::default().fg(theme.text_muted)),
                        Span::styled(
                            &p.app_group,
                            Style::default()
                                .fg(theme.text_primary)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::raw(" "),
                        Span::styled(tags, Style::default().fg(tag_c).add_modifier(Modifier::BOLD)),
                    ]));
                }
                let mem_pct = if snap.ram.total_bytes > 0 {
                    (p.phys_footprint as f64 / snap.ram.total_bytes as f64) * 100.0
                } else {
                    0.0
                };
                lines.push(Line::from(vec![
                    Span::styled("PID: ", Style::default().fg(theme.text_muted)),
                    Span::styled(format!("{}", p.pid), Style::default().fg(theme.text_primary)),
                    Span::styled(" · USER: ", Style::default().fg(theme.text_muted)),
                    Span::styled(&p.user, user_style(&p.user, theme)),
                    Span::styled(" · RES: ", Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{} ({:.1}%)", format_gib(p.phys_footprint), mem_pct),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" · CPU {:.1}% · {}", p.cpu_pct, up_str),
                        Style::default().fg(theme.teal),
                    ),
                ]));
                // Pro kernel diagnostics: Threads, Open FDs, Wired RAM, RAM Delta & Disk I/O
                if !micro_v {
                    let thr_s = info
                        .thread_count
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let fd_s = info
                        .open_fds
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let mut res_spans = vec![
                        Span::styled(
                            if zh { "线程: " } else { "Threads: " },
                            Style::default().fg(theme.text_muted),
                        ),
                        Span::styled(thr_s, Style::default().fg(theme.text_primary)),
                        Span::styled(
                            if zh { " · 句柄(FD): " } else { " · FDs: " },
                            Style::default().fg(theme.text_muted),
                        ),
                        Span::styled(fd_s, Style::default().fg(theme.text_primary)),
                    ];
                    if info.wired_bytes >= 1024 * 1024 {
                        res_spans.push(Span::styled(
                            if zh { " · 锁定: " } else { " · Wired: " },
                            Style::default().fg(theme.text_muted),
                        ));
                        res_spans.push(Span::styled(
                            format_gib_short(info.wired_bytes),
                            Style::default().fg(theme.amber),
                        ));
                    }
                    if p.mem_delta_bytes.abs() >= 1024 * 1024 {
                        res_spans.push(Span::styled(" · Δ: ", Style::default().fg(theme.text_muted)));
                        res_spans.push(Span::styled(
                            format_signed_bytes_short(p.mem_delta_bytes),
                            Style::default().fg(if p.mem_delta_bytes > 0 {
                                theme.amber
                            } else {
                                theme.green
                            }),
                        ));
                    }
                    lines.push(Line::from(res_spans));
                    lines.push(Line::from(vec![
                        Span::styled(
                            if zh { "磁盘累计: " } else { "Disk Total: " },
                            Style::default().fg(theme.text_muted),
                        ),
                        Span::styled(
                            format!(
                                "R {} / W {}",
                                format_gib_short(info.disk_read_bytes),
                                format_gib_short(info.disk_write_bytes)
                            ),
                            Style::default().fg(theme.blue),
                        ),
                        Span::styled(
                            format!(
                                "  ({} R:{} W:{})",
                                if zh { "实时" } else { "Live" },
                                format_rate_short(p.disk_read_bps),
                                format_rate_short(p.disk_write_bps)
                            ),
                            Style::default().fg(theme.text_muted),
                        ),
                    ]));
                }
                if !p.ports.is_empty() {
                    lines.push(Line::from(vec![
                        Span::styled(if zh { "端口: " } else { "Ports: " }, Style::default().fg(theme.text_muted)),
                        Span::styled(format_ports_compact(&p.ports), Style::default().fg(theme.teal)),
                    ]));
                }
                if !compact_v {
                    lines.push(Line::from(""));
                }
            }

            lines.push(Line::from(vec![
                Span::styled(
                    if zh { "目录 " } else { "CWD " },
                    Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    shorten_home_path(&info.cwd),
                    Style::default().fg(theme.text_primary),
                ),
            ]));
            if !micro_v {
                lines.push(Line::from(vec![
                    Span::styled(
                        if zh { "路径 " } else { "EXE " },
                        Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        shorten_home_path(&info.exe_path),
                        Style::default().fg(theme.text_muted),
                    ),
                ]));
                if !compact_v {
                    lines.push(Line::from(""));
                }
            }
            lines.push(Line::from(vec![
                Span::styled(
                    if zh { "命令 " } else { "CMD " },
                    Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    info.cmdline.as_str(),
                    Style::default().fg(theme.text_primary),
                ),
            ]));

            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), chunks[0]);
        }
        RamInspectTarget::Group {
            group_name,
            top_pid_info,
        } => {
            let mut lines: Vec<Line> = Vec::new();
            if let Some(g) = groups.iter().find(|g| g.name == *group_name) {
                let (tags, tag_c) = format_proc_tags(
                    g.is_protected,
                    g.is_frozen,
                    g.is_ai,
                    g.is_vm,
                    g.is_orphan,
                    g.is_dev,
                    false,
                    lang,
                    theme,
                );
                let explain = explain_process(
                    &g.name,
                    &g.name,
                    g.is_protected,
                    g.is_ai,
                    g.is_vm,
                    g.is_orphan,
                    g.is_dev,
                    lang,
                );
                lines.push(Line::from(vec![
                    Span::styled(
                        if zh { "这是什么: " } else { "What is it: " },
                        Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(explain, Style::default().fg(theme.text_primary)),
                ]));
                lines.push(Line::from(""));
                lines.push(Line::from(vec![
                    Span::styled(if zh { "总内存: " } else { "Total RAM: " }, Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format_gib(g.total_footprint),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" · CPU: ", Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{:.1}%", g.total_cpu_pct),
                        Style::default().fg(theme.text_primary),
                    ),
                    Span::styled(
                        if zh {
                            format!(" · 共{}个进程 ", g.pids.len())
                        } else {
                            format!(" · {}/{} killable ", g.killable_pids.len(), g.pids.len())
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                    Span::styled(tags, Style::default().fg(tag_c)),
                ]));
                if !g.ports.is_empty() {
                    lines.push(Line::from(vec![
                        Span::styled(if zh { "端口: " } else { "Ports: " }, Style::default().fg(theme.text_muted)),
                        Span::styled(
                            format_ports_compact(&g.ports),
                            Style::default().fg(theme.teal),
                        ),
                    ]));
                }
                if g.total_disk_io_bps >= 1024.0 || g.total_mem_delta_bytes.abs() >= 1024 * 1024 {
                    lines.push(Line::from(vec![
                        Span::styled(if zh { "实时I/O: " } else { "Live I/O: " }, Style::default().fg(theme.text_muted)),
                        Span::styled(
                            format!("{}/s", format_rate_short(g.total_disk_io_bps)),
                            Style::default().fg(theme.teal),
                        ),
                        Span::styled(if zh { " · 内存变化: " } else { " · RAM Δ: " }, Style::default().fg(theme.text_muted)),
                        Span::styled(
                            format_signed_bytes_short(g.total_mem_delta_bytes),
                            Style::default().fg(if g.total_mem_delta_bytes > 0 { theme.amber } else { theme.green }),
                        ),
                    ]));
                }
                if let Some(info) = top_pid_info {
                    if let (Some(thr), Some(fds)) = (info.thread_count, info.open_fds) {
                        lines.push(Line::from(vec![
                            Span::styled(if zh { "主进程资源: " } else { "Top Proc: " }, Style::default().fg(theme.text_muted)),
                            Span::styled(
                                if zh {
                                    format!("{} 线程 · {} 文件句柄 · 累计读写 {}/{}", thr, fds, format_gib_short(info.disk_read_bytes), format_gib_short(info.disk_write_bytes))
                                } else {
                                    format!("{} threads · {} FDs · Disk R/W {}/{}", thr, fds, format_gib_short(info.disk_read_bytes), format_gib_short(info.disk_write_bytes))
                                },
                                Style::default().fg(theme.text_primary),
                            ),
                        ]));
                    }
                    lines.push(Line::from(vec![
                        Span::styled(if zh { "工作目录: " } else { "Top CWD: " }, Style::default().fg(theme.amber)),
                        Span::styled(
                            shorten_home_path(&info.cwd),
                            Style::default().fg(theme.text_primary),
                        ),
                    ]));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    if zh { "包含的子进程（按内存从高到低）:" } else { "Member Processes (by RAM):" },
                    Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
                )));

                let mut members: Vec<&crate::state::ProcessEntry> = g
                    .member_indices
                    .iter()
                    .filter_map(|&idx| snap.top_processes.get(idx))
                    .collect();
                members.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));

                for m in members.into_iter().take(16) {
                    let ram_s = if narrow {
                        format!("{:>6}", format_gib_short(m.phys_footprint))
                    } else {
                        format!("{:>8}", format_gib(m.phys_footprint))
                    };
                    let max_name = if narrow { 16 } else { 32 };
                    let nm = truncate_to_width(&m.name, max_name);
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("{:>6} ", m.pid),
                            Style::default().fg(theme.text_muted),
                        ),
                        Span::styled(ram_s, Style::default().fg(theme.blue)),
                        Span::styled(
                            format!(" {:>4.0}% ", m.cpu_pct),
                            Style::default().fg(theme.text_muted),
                        ),
                        Span::styled(nm, Style::default().fg(theme.text_primary)),
                    ]));
                }
            } else {
                lines.push(Line::from(Span::styled(
                    if zh { "该软件已退出。" } else { "Group no longer active." },
                    Style::default().fg(theme.text_muted),
                )));
            }
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), chunks[0]);
        }
    }

    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}

/// Beginner-friendly safety confirmation dialog before closing or force-killing processes.
fn render_confirm_dialog(
    f: &mut Frame,
    area: Rect,
    req: &ConfirmSignalRequest,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let is_force = req.sig == libc::SIGKILL;
    let popup = if area.width < 68 {
        let h = 12u16.min(area.height);
        let y = area.y + area.height.saturating_sub(h) / 2;
        Rect::new(area.x, y, area.width, h)
    } else {
        centered_rect(64, 38, area)
    };

    let title = match (zh, is_force) {
        (true, true) => " ⚠ 确认强制结束？ ".to_string(),
        (true, false) => " 确认安全关闭？ ".to_string(),
        (false, true) => " ⚠ Confirm Force Quit? ".to_string(),
        (false, false) => " Confirm Safe Close? ".to_string(),
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    // Remap [×] to Cancel
    let close_w = 6u16.min(popup.width);
    hits.push(
        Rect::new(
            popup.x + popup.width.saturating_sub(close_w),
            popup.y,
            close_w,
            1,
        ),
        UiAction::ConfirmCancel,
    );
    if inner.width == 0 || inner.height < 4 {
        return;
    }

    let btns = if zh {
        [
            ActionButton {
                key: "[y/↵]",
                label: if is_force { "确认强关" } else { "确认关闭" },
                key_color: if is_force { theme.red } else { theme.green },
                action: UiAction::ConfirmOk,
            },
            ActionButton {
                key: "[n/Esc]",
                label: "取消",
                key_color: theme.blue,
                action: UiAction::ConfirmCancel,
            },
        ]
    } else {
        [
            ActionButton {
                key: "[y/↵]",
                label: if is_force { "Force Quit" } else { "Safe Close" },
                key_color: if is_force { theme.red } else { theme.green },
                action: UiAction::ConfirmOk,
            },
            ActionButton {
                key: "[n/Esc]",
                label: "Cancel",
                key_color: theme.blue,
                action: UiAction::ConfirmCancel,
            },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(bar_h)])
        .split(inner);

    let note = match (zh, is_force) {
        (true, true) => "强制结束会立即终止卡死程序，未保存的内容可能丢失，请确认！",
        (true, false) => "安全关闭就像按 Cmd+Q 正常退出软件；系统核心进程已自动跳过，不会影响 Mac 运行。",
        (false, true) => "Force Quit terminates immediately. Unsaved work in these apps may be lost!",
        (false, false) => "Safe Close asks apps to exit cleanly (like Cmd+Q). Protected system processes are skipped.",
    };

    let lines = vec![
        Line::from(vec![
            Span::styled(
                if zh { "目标软件: " } else { "Target:   " },
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(
                &req.target_summary,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                if zh { "预计释放: " } else { "Est. RAM: " },
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(
                format!("~{} ({} {})", format_gib(req.est_bytes), req.targets.len(), if zh { "个进程" } else { "proc(s)" }),
                Style::default()
                    .fg(theme.green)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            note,
            Style::default().fg(if is_force { theme.amber } else { theme.text_muted }),
        )),
    ];

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[0]);
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}

fn shorten_home_path(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if let Some(rest) = path.strip_prefix(&home) {
            return format!("~{}", rest);
        }
    }
    path.to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn render_disk_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    junk: &[DevJunkEntry],
    scanning: bool,
    table_state: &mut TableState,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(88, 84, area);
    let narrow = popup.width < 64;
    let title = if zh {
        if narrow {
            " 硬盘健康与缓存扫描 ".to_string()
        } else {
            " 硬盘 SMART 健康度与开发缓存扫描（只读安全查看） ".to_string()
        }
    } else if narrow {
        " Disk & Dev Cache ".to_string()
    } else {
        " Disk SMART Health & Developer Cache Scanner ".to_string()
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[r]", label: "重新扫描", key_color: theme.teal, action: UiAction::DiskRescan },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[r]", label: "Rescan", key_color: theme.teal, action: UiAction::DiskRescan },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let ssd_h = if narrow { 2 } else { 1 };
    let vol_count = snap.disk.volumes.len();
    let vol_h = if vol_count == 0 || inner.height < 14 {
        0
    } else if narrow {
        (vol_count.min(3) as u16) + 1
    } else {
        (vol_count.min(4) as u16) + 2
    };
    let msg_h = if narrow { 2 } else { 2 };
    let guide_h = if narrow {
        if inner.height >= 26 {
            4
        } else if inner.height >= 16 {
            1
        } else {
            0
        }
    } else if inner.height >= 20 {
        4
    } else {
        0
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(ssd_h),
            Constraint::Length(vol_h),
            Constraint::Length(msg_h),
            Constraint::Min(4),
            Constraint::Length(guide_h),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    let ssd_temp = snap
        .disk
        .ssd_temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let ssd_health = snap
        .disk
        .ssd_health_pct
        .map(|h| format!("{}%", h))
        .unwrap_or_else(|| "N/A".to_string());
    let ssd_tbw = snap
        .disk
        .ssd_tbw_tb
        .map(|w| format!("{:.2}TB", w))
        .unwrap_or_else(|| "N/A".to_string());
    let smart = snap.disk.smart_status.as_deref().unwrap_or("Verified");

    let temp_style = Style::default()
        .fg(snap
            .disk
            .ssd_temp_c
            .map(|t| theme.temp_color(t))
            .unwrap_or(theme.text_muted))
        .add_modifier(Modifier::BOLD);

    if narrow {
        let l1 = Line::from(vec![
            Span::styled(if zh { "SSD温度 " } else { "SSD " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_temp, temp_style),
            Span::styled(if zh { " · 健康 " } else { " · Hlth " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_health, Style::default().fg(theme.green)),
            Span::styled(" · ", Style::default().fg(theme.text_muted)),
            Span::styled(smart, Style::default().fg(theme.teal)),
        ]);
        let l2 = Line::from(vec![
            Span::styled(if zh { "累计写入(TBW): " } else { "Written (TBW): " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_tbw, Style::default().fg(theme.blue)),
        ]);
        f.render_widget(Paragraph::new(vec![l1, l2]), chunks[0]);
    } else {
        let ssd_line = Line::from(vec![
            Span::styled(if zh { "SSD 温度: " } else { "SSD Temp: " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_temp, temp_style),
            Span::styled(if zh { "  │  健康度: " } else { "  │  Health: " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_health, Style::default().fg(theme.green)),
            Span::styled(if zh { "  │  累计写入(TBW): " } else { "  │  Written (TBW): " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_tbw, Style::default().fg(theme.blue)),
            Span::styled("  │  SMART: ", Style::default().fg(theme.text_muted)),
            Span::styled(smart, Style::default().fg(theme.teal)),
        ]);
        f.render_widget(Paragraph::new(ssd_line), chunks[0]);
    }

    // Mounted Volumes table (internal APFS + external USB/Thunderbolt drives)
    if vol_h > 0 {
        let mut v_lines: Vec<Line> = Vec::with_capacity(vol_h as usize);
        v_lines.push(Line::from(Span::styled(
            if zh {
                format!("已挂载磁盘 ({})", snap.disk.volumes.len())
            } else {
                format!("Mounted Volumes ({})", snap.disk.volumes.len())
            },
            Style::default()
                .fg(theme.teal)
                .add_modifier(Modifier::BOLD),
        )));
        let max_v = if narrow { 3 } else { 4 };
        for v in snap.disk.volumes.iter().take(max_v) {
            let pct = if v.total_bytes > 0 {
                (v.used_bytes as f64 / v.total_bytes as f64) * 100.0
            } else {
                0.0
            };
            let pct_c = if pct >= 90.0 {
                theme.red
            } else if pct >= 80.0 {
                theme.amber
            } else {
                theme.green
            };
            let kind_tag = match (zh, v.is_internal) {
                (true, true) => "内置",
                (true, false) => "外接",
                (false, true) => "INT",
                (false, false) => "EXT",
            };
            let used_gb = v.used_bytes as f64 / 1_000_000_000.0;
            let tot_gb = v.total_bytes as f64 / 1_000_000_000.0;
            if narrow {
                v_lines.push(Line::from(vec![
                    Span::styled(
                        format!("[{}] ", kind_tag),
                        Style::default().fg(if v.is_internal { theme.text_muted } else { theme.amber }),
                    ),
                    Span::styled(
                        truncate_to_width(&v.name, 12),
                        Style::default().fg(theme.text_primary),
                    ),
                    Span::styled(
                        format!(" {:.0}/{:.0}G ", used_gb, tot_gb),
                        Style::default().fg(theme.blue),
                    ),
                    Span::styled(
                        format!("{:.0}% ", pct),
                        Style::default().fg(pct_c).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        v.fs_type.as_str(),
                        Style::default().fg(theme.text_muted),
                    ),
                ]));
            } else {
                v_lines.push(Line::from(vec![
                    Span::styled(
                        format!(" [{}] ", kind_tag),
                        Style::default().fg(if v.is_internal { theme.text_muted } else { theme.amber }),
                    ),
                    Span::styled(
                        format!("{:<20} ", truncate_to_width(&v.name, 20)),
                        Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{:>6.1} / {:<6.1} GB  ", used_gb, tot_gb),
                        Style::default().fg(theme.blue),
                    ),
                    Span::styled(
                        format!("{:>4.0}%", pct),
                        Style::default().fg(pct_c).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("  ({})", v.fs_type),
                        Style::default().fg(theme.text_muted),
                    ),
                ]));
            }
        }
        f.render_widget(Paragraph::new(v_lines), chunks[1]);
    }

    let total_junk: u64 = junk.iter().map(|j| j.size_bytes).sum();
    let header_msg = if scanning {
        if zh {
            "正在扫描常见大体积缓存目录（node_modules、target、.venv、DerivedData）...".to_string()
        } else if narrow {
            "Scanning dev caches (node_modules, target, ...)".to_string()
        } else {
            "Scanning common dev directories (node_modules, target, .venv, DerivedData)...".to_string()
        }
    } else if zh {
        format!(
            "共发现 {} 个大缓存文件夹，总计 {}（仅展示，不会自动删除；按 [r] 重新扫描）",
            junk.len(),
            format_gib_short(total_junk)
        )
    } else if narrow {
        format!(
            "{} cache folders · {} total ([r] rescan)",
            junk.len(),
            format_gib_short(total_junk)
        )
    } else {
        format!(
            "Found {} dev cache folders totaling {} (read-only view; click or press [r] to rescan)",
            junk.len(),
            format_gib(total_junk)
        )
    };
    f.render_widget(
        Paragraph::new(Span::styled(header_msg, Style::default().fg(theme.text_muted)))
            .wrap(Wrap { trim: true }),
        chunks[2],
    );

    let table_area = chunks[3];
    if narrow {
        let header = Row::new(if zh {
            vec!["大小", "缓存类型 / 路径"]
        } else {
            vec!["Size", "Type / Path"]
        })
        .style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        );
        let rows: Vec<Row> = junk
            .iter()
            .map(|j| {
                let short_p = shorten_home_path(&j.path);
                let size_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        format!("{:>7}", format_gib(j.size_bytes)),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(""),
                ]));
                let info_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        format!("[{}]", j.kind),
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        short_p,
                        Style::default().fg(theme.text_primary),
                    )),
                ]));
                Row::new(vec![size_cell, info_cell]).height(2)
            })
            .collect();
        let table = Table::new(
            rows,
            [Constraint::Length(8), Constraint::Min(14)],
        )
        .header(header)
        .column_spacing(1)
        .row_highlight_style(Style::default().bg(theme.row_sel_bg))
        .highlight_symbol("▶");
        f.render_stateful_widget(table, table_area, table_state);
    } else {
        let header = Row::new(if zh {
            vec!["大小", "缓存类型", "路径"]
        } else {
            vec!["Size", "Type", "Path"]
        })
        .style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        );
        let rows: Vec<Row> = junk
            .iter()
            .map(|j| {
                Row::new(vec![
                    Cell::from(format!("{:>9}", format_gib(j.size_bytes)))
                        .style(Style::default().fg(theme.blue)),
                    Cell::from(j.kind.as_str()).style(Style::default().fg(theme.amber)),
                    Cell::from(j.path.as_str()).style(Style::default().fg(theme.text_primary)),
                ])
            })
            .collect();

        let table = Table::new(
            rows,
            [
                Constraint::Length(10),
                Constraint::Length(18),
                Constraint::Min(24),
            ],
        )
        .header(header)
        .row_highlight_style(Style::default().bg(theme.row_sel_bg))
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, table_state);
    }

    let offset = table_state.offset();
    let row_h: u16 = if narrow { 2 } else { 1 };
    if table_area.height > 1 {
        let visible_rows = ((table_area.height - 1) / row_h) as usize;
        for row_off in 0..visible_rows {
            let idx = offset + row_off;
            if idx >= junk.len() {
                break;
            }
            hits.push(
                Rect::new(
                    table_area.x,
                    table_area.y + 1 + (row_off as u16) * row_h,
                    table_area.width,
                    row_h,
                ),
                UiAction::DiskSelectRow(idx),
            );
        }
    }

    if chunks[4].height >= 3 {
        let guide_block = Block::default()
            .title(Span::styled(
                if zh { " 参数说明 " } else { " Parameter Guide " },
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let guide_inner = guide_block.inner(chunks[4]);
        f.render_widget(guide_block, chunks[4]);

        let guide = if zh {
            vec![
                Line::from(vec![
                    Span::styled("SSD/SMART ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "闪存温度、剩余寿命%、累计写入 TBW"
                        } else {
                            "NAND 闪存温度、NVMe 剩余寿命百分比、累计写入量 TBW 与总线状态"
                        },
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("读写/容量 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "实时读写吞吐；APFS 及外接盘空间"
                        } else {
                            "实时块存储读写吞吐 (IOBlockStorageDriver)；上方列出所有内置及外接挂载卷"
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        } else {
            vec![
                Line::from(vec![
                    Span::styled("SSD/SMART ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "NAND temp, endurance %, TBW, bus status"
                        } else {
                            "NAND flash temperature, NVMe remaining endurance %, TBW (Terabytes Written), bus status"
                        },
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("R / W     ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "Live block R/W rate; APFS & ext volumes"
                        } else {
                            "Live block-storage read/write throughput (IOBlockStorageDriver); U/T = APFS Data volume"
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        };
        f.render_widget(Paragraph::new(guide).wrap(Wrap { trim: true }), guide_inner);
    } else if chunks[4].height == 1 {
        if let Some(sel) = table_state.selected().and_then(|s| junk.get(s)) {
            let detail = Line::from(vec![
                Span::styled(&sel.kind, Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(" · ", Style::default().fg(theme.text_muted)),
                Span::styled(shorten_home_path(&sel.path), Style::default().fg(theme.text_primary)),
            ]);
            f.render_widget(Paragraph::new(detail), chunks[4]);
        }
    }

    render_button_bar(f, chunks[5], &btns, theme.text_muted, hits);
}

#[allow(clippy::too_many_arguments)]
pub fn render_net_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    table_state: &mut TableState,
    lang: Lang,
    theme: &Theme,
    toast: Option<(&str, ToastKind)>,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(88, 86, area);
    let narrow = popup.width < 66;
    let title = if zh {
        if narrow {
            format!(" 网络与监听端口 ({}) ", snap.listening_ports.len())
        } else {
            format!(" 网卡流量与本机监听端口 ({}) ", snap.listening_ports.len())
        }
    } else if narrow {
        format!(" Net & Ports ({}) ", snap.listening_ports.len())
    } else {
        format!(
            " Network Interfaces & Listening TCP Ports ({}) ",
            snap.listening_ports.len()
        )
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[k]", label: if narrow { "关闭程序" } else { "关闭占端口程序" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else if narrow {
        [
            ActionButton { key: "[k]", label: "Term", key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[k]", label: "Term Owner", key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let if_h = if narrow {
        ((snap.net.interfaces.len() as u16) * 2 + 1).clamp(3, 7)
    } else {
        6
    };
    let guide_h = if narrow {
        if inner.height >= 22 {
            4
        } else {
            0
        }
    } else if inner.height >= 18 {
        4
    } else {
        0
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(if_h),
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(guide_h),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    if narrow {
        let if_header = Row::new(if zh {
            vec!["网卡 / 累计流量", "IPv4 / 状态"]
        } else {
            vec!["Interface / Total RX·TX", "IPv4 / State"]
        })
        .style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        );
        let if_rows: Vec<Row> = snap
            .net
            .interfaces
            .iter()
            .map(|i| {
                let left_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        i.name.as_str(),
                        Style::default()
                            .fg(theme.text_primary)
                            .add_modifier(Modifier::BOLD),
                    )),
                    Line::from(vec![
                        Span::styled("RX ", Style::default().fg(theme.text_muted)),
                        Span::styled(format_gib(i.rx_bytes), Style::default().fg(theme.teal)),
                        Span::styled(" · TX ", Style::default().fg(theme.text_muted)),
                        Span::styled(format_gib(i.tx_bytes), Style::default().fg(theme.blue)),
                    ]),
                ]));
                let right_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        i.ipv4.as_deref().unwrap_or("-"),
                        Style::default().fg(theme.blue),
                    )),
                    Line::from(Span::styled(
                        if i.is_up { "UP" } else { "DOWN" },
                        Style::default()
                            .fg(if i.is_up { theme.green } else { theme.text_muted })
                            .add_modifier(Modifier::BOLD),
                    )),
                ]));
                Row::new(vec![left_cell, right_cell]).height(2)
            })
            .collect();
        let if_table = Table::new(
            if_rows,
            [Constraint::Min(18), Constraint::Length(15)],
        )
        .column_spacing(1)
        .header(if_header);
        f.render_widget(if_table, chunks[0]);
    } else {
        let if_header = Row::new(if zh {
            vec!["网卡", "IPv4 地址", "累计接收 RX", "累计发送 TX", "状态"]
        } else {
            vec!["Interface", "IPv4", "Total RX", "Total TX", "State"]
        })
        .style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        );
        let if_rows: Vec<Row> = snap
            .net
            .interfaces
            .iter()
            .map(|i| {
                Row::new(vec![
                    Cell::from(i.name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(i.ipv4.as_deref().unwrap_or("-")).style(Style::default().fg(theme.blue)),
                    Cell::from(format_gib(i.rx_bytes)).style(Style::default().fg(theme.teal)),
                    Cell::from(format_gib(i.tx_bytes)).style(Style::default().fg(theme.blue)),
                    Cell::from(if i.is_up { "UP" } else { "DOWN" }).style(Style::default().fg(
                        if i.is_up { theme.green } else { theme.text_muted },
                    )),
                ])
            })
            .collect();

        let if_table = Table::new(
            if_rows,
            [
                Constraint::Length(12),
                Constraint::Length(17),
                Constraint::Length(12),
                Constraint::Length(12),
                Constraint::Length(6),
            ],
        )
        .header(if_header);
        f.render_widget(if_table, chunks[0]);
    }

    let sub_hdr = if let Some((msg, kind)) = toast {
        let color = match kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        Line::from(Span::styled(
            msg,
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ))
    } else if narrow {
        Line::from(Span::styled(
            if zh { "── 本机监听 TCP 端口 ──" } else { "── Listening TCP Ports ──" },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(Span::styled(
            if zh {
                "── 本机监听 TCP 端口（当前用户，原生 libproc · 点行选中）──"
            } else {
                "── Listening TCP Ports (current user, native libproc · click row to select) ──"
            },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
    };
    f.render_widget(Paragraph::new(sub_hdr), chunks[1]);

    let table_area = chunks[2];
    if narrow {
        let p_header = Row::new(if zh {
            vec!["端口", "程序 / 绑定地址·PID", "内存/类"]
        } else {
            vec!["Port", "Process / Bind·PID", "RAM/Tag"]
        })
        .style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        );
        let p_rows: Vec<Row> = snap
            .listening_ports
            .iter()
            .map(|lp| {
                let is_lan =
                    lp.bind_addr == "0.0.0.0" || lp.bind_addr == "::" || lp.bind_addr == "*";
                let tag = if lp.is_protected {
                    if zh { "[系统]" } else { "[SYS]" }
                } else if lp.is_dev {
                    if zh { "[开发]" } else { "[DEV]" }
                } else {
                    ""
                };
                let tag_color = if lp.is_protected {
                    theme.text_muted
                } else {
                    theme.amber
                };
                let port_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        format!(":{}", lp.port),
                        Style::default()
                            .fg(if is_lan { theme.amber } else { theme.teal })
                            .add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        if is_lan { "LAN" } else { "LOC" },
                        Style::default().fg(if is_lan { theme.amber } else { theme.text_muted }),
                    )),
                ]));
                let proc_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        lp.process_name.as_str(),
                        Style::default().fg(theme.text_primary),
                    )),
                    Line::from(vec![
                        Span::styled(
                            format!("{} · PID {}", lp.bind_addr, lp.pid),
                            Style::default().fg(theme.text_muted),
                        ),
                    ]),
                ]));
                let ram_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        pad_right_aligned(&format_gib_short(lp.phys_footprint), 7),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        pad_right_aligned(tag, 7),
                        Style::default().fg(tag_color),
                    )),
                ]));
                Row::new(vec![port_cell, proc_cell, ram_cell]).height(2)
            })
            .collect();
        let p_table = Table::new(
            p_rows,
            [
                Constraint::Length(6),
                Constraint::Min(14),
                Constraint::Length(7),
            ],
        )
        .header(p_header)
        .column_spacing(1)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶");
        f.render_stateful_widget(p_table, table_area, table_state);
    } else {
        let p_header = Row::new(if zh {
            vec!["端口", "绑定地址", "PID", "程序名", "内存", "标签"]
        } else {
            vec!["Port", "Bind Address", "PID", "Process", "RAM", "Tag"]
        })
        .style(
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::BOLD),
        );
        let p_rows: Vec<Row> = snap
            .listening_ports
            .iter()
            .map(|lp| {
                let tag = if lp.is_protected {
                    "[SYS]"
                } else if lp.is_dev {
                    "[DEV]"
                } else {
                    ""
                };
                let tag_color = if lp.is_protected {
                    theme.text_muted
                } else {
                    theme.amber
                };
                Row::new(vec![
                    Cell::from(format!(":{}", lp.port))
                        .style(Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Cell::from(lp.bind_addr.as_str()).style(Style::default().fg(theme.text_muted)),
                    Cell::from(format!("{:>6}", lp.pid)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(lp.process_name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(format!("{:>8}", format_gib(lp.phys_footprint)))
                        .style(Style::default().fg(theme.blue)),
                    Cell::from(tag).style(Style::default().fg(tag_color)),
                ])
            })
            .collect();

        let p_table = Table::new(
            p_rows,
            [
                Constraint::Length(8),
                Constraint::Length(18),
                Constraint::Length(7),
                Constraint::Min(16),
                Constraint::Length(9),
                Constraint::Length(7),
            ],
        )
        .header(p_header)
        .row_highlight_style(
            Style::default()
                .bg(theme.row_sel_bg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
        f.render_stateful_widget(p_table, table_area, table_state);
    }

    let offset = table_state.offset();
    let row_h: u16 = if narrow { 2 } else { 1 };
    if table_area.height > 1 {
        let visible_rows = ((table_area.height - 1) / row_h) as usize;
        for row_off in 0..visible_rows {
            let idx = offset + row_off;
            if idx >= snap.listening_ports.len() {
                break;
            }
            hits.push(
                Rect::new(
                    table_area.x,
                    table_area.y + 1 + (row_off as u16) * row_h,
                    table_area.width,
                    row_h,
                ),
                UiAction::NetSelectPort(idx),
            );
        }
    }

    if chunks[3].height >= 3 {
        let (sel_area, guide_area) = if narrow && chunks[3].height >= 5 {
            let sub = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(4)])
                .split(chunks[3]);
            (Some(sub[0]), sub[1])
        } else {
            (None, chunks[3])
        };

        if let Some(sa) = sel_area {
            if let Some(lp) = table_state.selected().and_then(|s| snap.listening_ports.get(s)) {
                let tag = if lp.is_protected {
                    if zh { " [系统]" } else { " [SYS]" }
                } else if lp.is_dev {
                    if zh { " [开发]" } else { " [DEV]" }
                } else {
                    ""
                };
                let is_lan = lp.bind_addr == "0.0.0.0" || lp.bind_addr == "::" || lp.bind_addr == "*";
                let detail = Line::from(vec![
                    Span::styled(if zh { "绑定 " } else { "Bind " }, Style::default().fg(theme.text_muted)),
                    Span::styled(
                        format!("{}:{}", lp.bind_addr, lp.port),
                        Style::default().fg(if is_lan { theme.amber } else { theme.teal }),
                    ),
                    Span::styled(
                        if is_lan {
                            if zh { " (局域网)" } else { " (LAN)" }
                        } else {
                            ""
                        },
                        Style::default().fg(theme.amber),
                    ),
                    Span::styled(tag, Style::default().fg(theme.amber)),
                ]);
                f.render_widget(Paragraph::new(detail), sa);
            }
        }

        let guide_block = Block::default()
            .title(Span::styled(
                if zh { " 参数说明 " } else { " Parameter Guide " },
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let guide_inner = guide_block.inner(guide_area);
        f.render_widget(guide_block, guide_area);

        let guide = if zh {
            vec![
                Line::from(vec![
                    Span::styled("收/发流量 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "开机以来总收发；↓/↑为当前网速"
                        } else {
                            "开机以来各网卡累计接收(RX)/发送(TX)；主页 ↓/↑ 为实时活跃网速"
                        },
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("绑定地址  ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "127.0.0.1仅本机；0.0.0.0/::局域网可见"
                        } else {
                            "127.0.0.1 / ::1 = 仅本机访问 · 0.0.0.0 / :: = 局域网其他设备可访问（琥珀色标出）"
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        } else {
            vec![
                Line::from(vec![
                    Span::styled("RX / TX   ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "Cumulative bytes since boot; ↓/↑ = live"
                        } else {
                            "Cumulative received / transmitted bytes since boot; ↓ / ↑ measures active en* rates"
                        },
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Bind Addr ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow {
                            "127.0.0.1=local · 0.0.0.0/::=LAN exposed"
                        } else {
                            "127.0.0.1 / ::1 = local loopback only · 0.0.0.0 / :: = reachable on LAN interfaces"
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        };
        f.render_widget(Paragraph::new(guide).wrap(Wrap { trim: true }), guide_inner);
    } else if chunks[3].height == 1 {
        if let Some(lp) = table_state.selected().and_then(|s| snap.listening_ports.get(s)) {
            let tag = if lp.is_protected {
                " [SYS]"
            } else if lp.is_dev {
                " [DEV]"
            } else {
                ""
            };
            let detail = Line::from(vec![
                Span::styled("Bind ", Style::default().fg(theme.text_muted)),
                Span::styled(
                    format!("{}:{}", lp.bind_addr, lp.port),
                    Style::default().fg(theme.teal),
                ),
                Span::styled(tag, Style::default().fg(theme.amber)),
            ]);
            f.render_widget(Paragraph::new(detail), chunks[3]);
        }
    }

    render_button_bar(f, chunks[4], &btns, theme.text_muted, hits);
}

/// Global [?] Beginner-Friendly Guide & Parameter Glossary (scrollable on mobile!)
pub fn render_help_modal(
    f: &mut Frame,
    area: Rect,
    scroll: u16,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(92, 88, area);
    let narrow = popup.width < 66;
    let title = if zh {
        if narrow {
            " 新手说明 (↑↓翻页) ".to_string()
        } else {
            " vitals 电脑管家 · 30秒上手指南与名词大白话 ".to_string()
        }
    } else if narrow {
        " vitals · Guide (↑↓ scroll) ".to_string()
    } else {
        " vitals · Complete Parameter Glossary & Shortcuts ".to_string()
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 4 {
        return;
    }

    let btns = if zh {
        if narrow {
            [
                ActionButton { key: "[f]", label: "清内存", key_color: theme.green, action: UiAction::OpenRam },
                ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
                ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
                ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
                ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
                ActionButton { key: "[l]", label: "EN", key_color: theme.amber, action: UiAction::ToggleLang },
                ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
            ]
        } else {
            [
                ActionButton { key: "[f]", label: "去清理内存", key_color: theme.green, action: UiAction::OpenRam },
                ActionButton { key: "[c]", label: "处理器", key_color: theme.blue, action: UiAction::OpenCpu },
                ActionButton { key: "[g]", label: "显卡", key_color: theme.teal, action: UiAction::OpenGpu },
                ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
                ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
                ActionButton { key: "[l]", label: "EN", key_color: theme.amber, action: UiAction::ToggleLang },
                ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
            ]
        }
    } else if narrow {
        [
            ActionButton { key: "[f]", label: "RAM", key_color: theme.green, action: UiAction::OpenRam },
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[l]", label: "中文", key_color: theme.amber, action: UiAction::ToggleLang },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.green, action: UiAction::OpenRam },
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[l]", label: "中文", key_color: theme.amber, action: UiAction::ToggleLang },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(bar_h)])
        .split(inner);

    let rows = if zh {
        vec![
            Line::from(Span::styled(
                "一、这个软件是干什么的？",
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "vitals 是你的 Mac 轻量化体检与内存清理工具：一眼看清电脑卡不卡、热不热、谁最吃内存，并安全关闭或暂停不用的软件。",
                Style::default().fg(theme.text_primary),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "二、电脑变卡时，最常用的 3 步清理：",
                Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  1. 点「RAM 内存」卡片（或按 f）：", Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("默认按软件合并，最占内存的排最前面", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  2. 选中想处理的软件：", Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("按 Enter 可看「这是什么」，点 [Space] 勾选", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  3. 安全释放内存：", Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("按 [k] 安全关闭（会二次确认），或按 [z] 暂时休眠（随时按 [R] 恢复）", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "三、安全保障（不会弄坏电脑！）",
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "  · 带 [系统] 标记的是 macOS/终端/SSH 核心进程，程序会自动拦截，防止误关导致黑屏或断网。",
                Style::default().fg(theme.text_primary),
            )),
            Line::from(Span::styled(
                "  · 点击「安全关闭」或「强制结束」前都会弹出确认框，告知预计释放多少内存。",
                Style::default().fg(theme.text_muted),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "四、常见名词大白话",
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  CPU 处理器   ", Style::default().fg(theme.text_primary)),
                Span::styled("电脑大脑繁忙度；温度 <65°C 凉爽，>82°C 偏热", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  GPU 显卡     ", Style::default().fg(theme.text_primary)),
                Span::styled("负责画面、视频剪辑和本地 AI 大模型推理", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  内存 充足/偏紧/告急 ", Style::default().fg(theme.text_primary)),
                Span::styled("告急或「借硬盘中」说明内存不够用，清掉大软件立刻流畅", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  后台残留     ", Style::default().fg(theme.text_primary)),
                Span::styled("关掉终端后遗留在后台偷吃内存的旧程序，通常可放心清理", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  AI / 虚机    ", Style::default().fg(theme.text_primary)),
                Span::styled("Ollama 等本地大模型或 Docker/虚拟机，不用时关闭最省内存", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  4 维排序     ", Style::default().fg(theme.text_primary)),
                Span::styled("清理页按 [s] 切换：内存占用 → CPU% → 磁盘I/O → 内存增长(ΔRAM)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  终端命令     ", Style::default().fg(theme.text_primary)),
                Span::styled("终端支持 vitals info / doctor / record / config", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  中英切换     ", Style::default().fg(theme.text_primary)),
                Span::styled("随时按 [l] 在「通俗中文」和「极客英文」之间切换（自动保存配置）", Style::default().fg(theme.text_muted)),
            ]),
        ]
    } else {
        vec![
            Line::from(Span::styled(
                "CPU & System",
                Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  User / Sys / Idle  ", Style::default().fg(theme.text_primary)),
                Span::styled("App code % / XNU kernel syscall % / unused CPU % (host_processor_info)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  P / E & Thermal    ", Style::default().fg(theme.text_primary)),
                Span::styled("Performance vs Efficiency cores & kernel thermal state (Nominal/Fair/Serious/Critical)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Load Avg & Uptime  ", Style::default().fg(theme.text_primary)),
                Span::styled("1m/5m/15m runnable task queue average & time since last macOS boot", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                "GPU (Apple Silicon Metal / IOAccelerator)",
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  Device / Ren / Til ", Style::default().fg(theme.text_primary)),
                Span::styled("Overall busy % / Fragment & Metal Compute (AI) % / Geometry TBDR Tiler %", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  GPU Mem & mGPU     ", Style::default().fg(theme.text_primary)),
                Span::styled("In-Use / Alloc unified memory pool; mGPU = homogeneous SIMD core clusters", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  PB / Split / Rec   ", Style::default().fg(theme.text_primary)),
                Span::styled("Tiler Parameter Buffer; SplitScene>0 = PB overflow; Recovery>0 = GPU reset", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                "RAM & Process Governance",
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  App / Wire / Comp  ", Style::default().fg(theme.text_primary)),
                Span::styled("Private app pages / non-swappable kernel RAM / compressed cold pages", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Pressure & PO/s    ", Style::default().fg(theme.text_primary)),
                Span::styled("Kernel memory pressure (Normal/Warn/Critical); PageOut/s = active swapping", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  4-Way Sort & Insp  ", Style::default().fg(theme.text_primary)),
                Span::styled("[s] cycles RAM/CPU/Disk I/O/ΔRAM; [Enter] shows threads, FDs, Disk I/O, cwd & cmd", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Footprint & Tags   ", Style::default().fg(theme.text_primary)),
                Span::styled("True physical footprint (ri_phys_footprint); [SYS] protected, [DEV], [AI], [VM], [ORPHAN], [FROZEN]", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                "Disk, Fan, Battery, Network & Pro CLI",
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  Disk & Volumes     ", Style::default().fg(theme.text_primary)),
                Span::styled("APFS & external mounted volumes, live R/W throughput, NAND SSD temp, Health & TBW", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Fan & Power (W)    ", Style::default().fg(theme.text_primary)),
                Span::styled("AppleSMC live RPM (No fan on fanless Macs); system wattage & battery health", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Net & Ports        ", Style::default().fg(theme.text_primary)),
                Span::styled("Active en* ↓/↑ rate, local IPv4, native libproc TCP LISTEN sockets (amber = LAN)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Pro CLI            ", Style::default().fg(theme.text_primary)),
                Span::styled("CLI supports `vitals info`, `doctor`, `record`, `config`, `completions`", Style::default().fg(theme.text_muted)),
            ]),
        ]
    };

    f.render_widget(
        Paragraph::new(rows)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        chunks[0],
    );
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}


/// OS & System Overview modal (`[o]`): displays full OS, kernel, architecture, host, hardware,
/// session environment, boot time, and timezone consistently on both desktop and mobile screens.
pub fn render_system_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    scroll: u16,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(86, 84, area);
    let narrow = popup.width < 64;
    let title = if zh {
        if narrow {
            format!(" 系统信息 · {} ", snap.os.hostname)
        } else {
            format!(" 操作系统与硬件基础信息 · {} ", snap.os.hostname)
        }
    } else if narrow {
        format!(" OS Info · {} ", snap.os.hostname)
    } else {
        format!(" OS & System Overview · {} ", snap.os.hostname)
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 5 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 2).max(1));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(bar_h)])
        .split(inner);

    let os = &snap.os;
    let kv = |label_zh: &'static str, label_en: &'static str, val: String, val_color: Color| -> Line<'static> {
        let lbl = if zh { label_zh } else { label_en };
        Line::from(vec![
            Span::styled(
                format!("  {:<10}", lbl),
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(val, Style::default().fg(val_color)),
        ])
    };

    let gpu_line = match snap.gpu.core_count {
        Some(c) => format!("{} ({} Core)", snap.gpu.chip_name, c),
        None => snap.gpu.chip_name.clone(),
    };
    let ram_line = format!(
        "{} / {} ({})",
        format_gib(snap.ram.used_bytes),
        format_gib(snap.ram.total_bytes),
        snap.ram.pressure.as_str()
    );
    let disk_line = format!(
        "{} ({:.1} / {:.1} GB)",
        snap.disk.volume_name,
        snap.disk.used_bytes as f64 / 1_000_000_000.0,
        snap.disk.total_bytes as f64 / 1_000_000_000.0
    );
    let net_line = format!("{} ({})", snap.net.local_ip, snap.net.primary_iface);
    let boot_line = format!(
        "{} ({} {})",
        os.boot_time_str,
        if zh { "已运行" } else { "Up" },
        format_uptime(snap.cpu.uptime_secs)
    );

    let rows = vec![
        Line::from(Span::styled(
            if zh { "一、操作系统与内核" } else { "1. Operating System & Kernel" },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        )),
        kv("系统版本", "OS", format!("{} ({})", os.os_name, os.os_build), theme.text_primary),
        kv("内核版本", "Kernel", os.kernel_version.clone(), theme.teal),
        kv("系统架构", "Arch", os.arch.clone(), theme.text_primary),
        kv("设备机型", "Model", os.model.clone(), theme.text_primary),
        kv("主机名称", "Host", os.hostname.clone(), theme.blue),
        Line::from(""),
        Line::from(Span::styled(
            if zh { "二、核心硬件摘要" } else { "2. Hardware Summary" },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        )),
        kv("处理器", "CPU", os.cpu_summary.clone(), theme.text_primary),
        kv("图形卡", "GPU", gpu_line, theme.text_primary),
        kv("物理内存", "RAM", ram_line, theme.blue),
        kv("主磁盘", "Disk", disk_line, theme.text_primary),
        kv("网络地址", "Network", net_line, theme.teal),
        Line::from(""),
        Line::from(Span::styled(
            if zh { "三、会话环境与时间" } else { "3. Session & Time" },
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
        )),
        kv("当前用户", "User", os.username.clone(), theme.text_primary),
        kv("默认Shell", "Shell", os.shell.clone(), theme.text_muted),
        kv("终端环境", "Terminal", os.terminal.clone(), theme.text_muted),
        kv("开机时间", "Booted", boot_line, theme.text_primary),
        kv("系统时区", "Timezone", os.timezone.clone(), theme.text_muted),
        Line::from(""),
        Line::from(Span::styled(
            if zh { "四、参数说明" } else { "4. OS Parameter Guide" },
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            if zh {
                "  · 内核 (Kernel)：操作系统最底层核心（macOS 为 XNU/Darwin，Linux 服务器为 Linux 内核）。"
            } else {
                "  · Kernel: Core OS layer managing CPU, VM & drivers (Darwin/XNU on macOS, Linux kernel on servers)."
            },
            Style::default().fg(theme.text_muted),
        )),
        Line::from(Span::styled(
            if zh {
                "  · 架构 (Arch)：CPU 指令集架构（Apple Silicon / ARM64 服务器为 arm64/aarch64，传统 PC/云服务器为 x86_64）。"
            } else {
                "  · Arch: CPU ISA (arm64/aarch64 on Apple Silicon & ARM servers; x86_64 on Intel/AMD servers)."
            },
            Style::default().fg(theme.text_muted),
        )),
        Line::from(Span::styled(
            if zh {
                "  · 快捷命令：终端直接运行 `vitals info` 或 `vitals info --json` 可秒出本页信息。"
            } else {
                "  · CLI tip: Run `vitals info` or `vitals info --json` for instant OS & host telemetry."
            },
            Style::default().fg(theme.text_muted),
        )),
    ];

    f.render_widget(
        Paragraph::new(rows)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        chunks[0],
    );
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}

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
    let therm_line = Line::from(vec![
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
    ]);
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
            let left_s = if zh {
                format!("风扇 {}  {:.0} RPM{}", fan.index + 1, fan.rpm, tg)
            } else {
                format!("Fan {}  {:.0} RPM{}", fan.index + 1, fan.rpm, tg)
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
    let curve_line = Line::from(Span::styled(
        if zh {
            "智能温控曲线: <48°C→25% · 48~80°C 线性加速 · ≥80°C→100% 满速 · ≥92°C 硬件强制满速保护"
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

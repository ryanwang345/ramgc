//! Mounted volumes, SSD thermal telemetry, and developer build-cache cleaner modal.

use super::{modal_frame, modal_rect, shorten_home_path};
use crate::state::{format_gib, format_gib_short, DevJunkEntry, SystemSnapshot};
use crate::ui::actions::{
    button_bar_rows, render_button_bar, truncate_to_width, ActionButton, HitMap, UiAction,
};
use crate::ui::i18n::Lang;
use crate::ui::theme::Theme;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Padding, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::Frame;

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

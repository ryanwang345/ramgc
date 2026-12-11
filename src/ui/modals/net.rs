//! Network interfaces, throughput, and listening TCP port audit modal.

use super::ram::pad_right_aligned;
use super::{modal_frame, modal_rect};
use crate::state::{format_gib, format_gib_short, SystemSnapshot};
use crate::ui::actions::{button_bar_rows, render_button_bar, ActionButton, HitMap, UiAction};
use crate::ui::cards::ToastKind;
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

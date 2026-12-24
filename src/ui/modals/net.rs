//! Network modal with 2 clickable tabs:
//! - Wi-Fi Status & Connected LAN Devices (SSID, PHY/Wi-Fi gen, signal/SNR bar, TX rate, ARP peers)
//! - Network Interfaces & Listening TCP Ports (throughput, bind addresses, owner termination)

use super::ram::pad_right_aligned;
use super::{modal_frame, modal_rect};
use crate::state::{format_gib, format_gib_short, LanDevice, SystemSnapshot, WifiStatus};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton, HitMap,
    NetModalTab, UiAction,
};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Padding, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::Frame;

pub struct NetModalContext<'a> {
    pub tab: NetModalTab,
    pub wifi: Option<&'a WifiStatus>,
    pub devices: &'a [LanDevice],
    pub scanning: bool,
    pub lang: Lang,
    pub toast: Option<(&'a str, ToastKind)>,
}

fn chip_fg(bg: Color) -> Color {
    match bg {
        Color::Reset => Color::Rgb(14, 16, 22),
        other => other,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_net_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    port_table_state: &mut TableState,
    dev_table_state: &mut TableState,
    ctx: &NetModalContext<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = ctx.lang.is_zh();
    let popup = modal_rect(90, 88, area);
    let narrow = popup.width < 66;
    let title = match (ctx.tab, zh, narrow) {
        (NetModalTab::WifiDevices, true, true) => {
            format!(" Wi-Fi 与设备 ({}) ", ctx.devices.len())
        }
        (NetModalTab::WifiDevices, true, false) => {
            format!(" Wi-Fi 连接状态与局域网已连设备 ({}) ", ctx.devices.len())
        }
        (NetModalTab::WifiDevices, false, true) => {
            format!(" Wi-Fi & LAN ({}) ", ctx.devices.len())
        }
        (NetModalTab::WifiDevices, false, false) => {
            format!(" Wi-Fi Status & Connected LAN Devices ({}) ", ctx.devices.len())
        }
        (NetModalTab::Ports, true, true) => {
            format!(" 网络与监听端口 ({}) ", snap.listening_ports.len())
        }
        (NetModalTab::Ports, true, false) => {
            format!(" 网卡流量与本机监听端口 ({}) ", snap.listening_ports.len())
        }
        (NetModalTab::Ports, false, true) => {
            format!(" Net & Ports ({}) ", snap.listening_ports.len())
        }
        (NetModalTab::Ports, false, false) => {
            format!(
                " Network Interfaces & Listening TCP Ports ({}) ",
                snap.listening_ports.len()
            )
        }
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let btns: Vec<ActionButton<'_>> = match (ctx.tab, zh, narrow) {
        (NetModalTab::WifiDevices, true, _) => vec![
            ActionButton { key: "[Tab]", label: "看端口", key_color: theme.blue, action: UiAction::NetSetTab(NetModalTab::Ports) },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::WifiDevices, false, _) => vec![
            ActionButton { key: "[Tab]", label: "Ports", key_color: theme.blue, action: UiAction::NetSetTab(NetModalTab::Ports) },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Ports, true, n) => vec![
            ActionButton { key: "[Tab]", label: "Wi-Fi", key_color: theme.teal, action: UiAction::NetSetTab(NetModalTab::WifiDevices) },
            ActionButton { key: "[k]", label: if n { "关闭程序" } else { "关闭占端口程序" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Ports, false, n) => vec![
            ActionButton { key: "[Tab]", label: "Wi-Fi", key_color: theme.teal, action: UiAction::NetSetTab(NetModalTab::WifiDevices) },
            ActionButton { key: "[k]", label: if n { "Term" } else { "Term Owner" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));

    // Top tab switcher row
    let body_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    render_net_tab_bar(f, body_chunks[0], snap, ctx, narrow, zh, theme, hits);

    match ctx.tab {
        NetModalTab::WifiDevices => {
            render_wifi_and_devices_tab(f, body_chunks[1], snap, dev_table_state, ctx, narrow, zh, theme, hits);
        }
        NetModalTab::Ports => {
            render_ports_tab(f, body_chunks[1], snap, port_table_state, ctx, narrow, zh, theme, hits);
        }
    }

    render_button_bar(f, body_chunks[2], &btns, theme.text_muted, hits);
}

#[allow(clippy::too_many_arguments)]
fn render_net_tab_bar(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let t1_lbl = match (zh, narrow) {
        (true, true) => format!("1 Wi-Fi({})", ctx.devices.len()),
        (true, false) => format!(" 1·Wi-Fi 与设备({}) ", ctx.devices.len()),
        (false, true) => format!("1 Wi-Fi({})", ctx.devices.len()),
        (false, false) => format!(" 1·Wi-Fi & Devices({}) ", ctx.devices.len()),
    };
    let t2_lbl = match (zh, narrow) {
        (true, true) => format!("2 端口({})", snap.listening_ports.len()),
        (true, false) => format!(" 2·网卡与端口({}) ", snap.listening_ports.len()),
        (false, true) => format!("2 Ports({})", snap.listening_ports.len()),
        (false, false) => format!(" 2·Interfaces & Ports({}) ", snap.listening_ports.len()),
    };

    let w1 = display_width(&t1_lbl);
    let w2 = display_width(&t2_lbl);
    let s1 = if ctx.tab == NetModalTab::WifiDevices {
        Style::default()
            .fg(chip_fg(theme.app_bg))
            .bg(theme.blue)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.text_primary).bg(theme.card_bg)
    };
    let s2 = if ctx.tab == NetModalTab::Ports {
        Style::default()
            .fg(chip_fg(theme.app_bg))
            .bg(theme.blue)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.text_primary).bg(theme.card_bg)
    };
    hits.push(Rect::new(area.x, area.y, w1, 1), UiAction::NetSetTab(NetModalTab::WifiDevices));
    hits.push(
        Rect::new(area.x.saturating_add(w1 + 1), area.y, w2, 1),
        UiAction::NetSetTab(NetModalTab::Ports),
    );
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(t1_lbl, s1),
            Span::raw(" "),
            Span::styled(t2_lbl, s2),
        ])),
        area,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_wifi_and_devices_tab(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    dev_state: &mut TableState,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let needs_two_ip_lines = narrow || area.width < 104;
    let wifi_card_h = if area.height < 15 {
        4
    } else if needs_two_ip_lines {
        7
    } else {
        6
    };
    let guide_h = if area.height >= 20 { 4 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(wifi_card_h),
            Constraint::Min(5),
            Constraint::Length(guide_h),
        ])
        .split(area);

    // 1. Wi-Fi Status Card (spacious rounded layout, adapts cleanly from mobile to ultrawide)
    let w_block = Block::default()
        .title(Span::styled(
            if zh { " Wi-Fi 无线连接状态 " } else { " Wi-Fi Connection Status " },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let w_inner = w_block.inner(chunks[0]);
    f.render_widget(w_block, chunks[0]);

    if let Some(wifi) = ctx.wifi {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(1),
            ])
            .split(w_inner);

        let conn_dot = if wifi.connected { "● " } else { "○ " };
        let conn_c = if wifi.connected { theme.green } else { theme.red };
        let ssid_txt = wifi
            .ssid
            .as_deref()
            .unwrap_or(if wifi.connected {
                if ctx.scanning {
                    if zh { "已连接（读取 SSID 中…）" } else { "Connected (reading SSID…)" }
                } else if zh {
                    "已连接"
                } else {
                    "Connected"
                }
            } else if zh {
                "未连接"
            } else {
                "Disconnected"
            });
        let gen_s = wifi.wifi_gen_label().unwrap_or_default();
        let rate_s = wifi
            .tx_rate_mbps
            .map(|r| format!("{} Mbps", r))
            .unwrap_or_default();

        // Row 1: Status dot + SSID + Wi-Fi gen (left) | TX Rate Mbps (right)
        if rows[0].height >= 1 {
            let mut l1 = vec![
                Span::styled(conn_dot, Style::default().fg(conn_c).add_modifier(Modifier::BOLD)),
                Span::styled(
                    truncate_to_width(ssid_txt, if narrow { 22 } else { 36 }),
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
            ];
            if !gen_s.is_empty() && !narrow {
                l1.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                l1.push(Span::styled(gen_s, Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)));
            }
            if !rate_s.is_empty() && rows[0].width > 16 {
                let rw = display_width(&rate_s);
                let split = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(10), Constraint::Length(rw)])
                    .split(rows[0]);
                f.render_widget(Paragraph::new(Line::from(l1)), split[0]);
                f.render_widget(
                    Paragraph::new(Span::styled(
                        rate_s,
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    split[1],
                );
            } else {
                f.render_widget(Paragraph::new(Line::from(l1)), rows[0]);
            }
        }

        // Row 2: Vivid Signal bar + dBm quality + SNR + MCS
        let sig_ratio = wifi.signal_ratio().unwrap_or(0.0);
        let sig_color = match wifi.signal_dbm {
            Some(s) if s >= -55 => theme.green,
            Some(s) if s >= -70 => theme.teal,
            Some(s) if s >= -80 => theme.amber,
            Some(_) => theme.red,
            None => theme.text_muted,
        };
        let sig_label = match (wifi.signal_dbm, zh) {
            (Some(s), true) if s >= -55 => format!("{} dBm 极佳", s),
            (Some(s), true) if s >= -70 => format!("{} dBm 良好", s),
            (Some(s), true) if s >= -80 => format!("{} dBm 一般", s),
            (Some(s), true) => format!("{} dBm 较弱", s),
            (Some(s), false) if s >= -55 => format!("{} dBm Excellent", s),
            (Some(s), false) if s >= -70 => format!("{} dBm Good", s),
            (Some(s), false) if s >= -80 => format!("{} dBm Fair", s),
            (Some(s), false) => format!("{} dBm Weak", s),
            (None, true) if ctx.scanning => "读取射频详情中…".to_string(),
            (None, false) if ctx.scanning => "Loading radio info…".to_string(),
            (None, _) => "N/A".to_string(),
        };
        if rows[1].height >= 1 && rows[1].width >= 20 {
            let bar_w = if narrow { 8u16 } else if w_inner.width < 76 { 12u16 } else { 18u16 };
            let r2_parts = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Length(if zh { 5 } else { 4 }),
                    Constraint::Length(bar_w),
                    Constraint::Min(8),
                ])
                .split(rows[1]);
            f.render_widget(
                Paragraph::new(Span::styled(
                    if zh { "信号 " } else { "Sig " },
                    Style::default().fg(theme.text_muted),
                )),
                r2_parts[0],
            );
            f.render_widget(
                SegmentedBar {
                    segments: &[(sig_ratio, sig_color)],
                    track: theme.track,
                },
                r2_parts[1],
            );
            let mut rest_spans = vec![Span::styled(
                format!("  {}", sig_label),
                Style::default().fg(sig_color).add_modifier(Modifier::BOLD),
            )];
            if let Some(snr) = wifi.snr_db() {
                rest_spans.push(Span::styled(
                    format!("  │  SNR {} dB", snr),
                    Style::default().fg(theme.text_primary),
                ));
            }
            if let Some(noise) = wifi.noise_dbm {
                if !narrow && w_inner.width >= 82 {
                    rest_spans.push(Span::styled(
                        if zh {
                            format!(" (底噪 {} dBm)", noise)
                        } else {
                            format!(" (noise {} dBm)", noise)
                        },
                        Style::default().fg(theme.text_muted),
                    ));
                }
            }
            if !narrow && w_inner.width >= 68 {
                if let Some(mcs) = wifi.mcs_index {
                    rest_spans.push(Span::styled(
                        format!("  │  MCS {}", mcs),
                        Style::default().fg(theme.teal),
                    ));
                }
            }
            f.render_widget(Paragraph::new(Line::from(rest_spans)), r2_parts[2]);
        }

        // Row 3: Channel / Band / Security / Interface
        let ch_s = wifi.channel.as_deref().unwrap_or("-");
        let sec_s = wifi.security.as_deref().unwrap_or("-");
        if rows[2].height >= 1 {
            let mut r3 = vec![
                Span::styled(if zh { "信道 " } else { "Ch   " }, Style::default().fg(theme.text_muted)),
                Span::styled(ch_s, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled(if narrow { " · " } else { "  │  " }, Style::default().fg(theme.text_muted)),
                Span::styled(if zh { "加密 " } else { "Sec " }, Style::default().fg(theme.text_muted)),
                Span::styled(sec_s, Style::default().fg(theme.text_primary)),
            ];
            if !narrow {
                r3.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                r3.push(Span::styled(if zh { "网卡 " } else { "Iface " }, Style::default().fg(theme.text_muted)));
                r3.push(Span::styled(wifi.interface.as_str(), Style::default().fg(theme.teal)));
            }
            f.render_widget(Paragraph::new(Line::from(r3)), rows[2]);
        }

        // Row 4: Local IP / Gateway / Subnet / DNS (full, zero awkward truncation!)
        if rows[3].height >= 1 {
            let gw_s = wifi.gateway_ip.as_deref().unwrap_or("-");
            let dns_s = if wifi.dns_servers.is_empty() {
                "-".to_string()
            } else {
                wifi.dns_servers.join(", ")
            };
            let mask_s = wifi.subnet_mask.as_deref().unwrap_or("-");
            let ip_lines = if narrow {
                vec![
                    Line::from(vec![
                        Span::styled(if zh { "本机 " } else { "IP " }, Style::default().fg(theme.text_muted)),
                        Span::styled(snap.net.local_ip.as_str(), Style::default().fg(theme.blue)),
                        Span::styled(if zh { " · 网关 " } else { " · GW " }, Style::default().fg(theme.text_muted)),
                        Span::styled(gw_s, Style::default().fg(theme.teal)),
                    ]),
                    Line::from(vec![
                        Span::styled("DNS ", Style::default().fg(theme.text_muted)),
                        Span::styled(dns_s, Style::default().fg(theme.text_primary)),
                    ]),
                ]
            } else if needs_two_ip_lines {
                vec![
                    Line::from(vec![
                        Span::styled(if zh { "本机 " } else { "IP   " }, Style::default().fg(theme.text_muted)),
                        Span::styled(snap.net.local_ip.as_str(), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                        Span::styled(if zh { "网关 " } else { "GW " }, Style::default().fg(theme.text_muted)),
                        Span::styled(gw_s, Style::default().fg(theme.teal)),
                        Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                        Span::styled(if zh { "子网 " } else { "Mask " }, Style::default().fg(theme.text_muted)),
                        Span::styled(mask_s, Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("DNS  ", Style::default().fg(theme.text_muted)),
                        Span::styled(dns_s, Style::default().fg(theme.text_primary)),
                    ]),
                ]
            } else {
                vec![Line::from(vec![
                    Span::styled(if zh { "本机 " } else { "IP   " }, Style::default().fg(theme.text_muted)),
                    Span::styled(snap.net.local_ip.as_str(), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if zh { "网关 " } else { "GW " }, Style::default().fg(theme.text_muted)),
                    Span::styled(gw_s, Style::default().fg(theme.teal)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if zh { "子网 " } else { "Mask " }, Style::default().fg(theme.text_muted)),
                    Span::styled(mask_s, Style::default().fg(theme.text_primary)),
                    Span::styled("  │  DNS ", Style::default().fg(theme.text_muted)),
                    Span::styled(dns_s, Style::default().fg(theme.text_primary)),
                ])]
            };
            f.render_widget(Paragraph::new(ip_lines).wrap(Wrap { trim: true }), rows[3]);
        }
    } else {
        let msg = if ctx.scanning {
            if zh { "正在获取 Wi-Fi 状态与局域网设备…" } else { "Scanning Wi-Fi status & LAN devices…" }
        } else if zh {
            "未检测到 Wi-Fi 连接信息（按 [r] 重试）"
        } else {
            "No Wi-Fi info detected (press [r] to retry)"
        };
        f.render_widget(
            Paragraph::new(Span::styled(msg, Style::default().fg(theme.text_muted))),
            w_inner,
        );
    }

    // 2. Connected Devices Card (matching rounded card frame!)
    let priv_cnt = ctx.devices.iter().filter(|d| d.is_private_mac).count();
    let gw_cnt = ctx.devices.iter().filter(|d| d.is_gateway).count();
    let dev_title = if let Some((msg, _)) = ctx.toast {
        format!(" {} ", truncate_to_width(msg, chunks[1].width.saturating_sub(6)))
    } else if ctx.scanning && ctx.devices.is_empty() {
        if zh {
            " 局域网 / Wi-Fi 活跃设备（扫描中…） ".to_string()
        } else {
            " Active LAN / Wi-Fi Devices (scanning…) ".to_string()
        }
    } else if zh {
        if narrow {
            format!(" 局域网设备 ({} 台) ", ctx.devices.len())
        } else {
            format!(
                " 局域网 / Wi-Fi 活跃设备（共 {} 台 · {} 网关 · {} 隐私地址） ",
                ctx.devices.len(),
                gw_cnt,
                priv_cnt
            )
        }
    } else if narrow {
        format!(" LAN Devices ({}) ", ctx.devices.len())
    } else {
        format!(
            " Active LAN / Wi-Fi Devices ({} total · {} router · {} private MAC) ",
            ctx.devices.len(),
            gw_cnt,
            priv_cnt
        )
    };
    let dev_block = Block::default()
        .title(Span::styled(
            dev_title,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let table_area = dev_block.inner(chunks[1]);
    f.render_widget(dev_block, chunks[1]);

    if ctx.devices.is_empty() {
        let gw_hint = ctx
            .wifi
            .and_then(|w| w.gateway_ip.as_deref())
            .unwrap_or("192.168.1.1");
        let empty_lines = if ctx.scanning {
            vec![Line::from(Span::styled(
                if zh { "正在读取系统 ARP 活跃设备…" } else { "Reading OS ARP table…" },
                Style::default().fg(theme.text_muted),
            ))]
        } else if cfg!(target_os = "macos") {
            if zh {
                vec![
                    Line::from(Span::styled(
                        "未获取到局域网设备列表（系统隐私限制）",
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        "macOS 27 起限制未签名/自签二进制直接读取内核 ARP 邻居缓存表（sysctl 与 arp -an 均返回空）。",
                        Style::default().fg(theme.text_muted),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("在系统「终端」直接运行 ", Style::default().fg(theme.text_primary)),
                        Span::styled("arp -an", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled(" 查看近期与本机通信的设备", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("或打开路由器管理页 ", Style::default().fg(theme.text_primary)),
                        Span::styled(format!("http://{}", gw_hint), Style::default().fg(theme.blue)),
                        Span::styled(" 查看全部 Wi-Fi 已连设备", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(Span::styled(
                        "（本工具不绕过系统隐私限制；在已授权环境或 Linux 下会自动读取并展示）",
                        Style::default().fg(theme.text_muted),
                    )),
                ]
            } else {
                vec![
                    Line::from(Span::styled(
                        "No LAN devices visible (macOS privacy restriction)",
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        "macOS 27 restricts unsigned/adhoc binaries from reading the kernel ARP neighbor cache (both sysctl and arp -an return empty).",
                        Style::default().fg(theme.text_muted),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("Run ", Style::default().fg(theme.text_primary)),
                        Span::styled("arp -an", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled(" directly in Terminal to list active LAN peers", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("Or open your router admin page ", Style::default().fg(theme.text_primary)),
                        Span::styled(format!("http://{}", gw_hint), Style::default().fg(theme.blue)),
                        Span::styled(" for the full Wi-Fi client list", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(Span::styled(
                        "(vitals does not bypass OS privacy boundaries; permitted environments and Linux populate this automatically)",
                        Style::default().fg(theme.text_muted),
                    )),
                ]
            }
        } else {
            vec![Line::from(Span::styled(
                if zh {
                    "暂无 ARP 活跃记录 · 可先访问局域网设备后按 [r] 刷新"
                } else {
                    "No active ARP entries yet · press [r] to refresh"
                },
                Style::default().fg(theme.text_muted),
            ))]
        };
        f.render_widget(Paragraph::new(empty_lines).wrap(Wrap { trim: true }), table_area);
    } else if narrow {
        let header = Row::new(if zh {
            vec!["IP / 角色", "MAC / 网卡"]
        } else {
            vec!["IP / Role", "MAC / Iface"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = ctx
            .devices
            .iter()
            .map(|d| {
                let (role, rc) = device_role(d, zh, theme);
                let c1 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(d.ip.as_str(), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(role, Style::default().fg(rc))),
                ]));
                let c2 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(d.mac.as_str(), Style::default().fg(theme.blue))),
                    Line::from(Span::styled(d.interface.as_str(), Style::default().fg(theme.text_muted))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Min(15), Constraint::Length(18)])
            .header(header)
            .row_highlight_style(Style::default().bg(theme.row_sel_bg))
            .highlight_symbol("▶");
        f.render_stateful_widget(table, table_area, dev_state);
    } else {
        let header = Row::new(if zh {
            vec!["IP 地址", "MAC 地址", "网卡", "类型", "说明"]
        } else {
            vec!["IP Address", "MAC Address", "Iface", "Role", "Notes"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = ctx
            .devices
            .iter()
            .map(|d| {
                let (role, rc) = device_role(d, zh, theme);
                let note = if d.is_gateway {
                    if zh { "默认网关 / Wi-Fi 路由器" } else { "Default gateway / Wi-Fi router" }
                } else if d.is_self {
                    if zh { "当前 Mac 本机" } else { "This Mac" }
                } else if d.is_private_mac {
                    if zh { "私有随机 MAC（iPhone/iPad/Mac/Android）" } else { "Private Wi-Fi MAC (phone/tablet/laptop)" }
                } else if zh {
                    "硬件 OUI 地址（局域网设备）"
                } else {
                    "Hardware OUI address (LAN device)"
                };
                Row::new(vec![
                    Cell::from(d.ip.as_str()).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                    Cell::from(d.mac.as_str()).style(Style::default().fg(theme.blue)),
                    Cell::from(d.interface.as_str()).style(Style::default().fg(theme.text_muted)),
                    Cell::from(role).style(Style::default().fg(rc).add_modifier(Modifier::BOLD)),
                    Cell::from(note).style(Style::default().fg(theme.text_muted)),
                ])
            })
            .collect();
        let table = Table::new(
            rows,
            [
                Constraint::Length(16),
                Constraint::Length(19),
                Constraint::Length(7),
                Constraint::Length(11),
                Constraint::Min(18),
            ],
        )
        .header(header)
        .row_highlight_style(Style::default().bg(theme.row_sel_bg))
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, dev_state);
    }

    let offset = dev_state.offset();
    let row_h: u16 = if narrow { 2 } else { 1 };
    if !ctx.devices.is_empty() && table_area.height > 1 {
        let vis_rows = ((table_area.height - 1) / row_h) as usize;
        for row_off in 0..vis_rows {
            let idx = offset + row_off;
            if idx >= ctx.devices.len() {
                break;
            }
            hits.push(
                Rect::new(
                    table_area.x,
                    table_area.y + 1 + (row_off as u16) * row_h,
                    table_area.width,
                    row_h,
                ),
                UiAction::NetSelectDevice(idx),
            );
        }
    }

    if chunks[2].height >= 3 {
        let guide_block = Block::default()
            .title(Span::styled(
                if zh { " 参数说明 " } else { " Guide " },
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let gi = guide_block.inner(chunks[2]);
        f.render_widget(guide_block, chunks[2]);
        let guide = if zh {
            vec![
                Line::from(vec![
                    Span::styled("信号/SNR  ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                    Span::styled("≥-55dBm 极佳 · -55~-70dBm 良好 · SNR（信噪比）越高连接越稳定", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("设备发现  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled("基于系统 ARP 表显示近期与本机通信的局域网设备；[随机MAC] 表示开启了隐私无线地址", Style::default().fg(theme.text_muted)),
                ]),
            ]
        } else {
            vec![
                Line::from(vec![
                    Span::styled("RSSI/SNR  ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                    Span::styled("≥-55dBm Excellent · -55..-70dBm Good · higher SNR means cleaner signal", Style::default().fg(theme.text_primary)),
                ]),
                Line::from(vec![
                    Span::styled("Discovery ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled("Uses OS ARP cache (no sudo/flooding); [PRIV] marks randomized private Wi-Fi MACs", Style::default().fg(theme.text_muted)),
                ]),
            ]
        };
        f.render_widget(Paragraph::new(guide).wrap(Wrap { trim: true }), gi);
    }
}

fn device_role(d: &LanDevice, zh: bool, theme: &Theme) -> (&'static str, Color) {
    if d.is_gateway {
        (if zh { "[网关]" } else { "[ROUTER]" }, theme.teal)
    } else if d.is_self {
        (if zh { "[本机]" } else { "[SELF]" }, theme.green)
    } else if d.is_private_mac {
        (if zh { "[随机MAC]" } else { "[PRIV]" }, theme.amber)
    } else {
        (if zh { "[局域网]" } else { "[LAN]" }, theme.blue)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_ports_tab(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    table_state: &mut TableState,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let if_h = if narrow {
        ((snap.net.interfaces.len() as u16) * 2 + 1).clamp(3, 7)
    } else {
        6
    };
    let guide_h = if narrow {
        if area.height >= 20 { 4 } else { 0 }
    } else if area.height >= 16 {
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
        ])
        .split(area);

    if narrow {
        let if_header = Row::new(if zh {
            vec!["网卡 / 累计流量", "IPv4 / 状态"]
        } else {
            vec!["Interface / Total RX·TX", "IPv4 / State"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let if_rows: Vec<Row> = snap
            .net
            .interfaces
            .iter()
            .map(|i| {
                let left_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(i.name.as_str(), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD))),
                    Line::from(vec![
                        Span::styled("RX ", Style::default().fg(theme.text_muted)),
                        Span::styled(format_gib(i.rx_bytes), Style::default().fg(theme.teal)),
                        Span::styled(" · TX ", Style::default().fg(theme.text_muted)),
                        Span::styled(format_gib(i.tx_bytes), Style::default().fg(theme.blue)),
                    ]),
                ]));
                let right_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(i.ipv4.as_deref().unwrap_or("-"), Style::default().fg(theme.blue))),
                    Line::from(Span::styled(
                        if i.is_up { "UP" } else { "DOWN" },
                        Style::default().fg(if i.is_up { theme.green } else { theme.text_muted }).add_modifier(Modifier::BOLD),
                    )),
                ]));
                Row::new(vec![left_cell, right_cell]).height(2)
            })
            .collect();
        let if_table = Table::new(if_rows, [Constraint::Min(18), Constraint::Length(15)])
            .column_spacing(1)
            .header(if_header);
        f.render_widget(if_table, chunks[0]);
    } else {
        let if_header = Row::new(if zh {
            vec!["网卡", "IPv4 地址", "累计接收 RX", "累计发送 TX", "状态"]
        } else {
            vec!["Interface", "IPv4", "Total RX", "Total TX", "State"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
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
                    Cell::from(if i.is_up { "UP" } else { "DOWN" }).style(Style::default().fg(if i.is_up { theme.green } else { theme.text_muted })),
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

    let sub_hdr = if let Some((msg, kind)) = ctx.toast {
        let color = match kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        Line::from(Span::styled(msg, Style::default().fg(color).add_modifier(Modifier::BOLD)))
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
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let p_rows: Vec<Row> = snap
            .listening_ports
            .iter()
            .map(|lp| {
                let is_lan = lp.bind_addr == "0.0.0.0" || lp.bind_addr == "::" || lp.bind_addr == "*";
                let tag = if lp.is_protected {
                    if zh { "[系统]" } else { "[SYS]" }
                } else if lp.is_dev {
                    if zh { "[开发]" } else { "[DEV]" }
                } else {
                    ""
                };
                let tag_color = if lp.is_protected { theme.text_muted } else { theme.amber };
                let port_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(format!(":{}", lp.port), Style::default().fg(if is_lan { theme.amber } else { theme.teal }).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(if is_lan { "LAN" } else { "LOC" }, Style::default().fg(if is_lan { theme.amber } else { theme.text_muted }))),
                ]));
                let proc_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(lp.process_name.as_str(), Style::default().fg(theme.text_primary))),
                    Line::from(Span::styled(format!("{} · PID {}", lp.bind_addr, lp.pid), Style::default().fg(theme.text_muted))),
                ]));
                let ram_cell = Cell::from(Text::from(vec![
                    Line::from(Span::styled(pad_right_aligned(&format_gib_short(lp.phys_footprint), 7), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(pad_right_aligned(tag, 7), Style::default().fg(tag_color))),
                ]));
                Row::new(vec![port_cell, proc_cell, ram_cell]).height(2)
            })
            .collect();
        let p_table = Table::new(p_rows, [Constraint::Length(6), Constraint::Min(14), Constraint::Length(7)])
            .header(p_header)
            .column_spacing(1)
            .row_highlight_style(Style::default().bg(theme.row_sel_bg).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶");
        f.render_stateful_widget(p_table, table_area, table_state);
    } else {
        let p_header = Row::new(if zh {
            vec!["端口", "绑定地址", "PID", "程序名", "内存", "标签"]
        } else {
            vec!["Port", "Bind Address", "PID", "Process", "RAM", "Tag"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let p_rows: Vec<Row> = snap
            .listening_ports
            .iter()
            .map(|lp| {
                let tag = if lp.is_protected { "[SYS]" } else if lp.is_dev { "[DEV]" } else { "" };
                let tag_color = if lp.is_protected { theme.text_muted } else { theme.amber };
                Row::new(vec![
                    Cell::from(format!(":{}", lp.port)).style(Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Cell::from(lp.bind_addr.as_str()).style(Style::default().fg(theme.text_muted)),
                    Cell::from(format!("{:>6}", lp.pid)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(lp.process_name.as_str()).style(Style::default().fg(theme.text_primary)),
                    Cell::from(format!("{:>8}", format_gib(lp.phys_footprint))).style(Style::default().fg(theme.blue)),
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
        .row_highlight_style(Style::default().bg(theme.row_sel_bg).add_modifier(Modifier::BOLD))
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
                Rect::new(table_area.x, table_area.y + 1 + (row_off as u16) * row_h, table_area.width, row_h),
                UiAction::NetSelectPort(idx),
            );
        }
    }

    if chunks[3].height >= 3 {
        let guide_block = Block::default()
            .title(Span::styled(
                if zh { " 参数说明 " } else { " Parameter Guide " },
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let guide_inner = guide_block.inner(chunks[3]);
        f.render_widget(guide_block, chunks[3]);

        let guide = if zh {
            vec![
                Line::from(vec![
                    Span::styled("收/发流量 ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow { "开机以来总收发；↓/↑为当前网速" } else { "开机以来各网卡累计接收(RX)/发送(TX)；主页 ↓/↑ 为实时活跃网速" },
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("绑定地址  ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow { "127.0.0.1仅本机；0.0.0.0/::局域网可见" } else { "127.0.0.1 / ::1 = 仅本机访问 · 0.0.0.0 / :: = 局域网其他设备可访问（琥珀色标出）" },
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        } else {
            vec![
                Line::from(vec![
                    Span::styled("RX / TX   ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow { "Cumulative bytes since boot; ↓/↑ = live" } else { "Cumulative received / transmitted bytes since boot; ↓ / ↑ measures active en* rates" },
                        Style::default().fg(theme.text_primary),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Bind Addr ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        if narrow { "127.0.0.1=local · 0.0.0.0/::=LAN exposed" } else { "127.0.0.1 / ::1 = local loopback only · 0.0.0.0 / :: = reachable on LAN interfaces" },
                        Style::default().fg(theme.text_muted),
                    ),
                ]),
            ]
        };
        f.render_widget(Paragraph::new(guide).wrap(Wrap { trim: true }), guide_inner);
    }
}

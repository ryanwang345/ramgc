//! Standalone Network & Peripheral modals (zero tab-bar clutter):
//! - Interfaces & Listening TCP Ports (`[n]`)
//! - Wi-Fi Status & Connected LAN Devices (click `Wi-Fi 与设备` card)
//! - Bluetooth Controller & All Devices (`[b]` / click `蓝牙设备` card)
//! - Connected I/O Devices (`[i]` / click `I/O 设备连接状态` card)

use super::ram::pad_right_aligned;
use super::{modal_frame, modal_rect};
use crate::state::{
    format_gib, format_gib_short, BluetoothDevice, BluetoothSnapshot, IoDeviceKind,
    IoDevicesSnapshot, LanDevice, SystemSnapshot, WifiStatus,
};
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
    pub bluetooth: Option<&'a BluetoothSnapshot>,
    pub bt_scanning: bool,
    pub io_devices: Option<&'a IoDevicesSnapshot>,
    pub io_scanning: bool,
    pub lang: Lang,
    pub toast: Option<(&'a str, ToastKind)>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_net_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    port_table_state: &mut TableState,
    dev_table_state: &mut TableState,
    bt_table_state: &mut TableState,
    io_table_state: &mut TableState,
    ctx: &NetModalContext<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = ctx.lang.is_zh();
    let popup = modal_rect(90, 88, area);
    let narrow = popup.width < 66;
    let bt_conn = ctx
        .bluetooth
        .map(|b| b.devices.iter().filter(|d| d.connected).count())
        .unwrap_or(0);
    let bt_total = ctx.bluetooth.map(|b| b.devices.len()).unwrap_or(0);
    let io_conn = ctx
        .io_devices
        .map(|i| i.devices.iter().filter(|d| d.connected).count())
        .unwrap_or(0);
    let io_total = ctx.io_devices.map(|i| i.devices.len()).unwrap_or(0);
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
        (NetModalTab::Bluetooth, true, true) => {
            format!(" 蓝牙 ({}/{}) ", bt_conn, bt_total)
        }
        (NetModalTab::Bluetooth, true, false) => {
            format!(" 蓝牙控制器与全部设备（已连 {} / 共 {}） ", bt_conn, bt_total)
        }
        (NetModalTab::Bluetooth, false, true) => {
            format!(" BT ({}/{}) ", bt_conn, bt_total)
        }
        (NetModalTab::Bluetooth, false, false) => {
            format!(" Bluetooth Devices ({} connected / {} total) ", bt_conn, bt_total)
        }
        (NetModalTab::IoDevices, true, true) => {
            format!(" I/O 设备 ({}/{}) ", io_conn, io_total)
        }
        (NetModalTab::IoDevices, true, false) => {
            format!(" 全部 I/O 外设连接状态（已连 {} / 共 {}） ", io_conn, io_total)
        }
        (NetModalTab::IoDevices, false, true) => {
            format!(" I/O ({}/{}) ", io_conn, io_total)
        }
        (NetModalTab::IoDevices, false, false) => {
            format!(" Connected I/O Devices ({} active / {} total) ", io_conn, io_total)
        }
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let btns: Vec<ActionButton<'_>> = match (ctx.tab, zh, narrow) {
        (NetModalTab::Ports, true, n) => vec![
            ActionButton { key: "[k]", label: if n { "关闭程序" } else { "关闭占端口程序" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Ports, false, n) => vec![
            ActionButton { key: "[k]", label: if n { "Term" } else { "Term Owner" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (_, true, _) => vec![
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (_, false, _) => vec![
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));

    let body_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(4),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    match ctx.tab {
        NetModalTab::WifiDevices => {
            render_wifi_and_devices_tab(f, body_chunks[0], snap, dev_table_state, ctx, narrow, zh, theme, hits);
        }
        NetModalTab::Ports => {
            render_ports_tab(f, body_chunks[0], snap, port_table_state, ctx, narrow, zh, theme, hits);
        }
        NetModalTab::Bluetooth => {
            render_bluetooth_tab(f, body_chunks[0], bt_table_state, ctx, narrow, zh, theme, hits);
        }
        NetModalTab::IoDevices => {
            render_io_devices_tab(f, body_chunks[0], snap, io_table_state, ctx, narrow, zh, theme, hits);
        }
    }

    render_button_bar(f, body_chunks[1], &btns, theme.text_muted, hits);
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

#[allow(clippy::too_many_arguments)]
fn render_bluetooth_tab(
    f: &mut Frame,
    area: Rect,
    bt_state: &mut TableState,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let ctrl_h = if area.height < 14 {
        3
    } else if narrow {
        4
    } else {
        5
    };
    let detail_h = if area.height >= 20 {
        5
    } else if area.height >= 16 {
        4
    } else {
        0
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(ctrl_h),
            Constraint::Min(5),
            Constraint::Length(detail_h),
        ])
        .split(area);

    // 1. Bluetooth Controller Status Card
    let c_block = Block::default()
        .title(Span::styled(
            if zh { " 蓝牙控制器状态 " } else { " Bluetooth Controller " },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let c_inner = c_block.inner(chunks[0]);
    f.render_widget(c_block, chunks[0]);

    if let Some(bt) = ctx.bluetooth {
        let conn_cnt = bt.devices.iter().filter(|d| d.connected).count();
        let nearby_cnt = bt
            .devices
            .iter()
            .filter(|d| !d.connected && d.rssi_dbm.is_some())
            .count();
        if let Some(ctrl) = &bt.controller {
            let crows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .split(c_inner);
            if crows[0].height >= 1 {
                let dot = if ctrl.state_on { "● " } else { "○ " };
                let dot_c = if ctrl.state_on { theme.green } else { theme.red };
                let state_txt = match (ctrl.state_on, zh) {
                    (true, true) => "已开启",
                    (true, false) => "On",
                    (false, true) => "已关闭",
                    (false, false) => "Off",
                };
                let chip = ctrl.chipset.as_deref().unwrap_or("Bluetooth");
                let mut left = vec![
                    Span::styled(dot, Style::default().fg(dot_c).add_modifier(Modifier::BOLD)),
                    Span::styled(state_txt, Style::default().fg(dot_c).add_modifier(Modifier::BOLD)),
                    Span::styled(if narrow { " · " } else { "  │  " }, Style::default().fg(theme.text_muted)),
                    Span::styled(chip, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                ];
                if !narrow {
                    if let Some(tr) = &ctrl.transport {
                        left.push(Span::styled(format!(" ({})", tr), Style::default().fg(theme.text_muted)));
                    }
                    left.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                    left.push(Span::styled(ctrl.address.as_str(), Style::default().fg(theme.blue)));
                }
                let badge = match (zh, narrow) {
                    (true, true) => format!("{}/{}", conn_cnt, bt.devices.len()),
                    (false, true) => format!("{}/{}", conn_cnt, bt.devices.len()),
                    (true, false) => format!("已连 {} · 附近 {} · 共 {}", conn_cnt, nearby_cnt, bt.devices.len()),
                    (false, false) => format!("{} conn · {} nearby · {}", conn_cnt, nearby_cnt, bt.devices.len()),
                };
                let bw = display_width(&badge);
                if crows[0].width > bw + 18 {
                    let sp = Layout::default()
                        .direction(Direction::Horizontal)
                        .constraints([Constraint::Min(10), Constraint::Length(bw)])
                        .split(crows[0]);
                    f.render_widget(Paragraph::new(Line::from(left)), sp[0]);
                    f.render_widget(
                        Paragraph::new(Span::styled(
                            badge,
                            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
                        )),
                        sp[1],
                    );
                } else {
                    f.render_widget(Paragraph::new(Line::from(left)), crows[0]);
                }
            }
            if crows[1].height >= 1 {
                let disc_s = match (ctrl.discoverable, zh) {
                    (true, true) => "可发现",
                    (true, false) => "Discoverable",
                    (false, true) => "不可发现",
                    (false, false) => "Hidden",
                };
                let mut l2 = vec![
                    Span::styled(if zh { "状态 " } else { "Mode " }, Style::default().fg(theme.text_muted)),
                    Span::styled(disc_s, Style::default().fg(theme.text_primary)),
                ];
                if narrow {
                    l2.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
                    l2.push(Span::styled(ctrl.address.as_str(), Style::default().fg(theme.blue)));
                } else {
                    if let Some(vid) = &ctrl.vendor {
                        l2.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                        l2.push(Span::styled(vid.as_str(), Style::default().fg(theme.text_primary)));
                    }
                    if let Some(fw) = &ctrl.firmware {
                        let fw_short = fw.replace("MAC FW Version: ", "MAC ").replace("PHY FW Version: ", "PHY ");
                        l2.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                        l2.push(Span::styled(
                            truncate_to_width(&fw_short, crows[1].width.saturating_sub(36)),
                            Style::default().fg(theme.text_muted),
                        ));
                    }
                }
                f.render_widget(Paragraph::new(Line::from(l2)), crows[1]);
            }
            if crows[2].height >= 1 && !ctrl.supported_services.is_empty() {
                let svc = ctrl.supported_services.join(" · ");
                f.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(if zh { "协议 " } else { "Svc  " }, Style::default().fg(theme.text_muted)),
                        Span::styled(svc, Style::default().fg(theme.blue)),
                    ])),
                    crows[2],
                );
            }
        } else {
            f.render_widget(
                Paragraph::new(Span::styled(
                    if zh { "未检测到蓝牙控制器信息" } else { "No Bluetooth controller detected" },
                    Style::default().fg(theme.text_muted),
                )),
                c_inner,
            );
        }

        // 2. All Bluetooth Devices Table Card
        let d_title = if let Some((msg, _)) = ctx.toast {
            format!(" {} ", truncate_to_width(msg, chunks[1].width.saturating_sub(6)))
        } else if ctx.bt_scanning && bt.devices.is_empty() {
            if zh { " 蓝牙设备列表（扫描中…） ".to_string() } else { " Bluetooth Devices (scanning…) ".to_string() }
        } else if zh {
            if narrow {
                format!(" 蓝牙设备 ({}/{}) ", conn_cnt, bt.devices.len())
            } else {
                format!(
                    " 全部蓝牙设备（已连接 {} · 附近有信号 {} · 配对总数 {}） ",
                    conn_cnt,
                    nearby_cnt,
                    bt.devices.len()
                )
            }
        } else if narrow {
            format!(" BT Devices ({}/{}) ", conn_cnt, bt.devices.len())
        } else {
            format!(
                " All Bluetooth Devices ({} connected · {} nearby · {} total) ",
                conn_cnt,
                nearby_cnt,
                bt.devices.len()
            )
        };
        let d_block = Block::default()
            .title(Span::styled(
                d_title,
                Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let table_area = d_block.inner(chunks[1]);
        f.render_widget(d_block, chunks[1]);

        if bt.devices.is_empty() {
            f.render_widget(
                Paragraph::new(Span::styled(
                    if zh {
                        "未发现已配对或已连接的蓝牙设备（按 [r] 重新扫描）"
                    } else {
                        "No paired or connected Bluetooth devices found (press [r] to refresh)"
                    },
                    Style::default().fg(theme.text_muted),
                )),
                table_area,
            );
        } else if narrow {
            let header = Row::new(if zh {
                vec!["设备 / 类型·厂商", "状态 / 速率"]
            } else {
                vec!["Device / Type", "State / Rate"]
            })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
            let rows: Vec<Row> = bt
                .devices
                .iter()
                .map(|d| {
                    let (st_txt, st_c) = bt_status_badge(d, zh, theme);
                    let meta = match d.vendor_label() {
                        Some(v) => format!("{} · {}", d.type_label(zh), v),
                        None => d.type_label(zh).to_string(),
                    };
                    let metric = bt_rate_or_rssi(d);
                    let bat = d.battery_summary().map(|b| format!(" {}", b)).unwrap_or_default();
                    let right_top = format!("{}{}", st_txt, bat);
                    let c1 = Cell::from(Text::from(vec![
                        Line::from(Span::styled(
                            truncate_to_width(&d.name, 22),
                            Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                        )),
                        Line::from(Span::styled(meta, Style::default().fg(theme.text_muted))),
                    ]));
                    let c2 = Cell::from(Text::from(vec![
                        Line::from(Span::styled(right_top, Style::default().fg(st_c).add_modifier(Modifier::BOLD))),
                        Line::from(Span::styled(metric.0, Style::default().fg(metric_color(metric.1, theme)))),
                    ]));
                    Row::new(vec![c1, c2]).height(2)
                })
                .collect();
            let table = Table::new(rows, [Constraint::Min(18), Constraint::Length(14)])
                .header(header)
                .column_spacing(1)
                .row_highlight_style(Style::default().bg(theme.row_sel_bg))
                .highlight_symbol("▶");
            f.render_stateful_widget(table, table_area, bt_state);
        } else {
            let header = Row::new(if zh {
                vec!["状态", "设备名称", "类型", "厂商 / 链路", "回报率 / 信号", "电量"]
            } else {
                vec!["State", "Device Name", "Type", "Vendor / Link", "Rate / RSSI", "Battery"]
            })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
            let rows: Vec<Row> = bt
                .devices
                .iter()
                .map(|d| {
                    let (st_txt, st_c) = bt_status_badge(d, zh, theme);
                    let vendor_link = match (d.vendor_label(), d.transport.as_deref()) {
                        (Some(v), Some(t)) => {
                            let short_t = if t.contains("Low Energy") { "BLE" } else { t };
                            format!("{} · {}", v, short_t)
                        }
                        (Some(v), None) => v,
                        (None, Some(t)) => t.to_string(),
                        (None, None) => "-".to_string(),
                    };
                    let (metric_s, metric_k) = bt_rate_or_rssi(d);
                    let bat_s = d.battery_summary().unwrap_or_else(|| "-".to_string());
                    let bat_c = bt_battery_color(d, theme);
                    Row::new(vec![
                        Cell::from(st_txt).style(Style::default().fg(st_c).add_modifier(Modifier::BOLD)),
                        Cell::from(d.name.as_str()).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                        Cell::from(d.type_label(zh)).style(Style::default().fg(theme.blue)),
                        Cell::from(vendor_link).style(Style::default().fg(theme.text_muted)),
                        Cell::from(metric_s).style(Style::default().fg(metric_color(metric_k, theme)).add_modifier(Modifier::BOLD)),
                        Cell::from(bat_s).style(Style::default().fg(bat_c)),
                    ])
                })
                .collect();
            let table = Table::new(
                rows,
                [
                    Constraint::Length(8),
                    Constraint::Min(22),
                    Constraint::Length(9),
                    Constraint::Length(17),
                    Constraint::Length(14),
                    Constraint::Length(13),
                ],
            )
            .header(header)
            .row_highlight_style(Style::default().bg(theme.row_sel_bg))
            .highlight_symbol("▶ ");
            f.render_stateful_widget(table, table_area, bt_state);
        }

        let offset = bt_state.offset();
        let row_h: u16 = if narrow { 2 } else { 1 };
        if !bt.devices.is_empty() && table_area.height > 1 {
            let vis_rows = ((table_area.height - 1) / row_h) as usize;
            for row_off in 0..vis_rows {
                let idx = offset + row_off;
                if idx >= bt.devices.len() {
                    break;
                }
                hits.push(
                    Rect::new(
                        table_area.x,
                        table_area.y + 1 + (row_off as u16) * row_h,
                        table_area.width,
                        row_h,
                    ),
                    UiAction::NetSelectBtDevice(idx),
                );
            }
        }

        // 3. Selected Bluetooth Device Inspector Card
        if chunks[2].height >= 3 {
            let sel_dev = bt_state.selected().and_then(|i| bt.devices.get(i));
            let det_title = match sel_dev {
                Some(d) => {
                    if zh {
                        format!(" 选中设备详情 · {} ", truncate_to_width(&d.name, 28))
                    } else {
                        format!(" Selected Device · {} ", truncate_to_width(&d.name, 28))
                    }
                }
                None => {
                    if zh { " 选中设备详情 ".to_string() } else { " Selected Device ".to_string() }
                }
            };
            let det_block = Block::default()
                .title(Span::styled(
                    det_title,
                    Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border))
                .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
            let di = det_block.inner(chunks[2]);
            f.render_widget(det_block, chunks[2]);

            if let Some(d) = sel_dev {
                let sep = if narrow { " · " } else { "  │  " };
                let mut lines = Vec::new();
                let mut l1 = vec![
                    Span::styled("MAC ", Style::default().fg(theme.text_muted)),
                    Span::styled(d.address.as_str(), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                ];
                if !narrow {
                    if let (Some(v), Some(p)) = (&d.vendor_id, &d.product_id) {
                        l1.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
                        l1.push(Span::styled("VID:PID ", Style::default().fg(theme.text_muted)));
                        l1.push(Span::styled(format!("{}:{}", v, p), Style::default().fg(theme.text_primary)));
                    }
                }
                if let Some(fw) = &d.firmware {
                    l1.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
                    l1.push(Span::styled(if zh { "固件 " } else { "FW " }, Style::default().fg(theme.text_muted)));
                    l1.push(Span::styled(fw.as_str(), Style::default().fg(theme.teal)));
                }
                if let Some(cv) = &d.case_version {
                    if !narrow {
                        l1.push(Span::styled(if zh { " (盒 " } else { " (Case " }, Style::default().fg(theme.text_muted)));
                        l1.push(Span::styled(format!("{})", cv), Style::default().fg(theme.text_muted)));
                    }
                }
                lines.push(Line::from(l1));

                let mut l2 = Vec::new();
                if let Some(hz) = d.polling_hz() {
                    let ms = d.report_interval_us.unwrap_or(0) as f32 / 1000.0;
                    l2.push(Span::styled(if zh { "回报率 " } else { "Poll " }, Style::default().fg(theme.text_muted)));
                    l2.push(Span::styled(format!("{} Hz ({:.1} ms)", hz, ms), Style::default().fg(theme.green).add_modifier(Modifier::BOLD)));
                }
                if let Some(rssi) = d.rssi_dbm {
                    if !l2.is_empty() {
                        l2.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
                    }
                    let q = match (rssi, zh) {
                        (r, true) if r >= -55 => "极近",
                        (r, true) if r >= -70 => "较近",
                        (_, true) => "偏远",
                        (r, false) if r >= -55 => "Very close",
                        (r, false) if r >= -70 => "Near",
                        (_, false) => "Far",
                    };
                    l2.push(Span::styled("RSSI ", Style::default().fg(theme.text_muted)));
                    l2.push(Span::styled(format!("{} dBm ({})", rssi, q), Style::default().fg(if rssi >= -55 { theme.green } else if rssi >= -70 { theme.teal } else { theme.amber })));
                }
                if let Some(svc) = &d.services {
                    if !narrow {
                        if !l2.is_empty() {
                            l2.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
                        }
                        l2.push(Span::styled(if zh { "服务 " } else { "Svc " }, Style::default().fg(theme.text_muted)));
                        l2.push(Span::styled(svc.as_str(), Style::default().fg(theme.text_primary)));
                    }
                }
                if let Some(sn) = &d.serial_number {
                    if !narrow {
                        if !l2.is_empty() {
                            l2.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
                        }
                        l2.push(Span::styled("S/N ", Style::default().fg(theme.text_muted)));
                        l2.push(Span::styled(sn.as_str(), Style::default().fg(theme.text_muted)));
                    }
                }
                if l2.is_empty() {
                    l2.push(Span::styled(
                        if zh {
                            "该设备当前未连接，macOS 仅报告配对记录（连接后可读取 HID 回报率与服务）"
                        } else {
                            "Device currently offline — macOS reports pairing metadata only"
                        },
                        Style::default().fg(theme.text_muted),
                    ));
                }
                lines.push(Line::from(l2));

                if di.height >= 3 && (d.serial_left.is_some() || d.serial_right.is_some() || d.battery_summary().is_none()) {
                    let l3 = if d.serial_left.is_some() || d.serial_right.is_some() {
                        Line::from(vec![
                            Span::styled(if zh { "左耳 S/N " } else { "Left S/N " }, Style::default().fg(theme.text_muted)),
                            Span::styled(d.serial_left.as_deref().unwrap_or("-"), Style::default().fg(theme.text_primary)),
                            Span::styled(if zh { "  │  右耳 S/N " } else { "  │  Right S/N " }, Style::default().fg(theme.text_muted)),
                            Span::styled(d.serial_right.as_deref().unwrap_or("-"), Style::default().fg(theme.text_primary)),
                        ])
                    } else {
                        Line::from(Span::styled(
                            if zh {
                                "提示：第三方 BLE 外设若未向 macOS 广播电量服务 (BAS)，电量列将显示为 -"
                            } else {
                                "Note: third-party BLE peripherals that don't expose battery via BAS show - here"
                            },
                            Style::default().fg(theme.text_muted),
                        ))
                    };
                    lines.push(l3);
                }
                f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), di);
            }
        }
    } else {
        let msg = if ctx.bt_scanning {
            if zh { "正在读取系统蓝牙控制器与已配对设备…" } else { "Reading Bluetooth controller & paired devices…" }
        } else if zh {
            "未获取到蓝牙信息（按 [r] 重试）"
        } else {
            "No Bluetooth data available (press [r] to retry)"
        };
        f.render_widget(
            Paragraph::new(Span::styled(msg, Style::default().fg(theme.text_muted))),
            c_inner,
        );
    }
}

fn bt_status_badge(d: &BluetoothDevice, zh: bool, theme: &Theme) -> (&'static str, Color) {
    if d.connected {
        (if zh { "● 已连" } else { "● CONN" }, theme.green)
    } else if d.rssi_dbm.is_some() {
        (if zh { "◐ 附近" } else { "◐ NEAR" }, theme.teal)
    } else {
        (if zh { "○ 离线" } else { "○ OFF" }, theme.text_muted)
    }
}

#[derive(Clone, Copy)]
enum BtMetricKind {
    Rate,
    RssiStrong,
    RssiMid,
    RssiWeak,
    None,
}

fn bt_rate_or_rssi(d: &BluetoothDevice) -> (String, BtMetricKind) {
    if let Some(hz) = d.polling_hz() {
        (format!("{} Hz", hz), BtMetricKind::Rate)
    } else if let Some(r) = d.rssi_dbm {
        let k = if r >= -55 {
            BtMetricKind::RssiStrong
        } else if r >= -70 {
            BtMetricKind::RssiMid
        } else {
            BtMetricKind::RssiWeak
        };
        (format!("{} dBm", r), k)
    } else {
        ("-".to_string(), BtMetricKind::None)
    }
}

fn metric_color(k: BtMetricKind, theme: &Theme) -> Color {
    match k {
        BtMetricKind::Rate => theme.teal,
        BtMetricKind::RssiStrong => theme.green,
        BtMetricKind::RssiMid => theme.teal,
        BtMetricKind::RssiWeak => theme.amber,
        BtMetricKind::None => theme.text_muted,
    }
}

fn bt_battery_color(d: &BluetoothDevice, theme: &Theme) -> Color {
    let min_pct = [d.battery_main, d.battery_left, d.battery_right, d.battery_case]
        .into_iter()
        .flatten()
        .min();
    match min_pct {
        Some(p) if p >= 50 => theme.green,
        Some(p) if p >= 20 => theme.amber,
        Some(_) => theme.red,
        None => theme.text_muted,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_io_devices_tab(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    io_state: &mut TableState,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let summary_h = 3u16;
    let detail_h = if area.height >= 16 { 4 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(summary_h),
            Constraint::Min(5),
            Constraint::Length(detail_h),
        ])
        .split(area);

    // 1. Summary Strip
    let s_block = Block::default()
        .title(Span::styled(
            if zh { " I/O 总线概览 " } else { " I/O Bus Summary " },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let s_inner = s_block.inner(chunks[0]);
    f.render_widget(s_block, chunks[0]);

    let Some(io) = ctx.io_devices else {
        f.render_widget(
            Paragraph::new(Span::styled(
                if ctx.io_scanning {
                    if zh { "正在扫描 USB / 显示 / 音频 / 雷电 I/O 设备…" } else { "Scanning USB / Display / Audio / Thunderbolt…" }
                } else if zh {
                    "暂无 I/O 设备信息（按 [r] 刷新）"
                } else {
                    "No I/O device data (press [r] to refresh)"
                },
                Style::default().fg(theme.text_muted),
            )),
            s_inner,
        );
        return;
    };

    let disp_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Display).count();
    let audio_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Audio).count();
    let usb_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Usb && !d.is_hub).count();
    let hub_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Usb && d.is_hub).count();
    let tb_active = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Thunderbolt && d.connected).count();
    let tb_total = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Thunderbolt).count();
    let eth_up = snap.net.interfaces.iter().filter(|i| i.is_up && i.name.starts_with("en")).count();

    let sum_line = if zh {
        Line::from(vec![
            Span::styled("显示 ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", disp_n), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled("  │  音频 ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", audio_n), Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled("  │  USB ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", usb_n), Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(format!(" (+{} Hub)", hub_n), Style::default().fg(theme.text_muted)),
            Span::styled("  │  雷电 ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}/{}", tb_active, tb_total), Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("  │  活跃网卡 ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", eth_up), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        ])
    } else {
        Line::from(vec![
            Span::styled("Disp ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", disp_n), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled("  │  Audio ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", audio_n), Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled("  │  USB ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", usb_n), Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(format!(" (+{} Hub)", hub_n), Style::default().fg(theme.text_muted)),
            Span::styled("  │  TB ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}/{}", tb_active, tb_total), Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("  │  NIC ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", eth_up), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        ])
    };
    f.render_widget(Paragraph::new(sum_line), s_inner);

    // 2. Full I/O Table
    let d_block = Block::default()
        .title(Span::styled(
            if zh {
                format!(" 全部 I/O 外设与总线（共 {} 项） ", io.devices.len())
            } else {
                format!(" All I/O Peripherals & Buses ({} total) ", io.devices.len())
            },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let table_area = d_block.inner(chunks[1]);
    f.render_widget(d_block, chunks[1]);

    if narrow {
        let header = Row::new(if zh {
            vec!["类型 / 设备", "状态 / 速率"]
        } else {
            vec!["Kind / Device", "State / Spec"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = io
            .devices
            .iter()
            .map(|d| {
                let st_s = if d.connected {
                    if zh { "● 已连" } else { "● ON" }
                } else if zh {
                    "○ 空闲"
                } else {
                    "○ IDLE"
                };
                let st_c = if d.connected { theme.green } else { theme.text_muted };
                let c1 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(truncate_to_width(&d.name, 22), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(format!("{} · {}", d.kind.label(zh), d.transport), Style::default().fg(theme.blue))),
                ]));
                let c2 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(st_s, Style::default().fg(st_c).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(truncate_to_width(&d.speed_or_spec, 13), Style::default().fg(theme.teal))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Min(18), Constraint::Length(14)])
            .header(header)
            .row_highlight_style(Style::default().bg(theme.row_sel_bg))
            .highlight_symbol("▶");
        f.render_stateful_widget(table, table_area, io_state);
    } else {
        let header = Row::new(if zh {
            vec!["状态", "类型", "设备名称", "厂商", "总线", "速率 / 规格", "详情"]
        } else {
            vec!["State", "Kind", "Device Name", "Vendor", "Bus", "Speed / Spec", "Details"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = io
            .devices
            .iter()
            .map(|d| {
                let (st_s, st_c) = if d.connected {
                    (if zh { "● 已连" } else { "● ON" }, theme.green)
                } else {
                    (if zh { "○ 空闲" } else { "○ IDLE" }, theme.text_muted)
                };
                let kind_c = match d.kind {
                    IoDeviceKind::Display => theme.blue,
                    IoDeviceKind::Audio => theme.teal,
                    IoDeviceKind::Usb => if d.is_hub { theme.text_muted } else { theme.amber },
                    IoDeviceKind::Thunderbolt => if d.connected { theme.green } else { theme.text_muted },
                };
                Row::new(vec![
                    Cell::from(st_s).style(Style::default().fg(st_c).add_modifier(Modifier::BOLD)),
                    Cell::from(d.kind.label(zh)).style(Style::default().fg(kind_c).add_modifier(Modifier::BOLD)),
                    Cell::from(d.name.as_str()).style(Style::default().fg(if d.connected { theme.text_primary } else { theme.text_muted })),
                    Cell::from(d.vendor.as_deref().unwrap_or("-")).style(Style::default().fg(theme.text_muted)),
                    Cell::from(d.transport.as_str()).style(Style::default().fg(theme.blue)),
                    Cell::from(d.speed_or_spec.as_str()).style(Style::default().fg(if d.connected { theme.teal } else { theme.text_muted })),
                    Cell::from(d.detail.as_str()).style(Style::default().fg(theme.text_muted)),
                ])
            })
            .collect();
        let table = Table::new(
            rows,
            [
                Constraint::Length(8),
                Constraint::Length(6),
                Constraint::Min(20),
                Constraint::Length(14),
                Constraint::Length(9),
                Constraint::Length(17),
                Constraint::Min(14),
            ],
        )
        .header(header)
        .row_highlight_style(Style::default().bg(theme.row_sel_bg))
        .highlight_symbol("▶ ");
        f.render_stateful_widget(table, table_area, io_state);
    }

    let offset = io_state.offset();
    let row_h: u16 = if narrow { 2 } else { 1 };
    if !io.devices.is_empty() && table_area.height > 1 {
        let vis_rows = ((table_area.height - 1) / row_h) as usize;
        for row_off in 0..vis_rows {
            let idx = offset + row_off;
            if idx >= io.devices.len() {
                break;
            }
            hits.push(
                Rect::new(
                    table_area.x,
                    table_area.y + 1 + (row_off as u16) * row_h,
                    table_area.width,
                    row_h,
                ),
                UiAction::NetSelectIoDevice(idx),
            );
        }
    }

    if chunks[2].height >= 3 {
        let sel = io_state.selected().and_then(|i| io.devices.get(i));
        let det_block = Block::default()
            .title(Span::styled(
                if zh { " 选中设备详情 " } else { " Selected I/O Device " },
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let di = det_block.inner(chunks[2]);
        f.render_widget(det_block, chunks[2]);
        if let Some(d) = sel {
            let mut lines = vec![Line::from(vec![
                Span::styled(d.name.as_str(), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                Span::styled(d.transport.as_str(), Style::default().fg(theme.blue)),
                Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                Span::styled(d.speed_or_spec.as_str(), Style::default().fg(theme.teal)),
            ])];
            if !d.detail.is_empty() || d.vendor.is_some() {
                lines.push(Line::from(vec![
                    Span::styled(if zh { "厂商 " } else { "Vendor " }, Style::default().fg(theme.text_muted)),
                    Span::styled(d.vendor.as_deref().unwrap_or("-"), Style::default().fg(theme.text_primary)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if d.detail.is_empty() { "-" } else { &d.detail }, Style::default().fg(theme.text_muted)),
                ]));
            }
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), di);
        }
    }
}

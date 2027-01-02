//! Standalone Network & Peripheral modals (zero tab-bar clutter):
//! - Interfaces & Listening TCP Ports (`[n]`)
//! - Wi-Fi Status & Connected LAN Devices (click `Wi-Fi 与设备` card)
//! - Bluetooth Controller & All Devices (`[b]` / click `蓝牙设备` card)
//! - Connected I/O Devices (`[i]` / click `I/O 设备连接状态` card)

use super::ram::pad_right_aligned;
use super::{modal_frame, modal_rect};
use crate::state::{
    format_bytes_human, format_gib, format_gib_short, format_rate, format_rate_short,
    BluetoothDevice, BluetoothSnapshot, HomeNetworkTopology, IoDeviceKind, IoDevicesSnapshot,
    IoMonitorViewData, LanDevice, LanNodeRole, LanTopologyNode, NetQualitySummary, SystemSnapshot,
    TelemetryHistory, WifiStatus,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton, HitMap,
    NetModalTab, UiAction,
};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::{
    DualSeriesBrailleChart, LatencyBrailleChart, SegmentedBar, WifiSignalChart,
};
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Padding, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::Frame;

pub struct NetModalContext<'a> {
    pub tab: NetModalTab,
    pub history: &'a TelemetryHistory,
    pub chart_expanded: bool,
    pub wifi: Option<&'a WifiStatus>,
    pub devices: &'a [LanDevice],
    pub scanned: bool,
    pub scanning: bool,
    pub topology: Option<&'a HomeNetworkTopology>,
    pub selected_topo: usize,
    pub topo_scanning: bool,
    pub bluetooth: Option<&'a BluetoothSnapshot>,
    pub bt_scanning: bool,
    pub io_devices: Option<&'a IoDevicesSnapshot>,
    pub io_scanning: bool,
    pub io_monitor: Option<&'a IoMonitorViewData>,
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
    let topo_total = ctx.topology.map(|t| t.nodes.len()).unwrap_or(0);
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
        (NetModalTab::Topology, true, true) => {
            format!(" 全屋拓扑 ({}) ", topo_total)
        }
        (NetModalTab::Topology, true, false) => {
            format!(" 全屋家庭网络拓扑扫描图 (发现 {} 台活跃设备) ", topo_total)
        }
        (NetModalTab::Topology, false, true) => {
            format!(" LAN Map ({}) ", topo_total)
        }
        (NetModalTab::Topology, false, false) => {
            format!(" Home Network Topology Scanner ({} hosts) ", topo_total)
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
            if ctx.io_monitor.is_some() {
                " I/O 实时监测 ".to_string()
            } else {
                format!(" I/O 设备 ({}/{}) ", io_conn, io_total)
            }
        }
        (NetModalTab::IoDevices, true, false) => {
            if let Some(mon) = ctx.io_monitor {
                format!(" 接口实时速率 · 功耗 · 温度监测 — {} ", mon.device_name)
            } else {
                format!(" 全部 I/O 外设连接状态（已连 {} / 共 {}） ", io_conn, io_total)
            }
        }
        (NetModalTab::IoDevices, false, true) => {
            if ctx.io_monitor.is_some() {
                " I/O Monitor ".to_string()
            } else {
                format!(" I/O ({}/{}) ", io_conn, io_total)
            }
        }
        (NetModalTab::IoDevices, false, false) => {
            if let Some(mon) = ctx.io_monitor {
                format!(" Live I/O Telemetry — {} ", mon.device_name)
            } else {
                format!(" Connected I/O Devices ({} active / {} total) ", io_conn, io_total)
            }
        }
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let zoom_lbl_zh = if narrow {
        if ctx.chart_expanded { "标准" } else { "大图" }
    } else if ctx.chart_expanded {
        "标准布局"
    } else {
        "放大图表"
    };
    let zoom_lbl_en = if narrow {
        if ctx.chart_expanded { "Fit" } else { "Zoom" }
    } else if ctx.chart_expanded {
        "Normal View"
    } else {
        "Zoom Charts"
    };
    let selected_io_dev = io_table_state
        .selected()
        .and_then(|i| ctx.io_devices.and_then(|io| io.devices.get(i)));
    let selected_io_monitorable = selected_io_dev
        .map(|d| d.supports_throughput_monitor())
        .unwrap_or(false);
    let selected_io_is_nic = selected_io_dev
        .map(|d| d.kind == IoDeviceKind::Usb)
        .unwrap_or(false);

    let btns: Vec<ActionButton<'_>> = match (ctx.tab, zh, narrow) {
        (NetModalTab::WifiDevices, true, n) => vec![
            ActionButton { key: "[m]", label: if n { "拓扑" } else { "全屋拓扑" }, key_color: theme.green, action: UiAction::OpenTopology },
            ActionButton { key: "[g]", label: if n { "端口" } else { "网卡与端口" }, key_color: theme.teal, action: UiAction::NetToggleView },
            ActionButton { key: "[z]", label: zoom_lbl_zh, key_color: theme.amber, action: UiAction::NetToggleChartZoom },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::WifiDevices, false, n) => vec![
            ActionButton { key: "[m]", label: if n { "Map" } else { "LAN Map" }, key_color: theme.green, action: UiAction::OpenTopology },
            ActionButton { key: "[g]", label: if n { "Ports" } else { "Net & Ports" }, key_color: theme.teal, action: UiAction::NetToggleView },
            ActionButton { key: "[z]", label: zoom_lbl_en, key_color: theme.amber, action: UiAction::NetToggleChartZoom },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Topology, true, n) => vec![
            ActionButton { key: "[r]", label: if n { "重扫" } else { "全网扫描" }, key_color: theme.green, action: UiAction::NetRefresh },
            ActionButton { key: "[g]", label: if n { "WiFi" } else { "Wi-Fi与曲线" }, key_color: theme.teal, action: UiAction::NetToggleView },
            ActionButton { key: "[p]", label: if n { "端口" } else { "本机端口" }, key_color: theme.amber, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Topology, false, n) => vec![
            ActionButton { key: "[r]", label: if n { "Scan" } else { "Deep Scan" }, key_color: theme.green, action: UiAction::NetRefresh },
            ActionButton { key: "[g]", label: if n { "WiFi" } else { "Wi-Fi" }, key_color: theme.teal, action: UiAction::NetToggleView },
            ActionButton { key: "[p]", label: "Ports", key_color: theme.amber, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Ports, true, n) => vec![
            ActionButton { key: "[m]", label: if n { "拓扑" } else { "全屋拓扑" }, key_color: theme.green, action: UiAction::OpenTopology },
            ActionButton { key: "[g]", label: if n { "WiFi" } else { "Wi-Fi与曲线" }, key_color: theme.teal, action: UiAction::NetToggleView },
            ActionButton { key: "[k]", label: if n { "关闭程序" } else { "关闭占端口程序" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::Ports, false, n) => vec![
            ActionButton { key: "[m]", label: if n { "Map" } else { "LAN Map" }, key_color: theme.green, action: UiAction::OpenTopology },
            ActionButton { key: "[g]", label: if n { "WiFi" } else { "Wi-Fi & Graphs" }, key_color: theme.teal, action: UiAction::NetToggleView },
            ActionButton { key: "[k]", label: if n { "Term" } else { "Term Owner" }, key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::IoDevices, true, n) if ctx.io_monitor.is_some() => {
            let show_layout = ctx.io_monitor.map(|m| m.show_layout).unwrap_or(false);
            let can_layout = ctx.io_monitor.map(|m| m.bsd_name.is_some()).unwrap_or(false);
            let mut v = Vec::new();
            if can_layout {
                v.push(ActionButton {
                    key: "[p]",
                    label: if show_layout {
                        if n { "速率" } else { "实时速率波形" }
                    } else if n {
                        "组成"
                    } else {
                        "硬盘组成与分区"
                    },
                    key_color: theme.green,
                    action: UiAction::IoToggleLayout,
                });
            }
            if !show_layout {
                v.push(ActionButton { key: "[z]", label: if n { "清峰" } else { "清零峰值" }, key_color: theme.amber, action: UiAction::IoResetPeak });
            }
            v.push(ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh });
            v.push(ActionButton { key: "[Esc]", label: if n { "返回" } else { "返回列表" }, key_color: theme.blue, action: UiAction::IoCloseMonitor });
            v
        }
        (NetModalTab::IoDevices, false, n) if ctx.io_monitor.is_some() => {
            let show_layout = ctx.io_monitor.map(|m| m.show_layout).unwrap_or(false);
            let can_layout = ctx.io_monitor.map(|m| m.bsd_name.is_some()).unwrap_or(false);
            let mut v = Vec::new();
            if can_layout {
                v.push(ActionButton {
                    key: "[p]",
                    label: if show_layout {
                        if n { "Rate" } else { "Live Rate" }
                    } else if n {
                        "Layout"
                    } else {
                        "Drive Layout"
                    },
                    key_color: theme.green,
                    action: UiAction::IoToggleLayout,
                });
            }
            if !show_layout {
                v.push(ActionButton { key: "[z]", label: if n { "Zero" } else { "Reset Peak" }, key_color: theme.amber, action: UiAction::IoResetPeak });
            }
            v.push(ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh });
            v.push(ActionButton { key: "[Esc]", label: "Back", key_color: theme.blue, action: UiAction::IoCloseMonitor });
            v
        }
        (NetModalTab::IoDevices, true, n) if selected_io_monitorable => vec![
            ActionButton {
                key: "[Enter]",
                label: if selected_io_is_nic {
                    if n { "流量" } else { "监测网卡流量" }
                } else if n {
                    "监测"
                } else {
                    "监测速率/功耗/温度"
                },
                key_color: theme.green,
                action: UiAction::IoOpenMonitor,
            },
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::IoDevices, false, n) if selected_io_monitorable => vec![
            ActionButton {
                key: "[Enter]",
                label: if selected_io_is_nic {
                    if n { "NIC" } else { "Monitor NIC" }
                } else if n {
                    "Monitor"
                } else {
                    "Live Monitor"
                },
                key_color: theme.green,
                action: UiAction::IoOpenMonitor,
            },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::IoDevices, true, _) => vec![
            ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        (NetModalTab::IoDevices, false, _) => vec![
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
        NetModalTab::Topology => {
            render_topology_tab(f, body_chunks[0], ctx, narrow, zh, theme, hits);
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
    let q = ctx.history.net_quality_summary();
    let (diag_txt, diag_color) =
        evaluate_net_diagnosis(snap, ctx.wifi, &q, zh, narrow || area.width < 84, theme);

    let wifi_card_h = if area.height < 15 {
        4
    } else if narrow {
        7
    } else {
        6
    };
    let guide_h = if !ctx.chart_expanded && area.height >= 26 { 3 } else { 0 };
    let avail_mid = area.height.saturating_sub(wifi_card_h + guide_h);
    let chart_card_h = if avail_mid < 13 {
        0
    } else if ctx.chart_expanded {
        avail_mid.saturating_sub(5).max(8)
    } else if narrow {
        avail_mid.saturating_sub(11).clamp(7, 11)
    } else {
        let desired_dev_h = if ctx.devices.is_empty() {
            8
        } else {
            (ctx.devices.len() as u16 + 3).clamp(5, 11)
        };
        avail_mid.saturating_sub(desired_dev_h).clamp(8, 22)
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(wifi_card_h),
            Constraint::Length(chart_card_h),
            Constraint::Min(5),
            Constraint::Length(guide_h),
        ])
        .split(area);

    // 1. Unified Wi-Fi & End-to-End Link Status Card (zero nested inner boxes!)
    let w_title = if zh {
        " Wi-Fi 与链路状态 "
    } else {
        " Wi-Fi & Link Status "
    };
    let mut w_block = Block::default()
        .title(Span::styled(
            w_title,
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));

    let diag_badge = format!(" {} ", diag_txt);
    if display_width(w_title) + display_width(&diag_badge) + 4 <= chunks[0].width {
        w_block = w_block.title_top(
            Line::from(Span::styled(
                diag_badge,
                Style::default().fg(diag_color).add_modifier(Modifier::BOLD),
            ))
            .alignment(Alignment::Right),
        );
    }
    let w_inner = w_block.inner(chunks[0]);
    f.render_widget(w_block, chunks[0]);

    let gw_ip = ctx
        .wifi
        .and_then(|w| w.gateway_ip.as_deref())
        .or_else(|| ctx.devices.iter().find(|d| d.is_gateway).map(|d| d.ip.as_str()))
        .unwrap_or("-");
    let wan_ip = if !ctx.history.wan_target.is_empty() {
        ctx.history.wan_target.as_str()
    } else {
        ctx.wifi
            .and_then(|w| w.dns_servers.first().map(|s| s.as_str()))
            .unwrap_or("1.1.1.1")
    };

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
                if !ctx.scanned && ctx.scanning {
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
        let ch_s = wifi.channel.as_deref().unwrap_or("-");
        let sec_s = wifi.security.as_deref().unwrap_or("-");
        let rate_s = match (wifi.tx_rate_mbps, wifi.mcs_index) {
            (Some(r), Some(mcs)) if !narrow => format!("{} Mbps · MCS {}", r, mcs),
            (Some(r), _) => format!("{} Mbps", r),
            _ => String::new(),
        };

        // Row 1: SSID + PHY Gen + Channel + Security (left) | Link Rate & MCS (right)
        if rows[0].height >= 1 {
            let mut l1 = vec![
                Span::styled(conn_dot, Style::default().fg(conn_c).add_modifier(Modifier::BOLD)),
                Span::styled(
                    truncate_to_width(ssid_txt, if narrow { 20 } else { 32 }),
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
            ];
            if !gen_s.is_empty() && !narrow {
                l1.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                l1.push(Span::styled(gen_s, Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)));
            }
            if !narrow && rows[0].width >= 88 {
                l1.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                l1.push(Span::styled(
                    if zh { format!("信道 {} · {}", ch_s, sec_s) } else { format!("Ch {} · {}", ch_s, sec_s) },
                    Style::default().fg(theme.text_muted),
                ));
            }
            if !rate_s.is_empty() && rows[0].width > 18 {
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

        // Row 2: Signal Bar + dBm + SNR + Noise + Mask (or Channel on mid widths)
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
            (None, true) if !ctx.scanned && ctx.scanning => "读取射频详情中…".to_string(),
            (None, false) if !ctx.scanned && ctx.scanning => "Loading radio info…".to_string(),
            (None, _) => "N/A".to_string(),
        };
        if rows[1].height >= 1 && rows[1].width >= 20 {
            let bar_w = if narrow { 7u16 } else if w_inner.width < 76 { 10u16 } else { 14u16 };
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
                if !narrow && w_inner.width >= 76 {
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
            if !narrow && w_inner.width >= 96 {
                let mask_s = wifi.subnet_mask.as_deref().unwrap_or("-");
                rest_spans.push(Span::styled(
                    if zh {
                        format!("  │  子网 {}", mask_s)
                    } else {
                        format!("  │  Mask {}", mask_s)
                    },
                    Style::default().fg(theme.text_muted),
                ));
            }
            f.render_widget(Paragraph::new(Line::from(rest_spans)), r2_parts[2]);
        }

        // Row 3: Borderless, full-width proportional 3-Hop Link Pipeline when width >= 94,
        // or clean IP/GW row on mid-narrow widths (where Charts card shows the compact link line).
        if rows[2].height >= 1 {
            if !narrow && rows[2].width >= 94 {
                render_stretched_topology_pipeline(
                    f, rows[2], snap, &q, gw_ip, wan_ip, &wifi.interface, zh, theme,
                );
            } else if !narrow {
                let mask_s = wifi.subnet_mask.as_deref().unwrap_or("-");
                let r3 = vec![
                    Span::styled(if zh { "本机 " } else { "IP " }, Style::default().fg(theme.text_muted)),
                    Span::styled(snap.net.local_ip.as_str(), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if zh { "网关 " } else { "GW " }, Style::default().fg(theme.text_muted)),
                    Span::styled(gw_ip, Style::default().fg(theme.teal)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if zh { "子网 " } else { "Mask " }, Style::default().fg(theme.text_muted)),
                    Span::styled(mask_s, Style::default().fg(theme.text_primary)),
                ];
                f.render_widget(Paragraph::new(Line::from(r3)), rows[2]);
            } else {
                let r3 = vec![
                    Span::styled(if zh { "信道 " } else { "Ch   " }, Style::default().fg(theme.text_muted)),
                    Span::styled(ch_s, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    Span::styled(" · ", Style::default().fg(theme.text_muted)),
                    Span::styled(if zh { "加密 " } else { "Sec " }, Style::default().fg(theme.text_muted)),
                    Span::styled(sec_s, Style::default().fg(theme.text_primary)),
                ];
                f.render_widget(Paragraph::new(Line::from(r3)), rows[2]);
            }
        }

        // Row 4: DNS & Cumulative Traffic (or full IP/GW/DNS on narrow screens)
        if rows[3].height >= 1 {
            let dns_s = if wifi.dns_servers.is_empty() {
                "-".to_string()
            } else {
                wifi.dns_servers.join(", ")
            };
            let (tot_rx, tot_tx) = total_physical_bytes(snap);
            if narrow {
                let ip_lines = vec![
                    Line::from(vec![
                        Span::styled(if zh { "本机 " } else { "IP " }, Style::default().fg(theme.text_muted)),
                        Span::styled(snap.net.local_ip.as_str(), Style::default().fg(theme.blue)),
                        Span::styled(if zh { " · 网关 " } else { " · GW " }, Style::default().fg(theme.text_muted)),
                        Span::styled(gw_ip, Style::default().fg(theme.teal)),
                    ]),
                    Line::from(vec![
                        Span::styled("DNS ", Style::default().fg(theme.text_muted)),
                        Span::styled(dns_s, Style::default().fg(theme.text_primary)),
                    ]),
                ];
                f.render_widget(Paragraph::new(ip_lines).wrap(Wrap { trim: true }), rows[3]);
            } else {
                let mut r4 = vec![
                    Span::styled("DNS  ", Style::default().fg(theme.text_muted)),
                    Span::styled(dns_s, Style::default().fg(theme.text_primary)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if zh { "网卡 " } else { "Iface " }, Style::default().fg(theme.text_muted)),
                    Span::styled(wifi.interface.as_str(), Style::default().fg(theme.teal)),
                ];
                if tot_rx > 0 || tot_tx > 0 {
                    r4.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                    r4.push(Span::styled(
                        if zh { "开机累计 " } else { "Session " },
                        Style::default().fg(theme.text_muted),
                    ));
                    r4.push(Span::styled(
                        format!("↓{} ", format_bytes_human(tot_rx)),
                        Style::default().fg(theme.blue),
                    ));
                    r4.push(Span::styled(
                        format!("↑{}", format_bytes_human(tot_tx)),
                        Style::default().fg(theme.teal),
                    ));
                }
                f.render_widget(Paragraph::new(Line::from(r4)), rows[3]);
            }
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

    // 2. Clean Borderless-Interior Real-Time Waveform Telemetry Card
    if chunks[1].height >= 6 {
        render_network_charts_and_topology(f, chunks[1], snap, ctx, narrow, zh, theme, true);
    }

    // 3. Connected Devices Card (matching rounded card frame!)
    let priv_cnt = ctx.devices.iter().filter(|d| d.is_private_mac).count();
    let gw_cnt = ctx.devices.iter().filter(|d| d.is_gateway).count();
    let dev_title = if let Some((msg, _)) = ctx.toast {
        format!(" {} ", truncate_to_width(msg, chunks[2].width.saturating_sub(6)))
    } else if !ctx.scanned && ctx.scanning && ctx.devices.is_empty() {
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
    let table_area = dev_block.inner(chunks[2]);
    f.render_widget(dev_block, chunks[2]);

    if ctx.devices.is_empty() {
        let gw_hint = ctx
            .wifi
            .and_then(|w| w.gateway_ip.as_deref())
            .unwrap_or("192.168.1.1");
        let empty_lines = if !ctx.scanned && ctx.scanning {
            vec![Line::from(Span::styled(
                if zh { "正在读取系统 ARP 活跃设备…" } else { "Reading OS ARP table…" },
                Style::default().fg(theme.text_muted),
            ))]
        } else if cfg!(target_os = "macos") {
            if zh {
                vec![
                    Line::from(Span::styled(
                        "普通权限下未获取到局域网设备（macOS 进程签名隐私限制）",
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        "macOS 会向未获本地网络授权的普通子进程返回空 ARP 表，而在终端直接运行系统 arp -an 不受此限。",
                        Style::default().fg(theme.text_muted),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("使用 ", Style::default().fg(theme.text_primary)),
                        Span::styled("sudo vitals", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                        Span::styled(" 启动可在本表直接查看全部局域网已连设备", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("或在终端运行 ", Style::default().fg(theme.text_primary)),
                        Span::styled("arp -an", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled(" / 打开路由器管理页 ", Style::default().fg(theme.text_primary)),
                        Span::styled(format!("http://{}", gw_hint), Style::default().fg(theme.blue)),
                    ]),
                ]
            } else {
                vec![
                    Line::from(Span::styled(
                        "LAN devices hidden under standard privileges (macOS TCC)",
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        "macOS returns an empty ARP cache to unsigned CLI subprocesses, while Apple-signed arp -an in Terminal is allowed.",
                        Style::default().fg(theme.text_muted),
                    )),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("Run ", Style::default().fg(theme.text_primary)),
                        Span::styled("sudo vitals", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                        Span::styled(" to display all active LAN peers directly in this table", Style::default().fg(theme.text_primary)),
                    ]),
                    Line::from(vec![
                        Span::styled("• ", Style::default().fg(theme.teal)),
                        Span::styled("Or run ", Style::default().fg(theme.text_primary)),
                        Span::styled("arp -an", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                        Span::styled(" in Terminal / visit router ", Style::default().fg(theme.text_primary)),
                        Span::styled(format!("http://{}", gw_hint), Style::default().fg(theme.blue)),
                    ]),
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
                    if d.mac == "-" {
                        if zh { "默认网关 / 路由器 (sudo 可看 MAC)" } else { "Gateway / router (run sudo for MAC)" }
                    } else if zh {
                        "默认网关 / Wi-Fi 路由器"
                    } else {
                        "Default gateway / Wi-Fi router"
                    }
                } else if d.is_self {
                    if zh { "当前 Mac 本机" } else { "This Mac" }
                } else if d.mac == "-" {
                    if zh { "ICMP 在线设备（sudo 可看 MAC）" } else { "ICMP live peer (run sudo for MAC)" }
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

    if chunks[3].height >= 3 {
        let guide_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
        let gi = guide_block.inner(chunks[3]);
        f.render_widget(guide_block, chunks[3]);
        let tight_guide = gi.width < 88;
        let guide = if zh {
            Line::from(vec![
                Span::styled("说明 ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(
                    if tight_guide {
                        "≥-55dBm 极佳 · 虚线 -70dBm · [随机MAC] 为隐私地址"
                    } else {
                        "≥-55dBm 极佳 · -70dBm 为良好分界虚线 · 基于 ARP 显示活跃局域网设备（[随机MAC] 为隐私地址）"
                    },
                    Style::default().fg(theme.text_muted),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled("Note ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(
                    if tight_guide {
                        "≥-55dBm Exc · -70dBm threshold · [PRIV] = random MAC"
                    } else {
                        "≥-55dBm Excellent · dotted -70dBm Good threshold · OS ARP cache ([PRIV] = randomized MAC)"
                    },
                    Style::default().fg(theme.text_muted),
                ),
            ])
        };
        f.render_widget(Paragraph::new(guide).wrap(Wrap { trim: true }), gi);
    }
}

fn device_role(d: &LanDevice, zh: bool, theme: &Theme) -> (&'static str, Color) {
    if d.is_gateway {
        (if zh { "[网关]" } else { "[ROUTER]" }, theme.teal)
    } else if d.is_self {
        (if zh { "[本机]" } else { "[SELF]" }, theme.green)
    } else if d.mac == "-" {
        (if zh { "[在线]" } else { "[LIVE]" }, theme.green)
    } else if d.is_private_mac {
        (if zh { "[随机MAC]" } else { "[PRIV]" }, theme.amber)
    } else {
        (if zh { "[局域网]" } else { "[LAN]" }, theme.blue)
    }
}

fn evaluate_net_diagnosis(
    snap: &SystemSnapshot,
    wifi: Option<&WifiStatus>,
    q: &NetQualitySummary,
    zh: bool,
    narrow: bool,
    theme: &Theme,
) -> (String, Color) {
    let offline = snap.net.local_ip.is_empty()
        || snap.net.local_ip == "Offline"
        || snap.net.local_ip == "-"
        || wifi.map(|w| !w.connected).unwrap_or(false);
    if offline {
        return (
            if zh { "○ 未连接网络".to_string() } else { "○ Offline".to_string() },
            theme.red,
        );
    }

    let probe = &q;
    if probe.probe_count == 0 {
        return (
            if zh {
                "● 网络已连通 · 正在探测延迟…".to_string()
            } else {
                "● Connected · Probing RTT…".to_string()
            },
            theme.teal,
        );
    }

    if probe.loss_pct >= 30.0 || (probe.wan_last_ms.is_none() && probe.gateway_last_ms.is_some()) {
        let msg = if probe.gateway_last_ms.map(|g| g < 30.0).unwrap_or(false) {
            if zh {
                if narrow {
                    format!("▲ 外网丢包 {:.0}%", probe.loss_pct.max(100.0))
                } else {
                    format!("▲ 外网断流/丢包 {:.0}%（Wi-Fi 路由器正常）", probe.loss_pct)
                }
            } else if narrow {
                format!("▲ WAN Loss {:.0}%", probe.loss_pct)
            } else {
                format!("▲ WAN Packet Loss {:.0}% (Router OK)", probe.loss_pct)
            }
        } else if zh {
            format!("▲ 链路丢包 {:.0}%", probe.loss_pct)
        } else {
            format!("▲ Packet Loss {:.0}%", probe.loss_pct)
        };
        return (msg, theme.red);
    }

    if let Some(gw) = probe.gateway_last_ms {
        if gw >= 35.0 {
            return (
                if zh {
                    if narrow {
                        format!("▲ 局域网 {:.0}ms", gw)
                    } else {
                        format!("▲ Wi-Fi/路由器延迟偏高 ({:.1}ms)", gw)
                    }
                } else if narrow {
                    format!("▲ LAN {:.0}ms", gw)
                } else {
                    format!("▲ High Wi-Fi/Router Latency ({:.1}ms)", gw)
                },
                theme.amber,
            );
        }
    }

    let wan_ms = probe.wan_last_ms.unwrap_or(0.0);
    let jit = probe.jitter_ms.unwrap_or(0.0);
    if wan_ms >= 95.0 || jit >= 22.0 || probe.loss_pct > 0.5 {
        return (
            if zh {
                if narrow {
                    format!("● 波动 ±{:.0}ms", jit)
                } else {
                    format!(
                        "● 轻度波动 · 外网 {:.1}ms · 抖动 ±{:.1}ms · 丢包 {:.0}%",
                        wan_ms, jit, probe.loss_pct
                    )
                }
            } else if narrow {
                format!("● Jitter ±{:.0}ms", jit)
            } else {
                format!(
                    "● Moderate Jitter · WAN {:.1}ms · ±{:.1}ms · Loss {:.0}%",
                    wan_ms, jit, probe.loss_pct
                )
            },
            theme.amber,
        );
    }

    let badge = if zh {
        if narrow {
            if wan_ms > 0.0 {
                format!("● 极佳 {:.0}ms", wan_ms)
            } else {
                "● 网络流畅".to_string()
            }
        } else if let Some(jit_v) = probe.jitter_ms {
            format!("● 网络流畅极佳 · 抖动 ±{:.1}ms · 丢包 {:.0}%", jit_v, probe.loss_pct)
        } else {
            format!("● 网络流畅极佳 · 丢包 {:.0}%", probe.loss_pct)
        }
    } else if narrow {
        if wan_ms > 0.0 {
            format!("● Good {:.0}ms", wan_ms)
        } else {
            "● Healthy".to_string()
        }
    } else if let Some(jit_v) = probe.jitter_ms {
        format!("● Network Healthy · Jitter ±{:.1}ms · Loss {:.0}%", jit_v, probe.loss_pct)
    } else {
        format!("● Network Healthy · Loss {:.0}%", probe.loss_pct)
    };
    (badge, theme.green)
}

fn total_physical_bytes(snap: &SystemSnapshot) -> (u64, u64) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    for i in &snap.net.interfaces {
        if i.name.starts_with("en") || i.name.starts_with("eth") || i.name.starts_with("wl") {
            rx = rx.saturating_add(i.rx_bytes);
            tx = tx.saturating_add(i.tx_bytes);
        }
    }
    (rx, tx)
}

/// Draw a sleek 1-column vertical hairline divider (`│`) between borderless chart panels.
fn render_vdivider(f: &mut Frame, area: Rect, color: Color) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let buf = f.buffer_mut();
    for y in area.y..area.y + area.height {
        buf[(area.x, y)].set_char('│').set_fg(color);
    }
}

/// Draw right-aligned Y-axis scale ticks (`top`, `mid`, `bot`) next to a Braille waveform canvas.
fn render_y_scale_rail(
    f: &mut Frame,
    area: Rect,
    top_lbl: &str,
    mid_lbl: &str,
    bot_lbl: &str,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let w = area.width as usize;
    let style = Style::default().fg(theme.text_muted).bg(theme.chart_bg);
    let mut lines = Vec::with_capacity(area.height as usize);
    let mid_row = area.height as usize / 2;
    for r in 0..area.height as usize {
        let lbl = if r == 0 {
            top_lbl
        } else if r + 1 == area.height as usize && area.height >= 2 {
            bot_lbl
        } else if r == mid_row && area.height >= 3 {
            mid_lbl
        } else {
            ""
        };
        let txt = if lbl.is_empty() {
            " ".repeat(w)
        } else {
            format!("{:>width$}", truncate_to_width(lbl, area.width), width = w)
        };
        lines.push(Line::from(Span::styled(txt, style)));
    }
    f.render_widget(Paragraph::new(lines), area);
}

/// Render a clean, edge-to-edge borderless 3-node link path pipeline:
/// `[● 本机 10.0.0.83] ━━━━ 3.9 ms ━━━━▶ [● 网关 10.0.0.1] ━━━━ 18.7 ms ━━━━▶ [● 外网 64.71.255.204]`
#[allow(clippy::too_many_arguments)]
fn render_stretched_topology_pipeline(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    q: &NetQualitySummary,
    gw_ip: &str,
    wan_ip: &str,
    iface: &str,
    zh: bool,
    theme: &Theme,
) {
    let online = !snap.net.local_ip.is_empty() && snap.net.local_ip != "Offline";
    let gw_ok = q.gateway_last_ms.is_some() || (online && q.probe_count == 0);
    let wan_ok = q.wan_last_ms.is_some() || (online && q.probe_count == 0);

    let host_lbl = if zh {
        format!("本机({}) {}", iface, snap.net.local_ip)
    } else {
        format!("Host({}) {}", iface, snap.net.local_ip)
    };
    let gw_lbl = if zh {
        format!("网关 {}", gw_ip)
    } else {
        format!("GW {}", gw_ip)
    };
    let wan_lbl = if zh {
        format!("外网 {}", wan_ip)
    } else {
        format!("WAN {}", wan_ip)
    };

    let (hop1_tag, hop1_c, hop1_ch) = match q.gateway_last_ms {
        Some(ms) if ms < 15.0 => (format!(" {:>4.1}ms ", ms), theme.green, '━'),
        Some(ms) if ms < 40.0 => (format!(" {:>4.1}ms ", ms), theme.amber, '━'),
        Some(ms) => (format!(" {:>4.0}ms ", ms), theme.red, '╌'),
        None if q.probe_count > 0 && q.gateway_last_ms.is_none() => (
            if zh { " 超时 ".to_string() } else { " Timeout ".to_string() },
            theme.red,
            '╌',
        ),
        None => ("  …  ".to_string(), theme.teal, '─'),
    };
    let (hop2_tag, hop2_c, hop2_ch) = match q.wan_last_ms {
        Some(ms) if ms < 60.0 => (format!(" {:>4.1}ms ", ms), theme.green, '━'),
        Some(ms) if ms < 120.0 => (format!(" {:>4.1}ms ", ms), theme.amber, '━'),
        Some(ms) => (format!(" {:>4.0}ms ", ms), theme.red, '╌'),
        None if q.probe_count > 0 => (
            if zh { " 超时 × ".to_string() } else { " Timeout × ".to_string() },
            theme.red,
            '╌',
        ),
        None => ("  …  ".to_string(), theme.blue, '─'),
    };

    let wan_c = if !online || (q.probe_count > 0 && q.wan_last_ms.is_none()) {
        theme.red
    } else if q.loss_pct >= 10.0 || q.wan_last_ms.unwrap_or(0.0) >= 100.0 {
        theme.amber
    } else {
        theme.green
    };

    // `[● label]` adds 4 cols (`[● ` + `]`), connectors add ` ━━...━━▶ ` (overhead = 3 cols for spaces + `▶`)
    let fixed_w = (4 + display_width(&host_lbl))
        + (4 + display_width(&gw_lbl))
        + (4 + display_width(&wan_lbl))
        + display_width(&hop1_tag)
        + display_width(&hop2_tag)
        + 6; // two connectors: leading space + `▶ ` each = 3 * 2 = 6

    let slack = area.width.saturating_sub(fixed_w);
    let c1_total = (slack / 2).max(2) as usize;
    let c2_total = (slack - (slack / 2)).max(2) as usize;
    let make_conn = |total: usize, ch: char, tag: &str| -> String {
        let left = total / 2;
        let right = total.saturating_sub(left).max(1);
        let l_dash: String = std::iter::repeat(ch).take(left).collect();
        let r_dash: String = std::iter::repeat(ch).take(right).collect();
        format!(" {}{}{}▶ ", l_dash, tag, r_dash)
    };

    let line = Line::from(vec![
        Span::styled("[", Style::default().fg(theme.border_focus)),
        Span::styled(
            if online { "● " } else { "○ " },
            Style::default()
                .fg(if online { theme.green } else { theme.red })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            host_lbl,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ),
        Span::styled("]", Style::default().fg(theme.border_focus)),
        Span::styled(
            make_conn(c1_total, hop1_ch, &hop1_tag),
            Style::default().fg(hop1_c).add_modifier(Modifier::BOLD),
        ),
        Span::styled("[", Style::default().fg(theme.teal)),
        Span::styled(
            if gw_ok { "● " } else { "▲ " },
            Style::default()
                .fg(if gw_ok { theme.teal } else { theme.amber })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            gw_lbl,
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ),
        Span::styled("]", Style::default().fg(theme.teal)),
        Span::styled(
            make_conn(c2_total, hop2_ch, &hop2_tag),
            Style::default().fg(hop2_c).add_modifier(Modifier::BOLD),
        ),
        Span::styled("[", Style::default().fg(wan_c)),
        Span::styled(
            if wan_ok { "● " } else { "× " },
            Style::default().fg(wan_c).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            wan_lbl,
            Style::default().fg(wan_c).add_modifier(Modifier::BOLD),
        ),
        Span::styled("]", Style::default().fg(wan_c)),
    ]);
    f.render_widget(Paragraph::new(line), area);
}

/// Render unified borderless-interior real-time network waveform suite:
/// 1. Download `↓` & Upload `↑` smooth Braille waveform + Y-axis scale + Peak/Avg summary
/// 2. Gateway vs WAN ping latency smooth curve + Y-axis scale + Jitter/Loss summary
/// 3. Wi-Fi RF signal (`dBm`) curve against `-70 dBm` threshold + SNR/Noise summary
#[allow(clippy::too_many_arguments)]
fn render_network_charts_and_topology(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    include_wifi_chart: bool,
) {
    let q = ctx.history.net_quality_summary();
    let gw_ip = ctx
        .wifi
        .and_then(|w| w.gateway_ip.as_deref())
        .or_else(|| ctx.devices.iter().find(|d| d.is_gateway).map(|d| d.ip.as_str()))
        .unwrap_or("-");
    let wan_ip = if !ctx.history.wan_target.is_empty() {
        ctx.history.wan_target.as_str()
    } else {
        ctx.wifi
            .and_then(|w| w.dns_servers.first().map(|s| s.as_str()))
            .unwrap_or("1.1.1.1")
    };

    let title_str = if zh {
        if narrow { " 实时网络曲线 " } else { " 实时网络监控图表 " }
    } else if narrow {
        " Live Net Graphs "
    } else {
        " Real-Time Network Telemetry "
    };

    let (diag_txt, diag_color) =
        evaluate_net_diagnosis(snap, ctx.wifi, &q, zh, narrow || area.width < 84, theme);

    let mut outer_block = Block::default()
        .title(Span::styled(
            title_str,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));

    let right_pill = if !include_wifi_chart {
        (format!(" {} ", diag_txt), diag_color)
    } else {
        (
            if zh {
                " 60 点滑动窗口 · ~1.2s/次 ".to_string()
            } else {
                " 60-sample window · ~1.2s probe ".to_string()
            },
            theme.text_muted,
        )
    };
    if !narrow && display_width(title_str) + display_width(&right_pill.0) + 4 <= area.width {
        outer_block = outer_block.title_top(
            Line::from(Span::styled(
                right_pill.0,
                Style::default()
                    .fg(right_pill.1)
                    .add_modifier(if !include_wifi_chart { Modifier::BOLD } else { Modifier::empty() }),
            ))
            .alignment(Alignment::Right),
        );
    }

    let inner = outer_block.inner(area);
    f.render_widget(outer_block, area);
    if inner.width < 16 || inner.height < 3 {
        return;
    }

    // On mid/narrow screens (or Ports tab), include 1-line link strip cleanly without duplicating top card's pipeline
    let need_topo_line = (!include_wifi_chart || narrow || area.width < 98) && inner.height >= 5;
    let topo_h: u16 = if need_topo_line { 1 } else { 0 };
    let vchunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(topo_h), Constraint::Min(3)])
        .split(inner);

    if topo_h == 1 {
        render_compact_topology_line(f, vchunks[0], snap, &q, gw_ip, wan_ip, narrow, zh, theme);
    }

    let chart_area = vchunks[1];
    if chart_area.height < 2 {
        return;
    }

    let live_rssi = ctx
        .history
        .latest_probe
        .wifi_rssi_dbm
        .or_else(|| ctx.wifi.and_then(|w| w.signal_dbm));
    let rssi_hist = ctx.history.wifi_rssi_ordered();
    let has_wifi_rf = include_wifi_chart && (live_rssi.is_some() || rssi_hist.iter().any(|&v| v < 0));

    if !narrow && chart_area.width >= 78 {
        if has_wifi_rf {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(34),
                    Constraint::Length(3),
                    Constraint::Percentage(33),
                    Constraint::Length(3),
                    Constraint::Percentage(33),
                ])
                .split(chart_area);
            render_throughput_subchart(f, cols[0], snap, ctx.history, &q, false, zh, theme);
            render_vdivider(
                f,
                Rect::new(cols[1].x + 1, cols[1].y, 1, cols[1].height),
                theme.border,
            );
            render_latency_subchart(f, cols[2], ctx.history, &q, false, zh, theme);
            render_vdivider(
                f,
                Rect::new(cols[3].x + 1, cols[3].y, 1, cols[3].height),
                theme.border,
            );
            render_wifi_rf_subchart(
                f,
                cols[4],
                ctx.wifi,
                ctx.history,
                &rssi_hist,
                live_rssi,
                false,
                zh,
                theme,
            );
        } else {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(50),
                    Constraint::Length(3),
                    Constraint::Percentage(50),
                ])
                .split(chart_area);
            render_throughput_subchart(f, cols[0], snap, ctx.history, &q, false, zh, theme);
            render_vdivider(
                f,
                Rect::new(cols[1].x + 1, cols[1].y, 1, cols[1].height),
                theme.border,
            );
            render_latency_subchart(f, cols[2], ctx.history, &q, false, zh, theme);
        }
    } else if chart_area.height >= 6 {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(chart_area);
        render_throughput_subchart(f, rows[0], snap, ctx.history, &q, true, zh, theme);
        if has_wifi_rf && q.probe_count == 0 {
            render_wifi_rf_subchart(
                f,
                rows[1],
                ctx.wifi,
                ctx.history,
                &rssi_hist,
                live_rssi,
                true,
                zh,
                theme,
            );
        } else {
            render_latency_subchart(f, rows[1], ctx.history, &q, true, zh, theme);
        }
    } else {
        render_throughput_subchart(f, chart_area, snap, ctx.history, &q, true, zh, theme);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_compact_topology_line(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    q: &NetQualitySummary,
    gw_ip: &str,
    wan_ip: &str,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    let gw_ms_s = q
        .gateway_last_ms
        .map(|m| format!("{:.1}ms", m))
        .unwrap_or_else(|| "…".to_string());
    let wan_ms_s = q
        .wan_last_ms
        .map(|m| format!("{:.1}ms", m))
        .unwrap_or_else(|| if q.probe_count > 0 { "×".to_string() } else { "…".to_string() });
    let wan_c = if q.wan_last_ms.is_none() && q.probe_count > 0 {
        theme.red
    } else {
        theme.green
    };
    let spans = if narrow || area.width < 52 {
        vec![
            Span::styled("● ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                if zh { "本机" } else { "Mac" },
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" ─{}▶ ", gw_ms_s), Style::default().fg(theme.teal)),
            Span::styled(
                if zh { "网关" } else { "GW" },
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" ─{}▶ ", wan_ms_s), Style::default().fg(wan_c)),
            Span::styled(
                if zh { "外网" } else { "WAN" },
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            ),
        ]
    } else if area.width < 76 {
        vec![
            Span::styled("● ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                snap.net.local_ip.as_str(),
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ─{}▶ ", gw_ms_s),
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} {}", if zh { "网关" } else { "GW" }, gw_ip),
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ─{}▶ ", wan_ms_s),
                Style::default().fg(wan_c).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                wan_ip,
                Style::default().fg(wan_c).add_modifier(Modifier::BOLD),
            ),
        ]
    } else {
        vec![
            Span::styled("● ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{} {}", if zh { "本机" } else { "Host" }, snap.net.local_ip),
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ━━ {} ━━▶ ", gw_ms_s),
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} {}", if zh { "网关" } else { "GW" }, gw_ip),
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ━━ {} ━━▶ ", wan_ms_s),
                Style::default().fg(wan_c).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} {}", if zh { "外网" } else { "WAN" }, wan_ip),
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            ),
        ]
    };
    f.render_widget(Paragraph::new(Line::from(spans)).alignment(Alignment::Center), area);
}

#[allow(clippy::too_many_arguments)]
fn render_throughput_subchart(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    q: &NetQualitySummary,
    compact: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.width < 8 || area.height == 0 {
        return;
    }
    let peak = q.down_peak_bps.max(q.up_peak_bps).max(16.0 * 1024.0);
    let title = if zh {
        if compact { "↓↑ 速率" } else { "↓↑ 实时流量" }
    } else if compact {
        "↓↑ Rate"
    } else {
        "↓↑ Throughput"
    };
    let right_hdr = if zh {
        format!("峰 {}", format_rate(peak))
    } else {
        format!("Pk {}", format_rate(peak))
    };

    let has_hdr = area.height >= 3;
    let has_ftr = area.height >= 2;
    let vrows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(if has_hdr { 1 } else { 0 }),
            Constraint::Min(1),
            Constraint::Length(if has_ftr { 1 } else { 0 }),
        ])
        .split(area);

    if has_hdr {
        super::super::cards::render_split_line(
            f,
            vrows[0],
            title,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            &right_hdr,
            Style::default().fg(theme.text_muted),
        );
    }

    let net_data = history.net_ordered();
    let canvas_area = vrows[1];
    let mirrored_scale = nice_io_scale(peak);
    if !compact && canvas_area.width >= 20 && canvas_area.height >= 3 {
        let y_axis_w: u16 = if canvas_area.width >= 30 { 7 } else { 0 };
        let plot_rect = Rect {
            x: canvas_area.x + y_axis_w,
            y: canvas_area.y,
            width: canvas_area.width.saturating_sub(y_axis_w),
            height: canvas_area.height,
        };
        let rx_lbl = if zh { "下载 RX" } else { "RX DOWN" };
        let tx_lbl = if zh { "上传 TX" } else { "TX UP" };
        render_mirrored_io_area_chart(
            f,
            plot_rect,
            Rect {
                x: canvas_area.x,
                y: canvas_area.y,
                width: y_axis_w,
                height: canvas_area.height,
            },
            &net_data,
            mirrored_scale,
            theme.blue,
            theme.amber,
            theme.chart_bg,
            theme.gridline,
            theme.text_muted,
            rx_lbl,
            tx_lbl,
            snap.net.down_bytes_per_sec,
            snap.net.up_bytes_per_sec,
        );
    } else {
        f.render_widget(
            DualSeriesBrailleChart {
                data: &net_data,
                min_scale: 16.0 * 1024.0,
                visible_floor: 128.0,
                primary_color: theme.blue,
                secondary_color: theme.amber,
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            canvas_area,
        );
    }

    if has_ftr {
        let left = Line::from(vec![
            Span::styled("■↓ ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                format_rate(snap.net.down_bytes_per_sec),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("  ■↑ ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(
                format_rate(snap.net.up_bytes_per_sec),
                Style::default().fg(theme.text_primary),
            ),
        ]);
        let avg_txt = if q.down_avg_bps >= 1024.0 || q.up_avg_bps >= 1024.0 {
            if zh {
                format!(
                    "均 ↓{} ↑{}",
                    format_rate_short(q.down_avg_bps),
                    format_rate_short(q.up_avg_bps)
                )
            } else {
                format!(
                    "Avg ↓{} ↑{}",
                    format_rate_short(q.down_avg_bps),
                    format_rate_short(q.up_avg_bps)
                )
            }
        } else {
            String::new()
        };
        if !avg_txt.is_empty() && vrows[2].width >= 32 {
            super::super::cards::render_split_line_widget(
                f,
                vrows[2],
                left,
                &avg_txt,
                Style::default().fg(theme.text_muted),
            );
        } else {
            f.render_widget(Paragraph::new(left), vrows[2]);
        }
    }
}

fn render_latency_subchart(
    f: &mut Frame,
    area: Rect,
    history: &TelemetryHistory,
    q: &NetQualitySummary,
    compact: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.width < 8 || area.height == 0 {
        return;
    }
    let ceil_ms = q.latency_peak_ms.max(30.0);
    let title = if zh {
        if compact { "⇄ 延迟" } else { "⇄ 延迟 (ms)" }
    } else if compact {
        "⇄ RTT"
    } else {
        "⇄ Latency (ms)"
    };
    let right_hdr = match q.wan_avg_ms {
        Some(avg) => {
            if zh {
                format!("均 {:.1} · 峰 {:.0}ms", avg, ceil_ms)
            } else {
                format!("Avg {:.1} · Pk {:.0}ms", avg, ceil_ms)
            }
        }
        None => format!("Max {:.0}ms", ceil_ms),
    };

    let has_hdr = area.height >= 3;
    let has_ftr = area.height >= 2;
    let vrows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(if has_hdr { 1 } else { 0 }),
            Constraint::Min(1),
            Constraint::Length(if has_ftr { 1 } else { 0 }),
        ])
        .split(area);

    if has_hdr {
        super::super::cards::render_split_line(
            f,
            vrows[0],
            title,
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            &right_hdr,
            Style::default().fg(theme.text_muted),
        );
    }

    let lat_data = history.net_latency_ordered();
    let canvas_area = vrows[1];
    if !compact && canvas_area.width >= 18 && canvas_area.height >= 2 {
        let rail_w = 5u16;
        let lr = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(8), Constraint::Length(rail_w)])
            .split(canvas_area);
        f.render_widget(
            LatencyBrailleChart {
                data: &lat_data,
                gw_color: theme.teal,
                wan_color: theme.amber,
                loss_color: theme.red,
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            lr[0],
        );
        let top_t = format!("{:.0}ms", ceil_ms);
        let mid_t = format!("{:.0}ms", ceil_ms * 0.5);
        render_y_scale_rail(f, lr[1], &top_t, &mid_t, "0ms", theme);
    } else {
        f.render_widget(
            LatencyBrailleChart {
                data: &lat_data,
                gw_color: theme.teal,
                wan_color: theme.amber,
                loss_color: theme.red,
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            canvas_area,
        );
    }

    if has_ftr {
        let gw_s = q
            .gateway_last_ms
            .map(|m| format!("{:.1}ms", m))
            .unwrap_or_else(|| "-".to_string());
        let wan_s = q
            .wan_last_ms
            .map(|m| format!("{:.1}ms", m))
            .unwrap_or_else(|| if q.probe_count > 0 { "×".to_string() } else { "…".to_string() });
        let left = Line::from(vec![
            Span::styled(
                if zh { "■网关 " } else { "■GW " },
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ),
            Span::styled(gw_s.clone(), Style::default().fg(theme.text_primary)),
            Span::styled(
                if zh { "  ■外网 " } else { "  ■WAN " },
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            ),
            Span::styled(wan_s.clone(), Style::default().fg(theme.text_primary)),
        ]);
        let left_w = display_width(if zh { "■网关 " } else { "■GW " })
            + display_width(&gw_s)
            + display_width(if zh { "  ■外网 " } else { "  ■WAN " })
            + display_width(&wan_s);
        let right_stats = match q.jitter_ms {
            Some(j) => format!("±{:.1}ms {:.0}%", j, q.loss_pct),
            None => format!("{:.0}%L", q.loss_pct),
        };
        let right_w = display_width(&right_stats);
        if vrows[2].width >= left_w + right_w + 2 {
            super::super::cards::render_split_line_widget(
                f,
                vrows[2],
                left,
                &right_stats,
                Style::default().fg(if q.loss_pct > 0.5 { theme.red } else { theme.text_muted }),
            );
        } else {
            f.render_widget(Paragraph::new(left), vrows[2]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_wifi_rf_subchart(
    f: &mut Frame,
    area: Rect,
    wifi: Option<&WifiStatus>,
    history: &TelemetryHistory,
    rssi_hist: &[i16],
    live_rssi: Option<i32>,
    compact: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.width < 8 || area.height == 0 {
        return;
    }
    let title = if zh {
        if compact { "〰 信号" } else { "〰 Wi-Fi 信号" }
    } else if compact {
        "〰 RSSI"
    } else {
        "〰 Wi-Fi RSSI"
    };
    let (badge, sig_c) = match live_rssi {
        Some(s) if s >= -55 => (
            if zh { format!("{} dBm 极佳", s) } else { format!("{} dBm Exc", s) },
            theme.green,
        ),
        Some(s) if s >= -70 => (
            if zh { format!("{} dBm 良好", s) } else { format!("{} dBm Good", s) },
            theme.teal,
        ),
        Some(s) if s >= -80 => (
            if zh { format!("{} dBm 一般", s) } else { format!("{} dBm Fair", s) },
            theme.amber,
        ),
        Some(s) => (
            if zh { format!("{} dBm 较弱", s) } else { format!("{} dBm Weak", s) },
            theme.red,
        ),
        None => (String::new(), theme.text_muted),
    };

    let has_hdr = area.height >= 3;
    let has_ftr = area.height >= 2;
    let vrows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(if has_hdr { 1 } else { 0 }),
            Constraint::Min(1),
            Constraint::Length(if has_ftr { 1 } else { 0 }),
        ])
        .split(area);

    if has_hdr {
        super::super::cards::render_split_line(
            f,
            vrows[0],
            title,
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            &badge,
            Style::default().fg(sig_c).add_modifier(Modifier::BOLD),
        );
    }

    let canvas_area = vrows[1];
    if !compact && canvas_area.width >= 18 && canvas_area.height >= 2 {
        let rail_w = 4u16;
        let lr = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(8), Constraint::Length(rail_w)])
            .split(canvas_area);
        f.render_widget(
            WifiSignalChart {
                data: rssi_hist,
                fallback_dbm: live_rssi,
                excellent_color: theme.green,
                good_color: theme.teal,
                fair_color: theme.amber,
                weak_color: theme.red,
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            lr[0],
        );
        render_y_scale_rail(f, lr[1], "-30", "-60", "-90", theme);
    } else {
        f.render_widget(
            WifiSignalChart {
                data: rssi_hist,
                fallback_dbm: live_rssi,
                excellent_color: theme.green,
                good_color: theme.teal,
                fair_color: theme.amber,
                weak_color: theme.red,
                bg: theme.chart_bg,
                gridline: theme.gridline,
            },
            canvas_area,
        );
    }

    if has_ftr {
        let q = history.net_quality_summary();
        let noise = history
            .latest_probe
            .wifi_noise_dbm
            .or_else(|| wifi.and_then(|w| w.noise_dbm));
        let snr = match (live_rssi, noise) {
            (Some(s), Some(n)) => Some((s - n).max(0)),
            _ => wifi.and_then(|w| w.snr_db()),
        };
        let mut left_spans = Vec::with_capacity(3);
        if let Some(snr_v) = snr {
            left_spans.push(Span::styled(
                format!("SNR {} dB", snr_v),
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ));
        }
        if let Some(n) = noise {
            if !left_spans.is_empty() {
                left_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
            }
            left_spans.push(Span::styled(
                if zh { format!("底噪 {}dBm", n) } else { format!("Noise {}dBm", n) },
                Style::default().fg(theme.text_muted),
            ));
        }
        let range_txt = match (q.rssi_min_dbm, q.rssi_max_dbm) {
            (Some(mn), Some(mx)) if mn != mx => format!("{}..{} dBm", mn, mx),
            (Some(mn), Some(_)) => {
                if zh {
                    format!("稳定 {} dBm", mn)
                } else {
                    format!("Steady {} dBm", mn)
                }
            }
            _ => String::new(),
        };
        if !range_txt.is_empty() && vrows[2].width >= 30 {
            super::super::cards::render_split_line_widget(
                f,
                vrows[2],
                Line::from(left_spans),
                &range_txt,
                Style::default().fg(theme.text_muted),
            );
        } else {
            f.render_widget(Paragraph::new(Line::from(left_spans)), vrows[2]);
        }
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
        (snap.net.interfaces.len() as u16 + 1).clamp(3, 6)
    };
    let guide_h = if narrow {
        if area.height >= 20 { 4 } else { 0 }
    } else if area.height >= 16 {
        4
    } else {
        0
    };
    let chart_h = if area.height >= 26 {
        if ctx.chart_expanded {
            (area.height * 60 / 100).clamp(16, 26)
        } else if area.height >= 32 {
            (area.height * 46 / 100).clamp(14, 20)
        } else {
            11
        }
    } else {
        0
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(chart_h),
            Constraint::Length(if_h),
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(guide_h),
        ])
        .split(area);

    if chunks[0].height >= 6 {
        render_network_charts_and_topology(f, chunks[0], snap, ctx, narrow, zh, theme, false);
    }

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
        f.render_widget(if_table, chunks[1]);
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
        f.render_widget(if_table, chunks[1]);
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
    f.render_widget(Paragraph::new(sub_hdr), chunks[2]);

    let table_area = chunks[3];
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

    if chunks[4].height >= 3 {
        let guide_block = Block::default()
            .title(Span::styled(
                if zh { " 参数说明 " } else { " Parameter Guide " },
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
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
                if let Some(bat) = d.battery_summary() {
                    l2.push(Span::styled(if zh { "电量 " } else { "Batt " }, Style::default().fg(theme.text_muted)));
                    l2.push(Span::styled(bat, Style::default().fg(bt_battery_color(d, theme)).add_modifier(Modifier::BOLD)));
                }
                if let Some(hz) = d.polling_hz() {
                    if !l2.is_empty() {
                        l2.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
                    }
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
    if let Some(mon) = ctx.io_monitor {
        render_io_monitor_view(f, area, snap, mon, narrow, zh, theme);
        return;
    }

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
    let stor_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Storage).count();
    let usb_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Usb && !d.is_hub).count();
    let hub_n = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Usb && d.is_hub).count();
    let tb_active = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Thunderbolt && d.connected).count();
    let tb_total = io.devices.iter().filter(|d| d.kind == IoDeviceKind::Thunderbolt).count();
    let eth_up = snap.net.interfaces.iter().filter(|i| i.is_up && i.name.starts_with("en")).count();

    let sum_line = if zh {
        Line::from(vec![
            Span::styled("硬盘 ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", stor_n), Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("  │  显示 ", Style::default().fg(theme.text_muted)),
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
            Span::styled("SSD ", Style::default().fg(theme.text_muted)),
            Span::styled(format!("{}", stor_n), Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("  │  Disp ", Style::default().fg(theme.text_muted)),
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
                    IoDeviceKind::Storage => if d.is_external { theme.amber } else { theme.green },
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
                Constraint::Length(5),
                Constraint::Min(26),
                Constraint::Length(12),
                Constraint::Length(11),
                Constraint::Length(17),
                Constraint::Min(18),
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
            let can_mon = d.supports_throughput_monitor();
            if !d.detail.is_empty() || d.vendor.is_some() {
                let mut spans = vec![
                    Span::styled(if zh { "厂商 " } else { "Vendor " }, Style::default().fg(theme.text_muted)),
                    Span::styled(d.vendor.as_deref().unwrap_or("-"), Style::default().fg(theme.text_primary)),
                    Span::styled("  │  ", Style::default().fg(theme.text_muted)),
                    Span::styled(if d.detail.is_empty() { "-" } else { &d.detail }, Style::default().fg(theme.text_muted)),
                ];
                if can_mon {
                    spans.push(Span::styled("  │  ", Style::default().fg(theme.text_muted)));
                    spans.push(Span::styled(
                        if d.kind == IoDeviceKind::Usb {
                            if zh { "⏎ Enter 监测网卡流量" } else { "⏎ Enter to monitor NIC" }
                        } else if zh {
                            "⏎ Enter 监测速率 / 功耗 / 温度"
                        } else {
                            "⏎ Enter for rate / power / temp"
                        },
                        Style::default().fg(theme.green),
                    ));
                }
                lines.push(Line::from(spans));
            } else if can_mon {
                lines.push(Line::from(Span::styled(
                    if zh {
                        "⏎ 按 Enter 或再次点击此行，进入实时速率 / 功耗 / 温度监测"
                    } else {
                        "⏎ Press Enter or click row again for live rate / power / temp monitor"
                    },
                    Style::default().fg(theme.green),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    if zh {
                        "该外设为常规连接设备，无读写吞吐监测指标（请选择硬盘、雷电总线或 USB 网卡）"
                    } else {
                        "Standard peripheral (no throughput counters; select a drive, TB bus, or USB NIC)"
                    },
                    Style::default().fg(theme.text_muted),
                )));
            }
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), di);
        }
    }
}

fn format_io_latency_us(us_opt: Option<f64>) -> String {
    match us_opt {
        Some(us) if us >= 1000.0 => format!("{:.2} ms", us / 1000.0),
        Some(us) if us > 0.0 => format!("{:.0} μs", us),
        _ => "-".to_string(),
    }
}

fn format_nvme_watts(w: f32) -> String {
    if w >= 0.1 {
        format!("{:.2}W", w)
    } else {
        format!("{:.4}W", w)
    }
}

fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_tb_or_gb(tb_opt: Option<f64>) -> String {
    match tb_opt {
        Some(tb) if tb >= 1.0 => format!("{:.2}T", tb),
        Some(tb) => format!("{:.0}G", tb * 1000.0),
        None => "-".to_string(),
    }
}

fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

fn render_io_monitor_view(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    mon: &IoMonitorViewData,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    let hdr_h = if narrow { 5 } else { 4 };
    let kpi_h = if narrow { 9 } else { 7 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(hdr_h),
            Constraint::Length(kpi_h),
            Constraint::Min(6),
        ])
        .split(area);

    // 1. Device Identity Header
    let hdr_block = Block::default()
        .title(Span::styled(
            if zh { " 监测目标与总线状态 " } else { " Monitored Interface " },
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let hi = hdr_block.inner(chunks[0]);
    f.render_widget(hdr_block, chunks[0]);

    let (dot_col, status_s) = if mon.is_waiting_for_device {
        (theme.amber, if zh { "等待外置硬盘接入..." } else { "Waiting for drive..." })
    } else if mon.is_network_fallback {
        (theme.teal, if zh { "网卡实时流量监测" } else { "Live NIC Throughput" })
    } else if mon.bsd_name.is_some() {
        (theme.green, if zh { "实时采集 (IOKit)" } else { "Live IOKit" })
    } else {
        (theme.text_muted, if zh { "仅规格参考" } else { "Spec Reference" })
    };
    let bsd_lbl = mon.bsd_name.as_deref().unwrap_or("-");
    let cap_lbl = mon
        .capacity_bytes
        .map(format_bytes_human)
        .unwrap_or_else(|| mon.link_spec.clone());
    let loc_tag = if mon.is_external {
        if zh { "外置" } else { "External" }
    } else if mon.bsd_name.is_some() {
        if zh { "内置" } else { "Internal" }
    } else {
        mon.kind_label.as_str()
    };

    let vendor_lbl = mon.vendor_name.as_deref().unwrap_or("-");
    let fw_lbl = mon.firmware_rev.as_deref().unwrap_or("-");
    let sn_lbl = mon.serial_number.as_deref().unwrap_or("-");
    let (pwr_badge, pwr_col) = match (mon.power_state_cur, mon.power_state_max) {
        (Some(cur), Some(max)) if cur >= max => (
            if zh {
                format!("● 正常供电 (PS {}/{})", cur, max)
            } else {
                format!("● Powered (PS {}/{})", cur, max)
            },
            theme.green,
        ),
        (Some(cur), Some(max)) if cur > 0 => (
            if zh {
                format!("◐ 节能待机 (PS {}/{})", cur, max)
            } else {
                format!("◐ Low Power (PS {}/{})", cur, max)
            },
            theme.amber,
        ),
        (Some(cur), Some(max)) => (
            if zh {
                format!("○ 休眠省电 (PS {}/{})", cur, max)
            } else {
                format!("○ Sleeping (PS {}/{})", cur, max)
            },
            theme.text_muted,
        ),
        _ if mon.is_waiting_for_device => (
            if zh { "○ 未接入供电".to_string() } else { "○ Unplugged".to_string() },
            theme.text_muted,
        ),
        _ => (
            if zh { "● 已通电".to_string() } else { "● Active".to_string() },
            theme.green,
        ),
    };

    let hdr_lines = if narrow {
        vec![
            Line::from(vec![
                Span::styled("● ", Style::default().fg(dot_col)),
                Span::styled(
                    truncate_to_width(&mon.device_name, hi.width.saturating_sub(4)),
                    Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled(format!("{} · {} · {}", mon.transport, cap_lbl, bsd_lbl), Style::default().fg(theme.teal)),
                Span::styled(format!("  [{}]", loc_tag), Style::default().fg(theme.amber)),
            ]),
            Line::from(vec![
                Span::styled(
                    truncate_to_width(
                        &format!("{} {} · FW {}", if zh { "厂商" } else { "Mfr" }, vendor_lbl, fw_lbl),
                        hi.width.saturating_sub(display_width(&pwr_badge) + 3),
                    ),
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(" · ", Style::default().fg(theme.border)),
                Span::styled(pwr_badge, Style::default().fg(pwr_col).add_modifier(Modifier::BOLD)),
            ]),
        ]
    } else {
        vec![
            Line::from(vec![
                Span::styled("● ", Style::default().fg(dot_col)),
                Span::styled(
                    &mon.device_name,
                    Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                ),
                Span::styled("  │  ", Style::default().fg(theme.border)),
                Span::styled(&mon.transport, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  │  {}  │  ", cap_lbl), Style::default().fg(theme.teal)),
                Span::styled(format!("{} ({})", bsd_lbl, loc_tag), Style::default().fg(theme.amber)),
                Span::styled("  │  ", Style::default().fg(theme.border)),
                Span::styled(status_s, Style::default().fg(dot_col)),
            ]),
            Line::from(vec![
                Span::styled(if zh { "制造厂商 " } else { "Vendor " }, Style::default().fg(theme.text_muted)),
                Span::styled(vendor_lbl, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("  │  ", Style::default().fg(theme.border)),
                Span::styled(if zh { "固件 " } else { "FW " }, Style::default().fg(theme.text_muted)),
                Span::styled(fw_lbl, Style::default().fg(theme.teal)),
                Span::styled("  │  ", Style::default().fg(theme.border)),
                Span::styled(if zh { "序列号 " } else { "S/N " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(sn_lbl, hi.width.saturating_sub(display_width(&pwr_badge) + 52)),
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled("  │  ", Style::default().fg(theme.border)),
                Span::styled(if zh { "供电 " } else { "Power " }, Style::default().fg(theme.text_muted)),
                Span::styled(pwr_badge, Style::default().fg(pwr_col).add_modifier(Modifier::BOLD)),
            ]),
        ]
    };
    f.render_widget(Paragraph::new(hdr_lines), hi);

    // 2. Body: Live Telemetry KPIs + Waveform OR Full Drive Anatomy / Partition Tree
    if mon.show_layout && mon.bsd_name.is_some() {
        let lower_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6)])
            .split(chunks[1].union(chunks[2]));
        render_io_drive_layout_view(f, lower_chunks[0], snap, mon, narrow, zh, theme);
        return;
    }

    // Three KPI Cards: Speed/IOPS, Temperature/SMART, Power Reference
    let kpi_rects = if narrow {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Length(3),
                Constraint::Length(3),
            ])
            .split(chunks[1])
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Ratio(32, 100),
                Constraint::Ratio(32, 100),
                Constraint::Ratio(36, 100),
            ])
            .split(chunks[1])
    };

    // KPI 1: Transfer Rate / IOPS / Latency (or NIC RX/TX)
    let rate_block = Block::default()
        .title(Span::styled(
            if mon.is_network_fallback {
                if zh { " 网卡实时流量 (RX/TX) " } else { " NIC Traffic (RX/TX) " }
            } else if zh {
                " 传输速率 (R/W) "
            } else {
                " Throughput (R/W) "
            },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.teal))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let ri = rate_block.inner(kpi_rects[0]);
    f.render_widget(rate_block, kpi_rects[0]);

    let rate_lines = if narrow {
        vec![Line::from(vec![
            Span::styled("↓", Style::default().fg(theme.blue)),
            Span::styled(format_rate_short(mon.read_bps), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled("  ↑", Style::default().fg(theme.amber)),
            Span::styled(format_rate_short(mon.write_bps), Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("  峰↓{} ↑{}", format_rate_short(mon.peak_read_bps), format_rate_short(mon.peak_write_bps)),
                Style::default().fg(theme.text_muted),
            ),
        ])]
    } else if mon.is_network_fallback {
        vec![
            Line::from(vec![
                Span::styled(if zh { "下行 ↓ " } else { "RX ↓  " }, Style::default().fg(theme.blue)),
                Span::styled(format_rate(mon.read_bps), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ({} {})", if zh { "峰" } else { "pk" }, format_rate_short(mon.peak_read_bps)), Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled(if zh { "上行 ↑ " } else { "TX ↑  " }, Style::default().fg(theme.amber)),
                Span::styled(format_rate(mon.write_bps), Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ({} {})", if zh { "峰" } else { "pk" }, format_rate_short(mon.peak_write_bps)), Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                format!(
                    "{} ↓{} ↑{}",
                    if zh { "累计" } else { "Total" },
                    format_bytes_human(mon.total_read_bytes),
                    format_bytes_human(mon.total_write_bytes),
                ),
                Style::default().fg(theme.text_muted),
            )),
        ]
    } else {
        vec![
            Line::from(vec![
                Span::styled(if zh { "读 ↓ " } else { "Read  ↓ " }, Style::default().fg(theme.blue)),
                Span::styled(format_rate(mon.read_bps), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ({} {})", if zh { "峰" } else { "pk" }, format_rate_short(mon.peak_read_bps)), Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled(if zh { "写 ↑ " } else { "Write ↑ " }, Style::default().fg(theme.amber)),
                Span::styled(format_rate(mon.write_bps), Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ({} {})", if zh { "峰" } else { "pk" }, format_rate_short(mon.peak_write_bps)), Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled(
                    format!("IOPS  R:{:.0}  W:{:.0}", mon.read_iops, mon.write_iops),
                    Style::default().fg(theme.text_primary),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    format!(
                        "{}  R:{}  W:{}",
                        if zh { "延迟" } else { "Lat" },
                        format_io_latency_us(mon.avg_read_us),
                        format_io_latency_us(mon.avg_write_us),
                    ),
                    Style::default().fg(theme.text_muted),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    truncate_to_width(
                        &format!(
                            "{} ↓{} ↑{} · E{}/R{}",
                            if zh { "累计" } else { "Sum" },
                            format_bytes_human(mon.total_read_bytes).replace(' ', ""),
                            format_bytes_human(mon.total_write_bytes).replace(' ', ""),
                            mon.errors,
                            mon.retries,
                        ),
                        ri.width,
                    ),
                    Style::default().fg(if mon.errors > 0 { theme.red } else { theme.text_muted }),
                ),
            ]),
        ]
    };
    f.render_widget(Paragraph::new(rate_lines), ri);

    // KPI 2: Temperature & NVMe SMART Health
    let has_native_smart = mon.smart.health_pct.is_some()
        || mon.smart.written_tb.is_some()
        || mon.smart.read_tb.is_some()
        || mon.smart.power_on_hours.is_some();
    let temp_col = match mon.smart.temp_c {
        Some(t) if t >= 60.0 => theme.red,
        Some(t) if t >= 45.0 => theme.amber,
        Some(_) => theme.green,
        None => theme.text_muted,
    };
    let temp_tag = match (mon.smart.temp_c, zh) {
        (Some(t), true) if t >= 60.0 => " · 偏高",
        (Some(t), true) if t >= 45.0 => " · 正常",
        (Some(_), true) => " · 清凉",
        (Some(t), false) if t >= 60.0 => " · Hot",
        (Some(t), false) if t >= 45.0 => " · Warm",
        (Some(_), false) => " · Cool",
        (None, _) => "",
    };
    let temp_title = if has_native_smart {
        if zh { " 温度与健康 (NVMe SMART) " } else { " Temp & Health (NVMe SMART) " }
    } else if mon.smart.temp_c.is_some() {
        if zh { " 温度与健康 (NAND) " } else { " Temp & Health (NAND) " }
    } else if zh {
        " 温度与健康 (无 SMART) "
    } else {
        " Temp & Health (No SMART) "
    };
    let temp_block = Block::default()
        .title(Span::styled(
            temp_title,
            Style::default().fg(temp_col).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let ti = temp_block.inner(kpi_rects[1]);
    f.render_widget(temp_block, kpi_rects[1]);

    let active_sensors: Vec<String> = mon
        .smart
        .sensors_c
        .iter()
        .enumerate()
        .filter_map(|(idx, &v)| v.map(|t| format!("S{} {:.0}°C", idx + 1, t)))
        .collect();

    let temp_lines = if mon.smart.temp_c.is_none() && mon.smart.health_pct.is_none() {
        let msg = if mon.is_waiting_for_device {
            if zh { "插入雷电/USB4 硬盘盒后自动读取" } else { "Plug TB/USB4 drive to read SMART" }
        } else if mon.bsd_name.is_some() {
            if zh { "未透传 NVMe SMART（桥接限制）" } else { "NVMe SMART not exposed" }
        } else {
            if zh { "该外设无独立温度传感器" } else { "No thermal sensor on device" }
        };
        if narrow {
            vec![Line::from(Span::styled(msg, Style::default().fg(theme.text_muted)))]
        } else {
            vec![
                Line::from(Span::styled(
                    if zh { "复合温度  -" } else { "Composite  -" },
                    Style::default().fg(theme.text_muted),
                )),
                Line::from(Span::styled(msg, Style::default().fg(theme.text_muted))),
                Line::from(Span::styled(
                    truncate_to_width(
                        if zh { "USB4/雷电直通 PCIe 可直读温度" } else { "TB/USB4 PCIe exposes SMART" },
                        ti.width,
                    ),
                    Style::default().fg(theme.text_muted),
                )),
            ]
        }
    } else if narrow {
        vec![Line::from(vec![
            Span::styled(
                mon.smart.temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into()),
                Style::default().fg(temp_col).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "  {} {}%",
                    if zh { "健康" } else { "HP" },
                    mon.smart.health_pct.map(|h| h.to_string()).unwrap_or_else(|| "-".into())
                ),
                Style::default().fg(theme.green),
            ),
        ])]
    } else {
        let sensor_line = if active_sensors.is_empty() {
            Line::from(vec![
                Span::styled(if zh { "传感器    " } else { "Sensors   " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(
                        if zh { "固件仅上报复合温度" } else { "Single composite sensor" },
                        ti.width.saturating_sub(10),
                    ),
                    Style::default().fg(theme.text_muted),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled(if zh { "传感器    " } else { "Sensors   " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&active_sensors.join(" · "), ti.width.saturating_sub(10)),
                    Style::default().fg(theme.text_primary),
                ),
            ])
        };

        let health_spare = match (mon.smart.available_spare_pct, mon.smart.spare_threshold_pct) {
            (Some(sp), Some(th)) => {
                if zh {
                    format!(" · 备用 {}% (≥{}%)", sp, th)
                } else {
                    format!(" · Spare {}% (≥{}%)", sp, th)
                }
            }
            (Some(sp), None) => {
                if zh {
                    format!(" · 备用 {}%", sp)
                } else {
                    format!(" · Spare {}%", sp)
                }
            }
            _ => String::new(),
        };
        let warn_flag = mon.smart.critical_warning.unwrap_or(0);
        let warn_tag = if warn_flag != 0 {
            format!(" · CW:0x{:02x}", warn_flag)
        } else {
            String::new()
        };
        let mut ls = vec![
            Line::from(vec![
                Span::styled(if zh { "复合温度  " } else { "Composite " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    mon.smart.temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into()),
                    Style::default().fg(temp_col).add_modifier(Modifier::BOLD),
                ),
                Span::styled(temp_tag, Style::default().fg(temp_col)),
                Span::styled(warn_tag, Style::default().fg(theme.red).add_modifier(Modifier::BOLD)),
            ]),
            sensor_line,
            Line::from(vec![
                Span::styled(if zh { "健康度    " } else { "Health    " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    mon.smart.health_pct.map(|h| format!("{}%", h)).unwrap_or_else(|| "-".into()),
                    Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
                ),
                Span::styled(health_spare, Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled(
                    truncate_to_width(
                        &format!(
                            "TBW  R:{} / W:{}",
                            format_tb_or_gb(mon.smart.read_tb),
                            format_tb_or_gb(mon.smart.written_tb),
                        ),
                        ti.width,
                    ),
                    Style::default().fg(theme.text_muted),
                ),
            ]),
        ];
        if mon.smart.power_cycles.is_some()
            || mon.smart.unsafe_shutdowns.is_some()
            || mon.smart.media_errors.is_some()
        {
            let poh_s = mon.smart.power_on_hours.map(|h| format!("{}h", h)).unwrap_or_else(|| "-".into());
            let cyc_s = mon.smart.power_cycles.map(|c| c.to_string()).unwrap_or_else(|| "-".into());
            let unsf_s = mon.smart.unsafe_shutdowns.map(|u| u.to_string()).unwrap_or_else(|| "-".into());
            let err_s = mon.smart.media_errors.unwrap_or(0).saturating_add(mon.smart.error_log_entries.unwrap_or(0));
            let err_col = if err_s > 0 { theme.red } else { theme.text_muted };
            let summary = if zh {
                format!("通电 {} · {}次 · 异常{} · ", poh_s, cyc_s, unsf_s)
            } else {
                format!("POH {} · Cyc {} · Unsf {} · ", poh_s, cyc_s, unsf_s)
            };
            ls.push(Line::from(vec![
                Span::styled(
                    truncate_to_width(&summary, ti.width.saturating_sub(6)),
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(
                    format!("{}{}", if zh { "错" } else { "E" }, err_s),
                    Style::default().fg(err_col),
                ),
            ]));
        } else if let Some(poh) = mon.smart.power_on_hours {
            ls.push(Line::from(Span::styled(
                format!("{}: {} h", if zh { "通电时间" } else { "Power-On" }, poh),
                Style::default().fg(theme.text_muted),
            )));
        } else if !mon.is_external && mon.smart.health_pct.is_none() {
            ls.push(Line::from(Span::styled(
                truncate_to_width(
                    if zh { "温度取自 NAND 传感器 (IOHID)" } else { "Temp via NAND sensor (IOHID)" },
                    ti.width,
                ),
                Style::default().fg(theme.text_muted),
            )));
        }
        ls
    };
    f.render_widget(Paragraph::new(temp_lines), ti);

    // KPI 3: NVMe Identify Controller Specs & Power States (native IOKit, zero smartctl)
    let has_specs = mon.nvme_specs.is_some();
    let pwr_block = Block::default()
        .title(Span::styled(
            if has_specs {
                if zh { " NVMe 规格与功耗 " } else { " NVMe Specs & Power " }
            } else if zh {
                " 功耗参考 (SMC) "
            } else {
                " Power Ref (SMC) "
            },
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let pi = pwr_block.inner(kpi_rects[2]);
    f.render_widget(pwr_block, kpi_rects[2]);

    let int_w_s = mon
        .internal_ssd_power_w
        .map(|w| format!("{:.2}W", w))
        .unwrap_or_else(|| "-".to_string());

    let pwr_lines = if narrow {
        let mut spans = Vec::new();
        if let Some(ref specs) = mon.nvme_specs {
            if let Some(ref ver) = specs.nvme_version {
                spans.push(Span::styled(format!("NVMe {} ", ver), Style::default().fg(theme.teal)));
            }
            if let Some(ps0) = specs.power_states.first() {
                spans.push(Span::styled(
                    format!("PS0 {} ", format_nvme_watts(ps0.max_watts)),
                    Style::default().fg(theme.amber),
                ));
            }
        }
        spans.push(Span::styled(
            if zh { "内置SSD " } else { "Int SSD " },
            Style::default().fg(theme.text_muted),
        ));
        spans.push(Span::styled(
            int_w_s,
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ));
        vec![Line::from(spans)]
    } else if let Some(ref specs) = mon.nvme_specs {
        let mut id_parts = Vec::new();
        if let Some(ref ver) = specs.nvme_version {
            id_parts.push(format!("NVMe {}", ver));
        }
        if let Some(vid) = specs.pci_vendor_id {
            id_parts.push(format!("VID 0x{:04x}", vid));
        }
        if let Some(oui) = specs.ieee_oui {
            id_parts.push(format!("OUI {:06x}", oui));
        }
        let mut cap_parts = Vec::new();
        if let Some(pages) = specs.max_transfer_pages {
            cap_parts.push(format!("{} Pages", pages));
        }
        if let Some(ns) = specs.num_namespaces {
            cap_parts.push(format!("NS {}", ns));
        }
        if let Some(cid) = specs.controller_id {
            cap_parts.push(format!("ID {}", cid));
        }
        let temp_thr = match (specs.warn_temp_c, specs.crit_temp_c) {
            (Some(w), Some(c)) => {
                if zh {
                    format!("警告 {}°C · 临界 {}°C", w, c)
                } else {
                    format!("Warn {}°C · Crit {}°C", w, c)
                }
            }
            (Some(w), None) => format!("{} {}°C", if zh { "警告" } else { "Warn" }, w),
            _ => "-".to_string(),
        };
        let ps_summary = if let Some(ps0) = specs.power_states.first() {
            let act_s = ps0
                .active_watts
                .map(|a| {
                    if zh {
                        format!("(活{})", format_nvme_watts(a))
                    } else {
                        format!("(act {})", format_nvme_watts(a))
                    }
                })
                .unwrap_or_default();
            if zh {
                format!("PS0 {}{} · {}档", format_nvme_watts(ps0.max_watts), act_s, specs.power_states.len())
            } else {
                format!("PS0 {}{} · {} PS", format_nvme_watts(ps0.max_watts), act_s, specs.power_states.len())
            }
        } else {
            "-".to_string()
        };
        let bottom_line = if !mon.is_external && mon.internal_ssd_power_w.is_some() {
            Line::from(vec![
                Span::styled(if zh { "内置SSD   " } else { "Int SSD   " }, Style::default().fg(theme.text_muted)),
                Span::styled(int_w_s, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled("  (SMC PH*R)", Style::default().fg(theme.teal)),
            ])
        } else if mon.smart.host_read_cmds.is_some() || mon.smart.host_write_cmds.is_some() {
            let rc = mon.smart.host_read_cmds.map(format_compact_count).unwrap_or_else(|| "-".into());
            let wc = mon.smart.host_write_cmds.map(format_compact_count).unwrap_or_else(|| "-".into());
            let busy = mon.smart.controller_busy_mins.map(|m| format!(" · {}{}", if zh { "忙" } else { "B:" }, format!("{}m", m))).unwrap_or_default();
            Line::from(Span::styled(
                truncate_to_width(
                    &format!("{} R:{} W:{}{}", if zh { "命令" } else { "Cmd" }, rc, wc, busy),
                    pi.width,
                ),
                Style::default().fg(theme.text_muted),
            ))
        } else if let Some(slots) = specs.fw_slots {
            Line::from(Span::styled(
                truncate_to_width(
                    &if zh {
                        format!(
                            "固件槽位  {} 槽{}",
                            slots,
                            if specs.fw_no_reset { " · 免重启" } else { "" }
                        )
                    } else {
                        format!(
                            "FW Slots  {}{}",
                            slots,
                            if specs.fw_no_reset { " · No Reset" } else { "" }
                        )
                    },
                    pi.width,
                ),
                Style::default().fg(theme.text_muted),
            ))
        } else {
            Line::from(Span::styled(
                if zh { "按 [p] 查看完整档位表" } else { "Press [p] for full PS table" },
                Style::default().fg(theme.text_muted),
            ))
        };

        let mut lines = vec![Line::from(Span::styled(
            truncate_to_width(&id_parts.join(" · "), pi.width),
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))];
        if !cap_parts.is_empty() {
            lines.push(Line::from(vec![
                Span::styled(if zh { "传输上限  " } else { "Transfer  " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&cap_parts.join(" · "), pi.width.saturating_sub(10)),
                    Style::default().fg(theme.text_primary),
                ),
            ]));
        }
        if specs.warn_temp_c.is_some() || specs.crit_temp_c.is_some() {
            lines.push(Line::from(vec![
                Span::styled(if zh { "温度阈值  " } else { "Temp Thr  " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&temp_thr, pi.width.saturating_sub(10)),
                    Style::default().fg(theme.amber),
                ),
            ]));
        }
        if !specs.power_states.is_empty() {
            lines.push(Line::from(vec![
                Span::styled(if zh { "功耗档位  " } else { "Power St  " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&ps_summary, pi.width.saturating_sub(10)),
                    Style::default().fg(theme.text_primary),
                ),
            ]));
        }
        if let Some(slots) = specs.fw_slots {
            if lines.len() < 4 {
                lines.push(Line::from(Span::styled(
                    truncate_to_width(
                        &if zh {
                            format!(
                                "固件槽位  {} 槽{}",
                                slots,
                                if specs.fw_no_reset { " · 免重启" } else { "" }
                            )
                        } else {
                            format!(
                                "FW Slots  {}{}",
                                slots,
                                if specs.fw_no_reset { " · No Reset" } else { "" }
                            )
                        },
                        pi.width,
                    ),
                    Style::default().fg(theme.text_muted),
                )));
            }
        }
        if lines.len() < 5 {
            lines.push(bottom_line);
        }
        lines
    } else {
        vec![
            Line::from(vec![
                Span::styled(if zh { "内置SSD   " } else { "Int SSD   " }, Style::default().fg(theme.text_muted)),
                Span::styled(int_w_s, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            ]),
            Line::from(vec![
                Span::styled(if zh { "采样源    " } else { "Source    " }, Style::default().fg(theme.text_muted)),
                Span::styled("SMC PH*R", Style::default().fg(theme.teal)),
            ]),
        ]
    };
    f.render_widget(Paragraph::new(pwr_lines), pi);

    // 3. Mirrored Dual-Channel Solid Braille Area Chart (btop / Activity Monitor style)
    //    Upper half: Read (upwards, Blue/Teal) | Zero baseline | Lower half: Write (downwards, Amber)
    let peak_any = mon
        .history_ordered
        .iter()
        .fold(0.0f64, |m, &(r, w)| m.max(r).max(w))
        .max(mon.read_bps)
        .max(mon.write_bps);
    let chart_scale = nice_io_scale(peak_any);
    let r_lbl = if mon.is_network_fallback {
        "RX"
    } else if zh {
        "读取 READ"
    } else {
        "READ"
    };
    let w_lbl = if mon.is_network_fallback {
        "TX"
    } else if zh {
        "写入 WRITE"
    } else {
        "WRITE"
    };

    let chart_block = Block::default()
        .title(Span::styled(
            if zh {
                format!(
                    " 实时吞吐波形  ▲蓝=读(R)  │  ▼橙=写(W)  ·  量程 ±{} ",
                    format_rate_short(chart_scale)
                )
            } else {
                format!(
                    " Live Throughput  ▲Blue=Read(R)  │  ▼Amber=Write(W)  ·  Scale ±{} ",
                    format_rate_short(chart_scale)
                )
            },
            Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let ci = chart_block.inner(chunks[2]);
    f.render_widget(chart_block, chunks[2]);

    if ci.width > 0 && ci.height > 0 {
        let footer_h: u16 = if ci.height >= 6 {
            2
        } else if ci.height >= 4 {
            1
        } else {
            0
        };
        let plot_h = ci.height.saturating_sub(footer_h);
        let y_axis_w: u16 = if narrow || ci.width < 28 { 0 } else { 8 };
        let plot_rect = Rect {
            x: ci.x + y_axis_w,
            y: ci.y,
            width: ci.width.saturating_sub(y_axis_w),
            height: plot_h,
        };

        render_mirrored_io_area_chart(
            f,
            plot_rect,
            Rect {
                x: ci.x,
                y: ci.y,
                width: y_axis_w,
                height: plot_h,
            },
            &mon.history_ordered,
            chart_scale,
            theme.blue,
            theme.amber,
            theme.modal_bg,
            theme.border,
            theme.text_muted,
            r_lbl,
            w_lbl,
            mon.read_bps,
            mon.write_bps,
        );

        // Time axis strip
        if footer_h >= 2 {
            let axis_y = ci.y + plot_h;
            let aw = plot_rect.width as usize;
            let mut axis_chars = vec![' '; aw];
            let put = |buf: &mut [char], pos: usize, text: &str| {
                for (i, ch) in text.chars().enumerate() {
                    if pos + i < buf.len() {
                        buf[pos + i] = ch;
                    }
                }
            };
            if aw >= 18 {
                let now_lbl = if zh { "现在" } else { "now" };
                put(&mut axis_chars, 0, "-60s");
                put(&mut axis_chars, aw / 2 - 2, "-30s");
                put(&mut axis_chars, aw.saturating_sub(now_lbl.len() + 2), now_lbl);
            }
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    axis_chars.into_iter().collect::<String>(),
                    Style::default().fg(theme.text_muted),
                ))),
                Rect {
                    x: plot_rect.x,
                    y: axis_y,
                    width: plot_rect.width,
                    height: 1,
                },
            );
        }

        // Bottom live legend & average summary
        if footer_h >= 1 {
            let leg_y = ci.y + plot_h + (footer_h - 1);
            let active_samples: Vec<&(f64, f64)> = mon
                .history_ordered
                .iter()
                .filter(|&&(r, w)| r > 0.0 || w > 0.0)
                .collect();
            let (avg_r, avg_w) = if active_samples.is_empty() {
                (0.0, 0.0)
            } else {
                let cnt = active_samples.len() as f64;
                let sr: f64 = active_samples.iter().map(|p| p.0).sum();
                let sw: f64 = active_samples.iter().map(|p| p.1).sum();
                (sr / cnt, sw / cnt)
            };
            let legend = if narrow {
                Line::from(vec![
                    Span::styled("■ ", Style::default().fg(theme.blue)),
                    Span::styled(format!("{} ", format_rate_short(mon.read_bps)), Style::default().fg(theme.text_primary)),
                    Span::styled("■ ", Style::default().fg(theme.amber)),
                    Span::styled(format!("{}", format_rate_short(mon.write_bps)), Style::default().fg(theme.text_primary)),
                ])
            } else if mon.is_network_fallback {
                Line::from(vec![
                    Span::styled("■ ", Style::default().fg(theme.blue)),
                    Span::styled(format!("RX {} ({} {})   ", format_rate_short(mon.read_bps), if zh { "峰" } else { "pk" }, format_rate_short(mon.peak_read_bps)), Style::default().fg(theme.text_primary)),
                    Span::styled("■ ", Style::default().fg(theme.amber)),
                    Span::styled(format!("TX {} ({} {})   ", format_rate_short(mon.write_bps), if zh { "峰" } else { "pk" }, format_rate_short(mon.peak_write_bps)), Style::default().fg(theme.text_primary)),
                    Span::styled(if zh { "· 60 点实时窗口" } else { "· 60-sample window" }, Style::default().fg(theme.text_muted)),
                ])
            } else {
                Line::from(vec![
                    Span::styled("■ ", Style::default().fg(theme.blue)),
                    Span::styled(
                        format!(
                            "{} {} ({} {} · {} {})   ",
                            if zh { "读" } else { "R" },
                            format_rate_short(mon.read_bps),
                            if zh { "峰" } else { "pk" },
                            format_rate_short(mon.peak_read_bps),
                            if zh { "均" } else { "avg" },
                            format_rate_short(avg_r),
                        ),
                        Style::default().fg(theme.text_primary),
                    ),
                    Span::styled("■ ", Style::default().fg(theme.amber)),
                    Span::styled(
                        format!(
                            "{} {} ({} {} · {} {})",
                            if zh { "写" } else { "W" },
                            format_rate_short(mon.write_bps),
                            if zh { "峰" } else { "pk" },
                            format_rate_short(mon.peak_write_bps),
                            if zh { "均" } else { "avg" },
                            format_rate_short(avg_w),
                        ),
                        Style::default().fg(theme.text_primary),
                    ),
                ])
            };
            f.render_widget(
                Paragraph::new(legend),
                Rect {
                    x: ci.x,
                    y: leg_y,
                    width: ci.width,
                    height: 1,
                },
            );
        }
    }
}

/// Snap the dynamic throughput ceiling to a clean human-friendly step (e.g. `1M`, `5M`, `10M`, `100M`, `1G`, `5G`).
fn nice_io_scale(peak_bps: f64) -> f64 {
    const K: f64 = 1024.0;
    const M: f64 = 1024.0 * 1024.0;
    const G: f64 = 1024.0 * 1024.0 * 1024.0;
    let steps = [
        16.0 * K,
        64.0 * K,
        256.0 * K,
        1.0 * M,
        5.0 * M,
        10.0 * M,
        25.0 * M,
        50.0 * M,
        100.0 * M,
        250.0 * M,
        500.0 * M,
        1.0 * G,
        2.0 * G,
        4.0 * G,
        8.0 * G,
        16.0 * G,
    ];
    let target = peak_bps * 1.15;
    for &s in &steps {
        if target <= s {
            return s;
        }
    }
    target.max(10.0 * M)
}

/// Render a smooth mirrored dual-channel solid Unicode Braille area chart (btop / Activity Monitor style):
/// - Upper half grows upward from the zero centerline for Read (`read_color`)
/// - Lower half grows downward from the zero centerline for Write (`write_color`)
/// - Includes crisp horizontal gridlines, Y-axis scale ticks, and smooth cubic/cosine interpolation
#[allow(clippy::too_many_arguments)]
fn render_mirrored_io_area_chart(
    f: &mut Frame,
    plot: Rect,
    y_axis: Rect,
    data: &[(f64, f64)],
    scale_bps: f64,
    read_color: Color,
    write_color: Color,
    bg: Color,
    grid_col: Color,
    label_col: Color,
    read_label: &str,
    write_label: &str,
    cur_read_bps: f64,
    cur_write_bps: f64,
) {
    if plot.width == 0 || plot.height < 3 || data.is_empty() {
        return;
    }
    let scale = scale_bps.max(1.0);
    let mid_row = plot.height / 2;
    let top_rows = mid_row as usize;
    let bot_rows = (plot.height - mid_row - 1) as usize;
    if top_rows == 0 || bot_rows == 0 {
        return;
    }

    // Y-axis ticks
    if y_axis.width >= 6 {
        let top_lbl = format!("{:>7}", format_rate_short(scale));
        let zero_lbl = format!("{:>7}", "0");
        let bot_lbl = format!("{:>7}", format_rate_short(scale));
        f.render_widget(
            Paragraph::new(Span::styled(top_lbl, Style::default().fg(read_color))),
            Rect { x: y_axis.x, y: plot.y, width: y_axis.width, height: 1 },
        );
        if top_rows >= 4 {
            let mid_top_lbl = format!("{:>7}", format_rate_short(scale * 0.5));
            f.render_widget(
                Paragraph::new(Span::styled(mid_top_lbl, Style::default().fg(label_col))),
                Rect { x: y_axis.x, y: plot.y + (top_rows / 2) as u16, width: y_axis.width, height: 1 },
            );
        }
        f.render_widget(
            Paragraph::new(Span::styled(zero_lbl, Style::default().fg(label_col))),
            Rect { x: y_axis.x, y: plot.y + mid_row, width: y_axis.width, height: 1 },
        );
        if bot_rows >= 4 {
            let mid_bot_lbl = format!("{:>7}", format_rate_short(scale * 0.5));
            f.render_widget(
                Paragraph::new(Span::styled(mid_bot_lbl, Style::default().fg(label_col))),
                Rect { x: y_axis.x, y: plot.y + mid_row + 1 + (bot_rows / 2) as u16, width: y_axis.width, height: 1 },
            );
        }
        f.render_widget(
            Paragraph::new(Span::styled(bot_lbl, Style::default().fg(write_color))),
            Rect { x: y_axis.x, y: plot.y + plot.height - 1, width: y_axis.width, height: 1 },
        );
    }

    // Cosine-interpolated smooth sampling across horizontal sub-pixels (2 dots per terminal cell)
    let px_w = (plot.width as usize) * 2;
    let n = data.len();
    let sample_smooth = |px: usize, pick_write: bool| -> f64 {
        if n == 1 {
            return if pick_write { data[0].1 } else { data[0].0 };
        }
        let pos = (px as f64) * ((n - 1) as f64) / ((px_w.saturating_sub(1)).max(1) as f64);
        let i0 = (pos.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let frac = pos - i0 as f64;
        // Smoothstep easing so transitions feel fluid and rounded instead of sharp triangular needles
        let t = (1.0 - (frac * std::f64::consts::PI).cos()) * 0.5;
        let v0 = if pick_write { data[i0].1 } else { data[i0].0 };
        let v1 = if pick_write { data[i1].1 } else { data[i1].0 };
        v0 * (1.0 - t) + v1 * t
    };

    const BRAILLE_MAP: [[u8; 4]; 2] = [
        [0x01, 0x02, 0x04, 0x40],
        [0x08, 0x10, 0x20, 0x80],
    ];
    let top_px_h = (top_rows * 4) as f64;
    let bot_px_h = (bot_rows * 4) as f64;
    let buf = f.buffer_mut();

    // Precompute column heights once
    let mut r_heights = vec![0usize; px_w];
    let mut w_heights = vec![0usize; px_w];
    for px in 0..px_w {
        let rv = (sample_smooth(px, false) / scale).clamp(0.0, 1.0);
        let wv = (sample_smooth(px, true) / scale).clamp(0.0, 1.0);
        r_heights[px] = if rv > 0.002 {
            ((rv * top_px_h).round() as usize).max(1)
        } else {
            0
        };
        w_heights[px] = if wv > 0.002 {
            ((wv * bot_px_h).round() as usize).max(1)
        } else {
            0
        };
    }

    let top_grid_row = if top_rows >= 4 { Some(top_rows / 2) } else { None };
    let bot_grid_row = if bot_rows >= 4 {
        Some(mid_row as usize + 1 + bot_rows / 2)
    } else {
        None
    };

    // Draw upper Read half (solid Braille fill growing upward)
    for cy in 0..top_rows {
        let is_grid = top_grid_row == Some(cy);
        for cx in 0..(plot.width as usize) {
            let mut mask = 0u8;
            for dx in 0..2 {
                let h = r_heights[cx * 2 + dx];
                for dy in 0..4 {
                    let py_from_base = top_rows * 4 - 1 - (cy * 4 + dy);
                    if py_from_base < h {
                        mask |= BRAILLE_MAP[dx][dy];
                    }
                }
            }
            if let Some(cell) = buf.cell_mut((plot.x + cx as u16, plot.y + cy as u16)) {
                if mask == 0 {
                    if is_grid && cx % 2 == 0 {
                        cell.set_char('┈').set_fg(grid_col).set_bg(bg);
                    } else {
                        cell.set_char(' ').set_bg(bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    cell.set_char(ch).set_fg(read_color).set_bg(bg);
                }
            }
        }
    }

    // Draw crisp zero centerline
    for cx in 0..(plot.width as usize) {
        if let Some(cell) = buf.cell_mut((plot.x + cx as u16, plot.y + mid_row)) {
            cell.set_char('─').set_fg(grid_col).set_bg(bg);
        }
    }

    // Draw lower Write half (solid Braille fill growing downward)
    for ry in 0..bot_rows {
        let cy = mid_row as usize + 1 + ry;
        let is_grid = bot_grid_row == Some(cy);
        for cx in 0..(plot.width as usize) {
            let mut mask = 0u8;
            for dx in 0..2 {
                let h = w_heights[cx * 2 + dx];
                for dy in 0..4 {
                    let py_from_base = ry * 4 + dy;
                    if py_from_base < h {
                        mask |= BRAILLE_MAP[dx][dy];
                    }
                }
            }
            if let Some(cell) = buf.cell_mut((plot.x + cx as u16, plot.y + cy as u16)) {
                if mask == 0 {
                    if is_grid && cx % 2 == 0 {
                        cell.set_char('┈').set_fg(grid_col).set_bg(bg);
                    } else {
                        cell.set_char(' ').set_bg(bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    cell.set_char(ch).set_fg(write_color).set_bg(bg);
                }
            }
        }
    }

    // Draw inline Read/Write channel badges directly inside each half so users tell them apart instantly
    if plot.width >= 20 && top_rows >= 2 && bot_rows >= 2 {
        let r_badge = format!(" ▲ {} · {} ", read_label, format_rate_short(cur_read_bps));
        let w_badge = format!(" ▼ {} · {} ", write_label, format_rate_short(cur_write_bps));
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate_to_width(&r_badge, plot.width.saturating_sub(2)),
                Style::default()
                    .fg(read_color)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )),
            Rect {
                x: plot.x + 1,
                y: plot.y,
                width: plot.width.saturating_sub(2),
                height: 1,
            },
        );
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate_to_width(&w_badge, plot.width.saturating_sub(2)),
                Style::default()
                    .fg(write_color)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )),
            Rect {
                x: plot.x + 1,
                y: plot.y + plot.height - 1,
                width: plot.width.saturating_sub(2),
                height: 1,
            },
        );
    }
}

/// Draw a mathematically exact segmented bar (NO artificial 1.5% inflation):
/// each partition receives exact proportional cells (`size / total`), while tiny slices (<1 cell)
/// get a single subtle hairline marker only if the total bar width allows, never inflating 13x.
fn render_exact_partition_bar(
    f: &mut Frame,
    area: Rect,
    fractions: &[(f64, Color)],
    track: Color,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let w = area.width as usize;
    let buf = f.buffer_mut();
    for x in 0..w {
        if let Some(cell) = buf.cell_mut((area.x + x as u16, area.y)) {
            cell.set_symbol(" ").set_bg(track);
        }
    }

    let mut cur = 0usize;
    let mut accum = 0.0f64;
    for &(frac, col) in fractions {
        if frac <= 0.0 || cur >= w {
            continue;
        }
        accum += frac * w as f64;
        let end = (accum.round() as usize).clamp(cur, w);
        // For tiny non-zero slices (e.g. 0.1% = 576 MB on 500 GB), draw a single 1/8-block edge tick
        // instead of blowing it up to multiple full cells.
        if end == cur && cur < w {
            if let Some(cell) = buf.cell_mut((area.x + cur as u16, area.y)) {
                cell.set_symbol("▎").set_fg(col).set_bg(track);
            }
            cur += 1;
        } else {
            for x in cur..end {
                if let Some(cell) = buf.cell_mut((area.x + x as u16, area.y)) {
                    cell.set_symbol(" ").set_bg(col);
                }
            }
            cur = end;
        }
    }
}

fn mini_ratio_bar(frac: f64, width: usize) -> String {
    let filled = (frac.clamp(0.0, 1.0) * width as f64).round() as usize;
    let mut s = String::with_capacity(width * 3);
    for i in 0..width {
        if i < filled {
            s.push('█');
        } else if i == 0 && frac > 0.0 {
            s.push('▏');
        } else {
            s.push('░');
        }
    }
    s
}

fn pad_display_right(s: &str, target_w: u16) -> String {
    let w = display_width(s);
    if w >= target_w {
        truncate_to_width(s, target_w)
    } else {
        let mut out = String::with_capacity(s.len() + (target_w - w) as usize);
        out.push_str(s);
        for _ in 0..(target_w - w) {
            out.push(' ');
        }
        out
    }
}

fn wrap_span_groups<'a>(
    groups: Vec<Vec<Span<'a>>>,
    max_w: u16,
    sep: &'static str,
    theme: &Theme,
) -> Vec<Line<'a>> {
    if groups.is_empty() || max_w == 0 {
        return Vec::new();
    }
    let sep_w = display_width(sep);
    let mut lines: Vec<Line<'a>> = Vec::new();
    let mut cur_spans: Vec<Span<'a>> = Vec::new();
    let mut cur_w: u16 = 0;

    for group in groups {
        let gw: u16 = group.iter().map(|s| display_width(s.content.as_ref())).sum();
        if !cur_spans.is_empty() && cur_w + sep_w + gw > max_w {
            lines.push(Line::from(std::mem::take(&mut cur_spans)));
            cur_w = 0;
        }
        if !cur_spans.is_empty() {
            cur_spans.push(Span::styled(sep, Style::default().fg(theme.border)));
            cur_w += sep_w;
        }
        cur_w = cur_w.saturating_add(gw);
        cur_spans.extend(group);
    }
    if !cur_spans.is_empty() {
        lines.push(Line::from(cur_spans));
    }
    lines
}

fn localize_apfs_label(label: &str, zh: bool) -> String {
    if zh && label.starts_with("APFS Container") {
        label.replacen("APFS Container", "APFS 容器", 1)
    } else {
        label.to_string()
    }
}

fn drive_short_type(t: &str, wide: bool) -> &str {
    if wide {
        t
    } else {
        match t {
            "Apple_APFS_ISC" => "APFS_ISC",
            "Apple_APFS_Recovery" => "APFS_Recov",
            "Apple_APFS" => "APFS",
            other => other,
        }
    }
}

fn drive_partition_purpose<'a>(content_type: &str, fallback: &'a str, zh: bool) -> &'a str {
    match (content_type, zh) {
        ("Apple_APFS_ISC", true) => "引导与安全固件",
        ("Apple_APFS_ISC", false) => "Boot & Security",
        ("Apple_APFS", true) => "系统与用户数据",
        ("Apple_APFS", false) => "OS & User Data",
        ("Apple_APFS_Recovery", true) => "恢复与急救模式",
        ("Apple_APFS_Recovery", false) => "Recovery OS",
        ("EFI System", true) => "EFI 引导分区",
        ("EFI System", false) => "EFI Boot",
        ("Basic Data", true) => "exFAT/NTFS 数据",
        ("Basic Data", false) => "exFAT/NTFS Data",
        ("Apple_HFS", true) => "Mac OS 扩展",
        ("Apple_HFS", false) => "HFS+ Volume",
        ("Linux FS", true) => "Linux 文件系统",
        ("Linux FS", false) => "Linux Filesystem",
        ("Data", true) => "通用分区",
        ("Data", false) => "Data Partition",
        _ => fallback,
    }
}

fn format_bytes_pair(bytes: u64) -> (String, String) {
    let dec = if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1_000_000_000.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    };
    let bin = if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    };
    (dec, bin)
}

fn kv_row<'a>(
    label: &'static str,
    label_w: u16,
    value: String,
    val_style: Style,
    max_w: u16,
    theme: &Theme,
) -> Line<'a> {
    let lbl = pad_display_right(label, label_w);
    let avail = max_w.saturating_sub(label_w + 1);
    Line::from(vec![
        Span::styled(format!("{} ", lbl), Style::default().fg(theme.text_muted)),
        Span::styled(truncate_to_width(&value, avail), val_style),
    ])
}

fn render_nvme_health_card(
    f: &mut Frame,
    area: Rect,
    mon: &IoMonitorViewData,
    specs: &crate::state::NvmeIdentifySpecs,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.height < 4 || area.width < 20 {
        return;
    }
    let block = Block::default()
        .title(Span::styled(
            if zh {
                if narrow { " 规格与健康 " } else { " 硬盘规格与健康详情 " }
            } else if narrow {
                " Specs & Health "
            } else {
                " NVMe Specs & Health "
            },
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let cw_val = mon.smart.critical_warning.unwrap_or(0);
    let sp = mon.smart.available_spare_pct.map(|v| format!("{}%", v)).unwrap_or_else(|| "-".into());
    let st = mon.smart.spare_threshold_pct.map(|v| format!("{}%", v)).unwrap_or_else(|| "-".into());
    let used = mon.smart.percentage_used.map(|v| format!("{}%", v)).unwrap_or_else(|| "-".into());
    let wt = mon.smart.warning_temp_mins.unwrap_or(0);
    let ct = mon.smart.critical_temp_mins.unwrap_or(0);
    let busy = mon.smart.controller_busy_mins.map(|m| m.to_string()).unwrap_or_else(|| "-".into());
    let cyc = mon.smart.power_cycles.map(|c| c.to_string()).unwrap_or_else(|| "-".into());
    let poh = mon.smart.power_on_hours.map(|h| h.to_string()).unwrap_or_else(|| "-".into());
    let unsf = mon.smart.unsafe_shutdowns.map(|u| u.to_string()).unwrap_or_else(|| "-".into());
    let merr = mon.smart.media_errors.unwrap_or(0);
    let el = mon.smart.error_log_entries.unwrap_or(0);

    let cw_str = if zh {
        if cw_val == 0 { "正常".to_string() } else { format!("告警0x{:02x}", cw_val) }
    } else {
        mon.smart.critical_warning.map(|v| format!("0x{:02x}", v)).unwrap_or_else(|| "-".into())
    };
    let ver_str = specs.nvme_version.as_deref().unwrap_or("-");
    let vid_str = specs.pci_vendor_id.map(|v| format!("0x{:04x}", v)).unwrap_or_else(|| "-".into());
    let fw_slots_str = specs
        .fw_slots
        .map(|s| {
            if zh {
                format!("{} 槽{}", s, if specs.fw_no_reset { "(免重启)" } else { "" })
            } else {
                format!("{} Slots{}", s, if specs.fw_no_reset { " (No Reset)" } else { "" })
            }
        })
        .unwrap_or_else(|| "-".into());
    let xfer_str = specs
        .max_transfer_pages
        .map(|p| if zh { format!("{} 页", p) } else { format!("{} Pages", p) })
        .unwrap_or_else(|| "-".into());
    let thr_str = if specs.warn_temp_c.is_some() || specs.crit_temp_c.is_some() {
        format!(
            "{}/{}°C",
            specs.warn_temp_c.map(|t| t.to_string()).unwrap_or_else(|| "-".into()),
            specs.crit_temp_c.map(|t| t.to_string()).unwrap_or_else(|| "-".into()),
        )
    } else {
        "-".to_string()
    };

    let mut lines: Vec<Line> = Vec::new();
    let side_by_side =
        !narrow && inner.width >= 90 && inner.height >= 5 && !specs.power_states.is_empty();
    let (info_area, sep_area, side_ps_area) = if side_by_side {
        let ps_w = if inner.width >= 104 {
            51
        } else {
            49
        };
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(38),
                Constraint::Length(3),
                Constraint::Length(ps_w),
            ])
            .split(inner);
        (cols[0], Some(cols[1]), Some(cols[2]))
    } else {
        (inner, None, None)
    };
    let max_h = info_area.height as usize;
    let lw: u16 = if narrow { 5 } else { 7 };

    if narrow {
        lines.push(Line::from(vec![
            Span::styled(if zh { "状态 " } else { "Stat " }, Style::default().fg(theme.text_muted)),
            Span::styled(
                cw_str,
                Style::default()
                    .fg(if cw_val != 0 { theme.red } else { theme.green })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", Style::default().fg(theme.border)),
            Span::styled(format!("NVMe {}", ver_str), Style::default().fg(theme.teal)),
        ]));
        if lines.len() < max_h {
            lines.push(Line::from(Span::styled(
                truncate_to_width(
                    &if zh {
                        format!("备用 {} · 损耗 {} · 线 {}", sp, used, thr_str)
                    } else {
                        format!("Spare {} · Used {} · Thr {}", sp, used, thr_str)
                    },
                    inner.width,
                ),
                Style::default().fg(theme.text_primary),
            )));
        }
        if lines.len() < max_h {
            lines.push(Line::from(Span::styled(
                truncate_to_width(
                    &if zh {
                        format!("通电 {}h · 开关 {} · 异常断电 {}", poh, cyc, unsf)
                    } else {
                        format!("POH {}h · Cyc {} · Unsafe {}", poh, cyc, unsf)
                    },
                    inner.width,
                ),
                Style::default().fg(theme.text_muted),
            )));
        }
        if lines.len() < max_h {
            lines.push(Line::from(vec![
                Span::styled(if zh { "数据错 " } else { "MediaErr " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    merr.to_string(),
                    Style::default().fg(if merr > 0 { theme.red } else { theme.green }),
                ),
                Span::styled(if zh { " · 日志错 " } else { " · ErrLog " }, Style::default().fg(theme.text_muted)),
                Span::styled(
                    el.to_string(),
                    Style::default().fg(if el > 0 { theme.red } else { theme.green }),
                ),
            ]));
        }
    } else {
        // Clean aligned key-value rows (zero crowding or truncation on wide & medium screens)
        let status_color = if cw_val != 0 { theme.red } else { theme.green };
        let err_color = if merr > 0 || el > 0 { theme.red } else { theme.green };
        let spacious_nv = !side_by_side && inner.height >= 14;
        let show_fw = side_by_side || spacious_nv;

        lines.push(Line::from(vec![
            Span::styled(if zh { "状态 " } else { "Status " }, Style::default().fg(theme.text_muted)),
            Span::styled(cw_str, Style::default().fg(status_color).add_modifier(Modifier::BOLD)),
            Span::styled("  ·  ", Style::default().fg(theme.border)),
            Span::styled(
                if zh { format!("NVMe {} · 厂商码 {}", ver_str, vid_str) } else { format!("NVMe {} · VID {}", ver_str, vid_str) },
                Style::default().fg(theme.teal),
            ),
        ]));
        if show_fw && lines.len() < max_h {
            lines.push(kv_row(
                if zh { "固件规格" } else { "Firmware" },
                lw + 2,
                if zh {
                    format!("{} · 单次传输 {}", fw_slots_str, xfer_str)
                } else {
                    format!("{} · MaxXfer {}", fw_slots_str, xfer_str)
                },
                Style::default().fg(theme.text_muted),
                info_area.width,
                theme,
            ));
        }
        if lines.len() < max_h {
            lines.push(kv_row(
                if zh { "备用损耗" } else { "Endurance" },
                lw + 2,
                if zh {
                    format!("备用 {} (底线 {}) · 已损耗 {}", sp, st, used)
                } else {
                    format!("Spare {} (Min {}) · Used {}", sp, st, used)
                },
                Style::default().fg(theme.text_primary),
                info_area.width,
                theme,
            ));
        }
        if lines.len() < max_h {
            lines.push(kv_row(
                if zh { "温控阈值" } else { "Temp Thr" },
                lw + 2,
                if zh {
                    format!("警戒/临界 {} · 过热 {}/{} 分", thr_str, wt, ct)
                } else {
                    format!("Warn/Crit {} · OverTemp {}/{}m", thr_str, wt, ct)
                },
                Style::default().fg(theme.text_primary),
                info_area.width,
                theme,
            ));
        }
        let mut extra_ps_h: u16 = 0;
        let has_ps_compact = !side_by_side && !specs.power_states.is_empty() && inner.height >= 5;
        if lines.len() < max_h && (side_by_side || inner.height >= 6) {
            lines.push(kv_row(
                if zh { "使用统计" } else { "Activity" },
                lw + 2,
                if zh {
                    if info_area.width >= 54 {
                        format!("通电 {}h · 开关 {}次 · 异常断电 {} · 忙碌 {}分", poh, cyc, unsf, busy)
                    } else {
                        format!("通电 {}h · 开关 {}次 · 异常断电 {}", poh, cyc, unsf)
                    }
                } else {
                    format!("POH {}h · Cyc {} · Unsafe {} · Busy {}m", poh, cyc, unsf, busy)
                },
                Style::default().fg(theme.text_muted),
                info_area.width,
                theme,
            ));
        }
        if lines.len() < max_h {
            let mut err_spans = vec![
                Span::styled(
                    format!("{} ", pad_display_right(if zh { "错误计数" } else { "Errors" }, lw + 2)),
                    Style::default().fg(theme.text_muted),
                ),
                Span::styled(if zh { "数据错 " } else { "MediaErr " }, Style::default().fg(theme.text_muted)),
                Span::styled(merr.to_string(), Style::default().fg(err_color).add_modifier(Modifier::BOLD)),
                Span::styled(if zh { "  ·  日志错 " } else { "  ·  ErrLog " }, Style::default().fg(theme.text_muted)),
                Span::styled(el.to_string(), Style::default().fg(err_color).add_modifier(Modifier::BOLD)),
            ];
            if zh && info_area.width < 54 {
                err_spans.push(Span::styled(
                    format!("  ·  忙碌 {}分", busy),
                    Style::default().fg(theme.text_muted),
                ));
            }
            lines.push(Line::from(err_spans));
        }
        if lines.len() < max_h && (side_by_side || inner.height >= 10) {
            let mut extra = Vec::new();
            if let Some(oui) = specs.ieee_oui {
                extra.push(format!("OUI 0x{:06x}", oui));
            }
            if let Some(cid) = specs.controller_id {
                extra.push(if zh {
                    format!("主控 {}", cid)
                } else {
                    format!("CtrlID {}", cid)
                });
            }
            if let Some(ns) = specs.num_namespaces {
                extra.push(format!("NS {}", ns));
            }
            if !extra.is_empty() {
                lines.push(kv_row(
                    if zh { "主控标识" } else { "Identify" },
                    lw + 2,
                    extra.join(" · "),
                    Style::default().fg(theme.text_muted),
                    info_area.width,
                    theme,
                ));
            }
        }
        if spacious_nv && lines.len() < max_h && !specs.power_states.is_empty() {
            lines.push(Line::from(""));
        } else if has_ps_compact && !spacious_nv {
            extra_ps_h = 2;
        }
        if extra_ps_h > 0 && lines.len() > max_h.saturating_sub(extra_ps_h as usize) {
            lines.truncate(max_h.saturating_sub(extra_ps_h as usize));
        }
    }

    let used_h = lines.len() as u16;
    f.render_widget(
        Paragraph::new(lines),
        Rect {
            x: info_area.x,
            y: info_area.y,
            width: info_area.width,
            height: used_h.min(info_area.height),
        },
    );

    // Draw subtle vertical divider when rendering side-by-side
    if let Some(sep) = sep_area {
        let sep_lines: Vec<Line> = (0..sep.height)
            .map(|_| Line::from(Span::styled(" │ ", Style::default().fg(theme.border))))
            .collect();
        f.render_widget(Paragraph::new(sep_lines), sep);
    }

    // Supported Power States sub-table (right column when wide, stacked below when narrow)
    let ps_area = if let Some(right) = side_ps_area {
        right
    } else {
        let rem_h = inner.height.saturating_sub(used_h);
        if specs.power_states.is_empty() || rem_h < 2 {
            return;
        }
        Rect {
            x: inner.x,
            y: inner.y + used_h,
            width: inner.width,
            height: rem_h,
        }
    };
    let rem_h = ps_area.height;
    if specs.power_states.is_empty() || rem_h < 2 {
        return;
    }

    if narrow || rem_h < 4 {
        // Ultra-compact inline power-state lines so watts stay visible even in short/narrow panes
        let mut plines = vec![Line::from(Span::styled(
            if zh { "功耗档位" } else { "Power States" },
            Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD),
        ))];
        let groups: Vec<Vec<Span>> = specs
            .power_states
            .iter()
            .map(|ps| {
                vec![
                    Span::styled(
                        format!("PS{} ", ps.state),
                        Style::default()
                            .fg(if ps.operational { theme.green } else { theme.text_muted })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format_nvme_watts(ps.max_watts), Style::default().fg(theme.text_primary)),
                ]
            })
            .collect();
        for l in wrap_span_groups(groups, ps_area.width, " · ", theme) {
            if plines.len() >= ps_area.height as usize {
                break;
            }
            plines.push(l);
        }
        f.render_widget(Paragraph::new(plines), ps_area);
    } else {
        // Crisp aligned Power States mini-table with optional divider (skip horizontal divider when side-by-side)
        let has_sep = !side_by_side && ps_area.height >= specs.power_states.len() as u16 + 3;
        let tbl_top = if has_sep {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "─".repeat(ps_area.width as usize),
                    Style::default().fg(theme.border),
                ))),
                Rect { x: ps_area.x, y: ps_area.y, width: ps_area.width, height: 1 },
            );
            ps_area.y + 1
        } else {
            ps_area.y
        };
        let hdr_y = tbl_top;
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                if zh {
                    if ps_area.width >= 40 {
                        "功耗档位（工作=可读写 · 休眠=省电待机）"
                    } else {
                        "功耗档位（工作/休眠）"
                    }
                } else {
                    "Power States (+ Active · - Sleep)"
                },
                Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD),
            ))),
            Rect { x: ps_area.x, y: hdr_y, width: ps_area.width, height: 1 },
        );
        let tbl_y = hdr_y + 1;
        let tbl_h = ps_area.y + ps_area.height - tbl_y;
        if tbl_h >= 2 {
            let show_lat = ps_area.width >= 47;
            let header = if show_lat {
                Row::new(if zh {
                    vec!["档位", "状态", "峰值", "活跃", "待机", "进入", "唤醒"]
                } else {
                    vec!["St", "Op", "Max", "Active", "Idle", "Entry", "Exit"]
                })
            } else {
                Row::new(if zh {
                    vec!["档位", "状态", "峰值", "活跃", "待机"]
                } else {
                    vec!["St", "Op", "Max", "Active", "Idle"]
                })
            }
            .style(Style::default().fg(theme.text_muted));
            let rows: Vec<Row> = specs
                .power_states
                .iter()
                .map(|ps| {
                    let op_s = if zh {
                        if ps.operational { "工作" } else { "休眠" }
                    } else if ps.operational {
                        "+"
                    } else {
                        "-"
                    };
                    let op_c = if ps.operational { theme.green } else { theme.text_muted };
                    let act_s = ps.active_watts.map(format_nvme_watts).unwrap_or_else(|| "-".into());
                    let idle_s = ps.idle_watts.map(format_nvme_watts).unwrap_or_else(|| "-".into());
                    if show_lat {
                        Row::new(vec![
                            Cell::from(format!("PS{}", ps.state)).style(Style::default().fg(op_c).add_modifier(Modifier::BOLD)),
                            Cell::from(op_s).style(Style::default().fg(op_c)),
                            Cell::from(format_nvme_watts(ps.max_watts)).style(Style::default().fg(theme.text_primary)),
                            Cell::from(act_s).style(Style::default().fg(theme.teal)),
                            Cell::from(idle_s).style(Style::default().fg(theme.text_muted)),
                            Cell::from(format!("{}μs", ps.entry_lat_us)).style(Style::default().fg(theme.text_muted)),
                            Cell::from(format!("{}μs", ps.exit_lat_us)).style(Style::default().fg(theme.text_muted)),
                        ])
                    } else {
                        Row::new(vec![
                            Cell::from(format!("PS{}", ps.state)).style(Style::default().fg(op_c).add_modifier(Modifier::BOLD)),
                            Cell::from(op_s).style(Style::default().fg(op_c)),
                            Cell::from(format_nvme_watts(ps.max_watts)).style(Style::default().fg(theme.text_primary)),
                            Cell::from(act_s).style(Style::default().fg(theme.teal)),
                            Cell::from(idle_s).style(Style::default().fg(theme.text_muted)),
                        ])
                    }
                })
                .collect();
            let tbl = if show_lat {
                Table::new(
                    rows,
                    [
                        Constraint::Length(4),
                        Constraint::Length(4),
                        Constraint::Length(7),
                        Constraint::Length(6),
                        Constraint::Length(7),
                        Constraint::Length(6),
                        Constraint::Min(7),
                    ],
                )
            } else {
                Table::new(
                    rows,
                    [
                        Constraint::Length(4),
                        Constraint::Length(4),
                        Constraint::Length(7),
                        Constraint::Length(6),
                        Constraint::Min(7),
                    ],
                )
            }
            .header(header)
            .column_spacing(1);
            f.render_widget(tbl, Rect { x: ps_area.x, y: tbl_y, width: ps_area.width, height: tbl_h });
        }
    }
}

fn render_volumes_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.height < 3 || area.width < 20 || snap.disk.volumes.is_empty() {
        return;
    }
    let block = Block::default()
        .title(Span::styled(
            if zh {
                format!(" 已挂载逻辑卷 ({}) ", snap.disk.volumes.len())
            } else {
                format!(" Mounted Volumes ({}) ", snap.disk.volumes.len())
            },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    if narrow || inner.width < 46 {
        let mut lines = Vec::new();
        for v in &snap.disk.volumes {
            if lines.len() >= inner.height as usize {
                break;
            }
            let pct = if v.total_bytes > 0 {
                (v.used_bytes as f64 / v.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let loc = if v.is_internal {
                if zh { "内置" } else { "Int" }
            } else if zh {
                "外置"
            } else {
                "Ext"
            };
            lines.push(Line::from(vec![
                Span::styled(
                    truncate_to_width(&v.name, inner.width.saturating_sub(18)),
                    Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                ),
                Span::styled(" · ", Style::default().fg(theme.border)),
                Span::styled(loc, Style::default().fg(if v.is_internal { theme.green } else { theme.amber })),
                Span::styled(format!(" · {:.2}%", pct), Style::default().fg(theme.teal)),
            ]));
        }
        f.render_widget(Paragraph::new(lines), inner);
    } else {
        let show_mount = inner.width >= 76;
        let show_bar = inner.width >= 56;
        let header = if show_mount {
            Row::new(if zh {
                vec!["卷名", "格式", "位置", "占比", "用量", "挂载点"]
            } else {
                vec!["Volume", "FS", "Loc", "Used", "Size", "Mount"]
            })
        } else if show_bar {
            Row::new(if zh {
                vec!["卷名", "格式", "位置", "占比", "用量"]
            } else {
                vec!["Volume", "FS", "Loc", "Used", "Size"]
            })
        } else {
            Row::new(if zh {
                vec!["卷名", "格式", "位置", "用量"]
            } else {
                vec!["Volume", "FS", "Loc", "Used"]
            })
        }
        .style(Style::default().fg(theme.text_muted));

        let rows: Vec<Row> = snap
            .disk
            .volumes
            .iter()
            .map(|v| {
                let pct = if v.total_bytes > 0 {
                    (v.used_bytes as f64 / v.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                let loc = if v.is_internal {
                    if zh { "内置" } else { "Int" }
                } else if zh {
                    "外置"
                } else {
                    "Ext"
                };
                let loc_c = if v.is_internal { theme.green } else { theme.amber };
                let usage = format!(
                    "{}/{}",
                    format_bytes_human(v.used_bytes),
                    format_bytes_human(v.total_bytes)
                );
                let pct_s = format!("{:>5.2}%", pct);
                let bar_s = format!("{} {}", mini_ratio_bar(pct / 100.0, 6), pct_s);
                if show_mount {
                    Row::new(vec![
                        Cell::from(truncate_to_width(&v.name, 16)).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                        Cell::from(v.fs_type.as_str()).style(Style::default().fg(theme.blue)),
                        Cell::from(loc).style(Style::default().fg(loc_c)),
                        Cell::from(bar_s).style(Style::default().fg(theme.teal)),
                        Cell::from(usage).style(Style::default().fg(theme.text_muted)),
                        Cell::from(v.mount_point.as_str()).style(Style::default().fg(theme.text_muted)),
                    ])
                } else if show_bar {
                    Row::new(vec![
                        Cell::from(truncate_to_width(&v.name, 14)).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                        Cell::from(v.fs_type.as_str()).style(Style::default().fg(theme.blue)),
                        Cell::from(loc).style(Style::default().fg(loc_c)),
                        Cell::from(bar_s).style(Style::default().fg(theme.teal)),
                        Cell::from(usage).style(Style::default().fg(theme.text_muted)),
                    ])
                } else {
                    Row::new(vec![
                        Cell::from(truncate_to_width(&v.name, 13)).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                        Cell::from(v.fs_type.as_str()).style(Style::default().fg(theme.blue)),
                        Cell::from(loc).style(Style::default().fg(loc_c)),
                        Cell::from(format!("{} {}", pct_s, usage)).style(Style::default().fg(theme.teal)),
                    ])
                }
            })
            .collect();

        let tbl = if show_mount {
            Table::new(
                rows,
                [
                    Constraint::Length(16),
                    Constraint::Length(5),
                    Constraint::Length(5),
                    Constraint::Length(14),
                    Constraint::Length(15),
                    Constraint::Min(12),
                ],
            )
        } else if show_bar {
            Table::new(
                rows,
                [
                    Constraint::Length(14),
                    Constraint::Length(5),
                    Constraint::Length(5),
                    Constraint::Length(14),
                    Constraint::Min(13),
                ],
            )
        } else {
            Table::new(
                rows,
                [
                    Constraint::Length(13),
                    Constraint::Length(5),
                    Constraint::Length(5),
                    Constraint::Min(16),
                ],
            )
        }
        .header(header)
        .column_spacing(1);
        f.render_widget(tbl, inner);
    }
}

fn render_controller_audit_card(
    f: &mut Frame,
    area: Rect,
    mon: &IoMonitorViewData,
    layout: &crate::state::DriveLayoutInfo,
    allocated_sum: u64,
    unalloc_bytes: u64,
    dec_gb: f64,
    bin_gib: f64,
    trim_badge: &str,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.height < 4 || area.width < 20 {
        return;
    }
    let rem_s = if layout.removable {
        if zh { "可插拔介质" } else { "Removable" }
    } else if mon.is_external {
        if zh { "外置固定盘" } else { "Fixed (Ext)" }
    } else if zh {
        "内置固定盘"
    } else {
        "Fixed (Int)"
    };
    let ej_s = if layout.ejectable {
        if zh { "可物理退盘" } else { "Ejectable" }
    } else if mon.is_external {
        if zh { "软件推出" } else { "SW Eject Only" }
    } else if zh {
        "不可退盘"
    } else {
        "Non-ejectable"
    };
    let alloc_gb = allocated_sum as f64 / 1_000_000_000.0;
    let unalloc_mb = unalloc_bytes as f64 / 1_000_000.0;
    let smart_summary = format!(
        "{} · {} · {}",
        mon.smart.health_pct.map(|h| format!("{}%", h)).unwrap_or_else(|| "-".into()),
        mon.smart.temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "-".into()),
        mon.smart.written_tb.map(|w| format!("TBW {:.2}T", w)).unwrap_or_else(|| "TBW -".into()),
    );
    let poh_s = mon
        .smart
        .power_on_hours
        .map(|h| if zh { format!("{} 小时", h) } else { format!("{} h", h) })
        .unwrap_or_else(|| "-".into());

    // When plenty of horizontal space and no NVMe card sharing the row, show two side-by-side cards
    if !narrow && area.width >= 82 && area.height <= 9 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area);

        let hw_block = Block::default()
            .title(Span::styled(
                if zh { " 控制器与硬件规格 " } else { " Controller & Hardware Specs " },
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(1));
        let hwi = hw_block.inner(cols[0]);
        f.render_widget(hw_block, cols[0]);
        let hw_lines = vec![
            kv_row(if zh { "制造厂商" } else { "Vendor" }, 9, mon.vendor_name.as_deref().unwrap_or("-").to_string(), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD), hwi.width, theme),
            kv_row(if zh { "控制芯片" } else { "Ctrl" }, 9, layout.controller_name.clone(), Style::default().fg(theme.teal), hwi.width, theme),
            kv_row(if zh { "分区表" } else { "Scheme" }, 9, layout.partition_scheme.clone(), Style::default().fg(theme.text_primary), hwi.width, theme),
            kv_row(if zh { "介质属性" } else { "Media" }, 9, format!("{} · {} · {}", rem_s, ej_s, trim_badge), Style::default().fg(theme.text_primary), hwi.width, theme),
            kv_row(if zh { "逻辑块" } else { "Block" }, 9, format!("{} B · FW {}", layout.block_size_bytes, mon.firmware_rev.as_deref().unwrap_or("-")), Style::default().fg(theme.text_muted), hwi.width, theme),
        ];
        f.render_widget(Paragraph::new(hw_lines), hwi);

        let audit_block = Block::default()
            .title(Span::styled(
                if zh { " 容量审计与健康摘要 " } else { " Capacity Audit & SMART " },
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(1));
        let ai = audit_block.inner(cols[1]);
        f.render_widget(audit_block, cols[1]);
        let audit_lines = vec![
            kv_row(if zh { "整盘字节" } else { "Raw Bytes" }, 10, format!("{} B", format_with_commas(layout.total_bytes)), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD), ai.width, theme),
            kv_row(if zh { "容量换算" } else { "Scale" }, 10, format!("{:.2} GB ≈ {:.2} GiB", dec_gb, bin_gib), Style::default().fg(theme.teal), ai.width, theme),
            kv_row(if zh { "已划/对齐" } else { "Alloc/Pad" }, 10, format!("{:.2} GB · {:.1} MB {}", alloc_gb, unalloc_mb, if zh { "未分配" } else { "overhead" }), Style::default().fg(theme.text_muted), ai.width, theme),
            kv_row(if zh { "SMART健康" } else { "SMART" }, 10, smart_summary, Style::default().fg(theme.green).add_modifier(Modifier::BOLD), ai.width, theme),
            kv_row(if zh { "累计通电" } else { "Power-On" }, 10, poh_s, Style::default().fg(theme.text_muted), ai.width, theme),
        ];
        f.render_widget(Paragraph::new(audit_lines), ai);
        return;
    }

    // Single unified card (used on narrow, medium, and right column of wide dashboard)
    let block = Block::default()
        .title(Span::styled(
            if zh {
                if narrow { " 规格与容量审计 " } else { " 控制器与容量审计 " }
            } else if narrow {
                " Specs & Audit "
            } else {
                " Controller & Capacity Audit "
            },
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let trim_med = if inner.width < 50 && zh {
        match layout.trim_supported {
            Some(true) => "TRIM ✓",
            Some(false) => "TRIM ✗",
            None => "TRIM -",
        }
    } else {
        trim_badge
    };

    if narrow {
        let lines = vec![
            Line::from(Span::styled(
                truncate_to_width(
                    &format!(
                        "{} · {} B · {}",
                        layout.partition_scheme.split(' ').next().unwrap_or("GPT"),
                        layout.block_size_bytes,
                        trim_badge
                    ),
                    inner.width,
                ),
                Style::default().fg(theme.text_primary),
            )),
            Line::from(Span::styled(
                truncate_to_width(
                    &format!("{} · {} · FW {}", mon.vendor_name.as_deref().unwrap_or("-"), rem_s, mon.firmware_rev.as_deref().unwrap_or("-")),
                    inner.width,
                ),
                Style::default().fg(theme.text_muted),
            )),
            Line::from(Span::styled(
                truncate_to_width(&format!("{:.2} GB ≈ {:.2} GiB", dec_gb, bin_gib), inner.width),
                Style::default().fg(theme.teal),
            )),
            Line::from(Span::styled(
                truncate_to_width(&format!("{} · {}", smart_summary, poh_s), inner.width),
                Style::default().fg(theme.green),
            )),
        ];
        f.render_widget(Paragraph::new(lines), inner);
    } else if inner.width >= 68 && inner.height <= 6 {
        // Medium landscape: compact 2-column grid inside one card
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(inner);
        let left_lines = vec![
            kv_row(if zh { "厂商" } else { "Vendor" }, 6, format!("{} · FW {}", mon.vendor_name.as_deref().unwrap_or("-"), mon.firmware_rev.as_deref().unwrap_or("-")), Style::default().fg(theme.text_primary), cols[0].width.saturating_sub(1), theme),
            kv_row(if zh { "控制" } else { "Ctrl" }, 6, layout.controller_name.clone(), Style::default().fg(theme.teal), cols[0].width.saturating_sub(1), theme),
            kv_row(if zh { "属性" } else { "Media" }, 6, format!("{} · {} · {}", rem_s, ej_s, trim_med), Style::default().fg(theme.text_muted), cols[0].width.saturating_sub(1), theme),
            kv_row(if zh { "分区" } else { "Scheme" }, 6, format!("{} · {} B", layout.partition_scheme.split(' ').next().unwrap_or("GPT"), layout.block_size_bytes), Style::default().fg(theme.text_muted), cols[0].width.saturating_sub(1), theme),
        ];
        let right_lines = vec![
            kv_row(if zh { "字节" } else { "Bytes" }, 6, format!("{} B", format_with_commas(layout.total_bytes)), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD), cols[1].width, theme),
            kv_row(if zh { "换算" } else { "Scale" }, 6, format!("{:.2} GB ≈ {:.2} GiB", dec_gb, bin_gib), Style::default().fg(theme.teal), cols[1].width, theme),
            kv_row(if zh { "对齐" } else { "Alloc" }, 6, format!("{:.2} GB · {:.1} MB {}", alloc_gb, unalloc_mb, if zh { "未分" } else { "pad" }), Style::default().fg(theme.text_muted), cols[1].width, theme),
            kv_row(if zh { "健康" } else { "SMART" }, 6, format!("{} · {}", smart_summary, poh_s), Style::default().fg(theme.green).add_modifier(Modifier::BOLD), cols[1].width, theme),
        ];
        f.render_widget(Paragraph::new(left_lines), cols[0]);
        f.render_widget(Paragraph::new(right_lines), cols[1]);
    } else {
        // Right column of wide dashboard (clean stacked key-value pairs)
        let lw = if zh { 10 } else { 10 };
        let all_lines = vec![
            kv_row(if zh { "制造厂商" } else { "Vendor" }, lw, mon.vendor_name.as_deref().unwrap_or("-").to_string(), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD), inner.width, theme),
            kv_row(if zh { "控制芯片" } else { "Ctrl" }, lw, layout.controller_name.clone(), Style::default().fg(theme.teal), inner.width, theme),
            kv_row(if zh { "分区方案" } else { "Scheme" }, lw, layout.partition_scheme.clone(), Style::default().fg(theme.text_primary), inner.width, theme),
            kv_row(if zh { "介质属性" } else { "Media" }, lw, format!("{} · {} · {}", rem_s, ej_s, trim_med), Style::default().fg(theme.text_primary), inner.width, theme),
            kv_row(if zh { "逻辑块" } else { "Block" }, lw, format!("{} B · FW {}", layout.block_size_bytes, mon.firmware_rev.as_deref().unwrap_or("-")), Style::default().fg(theme.text_muted), inner.width, theme),
            kv_row(if zh { "整盘字节" } else { "Raw Bytes" }, lw, format!("{} B", format_with_commas(layout.total_bytes)), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD), inner.width, theme),
            kv_row(if zh { "容量换算" } else { "Scale" }, lw, format!("{:.2} GB ≈ {:.2} GiB", dec_gb, bin_gib), Style::default().fg(theme.teal), inner.width, theme),
            kv_row(if zh { "已划/对齐" } else { "Alloc/Pad" }, lw, format!("{:.2} GB · {:.1} MB {}", alloc_gb, unalloc_mb, if zh { "未分配" } else { "overhead" }), Style::default().fg(theme.text_muted), inner.width, theme),
            kv_row(if zh { "SMART健康" } else { "SMART" }, lw, smart_summary, Style::default().fg(theme.green).add_modifier(Modifier::BOLD), inner.width, theme),
            kv_row(if zh { "累计通电" } else { "Power-On" }, lw, poh_s, Style::default().fg(theme.text_muted), inner.width, theme),
        ];
        // Show the most essential rows when vertically constrained
        let vis: Vec<Line> = if inner.height as usize >= all_lines.len() {
            all_lines
        } else {
            let mut compact = Vec::new();
            for idx in [0, 1, 3, 5, 6, 8, 9] {
                if compact.len() >= inner.height as usize {
                    break;
                }
                compact.push(all_lines[idx].clone());
            }
            compact
        };
        f.render_widget(Paragraph::new(vis), inner);
    }
}

fn render_io_drive_layout_view(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    mon: &IoMonitorViewData,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    let Some(ref layout) = mon.drive_layout else {
        let b = Block::default()
            .title(Span::styled(
                if zh { " 硬盘组成与分区结构 " } else { " Drive Layout " },
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border));
        let inner = b.inner(area);
        f.render_widget(b, area);
        f.render_widget(
            Paragraph::new(if zh {
                "暂未读取到该硬盘分区表（按 [r] 刷新或重新插入设备）。"
            } else {
                "No partition table found for this drive."
            }),
            inner,
        );
        return;
    };

    let total_bytes = layout.total_bytes.max(1);
    let total_f = total_bytes as f64;
    let allocated_sum: u64 = layout.partitions.iter().map(|p| p.size_bytes).sum();
    let unalloc_bytes = layout.total_bytes.saturating_sub(allocated_sum);
    let dec_gb = layout.total_bytes as f64 / 1_000_000_000.0;
    let bin_gib = layout.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let is_root_disk = !mon.is_external && mon.bsd_name.as_deref() == Some("disk0");
    let scheme_short = layout.partition_scheme.split(' ').next().unwrap_or("GPT");
    let trim_badge = match layout.trim_supported {
        Some(true) => if zh { "自动清理(TRIM) ✓" } else { "TRIM ON" },
        Some(false) => if zh { "无自动清理(TRIM) ✗" } else { "TRIM OFF" },
        None => if zh { "TRIM 未知" } else { "TRIM -" },
    };
    let is_narrow = narrow || area.width < 66;
    let is_wide = !is_narrow && area.width >= 104;

    let part_colors = [
        theme.amber,
        theme.blue,
        theme.teal,
        theme.green,
        Color::Rgb(192, 132, 252),
        Color::Rgb(244, 143, 177),
    ];

    // Pre-build capacity legend groups so we know exact wrapped row count for height allocation
    let mut leg_groups: Vec<Vec<Span>> = Vec::with_capacity(layout.partitions.len() + 1);
    for (i, p) in layout.partitions.iter().enumerate() {
        let pct = (p.size_bytes as f64 / total_f) * 100.0;
        let sz_s = if p.size_bytes >= 1_000_000_000 {
            format!("{:.1}GB", p.size_bytes as f64 / 1_000_000_000.0)
        } else {
            format!("{:.0}MB", p.size_bytes as f64 / 1_000_000.0)
        };
        leg_groups.push(vec![
            Span::styled("■ ", Style::default().fg(part_colors[i % part_colors.len()])),
            Span::styled(
                format!("{} {:.2}% ({})", p.bsd_name, pct, sz_s),
                Style::default().fg(theme.text_primary),
            ),
        ]);
    }
    if unalloc_bytes >= 1_000_000 {
        leg_groups.push(vec![Span::styled(
            format!("░ {} ({:.2}%)", if zh { "未分配" } else { "Unalloc" }, (unalloc_bytes as f64 / total_f) * 100.0),
            Style::default().fg(theme.text_muted),
        )]);
    }
    let bar_inner_w = area.width.saturating_sub(if is_narrow { 2 } else { 4 });
    let leg_lines = wrap_span_groups(leg_groups, bar_inner_w, "  ", theme);
    let show_root_usage = !is_narrow && is_root_disk && snap.disk.total_bytes > 0 && area.height >= 24;
    let root_extra_h: u16 = if show_root_usage { 3 } else { 0 };
    let bar_h: u16 = (2 + 1 + leg_lines.len().min(3) as u16 + root_extra_h).min(area.height.saturating_sub(8)).max(4);

    // Compute clean partition card height (no empty slack!)
    let part_tbl_h: u16 = if is_narrow {
        (layout.partitions.len() as u16 * 2 + 3).min(area.height / 2).max(5)
    } else {
        (layout.partitions.len() as u16 + 3).min(area.height / 2).max(5)
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(bar_h),
            Constraint::Length(part_tbl_h),
            Constraint::Min(4),
        ])
        .split(area);

    // 1. Clean Proportional Capacity Map Card
    let bar_title = if is_narrow {
        if zh {
            format!(" 容量构成 · {:.2} GB ", dec_gb)
        } else {
            format!(" Capacity · {:.2} GB ", dec_gb)
        }
    } else if zh {
        format!(
            " 容量构成 · {:.2} GB ≈ {:.2} GiB · 严格按字节比例 ",
            dec_gb, bin_gib
        )
    } else {
        format!(
            " Capacity Map · {:.2} GB ≈ {:.2} GiB · True Byte Scale ",
            dec_gb, bin_gib
        )
    };
    let bar_block = Block::default()
        .title(Span::styled(bar_title, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if is_narrow { 0 } else { 1 }));
    let bi = bar_block.inner(chunks[0]);
    f.render_widget(bar_block, chunks[0]);

    if bi.height >= 2 {
        let mut fracs: Vec<(f64, Color)> = layout
            .partitions
            .iter()
            .enumerate()
            .map(|(i, p)| ((p.size_bytes as f64) / total_f, part_colors[i % part_colors.len()]))
            .collect();
        if unalloc_bytes > 0 {
            fracs.push(((unalloc_bytes as f64) / total_f, theme.card_bg));
        }
        render_exact_partition_bar(
            f,
            Rect { x: bi.x, y: bi.y, width: bi.width, height: 1 },
            &fracs,
            theme.card_bg,
        );

        let leg_h = (leg_lines.len() as u16).min(bi.height.saturating_sub(1 + root_extra_h)).max(1);
        f.render_widget(
            Paragraph::new(leg_lines.into_iter().take(leg_h as usize).collect::<Vec<_>>()),
            Rect { x: bi.x, y: bi.y + 1, width: bi.width, height: leg_h },
        );

        // Optional Root APFS Container Usage bar (disk0 only, tall screens)
        let root_y = bi.y + 1 + leg_h;
        if show_root_usage && bi.y + bi.height >= root_y + 3 {
            let used_f = snap.disk.used_bytes as f64;
            let cap_f = snap.disk.total_bytes as f64;
            let used_pct = (used_f / cap_f).clamp(0.0, 1.0);
            let free_pct = (1.0 - used_pct).max(0.0);
            let used_col = if used_pct >= 0.85 {
                theme.red
            } else if used_pct >= 0.70 {
                theme.amber
            } else {
                theme.teal
            };
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        if zh { "主容器已用/可用：" } else { "Root Container: " },
                        Style::default().fg(theme.text_muted),
                    ),
                    Span::styled(
                        format!("■ {} {} ({:.2}%)", if zh { "已用" } else { "Used" }, format_bytes_human(snap.disk.used_bytes), used_pct * 100.0),
                        Style::default().fg(used_col).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("   ░ {} {} ({:.2}%)", if zh { "可用" } else { "Free" }, format_bytes_human(snap.disk.total_bytes.saturating_sub(snap.disk.used_bytes)), free_pct * 100.0),
                        Style::default().fg(theme.text_muted),
                    ),
                ])),
                Rect { x: bi.x, y: root_y, width: bi.width, height: 1 },
            );
            render_exact_partition_bar(
                f,
                Rect { x: bi.x, y: root_y + 1, width: bi.width, height: 1 },
                &[(used_pct, used_col), (free_pct, theme.card_bg)],
                theme.card_bg,
            );
            let extra_stats = format!(
                "{} {}  ·  {} {}  ·  {} {}",
                if zh { "累计读" } else { "Read" },
                mon.smart.read_tb.map(|v| format!("{:.2} TB", v)).unwrap_or_else(|| "-".into()),
                if zh { "累计写" } else { "Write" },
                mon.smart.written_tb.map(|v| format!("{:.2} TB", v)).unwrap_or_else(|| "-".into()),
                if zh { "健康度" } else { "Health" },
                mon.smart.health_pct.map(|h| format!("{}%", h)).unwrap_or_else(|| "-".into()),
            );
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width(&extra_stats, bi.width),
                    Style::default().fg(theme.text_muted),
                ))),
                Rect { x: bi.x, y: root_y + 2, width: bi.width, height: 1 },
            );
        }
    }

    // 2. Clean Responsive Partition Table Card (replaces cluttered arrow banner!)
    let part_title = if is_narrow {
        format!(" {} ", truncate_to_width(&layout.controller_name, area.width.saturating_sub(6)))
    } else if zh {
        format!(
            " {} · {} · {} · {} B · {} 个分区 ",
            layout.controller_name,
            scheme_short,
            trim_badge,
            layout.block_size_bytes,
            layout.partitions.len(),
        )
    } else {
        format!(
            " {} · {} · {} · {} B · {} slices ",
            layout.controller_name,
            scheme_short,
            trim_badge,
            layout.block_size_bytes,
            layout.partitions.len(),
        )
    };
    let table_block = Block::default()
        .title(Span::styled(part_title, Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if is_narrow { 0 } else { 1 }));
    let ti = table_block.inner(chunks[1]);
    f.render_widget(table_block, chunks[1]);

    if is_narrow {
        let mut lines = Vec::new();
        for (i, p) in layout.partitions.iter().enumerate() {
            let col = part_colors[i % part_colors.len()];
            let frac = p.size_bytes as f64 / total_f;
            let pct = frac * 100.0;
            let (dec_sz, _) = format_bytes_pair(p.size_bytes);
            let bar = mini_ratio_bar(frac, 6);
            lines.push(Line::from(vec![
                Span::styled("■ ", Style::default().fg(col)),
                Span::styled(format!("{} ", p.bsd_name), Style::default().fg(col).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{} ", bar), Style::default().fg(col)),
                Span::styled(format!("{} ({:.2}%)", dec_sz, pct), Style::default().fg(theme.text_primary)),
            ]));
            let lbl = localize_apfs_label(&p.label, zh);
            let purp = drive_partition_purpose(&p.content_type, &p.role_desc, zh);
            lines.push(Line::from(vec![
                Span::styled("  ", Style::default()),
                Span::styled(truncate_to_width(&lbl, 16), Style::default().fg(theme.teal)),
                Span::styled(" · ", Style::default().fg(theme.border)),
                Span::styled(truncate_to_width(purp, ti.width.saturating_sub(21)), Style::default().fg(theme.text_muted)),
            ]));
        }
        f.render_widget(Paragraph::new(lines), ti);
    } else {
        let header = if is_wide {
            Row::new(if zh {
                vec!["设备", "卷标 / 名称", "分区类型", "十进制 (GB)", "二进制 (GiB)", "整盘占比", "功能与用途"]
            } else {
                vec!["Slice", "Label", "Type", "Size (GB)", "Size (GiB)", "Share", "Purpose"]
            })
        } else {
            Row::new(if zh {
                vec!["设备", "卷标 / 名称", "类型", "容量", "整盘占比", "用途"]
            } else {
                vec!["Slice", "Label", "Type", "Size", "Share", "Purpose"]
            })
        }
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));

        let rows: Vec<Row> = layout
            .partitions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let col = part_colors[i % part_colors.len()];
                let frac = (p.size_bytes as f64) / total_f;
                let pct = frac * 100.0;
                let (dec_sz, bin_sz) = format_bytes_pair(p.size_bytes);
                let bar = format!("{} {:>6.2}%", mini_ratio_bar(frac, if is_wide { 8 } else { 5 }), pct);
                let disp_label = localize_apfs_label(&p.label, zh);
                let purp = drive_partition_purpose(&p.content_type, &p.role_desc, zh);
                if is_wide {
                    Row::new(vec![
                        Cell::from(format!("■ {}", p.bsd_name)).style(Style::default().fg(col).add_modifier(Modifier::BOLD)),
                        Cell::from(disp_label).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                        Cell::from(p.content_type.as_str()).style(Style::default().fg(theme.blue)),
                        Cell::from(dec_sz).style(Style::default().fg(theme.teal)),
                        Cell::from(bin_sz).style(Style::default().fg(theme.text_muted)),
                        Cell::from(bar).style(Style::default().fg(col)),
                        Cell::from(purp).style(Style::default().fg(theme.text_muted)),
                    ])
                } else {
                    Row::new(vec![
                        Cell::from(format!("■ {}", p.bsd_name)).style(Style::default().fg(col).add_modifier(Modifier::BOLD)),
                        Cell::from(disp_label).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                        Cell::from(drive_short_type(&p.content_type, false)).style(Style::default().fg(theme.blue)),
                        Cell::from(dec_sz).style(Style::default().fg(theme.teal)),
                        Cell::from(bar).style(Style::default().fg(col)),
                        Cell::from(purp).style(Style::default().fg(theme.text_muted)),
                    ])
                }
            })
            .collect();

        let table = if is_wide {
            Table::new(
                rows,
                [
                    Constraint::Length(10),
                    Constraint::Length(20),
                    Constraint::Length(20),
                    Constraint::Length(12),
                    Constraint::Length(13),
                    Constraint::Length(17),
                    Constraint::Min(15),
                ],
            )
        } else if ti.width >= 82 {
            Table::new(
                rows,
                [
                    Constraint::Length(10),
                    Constraint::Length(20),
                    Constraint::Length(12),
                    Constraint::Length(10),
                    Constraint::Length(14),
                    Constraint::Min(12),
                ],
            )
        } else {
            Table::new(
                rows,
                [
                    Constraint::Length(10),
                    Constraint::Length(15),
                    Constraint::Length(11),
                    Constraint::Length(10),
                    Constraint::Length(14),
                    Constraint::Min(10),
                ],
            )
        }
        .header(header)
        .column_spacing(1);
        f.render_widget(table, ti);
    }

    // 3. Responsive Structured Detail Cards (Wide 2-col dashboard / Medium & Narrow clean stack)
    let lower = chunks[2];
    if lower.height < 4 {
        return;
    }

    let has_nvme = mon.nvme_specs.is_some();
    let has_vols = !snap.disk.volumes.is_empty();

    if is_wide && has_nvme {
        // Side-by-side 2-column enterprise dashboard
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(lower);
        if let Some(ref specs) = mon.nvme_specs {
            render_nvme_health_card(f, cols[0], mon, specs, false, zh, theme);
        }
        if has_vols && cols[1].height >= 13 {
            let vol_h = (snap.disk.volumes.len() as u16 + 3).clamp(4, (cols[1].height / 3).max(4));
            let rchunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(vol_h), Constraint::Min(6)])
                .split(cols[1]);
            render_volumes_card(f, rchunks[0], snap, false, zh, theme);
            render_controller_audit_card(f, rchunks[1], mon, layout, allocated_sum, unalloc_bytes, dec_gb, bin_gib, trim_badge, false, zh, theme);
        } else {
            render_controller_audit_card(f, cols[1], mon, layout, allocated_sum, unalloc_bytes, dec_gb, bin_gib, trim_badge, false, zh, theme);
        }
    } else if !is_narrow && has_nvme && lower.width >= 72 && lower.height >= 6 && lower.height <= 12 {
        // Medium landscape (e.g. 88x30): crisp 52/48 side-by-side so BOTH NVMe health & Audit stay visible
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(lower);
        if let Some(ref specs) = mon.nvme_specs {
            render_nvme_health_card(f, cols[0], mon, specs, false, zh, theme);
        }
        render_controller_audit_card(f, cols[1], mon, layout, allocated_sum, unalloc_bytes, dec_gb, bin_gib, trim_badge, false, zh, theme);
    } else if !is_narrow && !has_nvme {
        // No NVMe Identify (e.g. USB bridge): full-width Volumes (optional) + 50/50 Controller & Audit
        if has_vols && lower.height >= 11 {
            let vol_h = (snap.disk.volumes.len() as u16 + 3).clamp(4, lower.height.saturating_sub(7));
            let vchunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(vol_h), Constraint::Length(7)])
                .split(lower);
            render_volumes_card(f, vchunks[0], snap, false, zh, theme);
            render_controller_audit_card(f, vchunks[1], mon, layout, allocated_sum, unalloc_bytes, dec_gb, bin_gib, trim_badge, false, zh, theme);
        } else {
            render_controller_audit_card(f, lower, mon, layout, allocated_sum, unalloc_bytes, dec_gb, bin_gib, trim_badge, false, zh, theme);
        }
    } else {
        // Medium & Narrow vertical stack with graceful height degradation
        let mut constraints: Vec<Constraint> = Vec::new();
        let mut slots: Vec<&str> = Vec::new();

        if has_nvme && lower.height >= 10 {
            let nv_h = if is_narrow {
                6.min(lower.height.saturating_sub(6))
            } else {
                let ps_n = mon.nvme_specs.as_ref().map(|s| s.power_states.len() as u16).unwrap_or(0);
                // Side-by-side NVMe card fits ALL 5 power states in ps_n + 4 lines (border + header + table hdr + rows)!
                let desired = if lower.width >= 94 {
                    ps_n.max(6) + 4
                } else {
                    ps_n + 9
                };
                desired.min(lower.height.saturating_sub(5)).max(6)
            };
            constraints.push(Constraint::Length(nv_h));
            slots.push("nvme");
        }
        let audit_min: u16 = if is_narrow { 6 } else { 6 };
        let used_nv: u16 = if !constraints.is_empty() {
            match constraints[0] {
                Constraint::Length(h) => h,
                _ => 0,
            }
        } else {
            0
        };
        let rem_after_nv = lower.height.saturating_sub(used_nv);
        if has_vols && rem_after_nv >= audit_min + 4 {
            let vh = (snap.disk.volumes.len() as u16 + 3).clamp(4, rem_after_nv.saturating_sub(audit_min));
            constraints.push(Constraint::Length(vh));
            slots.push("vols");
        }
        constraints.push(Constraint::Min(4));
        slots.push("audit");

        let vchunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(constraints)
            .split(lower);
        for (i, slot) in slots.into_iter().enumerate() {
            match slot {
                "nvme" => {
                    if let Some(ref specs) = mon.nvme_specs {
                        render_nvme_health_card(f, vchunks[i], mon, specs, is_narrow, zh, theme);
                    }
                }
                "vols" => render_volumes_card(f, vchunks[i], snap, is_narrow, zh, theme),
                "audit" => render_controller_audit_card(f, vchunks[i], mon, layout, allocated_sum, unalloc_bytes, dec_gb, bin_gib, trim_badge, is_narrow, zh, theme),
                _ => {}
            }
        }
    }
}

fn role_color(role: LanNodeRole, theme: &Theme) -> Color {
    match role {
        LanNodeRole::Gateway => theme.amber,
        LanNodeRole::ThisMac => theme.green,
        LanNodeRole::AppleDevice => theme.blue,
        LanNodeRole::NasOrServer => theme.teal,
        LanNodeRole::Printer => Color::Rgb(192, 132, 252),
        LanNodeRole::SmartIot => theme.teal,
        LanNodeRole::MobilePrivate => Color::Rgb(244, 143, 177),
        LanNodeRole::LanHost => theme.text_muted,
    }
}

fn topo_node_display_name(node: &LanTopologyNode, zh: bool) -> String {
    if let Some(ref host) = node.hostname {
        return host.trim_end_matches(".local").to_string();
    }
    if let Some(ref model) = node.device_model {
        return model.clone();
    }
    if node.is_gateway {
        return if zh { "主路由网关" } else { "Gateway" }.to_string();
    }
    if node.is_self {
        return if zh { "本机 Mac" } else { "This Mac" }.to_string();
    }
    if node.is_private_mac {
        return if zh { "移动/隐私MAC" } else { "Private MAC" }.to_string();
    }
    node.ip.clone()
}

fn format_topo_rtt(rtt_ms: Option<f32>) -> String {
    match rtt_ms {
        Some(ms) if ms < 1.0 => format!("{:.1}ms", ms),
        Some(ms) => format!("{:.0}ms", ms),
        None => "-".to_string(),
    }
}

fn render_topology_tab(
    f: &mut Frame,
    area: Rect,
    ctx: &NetModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let hdr_h = if narrow { 4 } else { 3 };
    let insp_h = if narrow { 7 } else { 7 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(hdr_h),
            Constraint::Min(6),
            Constraint::Length(insp_h.min(area.height / 2).max(4)),
        ])
        .split(area);

    // 1. Top Network Header Banner
    let hdr_block = Block::default()
        .title(Span::styled(
            if zh { " 子网总览与主动探测范围 " } else { " Subnet Overview & Discovery " },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let hdr_inner = hdr_block.inner(chunks[0]);
    f.render_widget(hdr_block, chunks[0]);

    let Some(topo) = ctx.topology else {
        let msg = if ctx.topo_scanning {
            if zh {
                "正在扫描全屋局域网：ICMP /24 全段探测 + mDNS 服务发现 + 端口指纹识别..."
            } else {
                "Scanning home network: ICMP /24 sweep + mDNS Bonjour + TCP port & banner probes..."
            }
        } else if zh {
            "点击 [r]全网扫描 开始绘制家庭网络拓扑图。"
        } else {
            "Press [r] Deep Scan to map the home network topology."
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(msg, Style::default().fg(theme.teal)))),
            hdr_inner,
        );
        return;
    };

    let ssid_lbl = topo.ssid.as_deref().unwrap_or(topo.interface.as_str());
    let scan_tag = if ctx.topo_scanning {
        if zh { "扫描中..." } else { "Scanning..." }.to_string()
    } else {
        format!("{}ms @ {}", topo.scan_duration_ms, topo.scanned_at)
    };
    let apple_cnt = topo
        .nodes
        .iter()
        .filter(|n| matches!(n.role, LanNodeRole::AppleDevice | LanNodeRole::ThisMac))
        .count();
    let other_cnt = topo.nodes.len().saturating_sub(apple_cnt);

    let summary_lines = if narrow {
        vec![
            Line::from(vec![
                Span::styled("● ", Style::default().fg(theme.green)),
                Span::styled(ssid_lbl, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled(format!(" · {}", topo.subnet_cidr), Style::default().fg(theme.teal)),
            ]),
            Line::from(vec![
                Span::styled(
                    format!(
                        "{}:{} · ",
                        if zh { "设备" } else { "Hosts" },
                        topo.nodes.len()
                    ),
                    Style::default().fg(theme.amber),
                ),
                Span::styled(scan_tag, Style::default().fg(theme.text_muted)),
            ]),
        ]
    } else {
        vec![Line::from(vec![
            Span::styled("● ", Style::default().fg(theme.green)),
            Span::styled(
                ssid_lbl,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" ({})", topo.interface), Style::default().fg(theme.text_muted)),
            Span::styled("  │  ", Style::default().fg(theme.border)),
            Span::styled(
                if zh { "子网 " } else { "CIDR " },
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(&topo.subnet_cidr, Style::default().fg(theme.teal)),
            Span::styled("  │  ", Style::default().fg(theme.border)),
            Span::styled(
                format!(
                    "{}: {} (Apple {}, {} {})",
                    if zh { "发现节点" } else { "Nodes" },
                    topo.nodes.len(),
                    apple_cnt,
                    if zh { "其他" } else { "Other" },
                    other_cnt
                ),
                Style::default().fg(theme.amber),
            ),
            Span::styled("  │  ", Style::default().fg(theme.border)),
            Span::styled(scan_tag, Style::default().fg(theme.text_muted)),
        ])]
    };
    f.render_widget(Paragraph::new(summary_lines), hdr_inner);

    // 2. Main Visual Hub-and-Spoke Map Area
    let map_title = match (zh, narrow) {
        (true, true) => " 拓扑节点 (点选查看端口) ",
        (true, false) => " 家庭网络拓扑结构图（↑↓←→ 或鼠标点选节点查看端口与详情） ",
        (false, true) => " LAN Tree (Select node) ",
        (false, false) => " Home Network Hub-and-Spoke Map (Click or Arrow keys to inspect) ",
    };
    let map_block = Block::default()
        .title(Span::styled(
            map_title,
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let map_inner = map_block.inner(chunks[1]);
    f.render_widget(map_block, chunks[1]);

    if topo.nodes.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                if zh { "暂未发现活跃局域网节点，请检查网络或按 [r] 重扫。" } else { "No active LAN hosts found. Press [r] to scan." },
                Style::default().fg(theme.text_muted),
            ))),
            map_inner,
        );
    } else if narrow || map_inner.width < 64 {
        render_topology_tree_mobile(f, map_inner, topo, ctx.selected_topo, zh, theme, hits);
    } else {
        render_topology_hub_desktop(f, map_inner, topo, ctx.selected_topo, zh, theme, hits);
    }

    // 3. Bottom Selected Node Inspector
    if chunks[2].height >= 3 {
        let sel = topo.nodes.get(ctx.selected_topo);
        render_topology_inspector(f, chunks[2], sel, narrow, zh, theme);
    }
}

fn render_topology_hub_desktop(
    f: &mut Frame,
    area: Rect,
    topo: &HomeNetworkTopology,
    selected_idx: usize,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.height < 6 || area.width < 40 {
        return;
    }
    let gw_idx = topo.nodes.iter().position(|n| n.is_gateway);
    let leaf_indices: Vec<usize> = topo
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != gw_idx)
        .map(|(i, _)| i)
        .collect();

    let v_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Top tier: Internet + Gateway Hub
            Constraint::Length(1), // Vertical trunk from Gateway Hub
            Constraint::Length(1), // Horizontal distribution bus
            Constraint::Min(4),    // Bottom tier: LAN leaf grid
        ])
        .split(area);

    // Top Tier: [ WAN Internet ] <--- rtt ---> [ ◈ Gateway Hub ]
    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(42),
            Constraint::Length(14),
            Constraint::Min(24),
        ])
        .split(v_chunks[0]);

    let wan_ip = topo.wan_target.as_deref().unwrap_or("Internet");
    let wan_rtt_str = format_topo_rtt(topo.wan_rtt_ms);
    let wan_block = Block::default()
        .title(Span::styled(
            if zh { " 广域网出口 " } else { " WAN Uplink " },
            Style::default().fg(theme.text_muted),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.green));
    let wi = wan_block.inner(top_cols[0]);
    f.render_widget(wan_block, top_cols[0]);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("● ", Style::default().fg(theme.green)),
            Span::styled(wan_ip, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("  DNS {}", topo.dns_servers.first().map(String::as_str).unwrap_or("-")),
                Style::default().fg(theme.text_muted),
            ),
        ])),
        wi,
    );

    let link_color = match topo.wan_rtt_ms {
        Some(ms) if ms <= 40.0 => theme.green,
        Some(_) => theme.amber,
        None => theme.text_muted,
    };
    f.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            Line::from(vec![
                Span::styled("◀─", Style::default().fg(link_color)),
                Span::styled(format!("{:^6}", wan_rtt_str), Style::default().fg(link_color).add_modifier(Modifier::BOLD)),
                Span::styled("─▶", Style::default().fg(link_color)),
            ]),
        ])
        .alignment(Alignment::Center),
        top_cols[1],
    );

    if let Some(gi) = gw_idx {
        let gw = &topo.nodes[gi];
        let is_sel = selected_idx == gi;
        let gw_border = if is_sel { theme.amber } else { theme.blue };
        let gw_block = Block::default()
            .title(Span::styled(
                if zh { " ◈ 核心网关路由器 " } else { " ◈ Router Gateway " },
                Style::default().fg(gw_border).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(if is_sel { BorderType::Thick } else { BorderType::Rounded })
            .border_style(Style::default().fg(gw_border));
        let gwi = gw_block.inner(top_cols[2]);
        f.render_widget(gw_block, top_cols[2]);
        let gw_mac = if gw.mac == "-" {
            if zh { "MAC隐藏" } else { "MAC hidden" }.to_string()
        } else {
            gw.mac.clone()
        };
        let gw_rtt_col = match gw.rtt_ms {
            Some(ms) if ms <= 25.0 => theme.green,
            Some(ms) if ms <= 80.0 => theme.amber,
            Some(_) => theme.red,
            None => theme.text_muted,
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("● ", Style::default().fg(gw_rtt_col)),
                Span::styled(&gw.ip, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  {}  ", gw_mac), Style::default().fg(theme.text_muted)),
                Span::styled(format_topo_rtt(gw.rtt_ms), Style::default().fg(gw_rtt_col).add_modifier(Modifier::BOLD)),
            ])),
            gwi,
        );
        hits.push(top_cols[2], UiAction::NetSelectTopoNode(gi));
    } else {
        let gw_ip = topo.gateway_ip.as_deref().unwrap_or("-");
        let gw_block = Block::default()
            .title(Span::styled(" ◈ Gateway ", Style::default().fg(theme.blue)))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border));
        let gwi = gw_block.inner(top_cols[2]);
        f.render_widget(gw_block, top_cols[2]);
        f.render_widget(Paragraph::new(gw_ip), gwi);
    }

    // Vertical trunk directly beneath the Gateway Hub box center
    let gw_center_rel = (top_cols[2].x + top_cols[2].width / 2).saturating_sub(area.x) as usize;
    let bus_w = v_chunks[2].width as usize;
    let trunk_idx = gw_center_rel.min(bus_w.saturating_sub(1));
    let mut trunk_chars = vec![' '; bus_w.max(1)];
    if bus_w > 0 {
        trunk_chars[trunk_idx] = '│';
    }
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            trunk_chars.into_iter().collect::<String>(),
            Style::default().fg(theme.blue),
        ))),
        v_chunks[1],
    );

    // Horizontal Distribution Bus Connector aligned to column centers
    let cols_per_row: usize = if v_chunks[3].width >= 96 && leaf_indices.len() >= 3 {
        3
    } else if leaf_indices.len() >= 2 {
        2
    } else {
        1
    };
    let col_centers: Vec<usize> = (0..cols_per_row)
        .map(|c| (bus_w * (2 * c + 1) / (2 * cols_per_row)).min(bus_w.saturating_sub(1)))
        .collect();
    let min_x = col_centers.iter().copied().min().unwrap_or(0).min(trunk_idx);
    let max_x = col_centers.iter().copied().max().unwrap_or(0).max(trunk_idx);
    let mut bus_chars = vec![' '; bus_w.max(1)];
    for x in min_x..=max_x {
        if x < bus_chars.len() {
            bus_chars[x] = '─';
        }
    }
    for &cx in &col_centers {
        if cx < bus_chars.len() {
            bus_chars[cx] = if cx == min_x && cx != trunk_idx {
                '┌'
            } else if cx == max_x && cx != trunk_idx {
                '┐'
            } else {
                '┬'
            };
        }
    }
    if trunk_idx < bus_chars.len() {
        bus_chars[trunk_idx] = if col_centers.contains(&trunk_idx) {
            '┼'
        } else if trunk_idx == max_x {
            '┘'
        } else if trunk_idx == min_x {
            '└'
        } else {
            '┴'
        };
    }
    let bus_line: String = bus_chars.into_iter().collect();
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(bus_line, Style::default().fg(theme.blue)))),
        v_chunks[2],
    );

    // Leaf Node Cards Grid
    if leaf_indices.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                if zh { "未发现其他局域网终端设备。" } else { "No other LAN devices detected." },
                Style::default().fg(theme.text_muted),
            ))),
            v_chunks[3],
        );
        return;
    }

    let row_count = leaf_indices.len().div_ceil(cols_per_row);
    let card_h: u16 = if v_chunks[3].height >= (row_count as u16) * 6 {
        6
    } else if v_chunks[3].height >= (row_count as u16) * 5 {
        5
    } else if v_chunks[3].height >= (row_count as u16) * 4 {
        4
    } else {
        3
    };
    let visible_rows = (v_chunks[3].height / card_h).max(1) as usize;
    let sel_leaf_pos = leaf_indices.iter().position(|&i| i == selected_idx).unwrap_or(0);
    let sel_row = sel_leaf_pos / cols_per_row;
    let start_row = sel_row.saturating_sub(visible_rows.saturating_sub(1));

    let row_constraints: Vec<Constraint> = (0..visible_rows.min(row_count))
        .map(|_| Constraint::Length(card_h))
        .collect();
    let grid_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(row_constraints)
        .split(v_chunks[3]);

    for (r_vis, &row_rect) in grid_rows.iter().enumerate() {
        let abs_row = start_row + r_vis;
        if abs_row >= row_count {
            break;
        }
        let col_constraints: Vec<Constraint> = (0..cols_per_row)
            .map(|_| Constraint::Ratio(1, cols_per_row as u32))
            .collect();
        let row_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(col_constraints)
            .split(row_rect);

        for c in 0..cols_per_row {
            let leaf_pos = abs_row * cols_per_row + c;
            let Some(&node_idx) = leaf_indices.get(leaf_pos) else {
                break;
            };
            let node = &topo.nodes[node_idx];
            let card_rect = row_cols[c];
            let is_sel = node_idx == selected_idx;
            let rc = role_color(node.role, theme);
            let border_col = if is_sel { theme.amber } else { rc };

            let name = topo_node_display_name(node, zh);
            let rtt_s = format_topo_rtt(node.rtt_ms);
            let rtt_col = match node.rtt_ms {
                Some(ms) if ms <= 15.0 => theme.green,
                Some(ms) if ms <= 60.0 => theme.amber,
                Some(_) => theme.red,
                None => theme.text_muted,
            };
            let inner_w = card_rect.width.saturating_sub(4) as usize;
            let max_name = inner_w.saturating_sub(rtt_s.len() + 3);
            let card_title = format!(
                " {} {} ",
                node.role.icon(),
                truncate_to_width(&name, max_name.max(6) as u16)
            );

            let block = Block::default()
                .title(Span::styled(
                    card_title,
                    Style::default()
                        .fg(if is_sel { theme.amber } else { rc })
                        .add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(if is_sel { BorderType::Thick } else { BorderType::Rounded })
                .border_style(Style::default().fg(border_col))
                .padding(Padding::horizontal(1));
            let inner = block.inner(card_rect);
            f.render_widget(block, card_rect);

            let line1 = Line::from(vec![
                Span::styled("● ", Style::default().fg(rtt_col)),
                Span::styled(
                    &node.ip,
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  ", Style::default()),
                Span::styled(rtt_s, Style::default().fg(rtt_col).add_modifier(Modifier::BOLD)),
            ]);

            let line2 = Line::from(vec![
                Span::styled(node.role.label(zh), Style::default().fg(rc)),
                Span::styled(" · ", Style::default().fg(theme.text_muted)),
                Span::styled(&node.discovery_source, Style::default().fg(theme.text_muted)),
            ]);

            let mdns_line = if !node.mdns_services.is_empty() {
                node.mdns_services.iter().take(2).cloned().collect::<Vec<_>>().join(" · ")
            } else if node.mac != "-" {
                format!("MAC {}", node.mac)
            } else {
                if zh { "静默/隐私设备" } else { "Silent/Private" }.to_string()
            };

            let port_line = if !node.open_ports.is_empty() {
                let ports: Vec<String> = node
                    .open_ports
                    .iter()
                    .take(3)
                    .map(|p| format!(":{} {}", p.port, p.label))
                    .collect();
                let extra = node.open_ports.len().saturating_sub(3);
                if extra > 0 {
                    format!("{} +{}", ports.join("  "), extra)
                } else {
                    ports.join("  ")
                }
            } else {
                if zh { "无开放常见端口" } else { "No open common ports" }.to_string()
            };

            let mut lines = vec![line1];
            if inner.height >= 2 {
                lines.push(line2);
            }
            if inner.height >= 3 {
                lines.push(Line::from(Span::styled(
                    truncate_to_width(&mdns_line, inner.width),
                    Style::default().fg(theme.blue),
                )));
            }
            if inner.height >= 4 {
                lines.push(Line::from(Span::styled(
                    truncate_to_width(&port_line, inner.width),
                    Style::default().fg(theme.amber),
                )));
            }
            f.render_widget(Paragraph::new(lines), inner);
            hits.push(card_rect, UiAction::NetSelectTopoNode(node_idx));
        }
    }
}

fn render_topology_tree_mobile(
    f: &mut Frame,
    area: Rect,
    topo: &HomeNetworkTopology,
    selected_idx: usize,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.height == 0 || area.width < 12 {
        return;
    }
    let mut y = area.y;
    let end_y = area.y + area.height;

    // Header Uplink line
    let wan_line = Line::from(vec![
        Span::styled("● WAN ", Style::default().fg(theme.green)),
        Span::styled(topo.wan_target.as_deref().unwrap_or("-"), Style::default().fg(theme.text_primary)),
        Span::styled(format!(" ({})", format_topo_rtt(topo.wan_rtt_ms)), Style::default().fg(theme.teal)),
    ]);
    f.render_widget(Paragraph::new(wan_line), Rect { x: area.x, y, width: area.width, height: 1 });
    y += 1;

    let rows_avail = (end_y.saturating_sub(y)) as usize;
    let scroll_start = selected_idx.saturating_sub(rows_avail.saturating_sub(1));

    for (idx, node) in topo.nodes.iter().enumerate().skip(scroll_start) {
        if y >= end_y {
            break;
        }
        let is_sel = idx == selected_idx;
        let rc = role_color(node.role, theme);
        let branch = if node.is_gateway {
            "▼ "
        } else if idx + 1 == topo.nodes.len() {
            "└─"
        } else {
            "├─"
        };
        let marker = if is_sel { "▶" } else { " " };
        let name = topo_node_display_name(node, zh);
        let rtt = format_topo_rtt(node.rtt_ms);
        let name_budget = (area.width as usize).saturating_sub(node.ip.len() + rtt.len() + 9);

        let row_rect = Rect { x: area.x, y, width: area.width, height: 1 };
        let bg = if is_sel {
            Style::default().bg(Color::Rgb(35, 45, 65))
        } else {
            Style::default()
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(marker, Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                Span::styled(branch, Style::default().fg(theme.border)),
                Span::styled(format!("{} ", node.role.icon()), Style::default().fg(rc)),
                Span::styled(&node.ip, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!(" {} ", truncate_to_width(&name, name_budget.max(4) as u16)),
                    Style::default().fg(rc),
                ),
                Span::styled(rtt, Style::default().fg(theme.green)),
            ]))
            .style(bg),
            row_rect,
        );
        hits.push(row_rect, UiAction::NetSelectTopoNode(idx));
        y += 1;
    }
}

fn render_topology_inspector(
    f: &mut Frame,
    area: Rect,
    selected: Option<&LanTopologyNode>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    let block = Block::default()
        .title(Span::styled(
            if zh { " 选中设备端口与服务档案 " } else { " Selected Node Inspector " },
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(node) = selected else {
        return;
    };
    let rc = role_color(node.role, theme);
    let host_lbl = node.hostname.as_deref().unwrap_or("-");
    let mac_lbl = if node.mac == "-" {
        if zh { "MAC 已由系统隐藏 (sudo vitals lan 可显全)" } else { "MAC hidden by OS privacy" }
    } else {
        node.mac.as_str()
    };
    let ports_text = if node.open_ports.is_empty() {
        if zh { "无常见开放 TCP 服务端口" } else { "No common open TCP ports" }.to_string()
    } else {
        node.open_ports
            .iter()
            .map(|p| match &p.detail {
                Some(det) => format!(":{} {} ({})", p.port, p.label, det),
                None => format!(":{} {}", p.port, p.label),
            })
            .collect::<Vec<_>>()
            .join("  ·  ")
    };
    let mdns_text = if node.mdns_services.is_empty() {
        "-".to_string()
    } else {
        node.mdns_services.join(", ")
    };

    if narrow {
        let lines = vec![
            Line::from(vec![
                Span::styled(format!("{} ", node.role.icon()), Style::default().fg(rc)),
                Span::styled(&node.ip, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled(format!(" ({}) ", host_lbl), Style::default().fg(theme.teal)),
                Span::styled(format_topo_rtt(node.rtt_ms), Style::default().fg(theme.green)),
            ]),
            Line::from(vec![
                Span::styled("MAC: ", Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(mac_lbl, inner.width.saturating_sub(6)),
                    Style::default().fg(theme.text_primary),
                ),
            ]),
            Line::from(vec![
                Span::styled("mDNS: ", Style::default().fg(theme.text_muted)),
                Span::styled(
                    truncate_to_width(&mdns_text, inner.width.saturating_sub(7)),
                    Style::default().fg(theme.blue),
                ),
            ]),
            Line::from(vec![
                Span::styled(if zh { "端口: " } else { "Ports: " }, Style::default().fg(theme.text_muted)),
                Span::styled(ports_text, Style::default().fg(theme.amber)),
            ]),
        ];
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
    } else {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
            .split(inner);

        let left_lines = vec![
            Line::from(vec![
                Span::styled(format!("{} ", node.role.icon()), Style::default().fg(rc)),
                Span::styled(node.role.label(zh), Style::default().fg(rc).add_modifier(Modifier::BOLD)),
                Span::styled("  │  ", Style::default().fg(theme.border)),
                Span::styled(&node.ip, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
            ]),
            Line::from(vec![
                Span::styled(if zh { "主机名: " } else { "Host: " }, Style::default().fg(theme.text_muted)),
                Span::styled(host_lbl, Style::default().fg(theme.teal)),
                Span::styled(format!("  ·  RTT {}", format_topo_rtt(node.rtt_ms)), Style::default().fg(theme.green)),
            ]),
            Line::from(vec![
                Span::styled("MAC: ", Style::default().fg(theme.text_muted)),
                Span::styled(truncate_to_width(mac_lbl, cols[0].width.saturating_sub(6)), Style::default().fg(theme.text_primary)),
            ]),
            Line::from(vec![
                Span::styled(if zh { "探测源: " } else { "Source: " }, Style::default().fg(theme.text_muted)),
                Span::styled(&node.discovery_source, Style::default().fg(theme.text_muted)),
            ]),
        ];
        f.render_widget(Paragraph::new(left_lines), cols[0]);

        let mut right_lines = vec![Line::from(vec![
            Span::styled("mDNS: ", Style::default().fg(theme.text_muted)),
            Span::styled(
                truncate_to_width(&mdns_text, cols[1].width.saturating_sub(7)),
                Style::default().fg(theme.blue),
            ),
        ])];
        if node.open_ports.is_empty() {
            right_lines.push(Line::from(Span::styled(
                if zh { "开放端口: 无常见开放 TCP 服务" } else { "Ports: No common open TCP services" },
                Style::default().fg(theme.text_muted),
            )));
        } else {
            for p in node.open_ports.iter().take(4) {
                let desc = match &p.detail {
                    Some(d) => format!(" {} · {}", p.label, d),
                    None => format!(" {}", p.label),
                };
                right_lines.push(Line::from(vec![
                    Span::styled(
                        format!(":{}", p.port),
                        Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        truncate_to_width(&desc, cols[1].width.saturating_sub(7)),
                        Style::default().fg(theme.text_primary),
                    ),
                ]));
            }
        }
        f.render_widget(Paragraph::new(right_lines), cols[1]);
    }
}

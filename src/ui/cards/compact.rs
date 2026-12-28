//! Compact single-column HUD mode (`-m` / `[m]`) for narrow panes and split terminals.
//! Displays ALL telemetry — CPU, GPU, RAM, Disk, Fan, Net, Power, Wi-Fi, Bluetooth & I/O —
//! with perfectly aligned bars and progressive height-based detail density.

use super::{DashboardPeripherals, FocusCard};
use crate::state::{
    calc_other_watts_precise, format_fan_watts, format_gb_decimal, format_gib, format_gib_short,
    format_rate, format_rate_short, format_ssd_watts, format_watts, SystemSnapshot,
};
use crate::ui::actions::{display_width, truncate_to_width, HitMap, UiAction};
use crate::ui::i18n::Lang;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_compact_hud(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    periph: &DashboardPeripherals<'_>,
    theme: &Theme,
    lang: Lang,
    focus: FocusCard,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let title = if area.width < 36 {
        if zh { " vitals 极简 ".to_string() } else { " vitals ".to_string() }
    } else {
        format!(
            " vitals · {} ",
            truncate_to_width(&snap.cpu.chip_name, area.width.saturating_sub(14))
        )
    };
    let pad = if area.width < 34 { 0 } else { 1 };
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(pad));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let narrow = inner.width < 46;
    let show_bar = inner.width >= 30;
    // Fixed right-column width keeps all 4 progress bars PERFECTLY aligned!
    let val_col_w: u16 = if inner.width >= 42 {
        16
    } else if inner.width >= 36 {
        13
    } else {
        10
    };

    let mut y = inner.y;
    let bottom = inner.y + inner.height;
    let next_row = |cy: &mut u16| -> Option<Rect> {
        if *cy < bottom {
            let r = Rect::new(inner.x, *cy, inner.width, 1);
            *cy += 1;
            Some(r)
        } else {
            None
        }
    };

    // 1. CPU
    if let Some(r) = next_row(&mut y) {
        let cpu_total = (snap.cpu.user_pct + snap.cpu.system_pct).clamp(0.0, 100.0);
        let cpu_pwr_str = snap
            .cpu
            .power_watts
            .map(|w| format!(" {}", format_watts(w)))
            .unwrap_or_default();
        let temp_str = snap
            .cpu
            .temp_c
            .map(|t| format!(" {:.0}°C", t))
            .unwrap_or_default();
        if show_bar && narrow {
            let val = if val_col_w >= 15 {
                format!("{:>2.0}%{}{}", cpu_total, cpu_pwr_str, temp_str)
            } else {
                format!("{:>2.0}%{}", cpu_total, temp_str)
            };
            render_compact_bar_row(
                f,
                r,
                "CPU",
                theme.blue,
                &[
                    ((snap.cpu.user_pct / 100.0).clamp(0.0, 1.0) as f64, theme.blue),
                    ((snap.cpu.system_pct / 100.0).clamp(0.0, 1.0) as f64, theme.red),
                ],
                &val,
                val_col_w,
                theme,
                focus == FocusCard::Cpu,
            );
        } else {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        "CPU  ",
                        Style::default()
                            .fg(if focus == FocusCard::Cpu { theme.border_focus } else { theme.blue })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("{:>3.0}%", cpu_total), Style::default().fg(theme.text_primary)),
                    Span::styled(
                        format!(" (U:{:.0}% S:{:.0}%)", snap.cpu.user_pct, snap.cpu.system_pct),
                        Style::default().fg(theme.text_muted),
                    ),
                    Span::styled(cpu_pwr_str, Style::default().fg(theme.amber)),
                    Span::styled(
                        temp_str,
                        Style::default().fg(
                            snap.cpu.temp_c.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted),
                        ),
                    ),
                ])),
                r,
            );
        }
        hits.push(r, UiAction::OpenCpu);
    }

    // 2. GPU
    if let Some(r) = next_row(&mut y) {
        let gpu_pwr_str = snap
            .gpu
            .power_watts
            .map(|w| format!(" {}", format_watts(w)))
            .unwrap_or_default();
        let gpu_temp_str = snap
            .gpu
            .temp_c
            .map(|t| format!(" {:.0}°C", t))
            .unwrap_or_default();
        if show_bar && narrow {
            let val = if val_col_w >= 15 && !gpu_pwr_str.is_empty() {
                format!("{:>2.0}%{}{}", snap.gpu.device_pct, gpu_pwr_str, gpu_temp_str)
            } else {
                format!("D{:.0}% R{:.0}%", snap.gpu.device_pct, snap.gpu.render_pct)
            };
            render_compact_bar_row(
                f,
                r,
                "GPU",
                theme.teal,
                &[((snap.gpu.device_pct / 100.0).clamp(0.0, 1.0) as f64, theme.teal)],
                &val,
                val_col_w,
                theme,
                focus == FocusCard::Gpu,
            );
        } else {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        "GPU  ",
                        Style::default()
                            .fg(if focus == FocusCard::Gpu { theme.border_focus } else { theme.teal })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "Dev {:>2.0}%  Ren {:>2.0}%  Til {:>2.0}%",
                            snap.gpu.device_pct, snap.gpu.render_pct, snap.gpu.tiler_pct
                        ),
                        Style::default().fg(theme.text_primary),
                    ),
                    Span::styled(gpu_pwr_str, Style::default().fg(theme.amber)),
                    Span::styled(
                        gpu_temp_str,
                        Style::default().fg(
                            snap.gpu.temp_c.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted),
                        ),
                    ),
                ])),
                r,
            );
        }
        hits.push(r, UiAction::OpenGpu);
    }

    // 3. RAM
    if let Some(r) = next_row(&mut y) {
        let ram_total = snap.ram.total_bytes.max(1) as f64;
        if show_bar && narrow {
            let val = format!(
                "{}/{}",
                format_gib_short(snap.ram.used_bytes),
                format_gib_short(snap.ram.total_bytes)
            );
            render_compact_bar_row(
                f,
                r,
                "RAM",
                theme.blue,
                &[
                    (snap.ram.app_bytes as f64 / ram_total, theme.blue),
                    (snap.ram.wired_bytes as f64 / ram_total, theme.amber),
                    (snap.ram.compressed_bytes as f64 / ram_total, theme.teal),
                ],
                &val,
                val_col_w,
                theme,
                focus == FocusCard::Ram,
            );
        } else {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        "RAM  ",
                        Style::default()
                            .fg(if focus == FocusCard::Ram { theme.border_focus } else { theme.blue })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "{} / {}  ({})",
                            format_gib(snap.ram.used_bytes),
                            format_gib(snap.ram.total_bytes),
                            snap.ram.pressure.as_str()
                        ),
                        Style::default().fg(theme.text_primary),
                    ),
                ])),
                r,
            );
        }
        hits.push(r, UiAction::OpenRam);
    }

    // Optional RAM breakdown line when height permits
    if bottom.saturating_sub(y) >= 11 {
        if let Some(r) = next_row(&mut y) {
            let txt = if zh {
                format!(
                    "     软件{} 系统{} 压缩{} 虚存{}",
                    format_gib_short(snap.ram.app_bytes),
                    format_gib_short(snap.ram.wired_bytes),
                    format_gib_short(snap.ram.compressed_bytes),
                    format_gib_short(snap.ram.swap_used_bytes)
                )
            } else {
                format!(
                    "     A:{} W:{} C:{} Sw:{}",
                    format_gib_short(snap.ram.app_bytes),
                    format_gib_short(snap.ram.wired_bytes),
                    format_gib_short(snap.ram.compressed_bytes),
                    format_gib_short(snap.ram.swap_used_bytes)
                )
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate_to_width(&txt, r.width),
                    Style::default().fg(theme.text_muted),
                )),
                r,
            );
            hits.push(r, UiAction::OpenRam);
        }
    }

    // 4. DISK
    if let Some(r) = next_row(&mut y) {
        let disk_pct = if snap.disk.total_bytes > 0 {
            (snap.disk.used_bytes as f64 / snap.disk.total_bytes as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if show_bar && narrow {
            let used_gb = snap.disk.used_bytes as f64 / 1_000_000_000.0;
            let total_gb = snap.disk.total_bytes as f64 / 1_000_000_000.0;
            let val = format!("{:.0}G/{:.0}G", used_gb, total_gb);
            render_compact_bar_row(
                f,
                r,
                "DSK",
                theme.blue,
                &[(disk_pct, theme.load_color((disk_pct * 100.0) as f32))],
                &val,
                val_col_w,
                theme,
                focus == FocusCard::Disk,
            );
        } else {
            let ssd_pwr_str = snap
                .disk
                .ssd_power_watts
                .map(|sw| format!("  {}", format_ssd_watts(sw)))
                .unwrap_or_default();
            let ssd_temp_str = snap
                .disk
                .ssd_temp_c
                .map(|t| format!(" {:.0}°C", t))
                .unwrap_or_default();
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        "DISK ",
                        Style::default()
                            .fg(if focus == FocusCard::Disk { theme.border_focus } else { theme.blue })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "{} / {}  R:{} W:{}",
                            format_gb_decimal(snap.disk.used_bytes),
                            format_gb_decimal(snap.disk.total_bytes),
                            format_rate(snap.disk.read_bytes_per_sec),
                            format_rate(snap.disk.write_bytes_per_sec)
                        ),
                        Style::default().fg(theme.text_primary),
                    ),
                    Span::styled(ssd_pwr_str, Style::default().fg(theme.amber)),
                    Span::styled(
                        ssd_temp_str,
                        Style::default().fg(
                            snap.disk.ssd_temp_c.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted),
                        ),
                    ),
                ])),
                r,
            );
        }
        hits.push(r, UiAction::OpenDisk);
    }

    // Optional Disk detail line (Free + R/W + SSD W/°C) when height permits
    if bottom.saturating_sub(y) >= 10 && narrow {
        if let Some(r) = next_row(&mut y) {
            let free_gb = snap.disk.total_bytes.saturating_sub(snap.disk.used_bytes) as f64 / 1_000_000_000.0;
            let ssd_p = snap
                .disk
                .ssd_power_watts
                .map(|w| format!(" {}", format_ssd_watts(w)))
                .unwrap_or_default();
            let ssd_t = snap
                .disk
                .ssd_temp_c
                .map(|t| format!(" {:.0}°C", t))
                .unwrap_or_default();
            let txt = if zh {
                format!(
                    "     余{:.0}G 读{} 写{}{}{}",
                    free_gb,
                    format_rate_short(snap.disk.read_bytes_per_sec),
                    format_rate_short(snap.disk.write_bytes_per_sec),
                    ssd_p,
                    ssd_t
                )
            } else {
                format!(
                    "     F:{:.0}G R:{} W:{}{}{}",
                    free_gb,
                    format_rate_short(snap.disk.read_bytes_per_sec),
                    format_rate_short(snap.disk.write_bytes_per_sec),
                    ssd_p,
                    ssd_t
                )
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate_to_width(&txt, r.width),
                    Style::default().fg(theme.text_muted),
                )),
                r,
            );
            hits.push(r, UiAction::OpenDisk);
        }
    }

    // 5. FAN (with PWM % + own wattage!)
    if let Some(r) = next_row(&mut y) {
        let mut spans = vec![Span::styled(
            "FAN  ",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        )];
        if let Some(f0) = snap.fan.fans.first() {
            spans.push(Span::styled(
                format!("{:.0} RPM", f0.rpm),
                Style::default().fg(theme.text_primary),
            ));
            if let Some(w) = f0.power_watts {
                spans.push(Span::styled(
                    format!("  {}", format_fan_watts(w, f0.power_is_estimated)),
                    Style::default().fg(theme.amber),
                ));
            }
            let pct = f0.duty_pct.or_else(|| {
                f0.max_rpm
                    .filter(|&m| m > 0.0)
                    .map(|m| (f0.rpm / m * 100.0).clamp(0.0, 100.0))
            });
            if let Some(p) = pct {
                spans.push(Span::styled(
                    format!(" · {:.0}%", p),
                    Style::default().fg(theme.blue),
                ));
            }
        } else {
            spans.push(Span::styled(
                if zh { "无风扇" } else { "No fan" },
                Style::default().fg(theme.text_muted),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), r);
        hits.push(r, UiAction::OpenFan);
    }

    // 6. NET
    if let Some(r) = next_row(&mut y) {
        let net_text = if narrow {
            format!(
                "↓{} ↑{} {} ({})",
                format_rate_short(snap.net.down_bytes_per_sec),
                format_rate_short(snap.net.up_bytes_per_sec),
                snap.net.local_ip,
                snap.net.primary_iface
            )
        } else {
            format!(
                "↓{} ↑{}  {} ({})",
                format_rate(snap.net.down_bytes_per_sec),
                format_rate(snap.net.up_bytes_per_sec),
                snap.net.local_ip,
                snap.net.primary_iface
            )
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("NET  ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Span::styled(truncate_to_width(&net_text, r.width.saturating_sub(5)), Style::default().fg(theme.text_primary)),
            ])),
            r,
        );
        hits.push(r, UiAction::OpenNet);
    }

    // 7. PWR (with Other watts breakdown!)
    if let Some(r) = next_row(&mut y) {
        let total_w = snap
            .system_power_watts
            .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
        let mut spans = vec![Span::styled(
            "PWR  ",
            Style::default()
                .fg(if snap.battery.is_some() { theme.green } else { theme.amber })
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(bat) = &snap.battery {
            let w = total_w.map(|v| format!(" · {}", format_watts(v))).unwrap_or_default();
            spans.push(Span::styled(
                format!("{:.0}%{}", bat.charge_pct, w),
                Style::default().fg(theme.text_primary),
            ));
        } else if let Some(w) = total_w {
            let other_s = match (snap.cpu.power_watts, snap.gpu.power_watts) {
                (Some(cw), Some(gw)) => {
                    let sw = snap.disk.ssd_power_watts.unwrap_or(0.0);
                    let other = calc_other_watts_precise(w, cw, gw, sw);
                    if zh {
                        format!(" · 其它{}", format_watts(other))
                    } else {
                        format!(" · Oth {}", format_watts(other))
                    }
                }
                _ => String::new(),
            };
            let label = if zh {
                format!("整机 {} (交流){}", format_watts(w), other_s)
            } else {
                format!("Total {} (AC){}", format_watts(w), other_s)
            };
            spans.push(Span::styled(
                truncate_to_width(&label, r.width.saturating_sub(5)),
                Style::default().fg(theme.text_primary),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), r);
        hits.push(r, UiAction::OpenCpu);
    }

    // Divider before live peripheral sections if we have at least 2 rows left
    if bottom.saturating_sub(y) >= 2 {
        if let Some(r) = next_row(&mut y) {
            let div = "─".repeat(r.width as usize);
            f.render_widget(
                Paragraph::new(Span::styled(div, Style::default().fg(theme.border))),
                r,
            );
        }
    }

    // 8. Wi-Fi compact live status
    if let Some(r) = next_row(&mut y) {
        let mut spans = vec![Span::styled(
            "WiFi ",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        )];
        if let Some(w) = periph.wifi {
            let dot_c = if w.connected { theme.green } else { theme.red };
            let sig = w
                .signal_dbm
                .map(|s| format!("{}dBm", s))
                .unwrap_or_else(|| "…".to_string());
            let rate = w.tx_rate_mbps.map(|v| format!(" {}M", v)).unwrap_or_default();
            let ch = w
                .channel
                .as_deref()
                .and_then(|c| c.split(" (").next())
                .map(|c| format!(" ch{}", c))
                .unwrap_or_default();
            spans.push(Span::styled(if w.connected { "● " } else { "○ " }, Style::default().fg(dot_c)));
            spans.push(Span::styled(
                format!("{}{}{}", sig, rate, ch),
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ));
            if let Some(ssid) = &w.ssid {
                let used = 7 + display_width(&sig) + display_width(&rate) + display_width(&ch);
                if r.width > used + 6 {
                    spans.push(Span::styled(
                        format!(" {}", truncate_to_width(ssid, r.width - used - 1)),
                        Style::default().fg(theme.text_muted),
                    ));
                }
            }
        } else {
            spans.push(Span::styled(
                if periph.scanning_wifi {
                    if zh { "读取中…" } else { "Loading…" }
                } else {
                    "-"
                },
                Style::default().fg(theme.text_muted),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), r);
        hits.push(r, UiAction::OpenWifi);
    }

    // Optional Wi-Fi detail line (GW / DNS / SNR)
    if let Some(w) = periph.wifi {
        if bottom.saturating_sub(y) >= 4 {
            if let Some(r) = next_row(&mut y) {
                let snr = w.snr_db().map(|s| format!("SNR{} ", s)).unwrap_or_default();
                let gw = w.gateway_ip.as_deref().unwrap_or("-");
                let dns = w.dns_servers.first().map(|s| s.as_str()).unwrap_or("-");
                let extra_dns = if w.dns_servers.len() > 1 {
                    format!("+{}", w.dns_servers.len() - 1)
                } else {
                    String::new()
                };
                let txt = format!("     {}GW {} DNS {}{}", snr, gw, dns, extra_dns);
                f.render_widget(
                    Paragraph::new(Span::styled(
                        truncate_to_width(&txt, r.width),
                        Style::default().fg(theme.text_muted),
                    )),
                    r,
                );
                hits.push(r, UiAction::OpenWifi);
            }
        }
    }

    // 9. Bluetooth live summary + connected devices
    if let Some(r) = next_row(&mut y) {
        let mut spans = vec![Span::styled(
            if zh { "蓝牙 " } else { "BT   " },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        )];
        if let Some(bt) = periph.bluetooth {
            let conn: Vec<_> = bt.devices.iter().filter(|d| d.connected).collect();
            let nearby = bt.devices.iter().filter(|d| !d.connected && d.rssi_dbm.is_some()).count();
            spans.push(Span::styled(
                if zh {
                    format!("{}/{} 已连 · {} 附近", conn.len(), bt.devices.len(), nearby)
                } else {
                    format!("{}/{} conn · {} near", conn.len(), bt.devices.len(), nearby)
                },
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                if periph.scanning_bt {
                    if zh { "扫描中…" } else { "Scanning…" }
                } else {
                    "-"
                },
                Style::default().fg(theme.text_muted),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), r);
        hits.push(r, UiAction::OpenBluetooth);
    }

    // Individual connected/nearby/battery-reporting Bluetooth device rows as space permits
    if let Some(bt) = periph.bluetooth {
        let reserve_for_io = if periph.io_devices.is_some() { 2u16 } else { 1u16 };
        for d in bt
            .devices
            .iter()
            .filter(|d| d.connected || d.rssi_dbm.is_some() || d.battery_summary().is_some())
        {
            if bottom.saturating_sub(y) <= reserve_for_io {
                break;
            }
            if let Some(r) = next_row(&mut y) {
                let (dot, dc) = if d.connected {
                    ("● ", theme.green)
                } else if d.rssi_dbm.is_some() {
                    ("◐ ", theme.teal)
                } else {
                    ("◔ ", theme.amber)
                };
                let (metric, mc) = if let Some(b) = d.battery_summary() {
                    let min_pct = [d.battery_main, d.battery_left, d.battery_right, d.battery_case]
                        .into_iter()
                        .flatten()
                        .min();
                    let c = match min_pct {
                        Some(p) if p >= 50 => theme.green,
                        Some(p) if p >= 20 => theme.amber,
                        _ => theme.red,
                    };
                    (b, c)
                } else if let Some(rssi) = d.rssi_dbm {
                    (format!("{}dBm", rssi), dc)
                } else if let Some(hz) = d.polling_hz() {
                    (format!("{}Hz", hz), theme.teal)
                } else {
                    (String::new(), theme.text_muted)
                };
                let max_name = r.width.saturating_sub(4 + display_width(&metric) + 1);
                let left_line = Line::from(vec![
                    Span::raw("  "),
                    Span::styled(dot, Style::default().fg(dc).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        truncate_to_width(&d.name, max_name),
                        Style::default().fg(if d.connected { theme.text_primary } else { theme.text_muted }),
                    ),
                ]);
                let mw = display_width(&metric).min(r.width.saturating_sub(4));
                let cols = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(6), Constraint::Length(mw)])
                    .split(r);
                f.render_widget(Paragraph::new(left_line), cols[0]);
                f.render_widget(
                    Paragraph::new(Span::styled(
                        metric,
                        Style::default().fg(mc).add_modifier(Modifier::BOLD),
                    ))
                    .alignment(Alignment::Right),
                    cols[1],
                );
                hits.push(r, UiAction::OpenBluetooth);
            }
        }
    }

    // 10. I/O Devices summary + active rows
    if let Some(r) = next_row(&mut y) {
        let mut spans = vec![Span::styled(
            "I/O  ",
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        )];
        if let Some(io) = periph.io_devices {
            let act = io.devices.iter().filter(|d| d.connected).count();
            spans.push(Span::styled(
                if zh {
                    format!("{} 已连 / {} 项", act, io.devices.len())
                } else {
                    format!("{} active / {} total", act, io.devices.len())
                },
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                if periph.scanning_io {
                    if zh { "扫描中…" } else { "Scanning…" }
                } else {
                    "-"
                },
                Style::default().fg(theme.text_muted),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), r);
        hits.push(r, UiAction::OpenIo);
    }

    if let Some(io) = periph.io_devices {
        for d in io.devices.iter().filter(|d| d.connected) {
            if let Some(r) = next_row(&mut y) {
                let kind_lbl = d.kind.label(zh);
                let spec = truncate_to_width(&d.speed_or_spec, 12);
                let sw = display_width(&spec).min(r.width.saturating_sub(10));
                let prefix_w = 4 + display_width(kind_lbl) + 1 + sw + 1;
                let max_name = r.width.saturating_sub(prefix_w);
                let cols = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(8), Constraint::Length(sw)])
                    .split(r);
                f.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::raw("  "),
                        Span::styled("● ", Style::default().fg(theme.green)),
                        Span::styled(format!("{} ", kind_lbl), Style::default().fg(theme.blue)),
                        Span::styled(
                            truncate_to_width(&d.name, max_name),
                            Style::default().fg(theme.text_primary),
                        ),
                    ])),
                    cols[0],
                );
                f.render_widget(
                    Paragraph::new(Span::styled(spec, Style::default().fg(theme.teal)))
                        .alignment(Alignment::Right),
                    cols[1],
                );
                hits.push(r, UiAction::OpenIo);
            } else {
                break;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_compact_bar_row(
    f: &mut Frame,
    area: Rect,
    label: &str,
    label_color: Color,
    segments: &[(f64, Color)],
    val_text: &str,
    val_col_w: u16,
    theme: &Theme,
    focused: bool,
) {
    let val_w = val_col_w.min(area.width.saturating_sub(8));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(4),
            Constraint::Length(val_w),
        ])
        .split(area);
    f.render_widget(
        Paragraph::new(Span::styled(
            format!("{} ", label),
            Style::default()
                .fg(if focused { theme.border_focus } else { label_color })
                .add_modifier(Modifier::BOLD),
        )),
        cols[0],
    );
    f.render_widget(
        SegmentedBar {
            segments,
            track: theme.track,
        },
        cols[1],
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate_to_width(val_text, val_w),
            Style::default().fg(theme.text_primary),
        ))
        .alignment(Alignment::Right),
        cols[2],
    );
}

//! Desktop 2x3 telemetry card renderers (CPU, GPU, Disk, RAM, Fan, Network).

use super::{
    card_block, card_block_line, gpu_fallback_badge, render_legend_row, render_split_line,
    render_split_line_right_spans, FAN_SPINNER,
};
use crate::state::{
    calc_other_watts_precise, format_fan_watts, format_gb_decimal, format_gib, format_gib_short,
    format_rate, format_ssd_watts, format_storage_size, format_watts, BluetoothSnapshot,
    IoDeviceKind, IoDevicesSnapshot, LanDevice, SystemSnapshot, TelemetryHistory, VolumeInfo,
    WifiStatus,
};
use crate::ui::actions::{display_width, truncate_to_width, HitMap, UiAction};
use crate::ui::i18n::{pressure_label, Lang};
use crate::ui::stacked_chart::{NetSparkline, SegmentedBar, StackedAreaChart};
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};
use ratatui::Frame;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_cpu_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenCpu);
    let data = history.cpu_ordered();
    let peak = data
        .iter()
        .map(|&(u, s, _)| u + s)
        .fold(0.0f32, f32::max);
    let badge = Span::styled(
        if lang.is_zh() {
            format!(" 峰值 {:>3.0}% · 看核心> ", peak.round())
        } else {
            format!(" Peak {:>3.0}% · Cores> ", peak.round())
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if lang.is_zh() { "CPU 处理器" } else { "CPU" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(3),
        ])
        .split(inner);

    let (temp_text, temp_color) = match snap.cpu.temp_c {
        Some(t) => (format!("{:.1}°C", t), theme.temp_color(t)),
        None => (
            if lang.is_zh() {
                format!("{} 核", snap.cpu.core_count)
            } else {
                format!("{} Cores", snap.cpu.core_count)
            },
            theme.blue,
        ),
    };
    let mut cpu_right_spans = Vec::with_capacity(3);
    let mut cpu_right_w = 0u16;
    if let Some(w) = snap.cpu.power_watts {
        let p_txt = format_watts(w);
        cpu_right_w += display_width(&p_txt) + 3;
        cpu_right_spans.push(Span::styled(
            p_txt,
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ));
        cpu_right_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
    }
    cpu_right_w += display_width(&temp_text);
    cpu_right_spans.push(Span::styled(
        temp_text,
        Style::default().fg(temp_color).add_modifier(Modifier::BOLD),
    ));
    render_split_line_right_spans(
        f,
        chunks[0],
        &snap.cpu.chip_name,
        Style::default().fg(theme.text_primary),
        Line::from(cpu_right_spans),
        cpu_right_w,
    );

    f.render_widget(
        StackedAreaChart {
            data: &data,
            colors: [theme.blue, theme.red, theme.chart_bg],
            bg: theme.chart_bg,
            gridline: theme.gridline,
        },
        chunks[1],
    );

    let legend_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(chunks[2]);

    let (l_u, l_s, l_i) = if lang.is_zh() {
        ("软件占用", "系统占用", "空闲")
    } else {
        ("User", "Sys", "Idle")
    };
    render_legend_row(f, legend_rows[0], theme.blue, l_u, snap.cpu.user_pct, theme);
    render_legend_row(f, legend_rows[1], theme.red, l_s, snap.cpu.system_pct, theme);
    render_legend_row(f, legend_rows[2], theme.track, l_i, snap.cpu.idle_pct, theme);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_gpu_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenGpu);
    let data = history.gpu_ordered();
    let peak = data.iter().map(|&(d, _, _)| d).fold(0.0f32, f32::max);
    let badge = Span::styled(
        if lang.is_zh() {
            format!(" 峰值 {:>3.0}% · 看详情> ", peak.round())
        } else {
            format!(" Peak {:>3.0}% · Detail> ", peak.round())
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if lang.is_zh() { "GPU 显卡" } else { "GPU" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(3),
        ])
        .split(inner);

    let mut gpu_parts: Vec<(String, Style)> = Vec::with_capacity(3);
    if let Some(c) = snap.gpu.core_count {
        let c_txt = if lang.is_zh() {
            format!("{} 核", c)
        } else if chunks[0].width < 32 {
            format!("{}C", c)
        } else {
            format!("{} Core", c)
        };
        gpu_parts.push((
            c_txt,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(w) = snap.gpu.power_watts {
        gpu_parts.push((
            format_watts(w),
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(t) = snap.gpu.temp_c {
        gpu_parts.push((
            format!("{:.0}°C", t),
            Style::default()
                .fg(theme.temp_color(t))
                .add_modifier(Modifier::BOLD),
        ));
    }
    if gpu_parts.is_empty() {
        gpu_parts.push((
            gpu_fallback_badge(snap, lang),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ));
    }
    let mut gpu_right_spans = Vec::with_capacity(gpu_parts.len() * 2);
    let mut gpu_right_w = 0u16;
    for (idx, (txt, st)) in gpu_parts.into_iter().enumerate() {
        if idx > 0 {
            gpu_right_w += 3;
            gpu_right_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
        }
        gpu_right_w += display_width(&txt);
        gpu_right_spans.push(Span::styled(txt, st));
    }
    render_split_line_right_spans(
        f,
        chunks[0],
        &snap.gpu.chip_name,
        Style::default().fg(theme.text_primary),
        Line::from(gpu_right_spans),
        gpu_right_w,
    );

    f.render_widget(
        StackedAreaChart {
            data: &data,
            colors: [theme.blue, theme.red, theme.teal],
            bg: theme.chart_bg,
            gridline: theme.gridline,
        },
        chunks[1],
    );

    let legend_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(chunks[2]);

    let (l_d, l_r, l_t) = if lang.is_zh() {
        ("总负载", "画面与AI渲染", "几何图形")
    } else {
        ("Device", "Render", "Tiler")
    };
    render_legend_row(f, legend_rows[0], theme.blue, l_d, snap.gpu.device_pct, theme);
    render_legend_row(f, legend_rows[1], theme.red, l_r, snap.gpu.render_pct, theme);
    render_legend_row(f, legend_rows[2], theme.teal, l_t, snap.gpu.tiler_pct, theme);
}

pub(super) fn render_disk_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenDisk);
    let pct = if snap.disk.total_bytes > 0 {
        (snap.disk.used_bytes as f64 / snap.disk.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    let load_col = theme.load_color(pct as f32);
    let mut badge_spans = vec![Span::raw(" ")];
    if area.width >= 32 {
        if let Some(sw) = snap.disk.ssd_power_watts {
            badge_spans.push(Span::styled(
                format_ssd_watts(sw),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
            badge_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
        }
    }
    if let Some(t) = snap.disk.ssd_temp_c {
        badge_spans.push(Span::styled(
            format!("{:.0}°C · {:.0}% ", t, pct),
            Style::default().fg(load_col),
        ));
    } else {
        badge_spans.push(Span::styled(
            format!("{:.0}% ", pct),
            Style::default().fg(load_col),
        ));
    }
    let title = if lang.is_zh() {
        "硬盘空间"
    } else {
        snap.disk.volume_name.as_str()
    };
    let block = card_block_line(title, Some(Line::from(badge_spans)), theme, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let left = if lang.is_zh() {
        format!("已用 {}", format_gb_decimal(snap.disk.used_bytes))
    } else {
        format!("U:{}", format_gb_decimal(snap.disk.used_bytes))
    };
    let right = if lang.is_zh() {
        format!("共 {}", format_gb_decimal(snap.disk.total_bytes))
    } else {
        format!("T:{}", format_gb_decimal(snap.disk.total_bytes))
    };
    render_split_line(
        f,
        chunks[0],
        &left,
        Style::default().fg(theme.text_primary),
        &right,
        Style::default().fg(theme.text_muted),
    );

    let ratio = (pct / 100.0).clamp(0.0, 1.0);
    f.render_widget(
        SegmentedBar {
            segments: &[(ratio, theme.load_color(pct as f32))],
            track: theme.track,
        },
        chunks[1],
    );

    if chunks[2].height >= 2 {
        let mut info_lines = Vec::with_capacity(chunks[2].height as usize);
        let avail_bytes = snap.disk.total_bytes.saturating_sub(snap.disk.used_bytes);
        let ssd_pwr_tag = snap
            .disk
            .ssd_power_watts
            .map(|sw| format!(" · SSD {}", format_ssd_watts(sw)))
            .unwrap_or_default();
        let avail_line = if lang.is_zh() {
            format!(
                "可用 {} · {}卷{}",
                format_gb_decimal(avail_bytes),
                snap.disk.volumes.len().max(1),
                ssd_pwr_tag
            )
        } else {
            format!(
                "Free {} · {}v{}",
                format_gb_decimal(avail_bytes),
                snap.disk.volumes.len().max(1),
                ssd_pwr_tag
            )
        };
        info_lines.push(Line::from(Span::styled(
            truncate_to_width(&avail_line, chunks[2].width),
            Style::default().fg(theme.text_muted),
        )));

        let ext_vols: Vec<&VolumeInfo> =
            snap.disk.volumes.iter().filter(|v| !v.is_internal).collect();
        if chunks[2].height >= 3 && !ext_vols.is_empty() {
            let max_ext = (chunks[2].height as usize).saturating_sub(2);
            let shown = ext_vols.len().min(max_ext);
            for (idx, vol) in ext_vols.iter().take(shown).enumerate() {
                let extra = if idx + 1 == shown {
                    ext_vols.len().saturating_sub(shown)
                } else {
                    0
                };
                info_lines.push(build_external_volume_line(
                    vol,
                    extra,
                    "",
                    chunks[2].width,
                    theme,
                    lang,
                ));
            }
            info_lines.push(Line::from(Span::styled(
                if lang.is_zh() {
                    "缓存 · 大文件 · 系统文件 · 全盘浏览 [d]"
                } else {
                    "Cache · Large · System · File Browser [d]"
                },
                Style::default().fg(theme.teal),
            )));
        } else if !ext_vols.is_empty() {
            info_lines.push(build_external_volume_line(
                ext_vols[0],
                ext_vols.len().saturating_sub(1),
                " · [d]",
                chunks[2].width,
                theme,
                lang,
            ));
        } else {
            info_lines.push(Line::from(Span::styled(
                if lang.is_zh() {
                    "缓存 · 大文件 · 系统文件 · 全盘浏览 [d]"
                } else {
                    "Cache · Large · System · File Browser [d]"
                },
                Style::default().fg(theme.teal),
            )));
        }
        f.render_widget(Paragraph::new(info_lines), chunks[2]);
    }

    let rw = if lang.is_zh() {
        format!(
            "读 {:>7} 写 {:>7}",
            format_rate(snap.disk.read_bytes_per_sec),
            format_rate(snap.disk.write_bytes_per_sec)
        )
    } else {
        format!(
            "R:{:>7}  W:{:>7}",
            format_rate(snap.disk.read_bytes_per_sec),
            format_rate(snap.disk.write_bytes_per_sec)
        )
    };
    render_split_line(
        f,
        chunks[3],
        &rw,
        Style::default().fg(theme.text_muted),
        if lang.is_zh() { "管文件>" } else { "Files>" },
        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
    );
}

fn build_external_volume_line(
    vol: &VolumeInfo,
    extra_count: usize,
    suffix: &str,
    max_width: u16,
    theme: &Theme,
    lang: Lang,
) -> Line<'static> {
    let ext_pct = if vol.total_bytes > 0 {
        (vol.used_bytes as f64 / vol.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    let tag = if lang.is_zh() { "外置 " } else { "EXT " };
    let more_tag = if extra_count > 0 {
        format!(" +{}", extra_count)
    } else {
        String::new()
    };
    let size_part = format!(
        " · {} / {} ",
        format_storage_size(vol.used_bytes),
        format_storage_size(vol.total_bytes)
    );
    let pct_part = format!("({:.0}%)", ext_pct);
    let fixed_w = display_width(tag)
        + display_width(&size_part)
        + display_width(&pct_part)
        + display_width(&more_tag)
        + display_width(suffix);
    let name_budget = max_width.saturating_sub(fixed_w);

    if name_budget >= 4 {
        let name = truncate_to_width(&vol.name, name_budget);
        let mut spans = vec![
            Span::styled(
                tag,
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(name, Style::default().fg(theme.text_primary)),
            Span::styled(size_part, Style::default().fg(theme.text_muted)),
            Span::styled(
                pct_part,
                Style::default().fg(theme.load_color(ext_pct as f32)),
            ),
        ];
        if !more_tag.is_empty() {
            spans.push(Span::styled(more_tag, Style::default().fg(theme.text_muted)));
        }
        if !suffix.is_empty() {
            spans.push(Span::styled(
                suffix.to_string(),
                Style::default().fg(theme.teal),
            ));
        }
        Line::from(spans)
    } else {
        let full = format!("{}{}{}{}{}{}", tag, vol.name, size_part, pct_part, more_tag, suffix);
        Line::from(Span::styled(
            truncate_to_width(&full, max_width),
            Style::default().fg(theme.amber),
        ))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_ram_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    session_freed_bytes: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenRam);
    let swapping = snap.ram.pageouts_per_sec >= 1.0;
    let p_lbl = pressure_label(snap.ram.pressure, lang);
    let badge_text = if swapping {
        if lang.is_zh() {
            format!(" {} · 借硬盘中 ", p_lbl)
        } else {
            format!(" {} · PO {:.0}/s ", p_lbl, snap.ram.pageouts_per_sec)
        }
    } else {
        format!(" {} ", p_lbl)
    };
    let badge_color = if swapping {
        theme.amber
    } else {
        theme.pressure_color(snap.ram.pressure)
    };
    let badge = Span::styled(
        badge_text,
        Style::default()
            .fg(badge_color)
            .add_modifier(Modifier::BOLD),
    );
    let block = card_block(
        if lang.is_zh() { "Mem 内存" } else { "Mem" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(inner);

    let left = if lang.is_zh() {
        format!("已用 {}", format_gib(snap.ram.used_bytes))
    } else {
        format!("U:{}", format_gib(snap.ram.used_bytes))
    };
    let right = if lang.is_zh() {
        format!("共 {}", format_gib(snap.ram.total_bytes))
    } else {
        format!("T:{}", format_gib(snap.ram.total_bytes))
    };
    render_split_line(
        f,
        chunks[0],
        &left,
        Style::default()
            .fg(theme.text_primary)
            .add_modifier(Modifier::BOLD),
        &right,
        Style::default().fg(theme.text_muted),
    );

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

    let (a_l, w_l, c_l) = if lang.is_zh() {
        ("软件", "系统", "压缩")
    } else {
        ("App ", "Wire ", "Comp ")
    };
    let breakdown = Line::from(vec![
        Span::styled("■", Style::default().fg(theme.blue)),
        Span::styled(
            format!("{}{} ", a_l, format_gib_short(snap.ram.app_bytes)),
            Style::default().fg(theme.text_muted),
        ),
        Span::styled("■", Style::default().fg(theme.amber)),
        Span::styled(
            format!("{}{} ", w_l, format_gib_short(snap.ram.wired_bytes)),
            Style::default().fg(theme.text_muted),
        ),
        Span::styled("■", Style::default().fg(theme.teal)),
        Span::styled(
            format!("{}{}", c_l, format_gib_short(snap.ram.compressed_bytes)),
            Style::default().fg(theme.text_muted),
        ),
    ]);
    f.render_widget(Paragraph::new(breakdown), chunks[2]);

    let (status_left, status_style) = if session_freed_bytes > 0 {
        (
            if lang.is_zh() {
                format!("✓ 已释放 {}", format_gib(session_freed_bytes))
            } else {
                format!("✓ Freed {}", format_gib(session_freed_bytes))
            },
            Style::default()
                .fg(theme.green)
                .add_modifier(Modifier::BOLD),
        )
    } else if snap.ram.swap_used_bytes > 0 {
        (
            if lang.is_zh() {
                format!("Swp(虚存) {}", format_gib_short(snap.ram.swap_used_bytes))
            } else {
                format!("Swp {}", format_gib_short(snap.ram.swap_used_bytes))
            },
            Style::default().fg(theme.text_muted),
        )
    } else {
        (
            if lang.is_zh() {
                "Swp(虚存) 0M".to_string()
            } else {
                "Swp 0M".to_string()
            },
            Style::default().fg(theme.text_muted),
        )
    };

    render_split_line(
        f,
        chunks[4],
        &status_left,
        status_style,
        if lang.is_zh() { "清理内存>" } else { "Free Up" },
        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_fan_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    tick_count: u64,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenFan);
    let badge = if snap.fan.fans.is_empty() {
        None
    } else {
        let spinning = snap.fan.fans.iter().any(|fn_i| fn_i.rpm > 10.0);
        let manual = snap.fan.fans.iter().any(|fn_i| fn_i.manual_mode);
        let icon = if spinning {
            FAN_SPINNER[(tick_count as usize) % FAN_SPINNER.len()]
        } else {
            "○"
        };
        let cta = if lang.is_zh() {
            if manual { "手动 · 调速>" } else { "调速>" }
        } else if manual {
            "Manual · Control>"
        } else {
            "Control>"
        };
        Some(Span::styled(
            format!(" {} {} ", icon, cta),
            Style::default().fg(if manual {
                theme.amber
            } else if spinning {
                theme.teal
            } else {
                theme.blue
            }),
        ))
    };
    let block = card_block(
        if lang.is_zh() { "风扇与电源" } else { "FAN" },
        badge,
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);

    let total_w = snap
        .system_power_watts
        .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
    let pwr_state = match &snap.battery {
        Some(bat) if bat.is_charging => {
            if lang.is_zh() { "充电中" } else { "Charging" }
        }
        Some(bat) if bat.external_connected => {
            if lang.is_zh() { "插电中" } else { "AC" }
        }
        Some(_) => {
            if lang.is_zh() { "用电池" } else { "Battery" }
        }
        None => {
            if lang.is_zh() { "交流电" } else { "AC" }
        }
    };

    if snap.fan.fans.is_empty() {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(if total_w.is_some() { 1 } else { 0 }),
            ])
            .split(inner);
        f.render_widget(
            Paragraph::new(Span::styled(
                if lang.is_zh() { "无风扇（静音机身）" } else { "No fan" },
                Style::default().fg(theme.text_muted),
            ))
            .alignment(Alignment::Center),
            chunks[1],
        );
        if let Some(w) = total_w {
            render_total_power_row(f, chunks[3], w, pwr_state, snap, theme, lang);
        }
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .split(inner);

    let fan = &snap.fan.fans[0];
    let max_rpm = fan.max_rpm.unwrap_or(5500.0).max(1000.0);
    let ratio = (fan.rpm as f64 / max_rpm as f64).clamp(0.0, 1.0);
    let left = if lang.is_zh() {
        format!("风扇 {}  {:>4.0} 转/分", fan.index + 1, fan.rpm)
    } else {
        format!("Fan {}  {:>4.0} RPM", fan.index + 1, fan.rpm)
    };
    let right_spans = if let Some(w) = fan.power_watts {
        let pwr_s = format_fan_watts(w, fan.power_is_estimated);
        Line::from(vec![
            Span::styled(
                pwr_s,
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{:.0}%", ratio * 100.0),
                Style::default().fg(theme.load_color((ratio * 100.0) as f32)),
            ),
        ])
    } else {
        Line::from(Span::styled(
            format!("{:.0}%", ratio * 100.0),
            Style::default().fg(theme.load_color((ratio * 100.0) as f32)),
        ))
    };
    let right_w = right_spans.width() as u16;
    render_split_line_right_spans(
        f,
        rows[0],
        &left,
        Style::default()
            .fg(theme.text_primary)
            .add_modifier(Modifier::BOLD),
        right_spans,
        right_w,
    );
    f.render_widget(
        SegmentedBar {
            segments: &[(ratio, theme.teal)],
            track: theme.track,
        },
        rows[1],
    );

    if rows[2].height >= 1 {
        let bottom_row = Rect::new(
            rows[2].x,
            rows[2].y + rows[2].height - 1,
            rows[2].width,
            1,
        );
        if snap.fan.fans.len() > 1 {
            let f2 = &snap.fan.fans[1];
            let f2_left = if lang.is_zh() {
                format!("风扇 {}  {:>4.0} RPM", f2.index + 1, f2.rpm)
            } else {
                format!("Fan {}  {:>4.0} RPM", f2.index + 1, f2.rpm)
            };
            if rows[2].height >= 2 {
                let top_sub = Rect::new(rows[2].x, rows[2].y, rows[2].width, 1);
                let mut f2_spans = vec![
                    Span::styled(
                        if lang.is_zh() {
                            format!("风扇 {}  ", f2.index + 1)
                        } else {
                            format!("Fan {}  ", f2.index + 1)
                        },
                        Style::default().fg(theme.text_muted),
                    ),
                    Span::styled(
                        format!("{:>4.0} RPM", f2.rpm),
                        Style::default().fg(theme.text_primary),
                    ),
                ];
                if let Some(w) = f2.power_watts {
                    f2_spans.push(Span::styled("  ", Style::default()));
                    f2_spans.push(Span::styled(
                        format_fan_watts(w, f2.power_is_estimated),
                        Style::default().fg(theme.amber),
                    ));
                }
                f.render_widget(Paragraph::new(Line::from(f2_spans)), top_sub);
                if let Some(w) = total_w {
                    render_total_power_row(f, bottom_row, w, pwr_state, snap, theme, lang);
                }
            } else if let Some(w) = total_w {
                let p_lbl = if lang.is_zh() {
                    format!("整机 {}", format_watts(w))
                } else {
                    format!("Total {}", format_watts(w))
                };
                render_split_line(
                    f,
                    bottom_row,
                    &f2_left,
                    Style::default().fg(theme.text_primary),
                    &p_lbl,
                    Style::default()
                        .fg(theme.amber)
                        .add_modifier(Modifier::BOLD),
                );
            } else {
                f.render_widget(
                    Paragraph::new(Span::styled(f2_left, Style::default().fg(theme.text_primary))),
                    bottom_row,
                );
            }
        } else if let Some(w) = total_w {
            render_total_power_row(f, bottom_row, w, pwr_state, snap, theme, lang);
        }
    }
}

fn render_total_power_row(
    f: &mut Frame,
    area: Rect,
    total_w: f32,
    state_label: &str,
    snap: &SystemSnapshot,
    theme: &Theme,
    lang: Lang,
) {
    let left_line = Line::from(vec![
        Span::styled(
            if lang.is_zh() { "整机功耗 " } else { "Total Power " },
            Style::default().fg(theme.text_muted),
        ),
        Span::styled(
            format_watts(total_w),
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" ({})", state_label),
            Style::default().fg(theme.text_muted),
        ),
    ]);
    let other_str = match (snap.cpu.power_watts, snap.gpu.power_watts) {
        (Some(cw), Some(gw)) if area.width >= 36 => {
            let sw = snap.disk.ssd_power_watts.unwrap_or(0.0);
            let other = calc_other_watts_precise(total_w, cw, gw, sw);
            if lang.is_zh() {
                format!("其它 {}", format_watts(other))
            } else {
                format!("Other {}", format_watts(other))
            }
        }
        _ => String::new(),
    };
    if other_str.is_empty() {
        f.render_widget(Paragraph::new(left_line), area);
    } else {
        super::render_split_line_widget(
            f,
            area,
            left_line,
            &other_str,
            Style::default().fg(theme.text_muted),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_net_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenNet);
    let q = history.net_quality_summary();
    let ping_tag = q
        .wan_last_ms
        .or(q.gateway_last_ms)
        .map(|ms| format!(" · {:.0}ms", ms))
        .unwrap_or_default();
    let badge = Span::styled(
        if lang.is_zh() {
            format!(" {}{} · 详情> ", snap.net.primary_iface, ping_tag)
        } else {
            format!(" {}{} · Ports> ", snap.net.primary_iface, ping_tag)
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if lang.is_zh() { "网络与端口" } else { "INTERNET" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let speed_line = Line::from(vec![
        Span::styled(
            "↓ ",
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:<9}", format_rate(snap.net.down_bytes_per_sec)),
            Style::default().fg(theme.text_primary),
        ),
        Span::raw("  "),
        Span::styled(
            "↑ ",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:<9}", format_rate(snap.net.up_bytes_per_sec)),
            Style::default().fg(theme.text_primary),
        ),
    ]);
    f.render_widget(
        Paragraph::new(speed_line).alignment(Alignment::Center),
        chunks[0],
    );

    if chunks[1].height >= 1 {
        let net_data = history.net_ordered();
        f.render_widget(
            NetSparkline {
                data: &net_data,
                down_color: theme.blue,
                up_color: theme.teal,
                bg: theme.chart_bg,
            },
            chunks[1],
        );
    }

    let peak_bps = q.down_peak_bps.max(q.up_peak_bps);
    let mut ip_spans = vec![
        Span::styled("⇄ ", Style::default().fg(theme.text_muted)),
        Span::styled(
            snap.net.local_ip.as_str(),
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ),
    ];
    if chunks[2].width >= 36 && peak_bps >= 1024.0 {
        ip_spans.push(Span::styled(
            if lang.is_zh() {
                format!(" · 峰值 {}", format_rate(peak_bps))
            } else {
                format!(" · Peak {}", format_rate(peak_bps))
            },
            Style::default().fg(theme.text_muted),
        ));
    }
    ip_spans.push(Span::styled("  >", Style::default().fg(theme.blue)));
    let ip_line = Line::from(ip_spans);
    f.render_widget(
        Paragraph::new(ip_line).alignment(Alignment::Center),
        chunks[2],
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_wifi_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    wifi: Option<&WifiStatus>,
    lan_devices: &[LanDevice],
    scanning: bool,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenWifi);
    let zh = lang.is_zh();
    let badge = Span::styled(
        if zh {
            format!(" {} 台 · 详情> ", lan_devices.len())
        } else {
            format!(" {} devs · Detail> ", lan_devices.len())
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if zh { "Wi-Fi 与设备" } else { "Wi-Fi & LAN" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let mut rows = Vec::new();
    if let Some(w) = wifi {
        let dot = if w.connected { "● " } else { "○ " };
        let dot_c = if w.connected { theme.green } else { theme.red };
        let ssid = w.ssid.as_deref().unwrap_or(if w.connected {
            if scanning {
                if zh { "读取中…" } else { "Loading…" }
            } else if zh {
                "已连接"
            } else {
                "Connected"
            }
        } else if zh {
            "未连接"
        } else {
            "Offline"
        });
        let rate = w.tx_rate_mbps.map(|r| format!("{}M", r)).unwrap_or_default();
        rows.push(Row::new(vec![
            Cell::from(if zh { "网络" } else { "SSID" }).style(Style::default().fg(theme.text_muted)),
            Cell::from(Line::from(vec![
                Span::styled(dot, Style::default().fg(dot_c).add_modifier(Modifier::BOLD)),
                Span::styled(
                    truncate_to_width(ssid, inner.width.saturating_sub(18)),
                    Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                ),
            ])),
            Cell::from(rate).style(Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
        ]));

        let sig_txt = match w.signal_dbm {
            Some(s) => {
                let q = if s >= -55 {
                    if zh { "极佳" } else { "Exc" }
                } else if s >= -70 {
                    if zh { "良好" } else { "Good" }
                } else if zh {
                    "一般"
                } else {
                    "Fair"
                };
                format!("{} dBm {}", s, q)
            }
            None => if scanning { "…".to_string() } else { "N/A".to_string() },
        };
        let sig_c = match w.signal_dbm {
            Some(s) if s >= -55 => theme.green,
            Some(s) if s >= -70 => theme.teal,
            Some(s) if s >= -80 => theme.amber,
            Some(_) => theme.red,
            None => theme.text_muted,
        };
        let snr_s = w.snr_db().map(|s| format!("SNR {}", s)).unwrap_or_default();
        rows.push(Row::new(vec![
            Cell::from(if zh { "信号" } else { "Sig" }).style(Style::default().fg(theme.text_muted)),
            Cell::from(sig_txt).style(Style::default().fg(sig_c).add_modifier(Modifier::BOLD)),
            Cell::from(snr_s).style(Style::default().fg(theme.teal)),
        ]));

        let ch_gen = match (w.wifi_gen_label(), w.channel.as_deref()) {
            (Some(g), Some(c)) => format!("{} · {}", g.replace(" (802.11ax)", "").replace(" (802.11ac)", "").replace(" (802.11be)", ""), c.split(" (").next().unwrap_or(c)),
            (Some(g), None) => g,
            (None, Some(c)) => c.to_string(),
            (None, None) => "-".to_string(),
        };
        let sec = w.security.as_deref().unwrap_or("-").replace(" Personal", "");
        rows.push(Row::new(vec![
            Cell::from(if zh { "规格" } else { "Spec" }).style(Style::default().fg(theme.text_muted)),
            Cell::from(truncate_to_width(&ch_gen, inner.width.saturating_sub(18))).style(Style::default().fg(theme.blue)),
            Cell::from(truncate_to_width(&sec, 8)).style(Style::default().fg(theme.text_muted)),
        ]));

        let gw = w.gateway_ip.as_deref().unwrap_or("-");
        rows.push(Row::new(vec![
            Cell::from("IP").style(Style::default().fg(theme.text_muted)),
            Cell::from(format!("{} / {}", snap.net.local_ip, gw)).style(Style::default().fg(theme.text_primary)),
            Cell::from(w.interface.as_str()).style(Style::default().fg(theme.teal)),
        ]));

        let dns_s = if w.dns_servers.is_empty() {
            "-".to_string()
        } else if w.dns_servers.len() > 1 && inner.width < 46 {
            format!("{} (+{})", w.dns_servers[0], w.dns_servers.len() - 1)
        } else {
            w.dns_servers.join(", ")
        };
        rows.push(Row::new(vec![
            Cell::from("DNS").style(Style::default().fg(theme.text_muted)),
            Cell::from(truncate_to_width(&dns_s, inner.width.saturating_sub(14))).style(Style::default().fg(theme.text_muted)),
            Cell::from(if lan_devices.is_empty() {
                if zh { "ARP限".to_string() } else { "0".to_string() }
            } else {
                format!("{}台", lan_devices.len())
            })
            .style(Style::default().fg(if lan_devices.is_empty() { theme.amber } else { theme.green })),
        ]));
    } else {
        rows.push(Row::new(vec![
            Cell::from(if zh { "状态" } else { "State" }).style(Style::default().fg(theme.text_muted)),
            Cell::from(if scanning {
                if zh { "正在读取 Wi-Fi…" } else { "Scanning Wi-Fi…" }
            } else if zh {
                "点击 [n] 刷新"
            } else {
                "Press [n]"
            })
            .style(Style::default().fg(theme.text_muted)),
            Cell::from(""),
        ]));
    }

    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Min(12),
            Constraint::Length(if inner.width < 34 { 7 } else { 8 }),
        ],
    )
    .column_spacing(1);
    f.render_widget(table, inner);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_bluetooth_card(
    f: &mut Frame,
    area: Rect,
    bt: Option<&BluetoothSnapshot>,
    scanning: bool,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenBluetooth);
    let zh = lang.is_zh();
    let (conn_cnt, total_cnt) = bt
        .map(|b| (b.devices.iter().filter(|d| d.connected).count(), b.devices.len()))
        .unwrap_or((0, 0));
    let badge = Span::styled(
        if zh {
            format!(" {}/{} · [b]> ", conn_cnt, total_cnt)
        } else {
            format!(" {}/{} · [b]> ", conn_cnt, total_cnt)
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if zh { "蓝牙设备" } else { "Bluetooth" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let Some(snap_bt) = bt else {
        f.render_widget(
            Paragraph::new(Span::styled(
                if scanning {
                    if zh { "正在读取蓝牙设备…" } else { "Scanning Bluetooth…" }
                } else if zh {
                    "按 [b] 扫描蓝牙设备"
                } else {
                    "Press [b] to scan"
                },
                Style::default().fg(theme.text_muted),
            )),
            inner,
        );
        return;
    };

    let header = Row::new(if zh {
        vec!["设备", "类型", "电量/信号"]
    } else {
        vec!["Device", "Type", "Batt/RSSI"]
    })
    .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));

    let max_rows = inner.height.saturating_sub(1) as usize;
    let rate_w: u16 = if inner.width < 36 { 8 } else { 10 };
    let type_w: u16 = if inner.width < 36 { 5 } else { 6 };
    let name_w = inner.width.saturating_sub(type_w + rate_w + 4).max(10);
    let rows: Vec<Row> = snap_bt
        .devices
        .iter()
        .take(max_rows)
        .map(|d| {
            let (dot, dot_c) = if d.connected {
                ("● ", theme.green)
            } else if d.rssi_dbm.is_some() {
                ("◐ ", theme.teal)
            } else if d.battery_summary().is_some() {
                ("◔ ", theme.amber)
            } else {
                ("○ ", theme.text_muted)
            };
            let batt_color = |pct: Option<u8>| match pct {
                Some(p) if p >= 50 => theme.green,
                Some(p) if p >= 20 => theme.amber,
                Some(_) => theme.red,
                None => theme.text_muted,
            };
            let min_pct = [d.battery_main, d.battery_left, d.battery_right, d.battery_case]
                .into_iter()
                .flatten()
                .min();
            let metric = if let Some(b) = d.battery_summary() {
                let s = if d.polling_hz().is_some() && rate_w >= 10 {
                    format!("{} {}", b, format!("{}Hz", d.polling_hz().unwrap()))
                } else {
                    b
                };
                (s, batt_color(min_pct))
            } else if let Some(r) = d.rssi_dbm {
                (
                    format!("{}dBm", r),
                    if r >= -55 { theme.green } else if r >= -70 { theme.teal } else { theme.amber },
                )
            } else if let Some(hz) = d.polling_hz() {
                (format!("{}Hz", hz), theme.teal)
            } else {
                ("-".to_string(), theme.text_muted)
            };
            Row::new(vec![
                Cell::from(Line::from(vec![
                    Span::styled(dot, Style::default().fg(dot_c).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        truncate_to_width(&d.name, name_w),
                        Style::default().fg(if d.connected { theme.text_primary } else { theme.text_muted }),
                    ),
                ])),
                Cell::from(d.type_label(zh)).style(Style::default().fg(theme.blue)),
                Cell::from(metric.0).style(Style::default().fg(metric.1).add_modifier(Modifier::BOLD)),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [Constraint::Min(12), Constraint::Length(type_w), Constraint::Length(rate_w)],
    )
    .header(header)
    .column_spacing(1);
    f.render_widget(table, inner);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_io_card(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    io: Option<&IoDevicesSnapshot>,
    scanning: bool,
    theme: &Theme,
    lang: Lang,
    focused: bool,
    hits: &mut HitMap,
) {
    hits.push(area, UiAction::OpenIo);
    let zh = lang.is_zh();
    let conn_cnt = io
        .map(|s| s.devices.iter().filter(|d| d.connected).count())
        .unwrap_or(0);
    let total_cnt = io.map(|s| s.devices.len()).unwrap_or(0);
    let max_rows_est = area.height.saturating_sub(3) as usize;
    let hidden_cnt = io.map(|s| s.devices.len().saturating_sub(max_rows_est)).unwrap_or(0);
    let badge = Span::styled(
        if hidden_cnt > 0 {
            if zh {
                format!(" {}已连/{} · 余{}项 [i]> ", conn_cnt, total_cnt, hidden_cnt)
            } else {
                format!(" {}/{} · +{} [i]> ", conn_cnt, total_cnt, hidden_cnt)
            }
        } else if zh {
            format!(" {} 已连 / {} 项 · [i]详情> ", conn_cnt, total_cnt)
        } else {
            format!(" {} active / {} total · [i]> ", conn_cnt, total_cnt)
        },
        Style::default().fg(theme.text_muted),
    );
    let block = card_block(
        if zh { "I/O 设备连接状态" } else { "I/O Devices" },
        Some(badge),
        theme,
        focused,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let Some(io_snap) = io else {
        f.render_widget(
            Paragraph::new(Span::styled(
                if scanning {
                    if zh { "正在扫描 USB / 显示 / 音频 / 雷电 I/O 设备…" } else { "Scanning USB / Display / Audio / Thunderbolt…" }
                } else if zh {
                    "按 [i] 扫描全部 I/O 设备"
                } else {
                    "Press [i] to scan I/O devices"
                },
                Style::default().fg(theme.text_muted),
            )),
            inner,
        );
        return;
    };

    let compact_cols = inner.width < 74;
    let max_rows = inner.height.saturating_sub(1) as usize;
    let header = if compact_cols {
        Row::new(if zh {
            vec!["类型", "设备", "规格"]
        } else {
            vec!["Kind", "Device", "Spec"]
        })
    } else {
        Row::new(if zh {
            vec!["状态", "类型", "设备名称", "厂商", "总线/协议", "速率 / 规格"]
        } else {
            vec!["State", "Kind", "Device Name", "Vendor", "Bus", "Speed / Spec"]
        })
    }
    .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));

    // Include primary wired Ethernet port row when active & room permits, alongside Display/Audio/USB/TB
    let eth_up = snap
        .net
        .interfaces
        .iter()
        .filter(|i| i.is_up && i.name.starts_with("en") && i.name != snap.net.primary_iface)
        .take(1)
        .collect::<Vec<_>>();

    let mut rows: Vec<Row> = Vec::with_capacity(max_rows);
    for d in io_snap.devices.iter().take(max_rows.saturating_sub(eth_up.len())) {
        let kind_c = match d.kind {
            IoDeviceKind::Display => theme.blue,
            IoDeviceKind::Audio => theme.teal,
            IoDeviceKind::Storage => if d.is_external { theme.amber } else { theme.green },
            IoDeviceKind::Usb => if d.is_hub { theme.text_muted } else { theme.amber },
            IoDeviceKind::Thunderbolt => if d.connected { theme.green } else { theme.text_muted },
        };
        let (st_s, st_c): (&str, Color) = if d.connected {
            (if zh { "● 已连" } else { "● ON" }, theme.green)
        } else {
            (if zh { "○ 空闲" } else { "○ IDLE" }, theme.text_muted)
        };
        if compact_cols {
            let dot_c = if d.connected { theme.green } else { theme.text_muted };
            rows.push(Row::new(vec![
                Cell::from(d.kind.label(zh)).style(Style::default().fg(kind_c).add_modifier(Modifier::BOLD)),
                Cell::from(Line::from(vec![
                    Span::styled(if d.connected { "● " } else { "○ " }, Style::default().fg(dot_c)),
                    Span::styled(
                        truncate_to_width(&d.name, inner.width.saturating_sub(18)),
                        Style::default().fg(if d.connected { theme.text_primary } else { theme.text_muted }),
                    ),
                ])),
                Cell::from(truncate_to_width(&d.speed_or_spec, 11)).style(Style::default().fg(theme.teal)),
            ]));
        } else {
            rows.push(Row::new(vec![
                Cell::from(st_s).style(Style::default().fg(st_c).add_modifier(Modifier::BOLD)),
                Cell::from(d.kind.label(zh)).style(Style::default().fg(kind_c).add_modifier(Modifier::BOLD)),
                Cell::from(d.name.as_str()).style(Style::default().fg(if d.connected { theme.text_primary } else { theme.text_muted })),
                Cell::from(d.vendor.as_deref().unwrap_or("-")).style(Style::default().fg(theme.text_muted)),
                Cell::from(d.transport.as_str()).style(Style::default().fg(theme.blue)),
                Cell::from(d.speed_or_spec.as_str()).style(Style::default().fg(if d.connected { theme.teal } else { theme.text_muted })),
            ]));
        }
    }
    for iface in eth_up {
        if rows.len() >= max_rows {
            break;
        }
        let ip = iface.ipv4.as_deref().unwrap_or("No IP");
        if compact_cols {
            rows.push(Row::new(vec![
                Cell::from(if zh { "网口" } else { "ETH" }).style(Style::default().fg(theme.blue)),
                Cell::from(iface.name.as_str()).style(Style::default().fg(theme.text_primary)),
                Cell::from(ip).style(Style::default().fg(theme.teal)),
            ]));
        } else {
            rows.push(Row::new(vec![
                Cell::from(if zh { "● 已连" } else { "● ON" }).style(Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
                Cell::from(if zh { "网口" } else { "ETH" }).style(Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                Cell::from(iface.name.as_str()).style(Style::default().fg(theme.text_primary)),
                Cell::from("-").style(Style::default().fg(theme.text_muted)),
                Cell::from("Ethernet").style(Style::default().fg(theme.blue)),
                Cell::from(ip).style(Style::default().fg(theme.teal)),
            ]));
        }
    }

    if compact_cols {
        let table = Table::new(
            rows,
            [Constraint::Length(5), Constraint::Min(10), Constraint::Length(11)],
        )
        .header(header)
        .column_spacing(1);
        f.render_widget(table, inner);
    } else {
        let table = Table::new(
            rows,
            [
                Constraint::Length(8),
                Constraint::Length(6),
                Constraint::Min(22),
                Constraint::Length(14),
                Constraint::Length(10),
                Constraint::Length(18),
            ],
        )
        .header(header)
        .column_spacing(1);
        f.render_widget(table, inner);
    }
}

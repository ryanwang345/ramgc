//! GPU pipeline utilization, unified memory, mGPU topology, and parameter guide modal.

use super::{modal_frame, modal_rect, render_bar_metric_row};
use crate::state::{format_gib, format_gib_short, format_uptime, SystemSnapshot};
use crate::ui::actions::{
    button_bar_rows, render_button_bar, truncate_to_width, ActionButton, HitMap, UiAction,
};
use crate::ui::i18n::Lang;
use crate::ui::theme::Theme;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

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
        let mut l2_spans = vec![Span::styled(arch, Style::default().fg(theme.text_muted))];
        if let Some(w) = g.power_watts {
            l2_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
            l2_spans.push(Span::styled(
                format!("{:.1}W", w),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        let l2 = Line::from(l2_spans);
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
        let mut hdr_spans = vec![Span::styled(
            core_summary,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(w) = g.power_watts {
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

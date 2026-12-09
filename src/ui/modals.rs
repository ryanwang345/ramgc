use crate::state::{
    format_gib, format_minutes, format_ports_compact, format_uptime, DevJunkEntry, SystemSnapshot,
};
use crate::ui::actions::{render_button_bar, ActionButton, HitMap, UiAction};
use crate::ui::cards::ToastKind;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, Padding, Paragraph, Row, Table, TableState,
};
use ratatui::Frame;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    Memory,
    Cpu,
}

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

/// Build an elevated modal frame with:
/// 1. Full-screen dimmed backdrop scrim (in-place buffer mutation, 0 heap alloc)
/// 2. Crisp 1-cell drop shadow around the right/bottom edges
/// 3. Distinct elevated `theme.modal_bg` surface + bright focus border + clickable `[×]`
fn modal_frame(
    f: &mut Frame,
    popup: Rect,
    title: String,
    theme: &Theme,
    hits: &mut HitMap,
) -> Rect {
    let full = f.area();
    {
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
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .title_top(Line::from(close_badge).alignment(Alignment::Right))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        .style(Style::default().bg(theme.modal_bg))
        .padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    // Top-right `[×]` hitbox on the modal border row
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

/// CPU Per-Core live utilization, Battery/Power telemetry & English Parameter Guide
pub fn render_cpu_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let popup = centered_rect(90, 88, area);
    let inner = modal_frame(
        f,
        popup,
        format!(" CPU Per-Core & Power Telemetry · {} ", snap.cpu.chip_name),
        theme,
        hits,
    );

    let has_bat = snap.battery.is_some();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(6),
            Constraint::Length(if has_bat { 4 } else { 0 }),
            Constraint::Length(6),
            Constraint::Length(1),
        ])
        .split(inner);

    let pe_info = match (snap.cpu.p_core_count, snap.cpu.e_core_count) {
        (Some(p), Some(e)) => format!("{} cores ({}P + {}E)", snap.cpu.core_count, p, e),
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

    let hdr = Line::from(vec![
        Span::styled(
            pe_info,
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
                "  │  Load {:.2} / {:.2} / {:.2}  │  Uptime {}",
                snap.cpu.load_avg[0],
                snap.cpu.load_avg[1],
                snap.cpu.load_avg[2],
                format_uptime(snap.cpu.uptime_secs)
            ),
            Style::default().fg(theme.text_muted),
        ),
    ]);
    f.render_widget(Paragraph::new(hdr), chunks[0]);

    let cores = &snap.cpu.per_core_pct;
    let half = (cores.len() + 1) / 2;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(49),
            Constraint::Length(2),
            Constraint::Percentage(49),
        ])
        .split(chunks[1]);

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
                Constraint::Length(6),
                Constraint::Min(4),
                Constraint::Length(6),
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

    if let Some(bat) = &snap.battery {
        let bat_block = Block::default()
            .title(Span::styled(
                " Battery & Power ",
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border))
            .padding(Padding::horizontal(1));
        let bat_inner = bat_block.inner(chunks[2]);
        f.render_widget(bat_block, chunks[2]);

        let state = if bat.fully_charged {
            "Fully Charged"
        } else if bat.is_charging {
            "Charging"
        } else if bat.external_connected {
            "Plugged In (AC)"
        } else {
            "Discharging"
        };
        let sys_w = bat
            .power_watts
            .map(|w| format!("{:.1} W", w))
            .unwrap_or_else(|| "N/A".to_string());
        let adp_w = bat
            .adapter_watts
            .map(|w| format!(" · Adapter {:.1} W", w))
            .unwrap_or_default();
        let health = bat
            .health_pct
            .map(|h| format!("{:.1}%", h))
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

        let l1 = Line::from(vec![
            Span::styled("Charge: ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{:.0}% ({})", bat.charge_pct, state),
                Style::default()
                    .fg(theme.green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  │  Power: ", Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("{}{}", sys_w, adp_w),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        let l2 = Line::from(vec![
            Span::styled("Health: ", Style::default().fg(theme.text_muted)),
            Span::styled(health, Style::default().fg(theme.text_primary)),
            Span::styled("  │  Cycles: ", Style::default().fg(theme.text_muted)),
            Span::styled(cyc, Style::default().fg(theme.text_primary)),
            Span::styled("  │  Temp: ", Style::default().fg(theme.text_muted)),
            Span::styled(btemp, Style::default().fg(theme.text_primary)),
            Span::styled("  │  Remaining: ", Style::default().fg(theme.text_muted)),
            Span::styled(rem, Style::default().fg(theme.text_primary)),
        ]);
        f.render_widget(Paragraph::new(vec![l1, l2]), bat_inner);
    }

    let guide_block = Block::default()
        .title(Span::styled(
            " Parameter Guide ",
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(1));
    let guide_inner = guide_block.inner(chunks[3]);
    f.render_widget(guide_block, chunks[3]);

    let guide = vec![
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
    ];
    f.render_widget(Paragraph::new(guide), guide_inner);

    render_button_bar(
        f,
        chunks[4],
        &[
            ActionButton { key: "[g]", label: "GPU Detail", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        theme.text_muted,
        hits,
    );
}

/// GPU Pipeline, Unified Memory, mGPU Topology & English Parameter Guide
pub fn render_gpu_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let popup = centered_rect(90, 88, area);
    let g = &snap.gpu;
    let arch = match (&g.metal_plugin, g.gpu_gen) {
        (Some(p), Some(gen)) => format!("{} · Gen {}", p, gen),
        (Some(p), None) => p.clone(),
        (None, Some(gen)) => format!("Apple GPU Gen {}", gen),
        (None, None) => "Apple GPU".to_string(),
    };
    let inner = modal_frame(
        f,
        popup,
        format!(" GPU Telemetry & Architecture · {} ({}) ", g.chip_name, arch),
        theme,
        hits,
    );

    let has_masks = !g.core_masks.is_empty();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Length(7),
            Constraint::Length(if has_masks { 5 } else { 3 }),
            Constraint::Min(7),
            Constraint::Length(1),
        ])
        .split(inner);

    let core_summary = match (g.core_count, g.mgpu_count, g.die_core_slots, g.gp_count) {
        (Some(c), Some(m), Some(s), Some(gp)) => {
            format!("{} Cores ({} mGPU / {} die slots · {} GP)", c, m, s, gp)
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

    let pipe_block = Block::default()
        .title(Span::styled(
            " Execution Pipelines & Unified Memory ",
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(1));
    let pipe_inner = pipe_block.inner(chunks[1]);
    f.render_widget(pipe_block, chunks[1]);

    let p_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(pipe_inner);

    render_bar_metric_row(
        f,
        p_rows[0],
        "Device   ",
        g.device_pct as f64 / 100.0,
        theme.blue,
        &format!("{:>3.0}%", g.device_pct.round()),
        theme,
    );
    render_bar_metric_row(
        f,
        p_rows[1],
        "Renderer ",
        g.render_pct as f64 / 100.0,
        theme.red,
        &format!("{:>3.0}%", g.render_pct.round()),
        theme,
    );
    render_bar_metric_row(
        f,
        p_rows[2],
        "Tiler    ",
        g.tiler_pct as f64 / 100.0,
        theme.teal,
        &format!("{:>3.0}%", g.tiler_pct.round()),
        theme,
    );

    let mem_denom = g.alloc_mem_bytes.max(g.in_use_mem_bytes).max(1) as f64;
    let mem_ratio = (g.in_use_mem_bytes as f64 / mem_denom).clamp(0.0, 1.0);
    render_bar_metric_row(
        f,
        p_rows[3],
        "GPU Mem  ",
        mem_ratio,
        theme.amber,
        &format!(
            "{} / {}",
            format_gib(g.in_use_mem_bytes),
            format_gib(g.alloc_mem_bytes)
        ),
        theme,
    );

    let submit_str = match g.last_submit_pid {
        Some(pid) => {
            if let Some(p) = snap.top_processes.iter().find(|p| p.pid == pid) {
                format!("{} (PID {})", p.name, pid)
            } else {
                format!("PID {}", pid)
            }
        }
        None => "-".to_string(),
    };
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

    let topo_block = Block::default()
        .title(Span::styled(
            " Core Topology (Homogeneous SIMD · No P/E Split) ",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(1));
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
                format!("mGPU {}  ", i),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            )];
            let mut active_cnt = 0usize;
            for bit in 0..slots_per_mgpu {
                if ((mask >> bit) & 1) != 0 {
                    active_cnt += 1;
                    spans.push(Span::styled("■ ", Style::default().fg(theme.teal)));
                } else {
                    spans.push(Span::styled("□ ", Style::default().fg(theme.track)));
                }
            }
            spans.push(Span::styled(
                format!(" ({}/{} active · mask 0x{:X})", active_cnt, slots_per_mgpu, mask),
                Style::default().fg(theme.text_muted),
            ));
            topo_lines.push(Line::from(spans));
        }
    }
    topo_lines.push(Line::from(Span::styled(
        "Apple GPU cores are homogeneous (no P/E split); macOS reports pipeline utilization rather than per-core %.",
        Style::default().fg(theme.text_muted),
    )));
    f.render_widget(Paragraph::new(topo_lines), topo_inner);

    let guide_block = Block::default()
        .title(Span::styled(
            " Parameter Guide ",
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(1));
    let guide_inner = guide_block.inner(chunks[3]);
    f.render_widget(guide_block, chunks[3]);

    let guide_lines = vec![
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
    ];
    f.render_widget(Paragraph::new(guide_lines), guide_inner);

    render_button_bar(
        f,
        chunks[4],
        &[
            ActionButton { key: "[c]", label: "CPU Detail", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        theme.text_muted,
        hits,
    );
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
    let val_w = (val_text.chars().count() as u16 + 1).max(6);
    let parts = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(10),
            Constraint::Min(6),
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

#[allow(clippy::too_many_arguments)]
pub fn render_ram_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    proc_indices: &[usize],
    table_state: &mut TableState,
    checked_pids: &HashSet<i32>,
    sort_mode: SortMode,
    filter: &str,
    filtering: bool,
    theme: &Theme,
    banner: Option<&FreeUpBanner>,
    session_freed_bytes: u64,
    hits: &mut HitMap,
) {
    let popup = centered_rect(94, 90, area);
    let sort_lbl = match sort_mode {
        SortMode::Memory => "Sort: Memory",
        SortMode::Cpu => "Sort: CPU%",
    };

    let checked_bytes: u64 = proc_indices
        .iter()
        .map(|&idx| &snap.top_processes[idx])
        .filter(|p| checked_pids.contains(&p.pid))
        .map(|p| p.phys_footprint)
        .sum();
    let session_tag = if session_freed_bytes > 0 {
        format!(" · Session Freed: {}", format_gib(session_freed_bytes))
    } else {
        String::new()
    };
    let title = if checked_pids.is_empty() {
        format!(" RAM Free Up & Process Manager ({}){} ", sort_lbl, session_tag)
    } else {
        format!(
            " RAM Free Up · {} Selected (~{}) ({}){} ",
            checked_pids.len(),
            format_gib(checked_bytes),
            sort_lbl,
            session_tag
        )
    };

    let inner = modal_frame(f, popup, title, theme, hits);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(2),
            Constraint::Length(2),
        ])
        .split(inner);

    let po_color = if snap.ram.pageouts_per_sec >= 10.0 {
        theme.red
    } else if snap.ram.pageouts_per_sec >= 1.0 {
        theme.amber
    } else {
        theme.green
    };
    let summary = Line::from(vec![
        Span::styled("Used ", Style::default().fg(theme.text_muted)),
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
        Span::styled(" │ Swap ", Style::default().fg(theme.text_muted)),
        Span::styled(
            format_gib(snap.ram.swap_used_bytes),
            Style::default().fg(theme.red),
        ),
        Span::styled(" │ PageOut ", Style::default().fg(theme.text_muted)),
        Span::styled(
            format!("{:.0}/s", snap.ram.pageouts_per_sec),
            Style::default().fg(po_color),
        ),
        Span::styled(" Decomp ", Style::default().fg(theme.text_muted)),
        Span::styled(
            format!("{:.0}/s", snap.ram.decompressions_per_sec),
            Style::default().fg(theme.text_muted),
        ),
    ]);
    f.render_widget(Paragraph::new(summary), chunks[0]);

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

    // Status Banner: neutral instruction by default, shows user's selection, or green completion feedback
    let banner_rect = chunks[2];
    if filtering || !filter.is_empty() {
        let filter_box = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.blue))
            .padding(Padding::horizontal(1));
        let filter_inner = filter_box.inner(banner_rect);
        f.render_widget(filter_box, banner_rect);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "Filter (/ name, pid, or port): ",
                    Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if filtering {
                        format!("{}▏", filter)
                    } else {
                        filter.to_string()
                    },
                    Style::default().fg(theme.text_primary),
                ),
            ])),
            filter_inner,
        );
        hits.push(banner_rect, UiAction::RamStartFilter);
    } else if let Some(res) = banner {
        let (border_c, bg_c, title_c) = match res.kind {
            ToastKind::Success => (theme.green, Color::Rgb(20, 48, 32), theme.green),
            ToastKind::Warn => (theme.amber, Color::Rgb(52, 42, 18), theme.amber),
            ToastKind::Info => (theme.blue, Color::Rgb(22, 36, 56), theme.blue),
        };
        let res_box = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border_c))
            .style(Style::default().bg(bg_c))
            .padding(Padding::horizontal(1));
        let res_inner = res_box.inner(banner_rect);
        f.render_widget(res_box, banner_rect);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    &res.title,
                    Style::default().fg(title_c).add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(&res.detail, Style::default().fg(theme.text_primary)),
            ])),
            res_inner,
        );
    } else {
        let info_box = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(if !checked_pids.is_empty() {
                theme.blue
            } else {
                theme.border
            }))
            .style(Style::default().bg(theme.card_bg))
            .padding(Padding::horizontal(1));
        let info_inner = info_box.inner(banner_rect);
        f.render_widget(info_box, banner_rect);
        let info_line = if !checked_pids.is_empty() {
            Line::from(vec![
                Span::styled(
                    format!(
                        "{} process(es) selected (~{}) ",
                        checked_pids.len(),
                        format_gib(checked_bytes)
                    ),
                    Style::default()
                        .fg(theme.blue)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "· Click or press [k] Term (release RAM) or [z] Freeze (pause)",
                    Style::default().fg(theme.text_primary),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled(
                    "Manual Control ",
                    Style::default()
                        .fg(theme.text_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "· Select process(es) via click or [Space], then press/click [k] Term or [z] Freeze",
                    Style::default().fg(theme.text_muted),
                ),
            ])
        };
        f.render_widget(Paragraph::new(info_line), info_inner);
    }

    let header = Row::new(vec![
        "Sel", "PID", "Process", "Ports", "RAM", "CPU%", "Tags",
    ])
    .style(
        Style::default()
            .fg(theme.text_muted)
            .add_modifier(Modifier::BOLD),
    )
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

            let mut tags = Vec::new();
            if p.is_protected {
                tags.push("[SYS]");
            }
            if p.is_frozen {
                tags.push("[FROZEN]");
            }
            if p.is_orphan {
                tags.push("[ORPHAN]");
            } else if p.is_dev {
                tags.push("[DEV]");
            }
            let tag_str = tags.join(" ");
            let tag_color = if p.is_protected {
                theme.text_muted
            } else if p.is_frozen {
                theme.blue
            } else if p.is_orphan {
                theme.red
            } else if p.is_dev {
                theme.amber
            } else {
                theme.text_muted
            };

            Row::new(vec![
                sel_cell,
                Cell::from(format!("{:>6}", p.pid)).style(Style::default().fg(theme.text_muted)),
                Cell::from(p.name.as_str()).style(Style::default().fg(theme.text_primary)),
                Cell::from(port_str).style(Style::default().fg(theme.teal)),
                Cell::from(format!("{:>8}", format_gib(p.phys_footprint)))
                    .style(Style::default().fg(theme.blue)),
                Cell::from(format!("{:>5.1}%", p.cpu_pct))
                    .style(Style::default().fg(theme.text_muted)),
                Cell::from(tag_str).style(Style::default().fg(tag_color)),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(4),
            Constraint::Length(7),
            Constraint::Min(18),
            Constraint::Length(14),
            Constraint::Length(9),
            Constraint::Length(7),
            Constraint::Length(17),
        ],
    )
    .header(header)
    .row_highlight_style(
        Style::default()
            .bg(theme.row_sel_bg)
            .add_modifier(Modifier::BOLD),
    )
    .highlight_symbol("▶ ");

    let table_area = chunks[3];
    f.render_stateful_widget(table, table_area, table_state);

    // Register clickable table rows & checkbox column using the post-render scroll offset
    let offset = table_state.offset();
    let header_h: u16 = 2; // 1 header line + 1 bottom_margin
    if table_area.height > header_h {
        let visible_rows = (table_area.height - header_h) as usize;
        for row_off in 0..visible_rows {
            let vis_idx = offset + row_off;
            if vis_idx >= proc_indices.len() {
                break;
            }
            let y = table_area.y + header_h + row_off as u16;
            let cb_w = 7u16.min(table_area.width);
            hits.push(
                Rect::new(table_area.x, y, table_area.width, 1),
                UiAction::RamSelectRow(vis_idx, false),
            );
            hits.push(
                Rect::new(table_area.x, y, cb_w, 1),
                UiAction::RamSelectRow(vis_idx, true),
            );
        }
    }

    let guide_lines = vec![
        Line::from(vec![
            Span::styled("Guide: ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(
                "App=private pages · Wire=locked kernel RAM · Comp=compressed cold RAM · PageOut/s>0=swapping",
                Style::default().fg(theme.text_muted),
            ),
        ]),
        Line::from(vec![
            Span::styled("Cols:  ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(
                "RAM=ri_phys_footprint · [SYS]=protected · [DEV]=dev · [ORPHAN]=PPID 1 · [FROZEN]=SIGSTOP",
                Style::default().fg(theme.text_muted),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(guide_lines), chunks[4]);

    let bar_row = Rect::new(chunks[5].x, chunks[5].y + 1, chunks[5].width, 1);
    render_button_bar(
        f,
        bar_row,
        &[
            ActionButton { key: "[Spc]", label: "Check", key_color: theme.green, action: UiAction::RamToggleCheck },
            ActionButton { key: "[k]", label: "Term", key_color: theme.amber, action: UiAction::RamTerm },
            ActionButton { key: "[K]", label: "Kill", key_color: theme.red, action: UiAction::RamKill },
            ActionButton { key: "[z]", label: "Freeze", key_color: theme.blue, action: UiAction::RamFreeze },
            ActionButton { key: "[r]", label: "Resume", key_color: theme.teal, action: UiAction::RamResume },
            ActionButton { key: "[R]", label: "ResumeAll", key_color: theme.teal, action: UiAction::RamResumeAll },
            ActionButton { key: "[s]", label: "Sort", key_color: theme.blue, action: UiAction::RamToggleSort },
            ActionButton { key: "[/]", label: "Filter", key_color: theme.blue, action: UiAction::RamStartFilter },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        theme.text_muted,
        hits,
    );
}

pub fn render_disk_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    junk: &[DevJunkEntry],
    scanning: bool,
    table_state: &mut TableState,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let popup = centered_rect(88, 84, area);
    let inner = modal_frame(
        f,
        popup,
        " Disk SMART Health & Developer Cache Scanner ".to_string(),
        theme,
        hits,
    );

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Min(5),
            Constraint::Length(4),
            Constraint::Length(1),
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
        .map(|w| format!("{:.2} TB", w))
        .unwrap_or_else(|| "N/A".to_string());
    let smart = snap.disk.smart_status.as_deref().unwrap_or("Verified");

    let ssd_line = Line::from(vec![
        Span::styled("SSD Temp: ", Style::default().fg(theme.text_muted)),
        Span::styled(
            ssd_temp,
            Style::default()
                .fg(snap
                    .disk
                    .ssd_temp_c
                    .map(|t| theme.temp_color(t))
                    .unwrap_or(theme.text_muted))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  │  Health: ", Style::default().fg(theme.text_muted)),
        Span::styled(ssd_health, Style::default().fg(theme.green)),
        Span::styled("  │  Written (TBW): ", Style::default().fg(theme.text_muted)),
        Span::styled(ssd_tbw, Style::default().fg(theme.blue)),
        Span::styled("  │  SMART: ", Style::default().fg(theme.text_muted)),
        Span::styled(smart, Style::default().fg(theme.teal)),
    ]);
    f.render_widget(Paragraph::new(ssd_line), chunks[0]);

    let total_junk: u64 = junk.iter().map(|j| j.size_bytes).sum();
    let header_msg = if scanning {
        "Scanning common dev directories (node_modules, target, .venv, DerivedData)...".to_string()
    } else {
        format!(
            "Found {} dev cache folders totaling {} (read-only view; click or press [r] to rescan)",
            junk.len(),
            format_gib(total_junk)
        )
    };
    f.render_widget(
        Paragraph::new(Span::styled(header_msg, Style::default().fg(theme.text_muted))),
        chunks[1],
    );

    let header = Row::new(vec!["Size", "Type", "Path"]).style(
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

    let table_area = chunks[2];
    f.render_stateful_widget(table, table_area, table_state);

    let offset = table_state.offset();
    if table_area.height > 1 {
        let visible_rows = (table_area.height - 1) as usize;
        for row_off in 0..visible_rows {
            let idx = offset + row_off;
            if idx >= junk.len() {
                break;
            }
            hits.push(
                Rect::new(table_area.x, table_area.y + 1 + row_off as u16, table_area.width, 1),
                UiAction::DiskSelectRow(idx),
            );
        }
    }

    let guide_block = Block::default()
        .title(Span::styled(
            " Parameter Guide ",
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(1));
    let guide_inner = guide_block.inner(chunks[3]);
    f.render_widget(guide_block, chunks[3]);

    let guide = vec![
        Line::from(vec![
            Span::styled("SSD/SMART ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(
                "NAND flash temperature, NVMe remaining endurance %, TBW (Terabytes Written), bus status",
                Style::default().fg(theme.text_primary),
            ),
        ]),
        Line::from(vec![
            Span::styled("R / W     ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                "Live block-storage read/write throughput (IOBlockStorageDriver); U/T = APFS Data volume",
                Style::default().fg(theme.text_muted),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(guide), guide_inner);

    render_button_bar(
        f,
        chunks[4],
        &[
            ActionButton { key: "[r]", label: "Rescan", key_color: theme.teal, action: UiAction::DiskRescan },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        theme.text_muted,
        hits,
    );
}

pub fn render_net_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    table_state: &mut TableState,
    theme: &Theme,
    toast: Option<(&str, ToastKind)>,
    hits: &mut HitMap,
) {
    let popup = centered_rect(88, 86, area);
    let inner = modal_frame(
        f,
        popup,
        format!(
            " Network Interfaces & Listening TCP Ports ({}) ",
            snap.listening_ports.len()
        ),
        theme,
        hits,
    );

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(6),
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(4),
            Constraint::Length(1),
        ])
        .split(inner);

    let if_header = Row::new(vec!["Interface", "IPv4", "Total RX", "Total TX", "State"]).style(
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
    } else {
        Line::from(Span::styled(
            "── Listening TCP Ports (current user, native libproc · click row to select) ──",
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        ))
    };
    f.render_widget(Paragraph::new(sub_hdr), chunks[1]);

    let p_header = Row::new(vec!["Port", "Bind Address", "PID", "Process", "RAM", "Tag"]).style(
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

    let table_area = chunks[2];
    f.render_stateful_widget(p_table, table_area, table_state);

    let offset = table_state.offset();
    if table_area.height > 1 {
        let visible_rows = (table_area.height - 1) as usize;
        for row_off in 0..visible_rows {
            let idx = offset + row_off;
            if idx >= snap.listening_ports.len() {
                break;
            }
            hits.push(
                Rect::new(table_area.x, table_area.y + 1 + row_off as u16, table_area.width, 1),
                UiAction::NetSelectPort(idx),
            );
        }
    }

    let guide_block = Block::default()
        .title(Span::styled(
            " Parameter Guide ",
            Style::default()
                .fg(theme.amber)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(1));
    let guide_inner = guide_block.inner(chunks[3]);
    f.render_widget(guide_block, chunks[3]);

    let guide = vec![
        Line::from(vec![
            Span::styled("RX / TX   ", Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
            Span::styled(
                "Cumulative received / transmitted bytes since boot; ↓ / ↑ measures active en* rates",
                Style::default().fg(theme.text_primary),
            ),
        ]),
        Line::from(vec![
            Span::styled("Bind Addr ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(
                "127.0.0.1 / ::1 = local loopback only · 0.0.0.0 / :: = reachable on LAN interfaces",
                Style::default().fg(theme.text_muted),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(guide), guide_inner);

    render_button_bar(
        f,
        chunks[4],
        &[
            ActionButton { key: "[k]", label: "Term Owner", key_color: theme.amber, action: UiAction::NetTermPort },
            ActionButton { key: "[r]", label: "Refresh", key_color: theme.teal, action: UiAction::NetRefresh },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        theme.text_muted,
        hits,
    );
}

/// Global [?] Full English Parameter Reference modal
pub fn render_help_modal(f: &mut Frame, area: Rect, theme: &Theme, hits: &mut HitMap) {
    let popup = centered_rect(92, 88, area);
    let inner = modal_frame(
        f,
        popup,
        " ramgc · Complete Parameter Glossary & Shortcuts ".to_string(),
        theme,
        hits,
    );

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(10), Constraint::Length(1)])
        .split(inner);

    let rows = vec![
        Line::from(Span::styled(
            "CPU & System",
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("  User / Sys / Idle  ", Style::default().fg(theme.text_primary)),
            Span::styled("App code % / XNU kernel syscall % / unused CPU % (host_processor_info)", Style::default().fg(theme.text_muted)),
        ]),
        Line::from(vec![
            Span::styled("  P / E Cores        ", Style::default().fg(theme.text_primary)),
            Span::styled("Performance cores (burst compute) vs Efficiency cores (background tasks)", Style::default().fg(theme.text_muted)),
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
            Span::styled("  Footprint & Tags   ", Style::default().fg(theme.text_primary)),
            Span::styled("True physical footprint (ri_phys_footprint); [SYS] protected, [DEV], [ORPHAN], [FROZEN]", Style::default().fg(theme.text_muted)),
        ]),
        Line::from(Span::styled(
            "Disk, Fan, Battery & Network",
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("  Disk & SMART       ", Style::default().fg(theme.text_primary)),
            Span::styled("APFS Data U/T capacity, live R/W throughput, NAND SSD temp, Health & TBW", Style::default().fg(theme.text_muted)),
        ]),
        Line::from(vec![
            Span::styled("  Fan & Power (W)    ", Style::default().fg(theme.text_primary)),
            Span::styled("AppleSMC live RPM (No fan on fanless Macs); system wattage & battery health", Style::default().fg(theme.text_muted)),
        ]),
        Line::from(vec![
            Span::styled("  Net & Ports        ", Style::default().fg(theme.text_primary)),
            Span::styled("Active en* ↓/↑ rate, local IPv4, native libproc TCP LISTEN sockets", Style::default().fg(theme.text_muted)),
        ]),
    ];

    f.render_widget(Paragraph::new(rows), chunks[0]);
    render_button_bar(
        f,
        chunks[1],
        &[
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ],
        theme.text_muted,
        hits,
    );
}

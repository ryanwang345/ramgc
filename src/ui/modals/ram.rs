//! Interactive RAM & process manager modal:
//! app-grouped / flat process tables, filter presets, clickable column sorting,
//! live process inspector, and explicit confirmation dialog.

use super::{centered_rect, modal_frame, modal_rect, shorten_home_path, FreeUpBanner};
use crate::state::{
    format_gib, format_gib_short, format_ports_compact, format_rate_short,
    format_signed_bytes_short, format_uptime, ProcessGroup, ProcessInspectInfo, SystemSnapshot,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton, HitMap,
    ProcFilterPreset, SortMode, UiAction,
};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::{explain_process, preset_label, Lang};
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Padding, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::Frame;
use std::collections::HashSet;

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
pub(super) fn pad_right_aligned(s: &str, target_w: u16) -> String {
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
                ActionButton { key: "[c]", label: "缓存", key_color: theme.green, action: UiAction::RamPurgeCache },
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
                ActionButton { key: "[c]", label: "清缓存", key_color: theme.green, action: UiAction::RamPurgeCache },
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
            ActionButton { key: "[c]", label: "Purge", key_color: theme.green, action: UiAction::RamPurgeCache },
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
            ActionButton { key: "[c]", label: "Purge", key_color: theme.green, action: UiAction::RamPurgeCache },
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

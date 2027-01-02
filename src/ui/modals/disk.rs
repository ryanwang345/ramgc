//! Apple System Settings-inspired Storage Overview, Category Drill-Down,
//! and 5-tab full file manager modal:
//! - Storage (macOS-style multi-color bar + category list + drill-down with Finder breadcrumb)
//! - Dev Caches (`node_modules`, `target`, `.venv`, Xcode `DerivedData`, etc.)
//! - Large Files (configurable threshold scanner across home / current folder)
//! - System Files (user & OS caches, logs, containers, `/System`, `/usr`, `/private/var`, etc.)
//! - File Browser (browse, filter, sort, inspect, calc sizes, rename, reveal, trash/delete any file)

use super::{centered_rect, modal_frame, modal_rect, shorten_home_path, FreeUpBanner};
use crate::collectors::files::quick_roots;
use crate::state::{
    format_bytes_human, format_bytes_short, format_gb_decimal, format_gib, format_gib_short,
    format_ssd_watts, format_storage_size, format_unix_date, format_unix_mode, DevJunkEntry,
    DirItemEntry, FileInspectInfo, FileSafety, LargeFileEntry, StorageCategoryData,
    StorageCategoryKind, StorageItemEntry, SystemFileEntry, SystemJunkEntry, SystemSnapshot,
};
use crate::ui::actions::{
    button_bar_rows, display_width, render_button_bar, truncate_to_width, ActionButton,
    DiskDeleteKind, DiskModalTab, FileSortMode, HitMap, UiAction,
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
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct DiskConfirmDeleteRequest {
    pub kind: DiskDeleteKind,
    pub paths: Vec<String>,
    pub total_bytes: u64,
    pub skipped_protected: usize,
}

pub struct DiskModalContext<'a> {
    pub tab: DiskModalTab,
    pub categories: &'a [StorageCategoryData],
    pub active_category: Option<StorageCategoryKind>,
    pub category_indices: &'a [usize],
    pub storage_scanning: bool,
    pub category_selected: usize,

    pub junk: &'a [DevJunkEntry],
    pub junk_indices: &'a [usize],
    pub junk_scanning: bool,
    pub large_files: &'a [LargeFileEntry],
    pub large_indices: &'a [usize],
    pub large_scanning: bool,
    pub large_min_bytes: u64,
    pub large_root: &'a str,
    pub sys_files: &'a [SystemFileEntry],
    pub sys_indices: &'a [usize],
    pub sys_scanning: bool,
    pub sys_junk: &'a [SystemJunkEntry],
    pub sys_junk_indices: &'a [usize],
    pub sys_junk_scanning: bool,
    pub browse_dir: &'a str,
    pub browse_items: &'a [DirItemEntry],
    pub browse_indices: &'a [usize],
    pub browse_error: Option<&'a str>,
    pub sizing_busy: bool,
    pub show_hidden: bool,
    pub sort_mode: FileSortMode,
    pub sort_asc: bool,
    pub checked_paths: &'a HashSet<String>,
    pub filter: &'a str,
    pub filtering: bool,
    pub rename_target: Option<&'a str>,
    pub rename_input: &'a str,
    pub banner: Option<&'a FreeUpBanner>,
    pub inspect: Option<&'a FileInspectInfo>,
    pub confirm: Option<&'a DiskConfirmDeleteRequest>,
    pub lang: Lang,
}

fn chip_fg(bg: Color) -> Color {
    match bg {
        Color::Reset => Color::Rgb(14, 16, 22),
        other => other,
    }
}

/// Vivid, high-contrast Apple macOS Storage Settings category palette.
/// Adjacent categories use distinct hues so every segment pops unmistakably against dark/light tracks.
fn category_color(kind: StorageCategoryKind, theme: &Theme) -> Color {
    let is_light = matches!(theme.card_bg, Color::Rgb(r, g, b) if r > 200 && g > 200 && b > 200);
    match kind {
        StorageCategoryKind::Applications => Color::Rgb(255, 69, 88),   // Vivid coral red
        StorageCategoryKind::Developer => Color::Rgb(255, 204, 0),      // Electric gold
        StorageCategoryKind::Documents => Color::Rgb(48, 132, 255),     // Vivid royal blue
        StorageCategoryKind::ICloudDrive => Color::Rgb(0, 212, 255),    // Bright cyan aqua
        StorageCategoryKind::Mail => Color::Rgb(124, 92, 255),          // Crisp indigo violet
        StorageCategoryKind::Messages => Color::Rgb(40, 218, 118),      // Vivid mint green
        StorageCategoryKind::MusicCreation => Color::Rgb(255, 82, 188), // Bright magenta pink
        StorageCategoryKind::Photos => Color::Rgb(255, 136, 0),         // Vivid sunset orange
        StorageCategoryKind::Trash => Color::Rgb(214, 130, 140),        // Warm rose gold
        StorageCategoryKind::MacOs => {
            if is_light { Color::Rgb(110, 120, 138) } else { Color::Rgb(210, 218, 232) }
        }
        StorageCategoryKind::SystemData => {
            if is_light { Color::Rgb(156, 166, 184) } else { Color::Rgb(122, 136, 162) }
        }
    }
}

fn safety_badge(safety: FileSafety, zh: bool, short: bool, theme: &Theme) -> (&'static str, Color) {
    match (safety, zh, short) {
        (FileSafety::Safe, true, true) => ("可清", theme.green),
        (FileSafety::Safe, true, false) => ("[可安全清理]", theme.green),
        (FileSafety::Safe, false, true) => ("SAFE", theme.green),
        (FileSafety::Safe, false, false) => ("[SAFE]", theme.green),
        (FileSafety::Caution, true, true) => ("谨慎", theme.amber),
        (FileSafety::Caution, true, false) => ("[需谨慎]", theme.amber),
        (FileSafety::Caution, false, true) => ("WARN", theme.amber),
        (FileSafety::Caution, false, false) => ("[CAUTION]", theme.amber),
        (FileSafety::SystemReadOnly, true, true) => ("只读", theme.red),
        (FileSafety::SystemReadOnly, true, false) => ("[系统只读]", theme.red),
        (FileSafety::SystemReadOnly, false, true) => ("RO", theme.red),
        (FileSafety::SystemReadOnly, false, false) => ("[SYS-RO]", theme.red),
    }
}

fn sort_label(mode: FileSortMode, asc: bool, zh: bool) -> String {
    let arrow = if asc { "▲" } else { "▼" };
    let base = match (mode, zh) {
        (FileSortMode::Size, true) => "大小",
        (FileSortMode::Size, false) => "Size",
        (FileSortMode::Name, true) => "名称",
        (FileSortMode::Name, false) => "Name",
        (FileSortMode::Modified, true) => "时间",
        (FileSortMode::Modified, false) => "Date",
        (FileSortMode::Kind, true) => "类型",
        (FileSortMode::Kind, false) => "Kind",
    };
    format!("{}{}", base, arrow)
}

#[allow(clippy::too_many_arguments)]
pub fn render_disk_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    table_state: &mut TableState,
    ctx: &DiskModalContext<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = ctx.lang.is_zh();
    let popup = modal_rect(94, 92, area);
    let narrow = popup.width < 66;
    let title = match (ctx.tab, ctx.active_category, zh, narrow) {
        (DiskModalTab::Storage, Some(cat), true, _) => {
            format!(" ‹ 存储空间  /  {} ", cat.title(true))
        }
        (DiskModalTab::Storage, Some(cat), false, _) => {
            format!(" ‹ Storage  /  {} ", cat.title(false))
        }
        (_, _, true, true) => " 存储空间与文件 ".to_string(),
        (_, _, true, false) => format!(
            " 存储空间（{}）· 缓存 / 大文件 / 系统 / 文件浏览 ",
            snap.disk.volume_name
        ),
        (_, _, false, true) => " Storage & Files ".to_string(),
        (_, _, false, false) => format!(
            " Storage ({}) · Apple-style Manager · {} ",
            snap.disk.volume_name,
            sort_label(ctx.sort_mode, ctx.sort_asc, false)
        ),
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 6 {
        return;
    }

    let btns = build_action_buttons(ctx, narrow, theme);
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));

    // When drilled into an Apple Storage Category sheet, render the clean focused Apple view
    if ctx.tab == DiskModalTab::Storage && ctx.active_category.is_some() {
        let cat = ctx.active_category.unwrap();
        render_storage_drilldown(f, inner, cat, table_state, ctx, &btns, bar_h, narrow, zh, theme, hits);
        if let Some(info) = ctx.inspect {
            render_file_inspect_modal(f, area, info, ctx.lang, theme, hits);
        }
        if let Some(req) = ctx.confirm {
            render_disk_confirm_dialog(f, area, req, ctx.lang, theme, hits);
        }
        return;
    }

    let tab_h = 1u16;
    if ctx.tab == DiskModalTab::Storage {
        let storage_hdr_h = if !narrow && inner.height >= 26 {
            6
        } else if !narrow && inner.height >= 23 {
            5
        } else {
            4
        };
        let ssd_h = if inner.height >= 24 && !narrow { 1 } else { 0 };
        let banner_h = if ctx.banner.is_some() { 1 } else { 0 };
        let vol_count = snap.disk.volumes.len();
        let max_vol_h = if narrow {
            (vol_count.min(2) as u16) + 1
        } else {
            (vol_count.min(3) as u16) + 1
        };
        let min_cat_h = 13u16;
        let used_without_vol = tab_h + storage_hdr_h + banner_h + ssd_h + bar_h;
        let vol_h = if vol_count == 0
            || inner.height < used_without_vol + min_cat_h + max_vol_h
        {
            0
        } else {
            max_vol_h
        };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(tab_h),
                Constraint::Length(storage_hdr_h),
                Constraint::Length(banner_h),
                Constraint::Min(6),
                Constraint::Length(vol_h),
                Constraint::Length(ssd_h),
                Constraint::Length(bar_h),
            ])
            .split(inner);

        render_tab_bar(f, chunks[0], ctx, narrow, zh, theme, hits);
        render_apple_storage_header(f, chunks[1], snap, ctx, narrow, zh, theme);
        if banner_h > 0 {
            if let Some(b) = ctx.banner {
                render_banner_line(f, chunks[2], b, theme);
            }
        }
        render_apple_category_list(f, chunks[3], snap, ctx, narrow, zh, theme, hits);
        if vol_h > 0 {
            render_volumes_row(f, chunks[4], snap, narrow, zh, theme, hits);
        }
        if ssd_h > 0 {
            render_ssd_row(f, chunks[5], snap, narrow, zh, theme);
        }
        render_button_bar(f, chunks[6], &btns, theme.text_muted, hits);
    } else {
        let ssd_h = if narrow { 2 } else { 1 };
        let vol_count = snap.disk.volumes.len();
        let vol_h = if vol_count == 0 || inner.height < 18 || ctx.tab == DiskModalTab::Browser {
            0
        } else if narrow {
            (vol_count.min(2) as u16) + 1
        } else {
            (vol_count.min(3) as u16) + 1
        };
        let info_h = if ctx.tab == DiskModalTab::Browser {
            if ctx.banner.is_some() || ctx.filtering || ctx.rename_target.is_some() { 3 } else { 2 }
        } else if ctx.banner.is_some() || ctx.filtering || ctx.rename_target.is_some() {
            2
        } else if narrow {
            2
        } else {
            1
        };
        let crumb_h = 1u16;
        let guide_h = if inner.height >= 26 && !narrow {
            4
        } else if inner.height >= 28 && narrow {
            3
        } else {
            0
        };

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(tab_h),
                Constraint::Length(ssd_h),
                Constraint::Length(vol_h),
                Constraint::Length(info_h),
                Constraint::Min(4),
                Constraint::Length(crumb_h),
                Constraint::Length(guide_h),
                Constraint::Length(bar_h),
            ])
            .split(inner);

        render_tab_bar(f, chunks[0], ctx, narrow, zh, theme, hits);
        render_ssd_row(f, chunks[1], snap, narrow, zh, theme);
        if vol_h > 0 {
            render_volumes_row(f, chunks[2], snap, narrow, zh, theme, hits);
        }
        render_info_bar(f, chunks[3], ctx, narrow, zh, theme, hits);

        let table_area = chunks[4];
        let (visible_len, selected_path) = match ctx.tab {
            DiskModalTab::Storage => (0, None),
            DiskModalTab::DevCache => {
                let len = render_junk_table(f, table_area, ctx, table_state, narrow, zh, theme);
                let sp = table_state
                    .selected()
                    .and_then(|s| ctx.junk_indices.get(s))
                    .map(|&i| ctx.junk[i].path.as_str());
                (len, sp)
            }
            DiskModalTab::LargeFiles => {
                let len = render_large_table(f, table_area, ctx, table_state, narrow, zh, theme);
                let sp = table_state
                    .selected()
                    .and_then(|s| ctx.large_indices.get(s))
                    .map(|&i| ctx.large_files[i].path.as_str());
                (len, sp)
            }
            DiskModalTab::SystemFiles => {
                let len = render_system_table(f, table_area, ctx, table_state, narrow, zh, theme);
                let sp = table_state
                    .selected()
                    .and_then(|s| ctx.sys_indices.get(s))
                    .map(|&i| ctx.sys_files[i].path.as_str());
                (len, sp)
            }
            DiskModalTab::SystemJunk => {
                let len = render_sys_junk_table(f, table_area, ctx, table_state, narrow, zh, theme);
                let sp = table_state
                    .selected()
                    .and_then(|s| ctx.sys_junk_indices.get(s))
                    .map(|&i| ctx.sys_junk[i].path.as_str());
                (len, sp)
            }
            DiskModalTab::Browser => {
                let len = render_browser_table(f, table_area, ctx, table_state, narrow, zh, theme);
                let sp = table_state
                    .selected()
                    .and_then(|s| ctx.browse_indices.get(s))
                    .map(|&i| ctx.browse_items[i].path.as_str())
                    .or(Some(ctx.browse_dir));
                (len, sp)
            }
        };

        register_table_hits(table_area, table_state, visible_len, narrow, hits);

        if let Some(p) = selected_path {
            render_finder_breadcrumb(f, chunks[5], p, theme, hits);
        }
        if guide_h > 0 {
            render_guide_box(f, chunks[6], ctx.tab, narrow, zh, theme);
        }
        render_button_bar(f, chunks[7], &btns, theme.text_muted, hits);
    }

    if let Some(info) = ctx.inspect {
        render_file_inspect_modal(f, area, info, ctx.lang, theme, hits);
    }
    if let Some(req) = ctx.confirm {
        render_disk_confirm_dialog(f, area, req, ctx.lang, theme, hits);
    }
}

fn register_table_hits(
    table_area: Rect,
    table_state: &TableState,
    visible_len: usize,
    narrow: bool,
    hits: &mut HitMap,
) {
    let offset = table_state.offset();
    let row_h: u16 = if narrow { 2 } else { 1 };
    if table_area.height > 1 {
        let vis_rows = ((table_area.height - 1) / row_h) as usize;
        let cb_w = if narrow { 5u16 } else { 6u16 };
        for row_off in 0..vis_rows {
            let idx = offset + row_off;
            if idx >= visible_len {
                break;
            }
            let y = table_area.y + 1 + (row_off as u16) * row_h;
            hits.push(
                Rect::new(table_area.x, y, cb_w.min(table_area.width), row_h),
                UiAction::DiskSelectRow(idx, true),
            );
            if table_area.width > cb_w {
                hits.push(
                    Rect::new(table_area.x + cb_w, y, table_area.width - cb_w, row_h),
                    UiAction::DiskSelectRow(idx, false),
                );
            }
        }
    }
}

fn render_banner_line(f: &mut Frame, area: Rect, b: &FreeUpBanner, theme: &Theme) {
    let c = match b.kind {
        ToastKind::Success => theme.green,
        ToastKind::Warn => theme.amber,
        ToastKind::Info => theme.blue,
    };
    let line = Line::from(vec![
        Span::styled(
            format!("{} ", b.title),
            Style::default().fg(c).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            truncate_to_width(&b.detail, area.width.saturating_sub(14)),
            Style::default().fg(theme.text_primary),
        ),
    ]);
    f.render_widget(Paragraph::new(line), area);
}

/// World-class Storage Overview header (macOS System Settings + iStat Menus + DaisyDisk):
/// - Title + exact `Used / Total (%)`
/// - Full-width solid multi-color bar strictly bounded to `used / total`, with `Free XX.X GB (XX.X%)`
///   rendered crisply INSIDE the empty right side of the bar!
/// - Optional capacity scale ruler (`0 GB ──── 124 GB ──── 247 GB ──── 371 GB ──── 494 GB`)
/// - High-contrast legend showing exact color swatches & percentages matching the bar left-to-right.
fn render_apple_storage_header(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    ctx: &DiskModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    if area.height < 3 {
        return;
    }
    let bar_rows = if area.height >= 5 && !narrow { 2 } else { 1 };
    let ruler_rows = if area.height >= 6 && !narrow { 1 } else { 0 };
    let legend_rows = if area.height >= 4 { 1 } else { 0 };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(bar_rows),
            Constraint::Length(ruler_rows),
            Constraint::Length(legend_rows),
            Constraint::Min(0),
        ])
        .split(area);

    let total = snap.disk.total_bytes.max(1);
    let used = snap.disk.used_bytes.min(total);
    let used_pct = (used as f64 / total as f64) * 100.0;
    let avail = total.saturating_sub(used);
    let avail_pct = (avail as f64 / total as f64) * 100.0;
    let used_cap_ratio = used as f64 / total as f64;

    let title_l = if zh {
        format!("{} · 存储空间", snap.disk.volume_name)
    } else {
        snap.disk.volume_name.clone()
    };
    let right_r = if ctx.storage_scanning {
        if zh {
            format!(
                "正在计算… · 已用 {} / {} ({:.1}%)",
                format_gb_decimal(used),
                format_gb_decimal(total),
                used_pct
            )
        } else {
            format!(
                "Calculating… · {} of {} ({:.1}%)",
                format_gb_decimal(used),
                format_gb_decimal(total),
                used_pct
            )
        }
    } else if zh {
        format!(
            "已用 {} · 可用 {} / 共 {} ({:.1}%)",
            format_gb_decimal(used),
            format_gb_decimal(avail),
            format_gb_decimal(total),
            used_pct
        )
    } else {
        format!(
            "{} used · {} free of {} ({:.1}%)",
            format_gb_decimal(used),
            format_gb_decimal(avail),
            format_gb_decimal(total),
            used_pct
        )
    };
    let right_w = display_width(&right_r);
    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(8), Constraint::Length(right_w)])
        .split(rows[0]);
    f.render_widget(
        Paragraph::new(Span::styled(
            title_l,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )),
        split[0],
    );
    f.render_widget(
        Paragraph::new(Span::styled(
            right_r,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )),
        split[1],
    );

    // Build category segments strictly clamped so total filled width NEVER exceeds `used / total`
    let mut segs: Vec<(f64, Color)> = Vec::with_capacity(12);
    let mut legend_items: Vec<(StorageCategoryKind, u64)> = Vec::new();
    let mut acc_ratio = 0.0f64;
    for &kind in &StorageCategoryKind::ALL {
        if let Some(cat) = ctx
            .categories
            .iter()
            .find(|c| c.kind == kind && c.ready && c.size_bytes > 0)
        {
            let raw_ratio = cat.size_bytes as f64 / total as f64;
            let remaining = (used_cap_ratio - acc_ratio).max(0.0);
            let clamped = raw_ratio.min(remaining);
            if clamped > 0.0 {
                segs.push((clamped, category_color(cat.kind, theme)));
                acc_ratio += clamped;
            }
            legend_items.push((cat.kind, cat.size_bytes));
        }
    }
    // While still scanning, show remaining uncategorized used space distinctly so Free is exact from frame 1!
    if ctx.storage_scanning && acc_ratio + 0.002 < used_cap_ratio {
        segs.push((used_cap_ratio - acc_ratio, Color::Rgb(78, 86, 106)));
    }
    if segs.is_empty() && used > 0 {
        segs.push((used_cap_ratio, theme.blue));
    }
    let bar_track = Color::Rgb(34, 42, 56);
    f.render_widget(
        SegmentedBar {
            segments: &segs,
            track: if matches!(theme.card_bg, Color::Rgb(r, g, b) if r > 200 && g > 200 && b > 200) {
                theme.track
            } else {
                bar_track
            },
        },
        rows[1],
    );

    // Render crisp `Free XX.X GB (XX.X%)` label centered INSIDE the empty Free portion of the bar!
    let bar_area = rows[1];
    let used_cols = (used_cap_ratio.clamp(0.0, 1.0) * bar_area.width as f64).round() as u16;
    let free_cols = bar_area.width.saturating_sub(used_cols);
    let free_inner_lbl = if zh {
        format!("可用 {} ({:.1}%)", format_gb_decimal(avail), avail_pct)
    } else {
        format!("Free {} ({:.1}%)", format_gb_decimal(avail), avail_pct)
    };
    let free_lbl_w = display_width(&free_inner_lbl);
    if free_cols >= free_lbl_w + 2 {
        let lbl_x = bar_area.x + used_cols + (free_cols - free_lbl_w) / 2;
        let lbl_y = bar_area.y; // top row of 2-row bar (or only row of 1-row bar)
        let bg = if matches!(theme.card_bg, Color::Rgb(r, g, b) if r > 200 && g > 200 && b > 200) {
            theme.track
        } else {
            bar_track
        };
        let fg = if matches!(theme.card_bg, Color::Rgb(r, g, b) if r > 200 && g > 200 && b > 200) {
            theme.text_primary
        } else {
            Color::Rgb(176, 192, 216)
        };
        let buf = f.buffer_mut();
        let mut cx = lbl_x;
        for ch in free_inner_lbl.chars() {
            let cw = display_width(ch.encode_utf8(&mut [0u8; 4]));
            if cx + cw > bar_area.x + bar_area.width {
                break;
            }
            buf[(cx, lbl_y)]
                .set_char(ch)
                .set_fg(fg)
                .set_bg(bg)
                .set_style(Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD));
            cx += cw;
        }
    }

    // Crisp capacity scale ruler spanning the full disk width (0 GB -> total GB)
    if ruler_rows > 0 && rows[2].width >= 40 {
        let rw = rows[2].width as usize;
        let mut chars: Vec<char> = vec![' '; rw];
        let total_gb = total as f64 / 1_000_000_000.0;
        let ticks: &[(f64, String)] = &[
            (0.0, "0 GB".to_string()),
            (0.25, format!("{:.0} GB", total_gb * 0.25)),
            (0.50, format!("{:.0} GB", total_gb * 0.50)),
            (0.75, format!("{:.0} GB", total_gb * 0.75)),
            (1.0, format!("{:.1} GB", total_gb)),
        ];
        for (frac, lbl) in ticks {
            let pos = ((*frac) * (rw.saturating_sub(1)) as f64).round() as usize;
            let start = if *frac >= 0.99 {
                rw.saturating_sub(lbl.len())
            } else if *frac <= 0.01 {
                0
            } else {
                pos.saturating_sub(lbl.len() / 2)
            };
            for (i, ch) in lbl.chars().enumerate() {
                if start + i < rw {
                    chars[start + i] = ch;
                }
            }
        }
        let line_s: String = chars.into_iter().collect();
        f.render_widget(
            Paragraph::new(Span::styled(line_s, Style::default().fg(theme.text_muted))),
            rows[2],
        );
    }

    // Vivid color-swatch legend under the bar with exact GB & % (same colors as bar!)
    if legend_rows > 0 {
        legend_items.sort_by(|a, b| b.1.cmp(&a.1));
        let mut leg_spans = Vec::with_capacity(24);
        let mut used_w = 0u16;
        let max_w = rows[3].width;
        let free_txt = if zh {
            format!("可用 {} ({:.1}%)", format_storage_size(avail), avail_pct)
        } else {
            format!("Free {} ({:.1}%)", format_storage_size(avail), avail_pct)
        };
        let free_w = display_width(&free_txt) + 4;

        for (i, (kind, bytes)) in legend_items.into_iter().enumerate() {
            let pct = (bytes as f64 / total as f64) * 100.0;
            let entry_txt = if narrow {
                format!("{} {:.0}%", kind.title(zh), pct)
            } else {
                format!("{} {:.1}%", kind.title(zh), pct)
            };
            let sep_w = if i > 0 { 2 } else { 0 };
            let entry_w = sep_w + 2 + display_width(&entry_txt);
            if used_w + entry_w + (if narrow { 0 } else { free_w }) > max_w {
                break;
            }
            if i > 0 {
                leg_spans.push(Span::raw("  "));
            }
            leg_spans.push(Span::styled(
                "█ ",
                Style::default().fg(category_color(kind, theme)),
            ));
            leg_spans.push(Span::styled(
                entry_txt,
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ));
            used_w += entry_w;
        }
        if !narrow && used_w + free_w <= max_w {
            if !leg_spans.is_empty() {
                leg_spans.push(Span::raw("  "));
            }
            leg_spans.push(Span::styled(
                "█ ",
                Style::default().fg(Color::Rgb(54, 68, 92)),
            ));
            leg_spans.push(Span::styled(
                free_txt,
                Style::default().fg(Color::Rgb(176, 192, 216)),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(leg_spans)), rows[3]);
    }
}

/// Apple System Settings grouped category list with vivid swatch badges, mini bars, exact GB & %.
#[allow(clippy::too_many_arguments)]
fn render_apple_category_list(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    ctx: &DiskModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let total_disk = snap.disk.total_bytes.max(1);
    let order = StorageCategoryKind::ALL;
    let max_vis = inner.height as usize;
    let scroll_off = if ctx.category_selected >= max_vis {
        ctx.category_selected + 1 - max_vis
    } else {
        0
    };
    let show_mini_bar = !narrow && inner.width >= 66;
    let mini_bar_w: usize = if inner.width >= 90 { 16 } else { 10 };

    for (row_idx, &kind) in order.iter().enumerate().skip(scroll_off).take(max_vis) {
        let y = inner.y + (row_idx - scroll_off) as u16;
        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        hits.push(row_rect, UiAction::DiskOpenCategory(kind));

        let cat = ctx.categories.iter().find(|c| c.kind == kind);
        let selected = row_idx == ctx.category_selected;
        let bg = if selected {
            Color::Rgb(34, 92, 204) // Apple System Settings focus blue
        } else {
            theme.modal_bg
        };
        let fg_main = if selected { Color::White } else { theme.text_primary };
        let fg_muted = if selected { Color::Rgb(220, 232, 255) } else { theme.text_muted };
        let cat_c = category_color(kind, theme);
        let badge_c = if selected { Color::White } else { cat_c };

        let (size_str, pct_str, ratio) = match cat {
            Some(c) if c.ready => {
                let r = (c.size_bytes as f64 / total_disk as f64).clamp(0.0, 1.0);
                let pct = if c.size_bytes > 0 {
                    format!("{:>5.1}%", r * 100.0)
                } else {
                    "  0.0%".to_string()
                };
                (format!("{:>9}", format_storage_size(c.size_bytes)), pct, r)
            }
            _ => (
                if zh { "  计算中…".to_string() } else { "Calc…    ".to_string() },
                "      ".to_string(),
                0.0,
            ),
        };

        let info_glyph = if selected || kind != StorageCategoryKind::SystemData {
            " ⓘ "
        } else {
            "   "
        };

        let prefix = if selected { "▸ " } else { "  " };
        let swatch = "██";
        let name = kind.title(zh);
        let right_extra = if kind == StorageCategoryKind::Trash
            && cat.map(|c| c.size_bytes > 0).unwrap_or(false)
            && !narrow
        {
            if zh { " [清空] " } else { " [Empty] " }
        } else {
            ""
        };
        let mini_w_u16 = if show_mini_bar { (mini_bar_w + 2) as u16 } else { 0 };
        let pct_part = if narrow { String::new() } else { format!(" {}", pct_str) };
        let right_txt = format!("{}{}{} {}", right_extra, size_str, pct_part, info_glyph);
        let left_txt = format!("{}{} {}", prefix, swatch, name);
        let left_w = display_width(&left_txt);
        let right_w = display_width(&right_txt);
        let pad_w = inner.width.saturating_sub(left_w + mini_w_u16 + right_w) as usize;

        let mut spans = vec![
            Span::styled(prefix, Style::default().fg(fg_muted).bg(bg)),
            Span::styled(swatch, Style::default().fg(badge_c).bg(bg)),
            Span::styled(
                format!(" {}", name),
                Style::default()
                    .fg(fg_main)
                    .bg(bg)
                    .add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }),
            ),
            Span::styled(" ".repeat(pad_w), Style::default().bg(bg)),
        ];

        if show_mini_bar {
            let filled = if ratio > 0.0 {
                ((ratio * mini_bar_w as f64).round() as usize).max(1).min(mini_bar_w)
            } else {
                0
            };
            let empty = mini_bar_w - filled;
            spans.push(Span::styled(
                "━".repeat(filled),
                Style::default().fg(if selected { Color::White } else { cat_c }).bg(bg),
            ));
            spans.push(Span::styled(
                "─".repeat(empty),
                Style::default().fg(if selected { Color::Rgb(120, 160, 235) } else { theme.track }).bg(bg),
            ));
            spans.push(Span::styled("  ", Style::default().bg(bg)));
        }

        if !right_extra.is_empty() {
            spans.push(Span::styled(
                right_extra,
                Style::default()
                    .fg(if selected { Color::White } else { theme.amber })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
            let ex_x = row_rect.x + row_rect.width.saturating_sub(right_w);
            hits.push(
                Rect::new(ex_x, y, display_width(right_extra), 1),
                UiAction::DiskEmptyTrash,
            );
        }
        spans.push(Span::styled(
            size_str,
            Style::default()
                .fg(fg_main)
                .bg(bg)
                .add_modifier(if cat.map(|c| c.size_bytes > 0).unwrap_or(false) {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ));
        if !narrow {
            spans.push(Span::styled(
                pct_part,
                Style::default().fg(if selected { Color::White } else { cat_c }).bg(bg),
            ));
        }
        spans.push(Span::styled(
            format!(" {}", info_glyph),
            Style::default().fg(if selected { Color::White } else { theme.teal }).bg(bg),
        ));

        f.render_widget(Paragraph::new(Line::from(spans)), row_rect);
    }

    // Bottom `Available / Free` summary row so every gigabyte of the SSD adds up to 100.0%
    if inner.height as usize > order.len() {
        let free_y = inner.y + order.len() as u16;
        if free_y < inner.y + inner.height {
            let avail = total_disk.saturating_sub(snap.disk.used_bytes.min(total_disk));
            let r = (avail as f64 / total_disk as f64).clamp(0.0, 1.0);
            let free_name = if zh { "可用空间 (Free)" } else { "Available (Free)" };
            let free_sz = format!("{:>9}", format_storage_size(avail));
            let free_pct = if narrow { String::new() } else { format!(" {:>5.1}%", r * 100.0) };
            let mini_w_u16 = if show_mini_bar { (mini_bar_w + 2) as u16 } else { 0 };
            let right_txt = format!("{}{}    ", free_sz, free_pct);
            let left_txt = format!("  ██ {}", free_name);
            let pad_w = inner
                .width
                .saturating_sub(display_width(&left_txt) + mini_w_u16 + display_width(&right_txt))
                as usize;
            let mut spans = vec![
                Span::raw("  "),
                Span::styled("██", Style::default().fg(Color::Rgb(54, 68, 92))),
                Span::styled(
                    format!(" {}", free_name),
                    Style::default().fg(Color::Rgb(176, 192, 216)),
                ),
                Span::raw(" ".repeat(pad_w)),
            ];
            if show_mini_bar {
                let filled = ((r * mini_bar_w as f64).round() as usize).min(mini_bar_w);
                let empty = mini_bar_w - filled;
                spans.push(Span::styled("━".repeat(filled), Style::default().fg(theme.green)));
                spans.push(Span::styled("─".repeat(empty), Style::default().fg(theme.track)));
                spans.push(Span::raw("  "));
            }
            spans.push(Span::styled(
                free_sz,
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            ));
            if !narrow {
                spans.push(Span::styled(free_pct, Style::default().fg(theme.green)));
            }
            spans.push(Span::raw("    "));
            f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(inner.x, free_y, inner.width, 1));
        }
    }
}

/// Apple-style Category Drill-Down Sheet (Screenshot 2: Applications — 116.33 GB).
#[allow(clippy::too_many_arguments)]
fn render_storage_drilldown(
    f: &mut Frame,
    inner: Rect,
    cat_kind: StorageCategoryKind,
    table_state: &mut TableState,
    ctx: &DiskModalContext<'_>,
    btns: &[ActionButton<'_>],
    bar_h: u16,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let cat = ctx.categories.iter().find(|c| c.kind == cat_kind);
    let total_bytes = cat.map(|c| c.size_bytes).unwrap_or(0);
    let items: &[StorageItemEntry] = cat.map(|c| c.items.as_slice()).unwrap_or(&[]);

    let hdr_h = if ctx.banner.is_some() || ctx.filtering || ctx.rename_target.is_some() {
        3u16
    } else {
        2u16
    };
    let crumb_h = 1u16;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(hdr_h),
            Constraint::Min(4),
            Constraint::Length(crumb_h),
            Constraint::Length(bar_h),
        ])
        .split(inner);

    // Header: `[badge] Applications — 116.33 GB` + right button `[ Open Folder ]`
    let hdr_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .split(chunks[0]);

    let back_lbl = if zh { "‹ 返回 " } else { "‹ Back " };
    let back_w = display_width(back_lbl);
    let open_lbl = match (cat_kind, zh) {
        (StorageCategoryKind::Applications, true) => "[打开应用程序]",
        (StorageCategoryKind::Applications, false) => "[Open Applications]",
        (StorageCategoryKind::Trash, true) => "[清空废纸篓]",
        (StorageCategoryKind::Trash, false) => "[Empty Trash]",
        (_, true) => "[打开目录]",
        (_, false) => "[Open Folder]",
    };
    let open_w = display_width(open_lbl);
    let open_action = if cat_kind == StorageCategoryKind::Trash {
        UiAction::DiskEmptyTrash
    } else {
        UiAction::DiskOpenCategoryRoot
    };

    let title_spans = vec![
        Span::styled(back_lbl, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("[{}] ", cat_kind.ascii_glyph()),
            Style::default()
                .fg(category_color(cat_kind, theme))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{} — {}", cat_kind.title(zh), format_storage_size(total_bytes)),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    hits.push(Rect::new(hdr_rows[0].x, hdr_rows[0].y, back_w, 1), UiAction::DiskCloseCategory);
    if !narrow && hdr_rows[0].width > open_w + 18 {
        let open_x = hdr_rows[0].x + hdr_rows[0].width - open_w;
        hits.push(Rect::new(open_x, hdr_rows[0].y, open_w, 1), open_action);
        let top_split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(10), Constraint::Length(open_w)])
            .split(hdr_rows[0]);
        f.render_widget(Paragraph::new(Line::from(title_spans)), top_split[0]);
        f.render_widget(
            Paragraph::new(Span::styled(
                open_lbl,
                Style::default()
                    .fg(if cat_kind == StorageCategoryKind::Trash { theme.red } else { theme.teal })
                    .add_modifier(Modifier::BOLD),
            )),
            top_split[1],
        );
    } else {
        f.render_widget(Paragraph::new(Line::from(title_spans)), hdr_rows[0]);
    }

    f.render_widget(
        Paragraph::new(Span::styled(
            cat_kind.subtitle(zh),
            Style::default().fg(theme.text_muted),
        )),
        hdr_rows[1],
    );
    if hdr_h >= 3 {
        if let Some(b) = ctx.banner {
            render_banner_line(f, hdr_rows[2], b, theme);
        } else if ctx.filtering {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(if zh { "搜索: " } else { "Filter: " }, Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
                    Span::styled(ctx.filter, Style::default().fg(theme.text_primary)),
                    Span::styled("▏", Style::default().fg(theme.blue)),
                ])),
                hdr_rows[2],
            );
        } else if ctx.rename_target.is_some() {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(if zh { "重命名: " } else { "Rename: " }, Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
                    Span::styled(ctx.rename_input, Style::default().fg(theme.text_primary)),
                    Span::styled("▏", Style::default().fg(theme.blue)),
                ])),
                hdr_rows[2],
            );
        }
    }

    // Apple-style table: Name | Kind | Last Accessed | Size
    let indices = ctx.category_indices;
    let table_area = chunks[1];
    if narrow {
        let header = Row::new(if zh {
            vec!["名称 / 类型", "大小"]
        } else {
            vec!["Name / Kind", "Size"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .filter_map(|&i| items.get(i))
            .map(|it| {
                let chk = if ctx.checked_paths.contains(&it.path) { "☑ " } else { "" };
                let c1 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        format!("{}{}", chk, it.name),
                        Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(
                        format!(
                            "{} · {}",
                            it.kind,
                            format_unix_date(it.accessed_secs.or(it.modified_secs), true)
                        ),
                        Style::default().fg(theme.text_muted),
                    )),
                ]));
                let c2 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        format_storage_size(it.size_bytes),
                        Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(""),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Min(14), Constraint::Length(10)])
            .header(header)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸");
        f.render_stateful_widget(table, table_area, table_state);
    } else {
        let header = Row::new(if zh {
            vec!["", "名称", "类型", "最近访问", "大小"]
        } else {
            vec!["", "Name", "Kind", "Last Accessed", "Size"]
        })
        .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .filter_map(|&i| items.get(i))
            .map(|it| {
                let checked = ctx.checked_paths.contains(&it.path);
                let kind_c = match it.kind.as_str() {
                    "Apple Silicon" => theme.teal,
                    "Universal" => theme.blue,
                    "Intel" => theme.amber,
                    "Xcode" | "Cache" | "Sys Cache" | "Log" | "Sys Log" => theme.green,
                    "System Core" | "Unix System" | "Core Binaries" | "VM / Swap" => theme.red,
                    _ => theme.text_muted,
                };
                let sz = format_storage_size(it.size_bytes);
                Row::new(vec![
                    Cell::from(if checked { "[✓]" } else { "   " })
                        .style(Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                    Cell::from(it.name.as_str())
                        .style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                    Cell::from(it.kind.as_str()).style(Style::default().fg(kind_c)),
                    Cell::from(format_unix_date(it.accessed_secs.or(it.modified_secs), false))
                        .style(Style::default().fg(theme.text_muted)),
                    Cell::from(format!("{:>11}", sz))
                        .style(Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                ])
            })
            .collect();
        let table = Table::new(
            rows,
            [
                Constraint::Length(4),
                Constraint::Min(22),
                Constraint::Length(15),
                Constraint::Length(18),
                Constraint::Length(12),
            ],
        )
        .header(header)
        .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
        .highlight_symbol("▸ ");
        f.render_stateful_widget(table, table_area, table_state);
    }

    register_table_hits(table_area, table_state, indices.len(), narrow, hits);

    // Finder-style Path Breadcrumb bar (Screenshot 2!)
    let sel_path = table_state
        .selected()
        .and_then(|s| indices.get(s))
        .and_then(|&i| items.get(i))
        .map(|it| it.path.as_str())
        .or_else(|| cat.and_then(|c| c.root_dir.as_deref()));
    if let Some(p) = sel_path {
        render_finder_breadcrumb(f, chunks[2], p, theme, hits);
    }

    render_button_bar(f, chunks[3], btns, theme.text_muted, hits);
}

/// Finder-style clickable path breadcrumb bar (`xwang345 › Library › Application Support › Steam › …`).
fn render_finder_breadcrumb(
    f: &mut Frame,
    area: Rect,
    path: &str,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let display_parts: Vec<(String, usize)> = if !home.is_empty() && path.starts_with(&home) {
        let user = std::path::Path::new(&home)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("~")
            .to_string();
        let rest = path.strip_prefix(&home).unwrap_or("");
        let mut out = vec![(user, 0)];
        let home_segs = home.split('/').filter(|s| !s.is_empty()).count();
        for (i, seg) in rest.split('/').filter(|s| !s.is_empty()).enumerate() {
            out.push((seg.to_string(), home_segs + i + 1));
        }
        out
    } else {
        let mut out = vec![("/".to_string(), 0)];
        for (i, seg) in path.split('/').filter(|s| !s.is_empty()).enumerate() {
            out.push((seg.to_string(), i + 1));
        }
        out
    };

    // Trim leading segments if too wide so the tail (target file) is always visible
    let max_w = area.width.saturating_sub(2) as usize;
    let mut start = 0usize;
    while start + 1 < display_parts.len() {
        let total_w: usize = display_parts[start..]
            .iter()
            .map(|(s, _)| display_width(s) as usize + 5)
            .sum();
        if total_w <= max_w {
            break;
        }
        start += 1;
    }

    let mut spans = Vec::with_capacity(display_parts.len() * 3);
    let mut cx = area.x;
    if start > 0 {
        spans.push(Span::styled("… › ", Style::default().fg(theme.text_muted)));
        cx = cx.saturating_add(4);
    }
    for (idx, (label, seg_idx)) in display_parts[start..].iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(" › ", Style::default().fg(theme.text_muted)));
            cx = cx.saturating_add(3);
        }
        let is_last = start + idx + 1 == display_parts.len();
        let icon = if is_last { "▸ " } else { "□ " };
        let full = format!("{}{}", icon, label);
        let w = display_width(&full);
        if cx + w <= area.x + area.width {
            hits.push(Rect::new(cx, area.y, w, 1), UiAction::DiskBreadcrumbJump(*seg_idx));
        }
        spans.push(Span::styled(
            icon,
            Style::default().fg(if is_last { theme.blue } else { theme.teal }),
        ));
        spans.push(Span::styled(
            label.clone(),
            Style::default()
                .fg(if is_last { theme.text_primary } else { theme.text_muted })
                .add_modifier(if is_last { Modifier::BOLD } else { Modifier::empty() }),
        ));
        cx = cx.saturating_add(w);
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn build_action_buttons<'a>(
    ctx: &DiskModalContext<'_>,
    narrow: bool,
    theme: &Theme,
) -> Vec<ActionButton<'a>> {
    let zh = ctx.lang.is_zh();
    let mut v = Vec::with_capacity(12);

    if ctx.tab == DiskModalTab::Storage && ctx.active_category.is_none() {
        if zh {
            v.push(ActionButton { key: "[↵]", label: "查看明细", key_color: theme.blue, action: UiAction::DiskOpenOrInspect });
            v.push(ActionButton { key: "[c]", label: "清理垃圾", key_color: theme.green, action: UiAction::DiskRequestCleanJunk });
            v.push(ActionButton { key: "[b]", label: "全部文件", key_color: theme.teal, action: UiAction::DiskSetTab(DiskModalTab::Browser) });
            v.push(ActionButton { key: "[l]", label: "大文件", key_color: theme.amber, action: UiAction::DiskSetTab(DiskModalTab::LargeFiles) });
            v.push(ActionButton { key: "[E]", label: "清空废纸篓", key_color: theme.red, action: UiAction::DiskEmptyTrash });
            v.push(ActionButton { key: "[r]", label: "重新扫描", key_color: theme.teal, action: UiAction::DiskRescan });
            v.push(ActionButton { key: "[Esc]", label: "完成", key_color: theme.blue, action: UiAction::CloseModal });
        } else {
            v.push(ActionButton { key: "[↵]", label: "Inspect", key_color: theme.blue, action: UiAction::DiskOpenOrInspect });
            v.push(ActionButton { key: "[c]", label: "Clean Junk", key_color: theme.green, action: UiAction::DiskRequestCleanJunk });
            v.push(ActionButton { key: "[b]", label: "All Files", key_color: theme.teal, action: UiAction::DiskSetTab(DiskModalTab::Browser) });
            v.push(ActionButton { key: "[l]", label: "Large", key_color: theme.amber, action: UiAction::DiskSetTab(DiskModalTab::LargeFiles) });
            v.push(ActionButton { key: "[E]", label: "Empty Trash", key_color: theme.red, action: UiAction::DiskEmptyTrash });
            v.push(ActionButton { key: "[r]", label: "Rescan", key_color: theme.teal, action: UiAction::DiskRescan });
            v.push(ActionButton { key: "[Esc]", label: "Done", key_color: theme.blue, action: UiAction::CloseModal });
        }
        return v;
    }

    if ctx.tab == DiskModalTab::Storage && ctx.active_category.is_some() {
        let is_trash = ctx.active_category == Some(StorageCategoryKind::Trash);
        if zh {
            v.push(ActionButton { key: "[Spc]", label: "选", key_color: theme.green, action: UiAction::DiskToggleCheck });
            v.push(ActionButton { key: "[o]", label: "访达显示", key_color: theme.teal, action: UiAction::DiskRevealFinder });
            v.push(ActionButton { key: "[b]", label: "浏览器打开", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            v.push(ActionButton { key: "[s]", label: "排序", key_color: theme.blue, action: UiAction::DiskCycleSort });
            v.push(ActionButton { key: "[/]", label: "搜", key_color: theme.blue, action: UiAction::DiskStartFilter });
            if is_trash {
                v.push(ActionButton { key: "[E]", label: "清空废纸篓", key_color: theme.red, action: UiAction::DiskEmptyTrash });
            }
            v.push(ActionButton { key: "[x]", label: "废纸篓", key_color: theme.amber, action: UiAction::DiskRequestTrash });
            v.push(ActionButton { key: "[X]", label: "删除", key_color: theme.red, action: UiAction::DiskRequestDelete });
            v.push(ActionButton { key: "[Esc]", label: "完成", key_color: theme.blue, action: UiAction::DiskCloseCategory });
        } else {
            v.push(ActionButton { key: "[Spc]", label: "Sel", key_color: theme.green, action: UiAction::DiskToggleCheck });
            v.push(ActionButton { key: "[o]", label: "Finder", key_color: theme.teal, action: UiAction::DiskRevealFinder });
            v.push(ActionButton { key: "[b]", label: "Browse", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            v.push(ActionButton { key: "[s]", label: "Sort", key_color: theme.blue, action: UiAction::DiskCycleSort });
            v.push(ActionButton { key: "[/]", label: "Find", key_color: theme.blue, action: UiAction::DiskStartFilter });
            if is_trash {
                v.push(ActionButton { key: "[E]", label: "Empty Trash", key_color: theme.red, action: UiAction::DiskEmptyTrash });
            }
            v.push(ActionButton { key: "[x]", label: "Trash", key_color: theme.amber, action: UiAction::DiskRequestTrash });
            v.push(ActionButton { key: "[X]", label: "Delete...", key_color: theme.red, action: UiAction::DiskRequestDelete });
            v.push(ActionButton { key: "[Esc]", label: "Done", key_color: theme.blue, action: UiAction::DiskCloseCategory });
        }
        return v;
    }

    // Tabs 2–5 (DevCache, LargeFiles, SystemFiles, Browser)
    if zh {
        v.push(ActionButton { key: "[Spc]", label: "选", key_color: theme.green, action: UiAction::DiskToggleCheck });
        if !narrow {
            v.push(ActionButton { key: "[a]", label: "全选", key_color: theme.green, action: UiAction::DiskSelectAll });
        }
        v.push(ActionButton { key: "[↵]", label: if ctx.tab == DiskModalTab::Browser { "打开" } else { "详情" }, key_color: theme.teal, action: UiAction::DiskOpenOrInspect });
        match ctx.tab {
            DiskModalTab::Browser => {
                v.push(ActionButton { key: "[BS]", label: "上级", key_color: theme.blue, action: UiAction::DiskParentDir });
                v.push(ActionButton { key: "[.]", label: if ctx.show_hidden { "隐✓" } else { "隐藏" }, key_color: theme.teal, action: UiAction::DiskToggleHidden });
                v.push(ActionButton { key: "[c]", label: "算大小", key_color: theme.amber, action: UiAction::DiskCalcSizes });
                v.push(ActionButton { key: "[e]", label: "改名", key_color: theme.blue, action: UiAction::DiskStartRename });
            }
            DiskModalTab::LargeFiles => {
                v.push(ActionButton { key: "[t]", label: "阈值", key_color: theme.amber, action: UiAction::DiskCycleMinSize });
                v.push(ActionButton { key: "[b]", label: "定位", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
            DiskModalTab::SystemJunk => {
                v.push(ActionButton { key: "[c]", label: "清理所选", key_color: theme.red, action: UiAction::DiskRequestCleanJunk });
                v.push(ActionButton { key: "[b]", label: "浏览", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
            DiskModalTab::SystemFiles => {
                v.push(ActionButton { key: "[c]", label: "清理垃圾", key_color: theme.green, action: UiAction::DiskRequestCleanJunk });
                v.push(ActionButton { key: "[b]", label: "浏览", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
            _ => {
                v.push(ActionButton { key: "[b]", label: "浏览", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
        }
        v.push(ActionButton { key: "[s]", label: "排序", key_color: theme.blue, action: UiAction::DiskCycleSort });
        v.push(ActionButton { key: "[/]", label: "搜", key_color: theme.blue, action: UiAction::DiskStartFilter });
        v.push(ActionButton { key: "[o]", label: "访达", key_color: theme.teal, action: UiAction::DiskRevealFinder });
        v.push(ActionButton { key: "[x]", label: "废纸篓", key_color: theme.amber, action: UiAction::DiskRequestTrash });
        v.push(ActionButton { key: "[X]", label: "删", key_color: theme.red, action: UiAction::DiskRequestDelete });
        v.push(ActionButton { key: "[r]", label: "刷新", key_color: theme.teal, action: UiAction::DiskRescan });
        v.push(ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal });
    } else {
        v.push(ActionButton { key: "[Spc]", label: "Sel", key_color: theme.green, action: UiAction::DiskToggleCheck });
        if !narrow {
            v.push(ActionButton { key: "[a]", label: "All", key_color: theme.green, action: UiAction::DiskSelectAll });
        }
        v.push(ActionButton { key: "[↵]", label: if ctx.tab == DiskModalTab::Browser { "Open" } else { "Info" }, key_color: theme.teal, action: UiAction::DiskOpenOrInspect });
        match ctx.tab {
            DiskModalTab::Browser => {
                v.push(ActionButton { key: "[BS]", label: "Up", key_color: theme.blue, action: UiAction::DiskParentDir });
                v.push(ActionButton { key: "[.]", label: if ctx.show_hidden { "Dot✓" } else { "Dot" }, key_color: theme.teal, action: UiAction::DiskToggleHidden });
                v.push(ActionButton { key: "[c]", label: "Sizes", key_color: theme.amber, action: UiAction::DiskCalcSizes });
                v.push(ActionButton { key: "[e]", label: "Ren", key_color: theme.blue, action: UiAction::DiskStartRename });
            }
            DiskModalTab::LargeFiles => {
                v.push(ActionButton { key: "[t]", label: "Min", key_color: theme.amber, action: UiAction::DiskCycleMinSize });
                v.push(ActionButton { key: "[b]", label: "Dir", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
            DiskModalTab::SystemJunk => {
                v.push(ActionButton { key: "[c]", label: "Clean", key_color: theme.red, action: UiAction::DiskRequestCleanJunk });
                v.push(ActionButton { key: "[b]", label: "Browse", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
            DiskModalTab::SystemFiles => {
                v.push(ActionButton { key: "[c]", label: "Junk", key_color: theme.green, action: UiAction::DiskRequestCleanJunk });
                v.push(ActionButton { key: "[b]", label: "Browse", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
            _ => {
                v.push(ActionButton { key: "[b]", label: "Browse", key_color: theme.blue, action: UiAction::DiskBrowseSelected });
            }
        }
        v.push(ActionButton { key: "[s]", label: "Sort", key_color: theme.blue, action: UiAction::DiskCycleSort });
        v.push(ActionButton { key: "[/]", label: "Find", key_color: theme.blue, action: UiAction::DiskStartFilter });
        v.push(ActionButton { key: "[o]", label: "Reveal", key_color: theme.teal, action: UiAction::DiskRevealFinder });
        v.push(ActionButton { key: "[x]", label: "Trash", key_color: theme.amber, action: UiAction::DiskRequestTrash });
        v.push(ActionButton { key: "[X]", label: "Del", key_color: theme.red, action: UiAction::DiskRequestDelete });
        v.push(ActionButton { key: "[r]", label: "Scan", key_color: theme.teal, action: UiAction::DiskRescan });
        v.push(ActionButton { key: "[Esc]", label: "Done", key_color: theme.blue, action: UiAction::CloseModal });
    }
    v
}

fn render_ssd_row(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    let ssd_temp = snap.disk.ssd_temp_c.map(|t| format!("{:.1}°C", t)).unwrap_or_else(|| "N/A".to_string());
    let ssd_health = snap.disk.ssd_health_pct.map(|h| format!("{}%", h)).unwrap_or_else(|| "N/A".to_string());
    let ssd_tbw = snap.disk.ssd_tbw_tb.map(|w| format!("{:.2}TB", w)).unwrap_or_else(|| "N/A".to_string());
    let smart = snap.disk.smart_status.as_deref().unwrap_or("Verified");
    let temp_style = Style::default()
        .fg(snap.disk.ssd_temp_c.map(|t| theme.temp_color(t)).unwrap_or(theme.text_muted))
        .add_modifier(Modifier::BOLD);

    if narrow {
        let l1 = Line::from(vec![
            Span::styled("SSD ", Style::default().fg(theme.text_muted)),
            Span::styled(ssd_temp, temp_style),
            Span::styled(if zh { " · 健康 " } else { " · Hlth " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_health, Style::default().fg(theme.green)),
            Span::styled(" · ", Style::default().fg(theme.text_muted)),
            Span::styled(smart, Style::default().fg(theme.teal)),
        ]);
        let mut l2_spans = Vec::with_capacity(5);
        if let Some(sw) = snap.disk.ssd_power_watts {
            l2_spans.push(Span::styled(
                if zh { "功耗 " } else { "Pwr " },
                Style::default().fg(theme.text_muted),
            ));
            l2_spans.push(Span::styled(
                format_ssd_watts(sw),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
            l2_spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
        }
        l2_spans.push(Span::styled(
            if zh { "累计写入(TBW): " } else { "TBW: " },
            Style::default().fg(theme.text_muted),
        ));
        l2_spans.push(Span::styled(ssd_tbw, Style::default().fg(theme.blue)));
        let l2 = Line::from(l2_spans);
        f.render_widget(Paragraph::new(vec![l1, l2]), area);
    } else {
        let mut spans = Vec::with_capacity(12);
        if let Some(sw) = snap.disk.ssd_power_watts {
            spans.push(Span::styled(
                if zh { "SSD 功耗: " } else { "SSD Power: " },
                Style::default().fg(theme.text_muted),
            ));
            spans.push(Span::styled(
                format_ssd_watts(sw),
                Style::default()
                    .fg(theme.amber)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                if zh { "  │  温度: " } else { "  │  Temp: " },
                Style::default().fg(theme.text_muted),
            ));
        } else {
            spans.push(Span::styled(
                if zh { "SSD 温度: " } else { "SSD Temp: " },
                Style::default().fg(theme.text_muted),
            ));
        }
        spans.extend([
            Span::styled(ssd_temp, temp_style),
            Span::styled(if zh { "  │  健康度: " } else { "  │  Health: " }, Style::default().fg(theme.text_muted)),
            Span::styled(ssd_health, Style::default().fg(theme.green)),
            Span::styled("  │  TBW: ", Style::default().fg(theme.text_muted)),
            Span::styled(ssd_tbw, Style::default().fg(theme.blue)),
            Span::styled("  │  SMART: ", Style::default().fg(theme.text_muted)),
            Span::styled(smart, Style::default().fg(theme.teal)),
        ]);
        f.render_widget(Paragraph::new(Line::from(spans)), area);
    }
}

fn render_volumes_row(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let mut lines = Vec::with_capacity(area.height as usize);
    lines.push(Line::from(Span::styled(
        if zh {
            format!("已挂载磁盘 ({}) · 点击可直接浏览", snap.disk.volumes.len())
        } else {
            format!("Mounted Volumes ({}) · click to browse", snap.disk.volumes.len())
        },
        Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
    )));
    let max_v = if narrow { 2 } else { 3 };
    for (idx, v) in snap.disk.volumes.iter().take(max_v).enumerate() {
        let y = area.y + 1 + idx as u16;
        if y < area.y + area.height {
            hits.push(Rect::new(area.x, y, area.width, 1), UiAction::DiskOpenVolume(idx));
        }
        let pct = if v.total_bytes > 0 { (v.used_bytes as f64 / v.total_bytes as f64) * 100.0 } else { 0.0 };
        let pct_c = if pct >= 90.0 { theme.red } else if pct >= 80.0 { theme.amber } else { theme.green };
        let kind_tag = match (zh, v.is_internal) {
            (true, true) => "内置",
            (true, false) => "外接",
            (false, true) => "INT",
            (false, false) => "EXT",
        };
        let used_gb = v.used_bytes as f64 / 1_000_000_000.0;
        let tot_gb = v.total_bytes as f64 / 1_000_000_000.0;
        if narrow {
            lines.push(Line::from(vec![
                Span::styled(format!("[{}] ", kind_tag), Style::default().fg(if v.is_internal { theme.text_muted } else { theme.amber })),
                Span::styled(truncate_to_width(&v.name, 12), Style::default().fg(theme.text_primary)),
                Span::styled(format!(" {:.0}/{:.0}G ", used_gb, tot_gb), Style::default().fg(theme.blue)),
                Span::styled(format!("{:.0}% ", pct), Style::default().fg(pct_c).add_modifier(Modifier::BOLD)),
                Span::styled(v.fs_type.as_str(), Style::default().fg(theme.text_muted)),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled(format!(" [{}] ", kind_tag), Style::default().fg(if v.is_internal { theme.text_muted } else { theme.amber })),
                Span::styled(format!("{:<20} ", truncate_to_width(&v.name, 20)), Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:>6.1} / {:<6.1} GB  ", used_gb, tot_gb), Style::default().fg(theme.blue)),
                Span::styled(format!("{:>4.0}%", pct), Style::default().fg(pct_c).add_modifier(Modifier::BOLD)),
                Span::styled(format!("  ({})", v.fs_type), Style::default().fg(theme.text_muted)),
                Span::styled(if zh { "  [浏览→]" } else { "  [Browse→]" }, Style::default().fg(theme.teal)),
            ]));
        }
    }
    f.render_widget(Paragraph::new(lines), area);
}

fn render_tab_bar(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let mut spans = Vec::with_capacity(14);
    let mut cursor_x = area.x;
    let max_x = area.x + area.width;

    for (i, tab) in DiskModalTab::ALL.iter().copied().enumerate() {
        if i > 0 && cursor_x < max_x {
            spans.push(Span::raw(" "));
            cursor_x += 1;
        }
        let lbl = match (tab, zh, narrow) {
            (DiskModalTab::Storage, true, true) => "1存储".to_string(),
            (DiskModalTab::Storage, true, false) => " 1·存储空间 ".to_string(),
            (DiskModalTab::Storage, false, true) => "1Stor".to_string(),
            (DiskModalTab::Storage, false, false) => " 1·Storage ".to_string(),
            (DiskModalTab::DevCache, true, true) => format!("2缓存"),
            (DiskModalTab::DevCache, true, false) => format!(" 2·开发缓存({}) ", ctx.junk.len()),
            (DiskModalTab::DevCache, false, true) => "2Cch".to_string(),
            (DiskModalTab::DevCache, false, false) => format!(" 2·Cache({}) ", ctx.junk.len()),
            (DiskModalTab::LargeFiles, true, true) => "3大件".to_string(),
            (DiskModalTab::LargeFiles, true, false) => format!(" 3·大文件({}) ", ctx.large_files.len()),
            (DiskModalTab::LargeFiles, false, true) => "3Big".to_string(),
            (DiskModalTab::LargeFiles, false, false) => format!(" 3·Large({}) ", ctx.large_files.len()),
            (DiskModalTab::SystemFiles, true, true) => "4系统".to_string(),
            (DiskModalTab::SystemFiles, true, false) => format!(" 4·系统文件({}) ", ctx.sys_files.len()),
            (DiskModalTab::SystemFiles, false, true) => "4Sys".to_string(),
            (DiskModalTab::SystemFiles, false, false) => format!(" 4·System({}) ", ctx.sys_files.len()),
            (DiskModalTab::Browser, true, true) => "5文件".to_string(),
            (DiskModalTab::Browser, true, false) => format!(" 5·全部文件({}) ", ctx.browse_items.len()),
            (DiskModalTab::Browser, false, true) => "5All".to_string(),
            (DiskModalTab::Browser, false, false) => format!(" 5·Browse({}) ", ctx.browse_items.len()),
            (DiskModalTab::SystemJunk, true, true) => "6清理".to_string(),
            (DiskModalTab::SystemJunk, true, false) => format!(" 6·垃圾清理({}) ", ctx.sys_junk.len()),
            (DiskModalTab::SystemJunk, false, true) => "6Cln".to_string(),
            (DiskModalTab::SystemJunk, false, false) => format!(" 6·Junk({}) ", ctx.sys_junk.len()),
        };
        let w = display_width(&lbl);
        let active = tab == ctx.tab;
        let style = if active {
            Style::default()
                .fg(chip_fg(theme.app_bg))
                .bg(Color::Rgb(56, 126, 255))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text_primary).bg(theme.card_bg)
        };
        hits.push(Rect::new(cursor_x, area.y, w, 1), UiAction::DiskSetTab(tab));
        spans.push(Span::styled(lbl, style));
        cursor_x = cursor_x.saturating_add(w);
    }

    if !ctx.checked_paths.is_empty() && !narrow {
        spans.push(Span::styled(
            if zh {
                format!("  已勾 {} 项", ctx.checked_paths.len())
            } else {
                format!("  {} sel", ctx.checked_paths.len())
            },
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
        ));
    }

    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_info_bar(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    narrow: bool,
    zh: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let mut lines: Vec<Line<'_>> = Vec::with_capacity(area.height as usize);
    let mut row_y = area.y;

    if let Some(b) = ctx.banner {
        let c = match b.kind {
            ToastKind::Success => theme.green,
            ToastKind::Warn => theme.amber,
            ToastKind::Info => theme.blue,
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", b.title), Style::default().fg(c).add_modifier(Modifier::BOLD)),
            Span::styled(truncate_to_width(&b.detail, area.width.saturating_sub(14)), Style::default().fg(theme.text_primary)),
        ]));
        row_y += 1;
    } else if ctx.filtering {
        lines.push(Line::from(vec![
            Span::styled(if zh { "搜索过滤 (/): " } else { "Filter (/): " }, Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled(ctx.filter, Style::default().fg(theme.text_primary)),
            Span::styled("▏", Style::default().fg(theme.blue)),
            Span::styled(if zh { "  [Enter确认 Esc取消]" } else { "  [Enter/Esc done]" }, Style::default().fg(theme.text_muted)),
        ]));
        row_y += 1;
    } else if ctx.rename_target.is_some() {
        lines.push(Line::from(vec![
            Span::styled(if zh { "重命名: " } else { "Rename: " }, Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled(ctx.rename_input, Style::default().fg(theme.text_primary)),
            Span::styled("▏", Style::default().fg(theme.blue)),
            Span::styled(if zh { "  [Enter保存 Esc取消]" } else { "  [Enter save / Esc cancel]" }, Style::default().fg(theme.text_muted)),
        ]));
        row_y += 1;
    }

    if ctx.tab == DiskModalTab::Browser && lines.len() < area.height as usize {
        let roots = quick_roots();
        let mut spans = Vec::with_capacity(roots.len() * 2);
        let mut cx = area.x;
        for (i, (label, _)) in roots.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw(" "));
                cx += 1;
            }
            let chip = format!("[{}]", label);
            let w = display_width(&chip);
            if cx + w <= area.x + area.width {
                hits.push(Rect::new(cx, row_y, w, 1), UiAction::DiskJumpRoot(i));
            }
            spans.push(Span::styled(chip, Style::default().fg(theme.teal)));
            cx = cx.saturating_add(w);
        }
        if ctx.sizing_busy {
            spans.push(Span::styled(if zh { " · 计算大小中..." } else { " · sizing..." }, Style::default().fg(theme.amber)));
        }
        lines.push(Line::from(spans));
    }

    if lines.len() < area.height as usize {
        let msg = match ctx.tab {
            DiskModalTab::Storage => String::new(),
            DiskModalTab::DevCache => {
                let total: u64 = ctx.junk.iter().map(|j| j.size_bytes).sum();
                if ctx.junk_scanning {
                    if zh { "正在扫描开发缓存（node_modules、target、.venv、DerivedData）...".to_string() } else { "Scanning dev caches (node_modules, target, .venv, DerivedData)...".to_string() }
                } else if zh {
                    format!("发现 {} 个开发缓存 · 总计 {} · [x]废纸篓 [b]浏览 [Tab]切标签", ctx.junk_indices.len(), format_gib_short(total))
                } else {
                    format!("{} dev caches · {} total · [x] trash / [b] browse / [Tab] switch tab", ctx.junk_indices.len(), format_gib(total))
                }
            }
            DiskModalTab::LargeFiles => {
                let total: u64 = ctx.large_files.iter().map(|j| j.size_bytes).sum();
                let thresh = format_bytes_short(ctx.large_min_bytes);
                let short_root = shorten_home_path(ctx.large_root);
                if ctx.large_scanning {
                    if zh { format!("正在扫描 {} 中 ≥{} 的大文件...", short_root, thresh) } else { format!("Scanning {} for files >= {}...", short_root, thresh) }
                } else if zh {
                    format!("{} · ≥{} 共 {} 个 ({}) · [t]切阈值 [b]定位", short_root, thresh, ctx.large_indices.len(), format_storage_size(total))
                } else {
                    format!("{} · >={} : {} files ({}) · [t] thresh [b] dir", short_root, thresh, ctx.large_indices.len(), format_storage_size(total))
                }
            }
            DiskModalTab::SystemFiles => {
                if ctx.sys_scanning {
                    if zh { "正在扫描系统文件、缓存、日志、容器与核心目录...".to_string() } else { "Scanning system files, caches, logs, containers & OS dirs...".to_string() }
                } else if zh {
                    format!("共 {} 个系统/用户关键目录 · 绿=可安全清理 橙=需谨慎 红=系统只读 · [c]进入垃圾清理", ctx.sys_indices.len())
                } else {
                    format!("{} system & library locations · Green=Safe Amber=Caution Red=Sys-RO · [c] Junk Cleaner", ctx.sys_indices.len())
                }
            }
            DiskModalTab::SystemJunk => {
                let total: u64 = ctx.sys_junk.iter().map(|j| j.size_bytes).sum();
                let tm_cnt = ctx.sys_junk.iter().filter(|j| j.is_snapshot).count();
                let sel_bytes: u64 = ctx
                    .sys_junk
                    .iter()
                    .filter(|j| ctx.checked_paths.contains(&j.path))
                    .map(|j| j.size_bytes)
                    .sum();
                let sel_cnt = ctx
                    .sys_junk
                    .iter()
                    .filter(|j| ctx.checked_paths.contains(&j.path))
                    .count();
                let tm_tag = if tm_cnt > 0 {
                    if zh {
                        format!(" · 含 {} 个 TM 快照", tm_cnt)
                    } else {
                        format!(" · {} TM snapshot(s)", tm_cnt)
                    }
                } else {
                    String::new()
                };
                if ctx.sys_junk_scanning {
                    if zh {
                        "正在扫描系统垃圾（缓存、日志、临时文件、废纸篓、TM 本地快照）...".to_string()
                    } else {
                        "Scanning system junk (caches, logs, temp files, Trash, TM snapshots)...".to_string()
                    }
                } else if zh {
                    format!(
                        "可清理 {} 项 ({}){} · 已勾 {} 项 ({}) · 按 [c] 清理",
                        ctx.sys_junk_indices.len(),
                        format_storage_size(total),
                        tm_tag,
                        sel_cnt,
                        format_storage_size(sel_bytes)
                    )
                } else {
                    format!(
                        "{} junk item(s) ({}){} · {} selected ({}) · press [c]",
                        ctx.sys_junk_indices.len(),
                        format_storage_size(total),
                        tm_tag,
                        sel_cnt,
                        format_storage_size(sel_bytes)
                    )
                }
            }
            DiskModalTab::Browser => {
                let cur = shorten_home_path(ctx.browse_dir);
                let hid = if ctx.show_hidden {
                    if zh { "含隐藏" } else { "+dot" }
                } else if zh { "常规" } else { "std" };
                if let Some(err) = ctx.browse_error {
                    format!("⚠ {}", err)
                } else if narrow {
                    format!("{} ({} · {})", truncate_to_width(&cur, 22), ctx.browse_indices.len(), hid)
                } else {
                    format!("{}  ·  {} {} · {}", cur, ctx.browse_indices.len(), if zh { "项" } else { "items" }, hid)
                }
            }
        };
        let fg = if ctx.tab == DiskModalTab::Browser && ctx.browse_error.is_some() { theme.amber } else { theme.text_muted };
        lines.push(Line::from(Span::styled(msg, Style::default().fg(fg))));
    }
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

#[allow(clippy::too_many_arguments)]
fn render_sys_junk_table(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    state: &mut TableState,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) -> usize {
    let indices = ctx.sys_junk_indices;
    if narrow {
        let header = Row::new(if zh { vec!["选/大小", "分类 / 路径"] } else { vec!["Sel/Sz", "Category / Path"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let j = &ctx.sys_junk[i];
                let chk = if ctx.checked_paths.contains(&j.path) { "☑" } else { "☐" };
                let chk_c = if ctx.checked_paths.contains(&j.path) { theme.green } else { theme.text_muted };
                let cat_c = if j.is_trash {
                    theme.red
                } else if j.is_snapshot {
                    theme.teal
                } else {
                    theme.amber
                };
                let sz_txt = if j.is_snapshot {
                    if zh { "授权" } else { "Auth" }.to_string()
                } else {
                    format_bytes_short(j.size_bytes)
                };
                let c1 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(format!("{} ", chk), Style::default().fg(chk_c)),
                        Span::styled(sz_txt, Style::default().fg(if j.is_snapshot { theme.teal } else { theme.blue }).add_modifier(Modifier::BOLD)),
                    ]),
                    Line::from(""),
                ]));
                let disp_path = if j.is_snapshot {
                    j.path
                        .strip_prefix("com.apple.TimeMachine.")
                        .unwrap_or(&j.path)
                        .strip_suffix(".local")
                        .unwrap_or(&j.path)
                        .to_string()
                } else {
                    shorten_home_path(&j.path)
                };
                let c2 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(
                        format!("[{}]", if zh { &j.category_zh } else { &j.category }),
                        Style::default().fg(cat_c).add_modifier(Modifier::BOLD),
                    )),
                    Line::from(Span::styled(disp_path, Style::default().fg(theme.text_primary))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(8), Constraint::Min(14)])
            .header(header)
            .column_spacing(1)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸");
        f.render_stateful_widget(table, area, state);
    } else {
        let header = Row::new(if zh { vec!["选", "大小", "垃圾类型", "路径"] } else { vec!["", "Size", "Category", "Path"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let j = &ctx.sys_junk[i];
                let checked = ctx.checked_paths.contains(&j.path);
                let cat_c = if j.is_trash {
                    theme.red
                } else if j.is_snapshot {
                    theme.teal
                } else {
                    theme.amber
                };
                let sz_str = if j.is_snapshot {
                    if zh { "需授权" } else { "Admin" }.to_string()
                } else {
                    format_storage_size(j.size_bytes)
                };
                Row::new(vec![
                    Cell::from(if checked { "[✓]" } else { "[ ]" }).style(Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                    Cell::from(format!("{:>10}", sz_str)).style(Style::default().fg(if j.is_snapshot { theme.teal } else { theme.blue })),
                    Cell::from(if zh { j.category_zh.as_str() } else { j.category.as_str() }).style(Style::default().fg(cat_c)),
                    Cell::from(shorten_home_path(&j.path)).style(Style::default().fg(theme.text_primary)),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(4), Constraint::Length(11), Constraint::Length(14), Constraint::Min(24)])
            .header(header)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸ ");
        f.render_stateful_widget(table, area, state);
    }
    indices.len()
}

#[allow(clippy::too_many_arguments)]
fn render_junk_table(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    state: &mut TableState,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) -> usize {
    let indices = ctx.junk_indices;
    if narrow {
        let header = Row::new(if zh { vec!["选/大小", "缓存类型 / 路径"] } else { vec!["Sel/Sz", "Type / Path"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let j = &ctx.junk[i];
                let chk = if ctx.checked_paths.contains(&j.path) { "☑" } else { "☐" };
                let chk_c = if ctx.checked_paths.contains(&j.path) { theme.green } else { theme.text_muted };
                let c1 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(format!("{} ", chk), Style::default().fg(chk_c)),
                        Span::styled(format_gib_short(j.size_bytes), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    ]),
                    Line::from(""),
                ]));
                let c2 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(format!("[{}]", j.kind), Style::default().fg(theme.amber).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(shorten_home_path(&j.path), Style::default().fg(theme.text_primary))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(8), Constraint::Min(14)])
            .header(header)
            .column_spacing(1)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸");
        f.render_stateful_widget(table, area, state);
    } else {
        let header = Row::new(if zh { vec!["选", "大小", "缓存类型", "路径"] } else { vec!["", "Size", "Type", "Path"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let j = &ctx.junk[i];
                let checked = ctx.checked_paths.contains(&j.path);
                Row::new(vec![
                    Cell::from(if checked { "[✓]" } else { "[ ]" }).style(Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                    Cell::from(format!("{:>10}", format_storage_size(j.size_bytes))).style(Style::default().fg(theme.blue)),
                    Cell::from(j.kind.as_str()).style(Style::default().fg(theme.amber)),
                    Cell::from(shorten_home_path(&j.path)).style(Style::default().fg(theme.text_primary)),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(4), Constraint::Length(11), Constraint::Length(18), Constraint::Min(24)])
            .header(header)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸ ");
        f.render_stateful_widget(table, area, state);
    }
    indices.len()
}

#[allow(clippy::too_many_arguments)]
fn render_large_table(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    state: &mut TableState,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) -> usize {
    let indices = ctx.large_indices;
    if narrow {
        let header = Row::new(if zh { vec!["选/大小", "文件 / 路径"] } else { vec!["Sel/Sz", "File / Path"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let item = &ctx.large_files[i];
                let checked = ctx.checked_paths.contains(&item.path);
                let (b_txt, b_c) = safety_badge(item.safety, zh, true, theme);
                let c1 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(if checked { "☑ " } else { "☐ " }, Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                        Span::styled(format_bytes_short(item.size_bytes), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    ]),
                    Line::from(Span::styled(b_txt, Style::default().fg(b_c))),
                ]));
                let c2 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(format!("[{}] ", item.category), Style::default().fg(theme.teal)),
                        Span::styled(&item.name, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                    ]),
                    Line::from(Span::styled(shorten_home_path(&item.path), Style::default().fg(theme.text_muted))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(9), Constraint::Min(14)])
            .header(header)
            .column_spacing(1)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸");
        f.render_stateful_widget(table, area, state);
    } else {
        let header = Row::new(if zh { vec!["选", "名称", "类型", "修改时间", "安全", "大小"] } else { vec!["", "Name", "Kind", "Modified", "Tag", "Size"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let item = &ctx.large_files[i];
                let checked = ctx.checked_paths.contains(&item.path);
                let (b_txt, b_c) = safety_badge(item.safety, zh, true, theme);
                Row::new(vec![
                    Cell::from(if checked { "[✓]" } else { "[ ]" }).style(Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                    Cell::from(item.name.as_str()).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                    Cell::from(item.category.as_str()).style(Style::default().fg(theme.teal)),
                    Cell::from(format_unix_date(item.modified_secs, false)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(b_txt).style(Style::default().fg(b_c)),
                    Cell::from(format!("{:>10}", format_storage_size(item.size_bytes))).style(Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(4), Constraint::Min(22), Constraint::Length(9), Constraint::Length(17), Constraint::Length(5), Constraint::Length(11)])
            .header(header)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸ ");
        f.render_stateful_widget(table, area, state);
    }
    indices.len()
}

#[allow(clippy::too_many_arguments)]
fn render_system_table(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    state: &mut TableState,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) -> usize {
    let indices = ctx.sys_indices;
    if narrow {
        let header = Row::new(if zh { vec!["大小/态", "系统项 / 路径"] } else { vec!["Size", "Item / Path"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let s = &ctx.sys_files[i];
                let checked = ctx.checked_paths.contains(&s.path);
                let (b_txt, b_c) = safety_badge(s.safety, zh, true, theme);
                let sz = if s.size_known { format_bytes_short(s.size_bytes) } else { "...".to_string() };
                let c1 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(if checked { "☑ " } else { "☐ " }, Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                        Span::styled(sz, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                    ]),
                    Line::from(Span::styled(b_txt, Style::default().fg(b_c))),
                ]));
                let label = if zh { &s.label_zh } else { &s.label };
                let c2 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(format!("[{}] ", s.scope), Style::default().fg(theme.teal)),
                        Span::styled(label, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                    ]),
                    Line::from(Span::styled(shorten_home_path(&s.path), Style::default().fg(theme.text_muted))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(9), Constraint::Min(14)])
            .header(header)
            .column_spacing(1)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸");
        f.render_stateful_widget(table, area, state);
    } else {
        let header = Row::new(if zh { vec!["选", "说明", "域", "安全等级", "路径", "大小"] } else { vec!["", "Label", "Scope", "Safety", "Path", "Size"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let s = &ctx.sys_files[i];
                let checked = ctx.checked_paths.contains(&s.path);
                let (b_txt, b_c) = safety_badge(s.safety, zh, false, theme);
                let sz = if s.size_known { format!("{:>10}", format_storage_size(s.size_bytes)) } else { "       ...".to_string() };
                Row::new(vec![
                    Cell::from(if checked { "[✓]" } else { "[ ]" }).style(Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                    Cell::from(if zh { s.label_zh.as_str() } else { s.label.as_str() }).style(Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                    Cell::from(s.scope.as_str()).style(Style::default().fg(if s.scope == "SYS" { theme.amber } else { theme.teal })),
                    Cell::from(b_txt).style(Style::default().fg(b_c)),
                    Cell::from(shorten_home_path(&s.path)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(sz).style(Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(4), Constraint::Length(20), Constraint::Length(5), Constraint::Length(12), Constraint::Min(18), Constraint::Length(11)])
            .header(header)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸ ");
        f.render_stateful_widget(table, area, state);
    }
    indices.len()
}

#[allow(clippy::too_many_arguments)]
fn render_browser_table(
    f: &mut Frame,
    area: Rect,
    ctx: &DiskModalContext<'_>,
    state: &mut TableState,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) -> usize {
    let indices = ctx.browse_indices;
    if narrow {
        let header = Row::new(if zh { vec!["选/大小", "名称 / 权限"] } else { vec!["Sel/Sz", "Name / Mode"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let it = &ctx.browse_items[i];
                let checked = ctx.checked_paths.contains(&it.path);
                let sz = if it.is_dir && !it.size_known { "<DIR>".to_string() } else { format_bytes_short(it.size_bytes) };
                let (b_txt, b_c) = safety_badge(it.safety, zh, true, theme);
                let icon = if it.is_symlink { "↗ " } else if it.is_dir { "▸ " } else { "· " };
                let name_c = if it.is_dir { theme.blue } else if it.is_symlink { theme.teal } else { theme.text_primary };
                let c1 = Cell::from(Text::from(vec![
                    Line::from(vec![
                        Span::styled(if checked { "☑ " } else { "☐ " }, Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                        Span::styled(sz, Style::default().fg(theme.blue)),
                    ]),
                    Line::from(Span::styled(b_txt, Style::default().fg(b_c))),
                ]));
                let c2 = Cell::from(Text::from(vec![
                    Line::from(Span::styled(format!("{}{}", icon, it.name), Style::default().fg(name_c).add_modifier(if it.is_dir { Modifier::BOLD } else { Modifier::empty() }))),
                    Line::from(Span::styled(format!("{} {}", format_unix_mode(it.mode, it.is_dir, it.is_symlink), format_unix_date(it.modified_secs, true)), Style::default().fg(theme.text_muted))),
                ]));
                Row::new(vec![c1, c2]).height(2)
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(9), Constraint::Min(14)])
            .header(header)
            .column_spacing(1)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸");
        f.render_stateful_widget(table, area, state);
    } else {
        let header = Row::new(if zh { vec!["选", "名称", "权限", "修改时间", "安全", "大小"] } else { vec!["", "Name", "Mode", "Modified", "Tag", "Size"] })
            .style(Style::default().fg(theme.text_muted).add_modifier(Modifier::BOLD));
        let rows: Vec<Row> = indices
            .iter()
            .map(|&i| {
                let it = &ctx.browse_items[i];
                let checked = ctx.checked_paths.contains(&it.path);
                let sz = if it.is_dir && !it.size_known { "     <DIR>".to_string() } else { format!("{:>10}", format_storage_size(it.size_bytes)) };
                let (b_txt, b_c) = safety_badge(it.safety, zh, true, theme);
                let icon = if it.is_symlink { "↗ " } else if it.is_dir { "▸ " } else { "  " };
                let name_display = if it.is_dir { format!("{}{}/", icon, it.name) } else { format!("{}{}", icon, it.name) };
                let name_c = if it.is_hidden { theme.text_muted } else if it.is_dir { theme.blue } else if it.is_symlink { theme.teal } else { theme.text_primary };
                Row::new(vec![
                    Cell::from(if checked { "[✓]" } else { "[ ]" }).style(Style::default().fg(if checked { theme.green } else { theme.text_muted })),
                    Cell::from(name_display).style(Style::default().fg(name_c).add_modifier(if it.is_dir { Modifier::BOLD } else { Modifier::empty() })),
                    Cell::from(format_unix_mode(it.mode, it.is_dir, it.is_symlink)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(format_unix_date(it.modified_secs, false)).style(Style::default().fg(theme.text_muted)),
                    Cell::from(b_txt).style(Style::default().fg(b_c)),
                    Cell::from(sz).style(Style::default().fg(if it.is_dir && !it.size_known { theme.text_muted } else { theme.blue })),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(4), Constraint::Min(20), Constraint::Length(11), Constraint::Length(17), Constraint::Length(5), Constraint::Length(11)])
            .header(header)
            .row_highlight_style(Style::default().bg(Color::Rgb(34, 92, 204)).fg(Color::White))
            .highlight_symbol("▸ ");
        f.render_stateful_widget(table, area, state);
    }
    indices.len()
}

fn render_guide_box(
    f: &mut Frame,
    area: Rect,
    tab: DiskModalTab,
    narrow: bool,
    zh: bool,
    theme: &Theme,
) {
    let guide_block = Block::default()
        .title(Span::styled(if zh { " 参数说明 " } else { " Parameter Guide " }, Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .padding(Padding::horizontal(if narrow { 0 } else { 1 }));
    let guide_inner = guide_block.inner(area);
    f.render_widget(guide_block, area);

    let line1 = match (tab, zh) {
        (DiskModalTab::SystemJunk, true) => Line::from(vec![
            Span::styled("垃圾清理 ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("扫描可重建缓存、日志、临时文件、废纸篓及 TM 本地快照；默认不勾废纸篓与 TM 快照（删快照需系统 Touch ID/密码授权）", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::SystemJunk, false) => Line::from(vec![
            Span::styled("Junk Cln ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("Scans caches, logs, temp files, Trash & TM local snapshots (Trash/TM unchecked; TM prompts macOS admin auth)", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::SystemFiles, true) => Line::from(vec![
            Span::styled("安全等级 ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("绿=缓存/日志/废纸篓(可安全清理) · 橙=应用与用户数据(需谨慎) · 红=系统核心/SIP只读(拦截删除)", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::SystemFiles, false) => Line::from(vec![
            Span::styled("Safety   ", Style::default().fg(theme.green).add_modifier(Modifier::BOLD)),
            Span::styled("SAFE=caches/logs/trash · CAUTION=app/user data · SYS-RO=protected OS paths (read-only)", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::Browser, true) => Line::from(vec![
            Span::styled("文件浏览 ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled("[↵]进入目录/查看属性 · [BS]返回上级 · [.]显隐隐藏文件 · [c]计算文件夹大小 · [e]重命名", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::Browser, false) => Line::from(vec![
            Span::styled("Browser  ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled("[↵] Open/Inspect · [BS] Parent · [.] Hidden · [c] Calc dir sizes · [e] Rename · [o] Reveal", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::LargeFiles, true) => Line::from(vec![
            Span::styled("大文件   ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled("按大小倒序扫描 ≥阈值 文件 · [t]切换阈值(50M/100M/500M/1G) · [b]跳转到所在文件夹管理", Style::default().fg(theme.text_primary)),
        ]),
        (DiskModalTab::LargeFiles, false) => Line::from(vec![
            Span::styled("Large    ", Style::default().fg(theme.amber).add_modifier(Modifier::BOLD)),
            Span::styled("Scans files >= threshold largest-first · [t] cycle 50M/100M/500M/1G · [b] open parent dir", Style::default().fg(theme.text_primary)),
        ]),
        (_, true) => Line::from(vec![
            Span::styled("SSD/SMART ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled("NAND 闪存温度、剩余寿命%、累计写入 TBW · 按 [1-6]/[Tab] 切换存储/缓存/大文件/系统/浏览/垃圾清理", Style::default().fg(theme.text_primary)),
        ]),
        (_, false) => Line::from(vec![
            Span::styled("SSD/SMART ", Style::default().fg(theme.teal).add_modifier(Modifier::BOLD)),
            Span::styled("NAND temp, endurance %, TBW · [1-6]/[Tab] switch Storage / Cache / Large / System / Browse / Junk", Style::default().fg(theme.text_primary)),
        ]),
    };

    let line2 = Line::from(vec![
        Span::styled(if zh { "管理操作 " } else { "Actions  " }, Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        Span::styled(
            if zh { "[Space]多选 · [x]移到废纸篓(可恢复) · [X]永久删除 · [o]在访达中显示（均受系统权限保护）" }
            else { "[Space] select · [x] move to Trash · [X] permanent delete · [o] reveal in Finder" },
            Style::default().fg(theme.text_muted),
        ),
    ]);
    f.render_widget(Paragraph::new(vec![line1, line2]).wrap(Wrap { trim: true }), guide_inner);
}

fn render_file_inspect_modal(
    f: &mut Frame,
    area: Rect,
    info: &FileInspectInfo,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = if area.width < 68 || area.height < 22 { area } else { centered_rect(76, 62, area) };
    let title = if zh {
        format!(" 文件详情 · {} ", truncate_to_width(&info.name, 28))
    } else {
        format!(" File Details · {} ", truncate_to_width(&info.name, 28))
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    let close_w = 6u16.min(popup.width);
    hits.push(Rect::new(popup.x + popup.width.saturating_sub(close_w), popup.y, close_w, 1), UiAction::DiskCloseInspect);
    if inner.width == 0 || inner.height < 5 {
        return;
    }

    let btns = if zh {
        vec![
            ActionButton { key: "[b]", label: "浏览器打开", key_color: theme.blue, action: UiAction::DiskBrowseSelected },
            ActionButton { key: "[o]", label: "访达显示", key_color: theme.teal, action: UiAction::DiskRevealFinder },
            ActionButton { key: "[x]", label: "废纸篓", key_color: theme.amber, action: UiAction::DiskRequestTrash },
            ActionButton { key: "[X]", label: "删除", key_color: theme.red, action: UiAction::DiskRequestDelete },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::DiskCloseInspect },
        ]
    } else {
        vec![
            ActionButton { key: "[b]", label: "Browse", key_color: theme.blue, action: UiAction::DiskBrowseSelected },
            ActionButton { key: "[o]", label: "Reveal", key_color: theme.teal, action: UiAction::DiskRevealFinder },
            ActionButton { key: "[x]", label: "Trash", key_color: theme.amber, action: UiAction::DiskRequestTrash },
            ActionButton { key: "[X]", label: "Delete", key_color: theme.red, action: UiAction::DiskRequestDelete },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::DiskCloseInspect },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(bar_h)])
        .split(inner);

    let (b_txt, b_c) = safety_badge(info.safety, zh, false, theme);
    let kind_str = if info.is_symlink {
        if zh { "符号链接 (Symlink)" } else { "Symlink" }
    } else if info.is_dir {
        if zh { "目录 (Folder)" } else { "Directory" }
    } else if zh {
        "文件 (File)"
    } else {
        "File"
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(if zh { "路径: " } else { "Path:     " }, Style::default().fg(theme.text_muted)),
            Span::styled(&info.path, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled(if zh { "类型: " } else { "Type:     " }, Style::default().fg(theme.text_muted)),
            Span::styled(kind_str, Style::default().fg(theme.teal)),
            Span::raw("  "),
            Span::styled(b_txt, Style::default().fg(b_c).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled(if zh { "大小: " } else { "Size:     " }, Style::default().fg(theme.text_muted)),
            Span::styled(format!("{} ({} bytes)", format_storage_size(info.size_bytes), info.size_bytes), Style::default().fg(theme.blue).add_modifier(Modifier::BOLD)),
        ]),
    ];
    if let Some(cnt) = info.item_count {
        lines.push(Line::from(vec![
            Span::styled(if zh { "包含项: " } else { "Items:    " }, Style::default().fg(theme.text_muted)),
            Span::styled(cnt.to_string(), Style::default().fg(theme.text_primary)),
        ]));
    }
    if let Some(ref tgt) = info.symlink_target {
        lines.push(Line::from(vec![
            Span::styled(if zh { "指向: " } else { "Target:   " }, Style::default().fg(theme.text_muted)),
            Span::styled(tgt, Style::default().fg(theme.teal)),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled(if zh { "权限: " } else { "Mode:     " }, Style::default().fg(theme.text_muted)),
        Span::styled(
            format!("{} ({:04o}) · uid:{} gid:{}{}", format_unix_mode(info.mode, info.is_dir, info.is_symlink), info.mode & 0o7777, info.uid, info.gid, if info.is_readonly { if zh { " [只读]" } else { " [RO]" } } else { "" }),
            Style::default().fg(theme.text_primary),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled(if zh { "修改: " } else { "Modified: " }, Style::default().fg(theme.text_muted)),
        Span::styled(format_unix_date(info.modified_secs, false), Style::default().fg(theme.text_primary)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(if zh { "创建: " } else { "Created:  " }, Style::default().fg(theme.text_muted)),
        Span::styled(format_unix_date(info.created_secs, false), Style::default().fg(theme.text_primary)),
    ]));

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), chunks[0]);
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}

fn render_disk_confirm_dialog(
    f: &mut Frame,
    area: Rect,
    req: &DiskConfirmDeleteRequest,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let is_empty_trash = req.kind == DiskDeleteKind::EmptyTrash;
    let is_clean_junk = req.kind == DiskDeleteKind::CleanSystemJunk;
    let is_perm = req.kind == DiskDeleteKind::Permanent || is_empty_trash || is_clean_junk;
    let popup = if area.width < 68 {
        let h = 13u16.min(area.height);
        Rect::new(area.x, area.y + area.height.saturating_sub(h) / 2, area.width, h)
    } else {
        centered_rect(66, 42, area)
    };
    let title = match (zh, req.kind) {
        (true, DiskDeleteKind::EmptyTrash) => " ⚠ 确认清空废纸篓？（不可恢复） ".to_string(),
        (true, DiskDeleteKind::CleanSystemJunk) => " ⚠ 确认清理系统垃圾？（不可恢复） ".to_string(),
        (true, DiskDeleteKind::Permanent) => " ⚠ 确认永久删除？（不可恢复） ".to_string(),
        (true, DiskDeleteKind::Trash) => " 确认移到废纸篓？ ".to_string(),
        (false, DiskDeleteKind::EmptyTrash) => " ⚠ Empty Trash Permanently? ".to_string(),
        (false, DiskDeleteKind::CleanSystemJunk) => " ⚠ Clean System Junk? (Irreversible) ".to_string(),
        (false, DiskDeleteKind::Permanent) => " ⚠ Permanent Delete? (Irreversible) ".to_string(),
        (false, DiskDeleteKind::Trash) => " Move to Trash? ".to_string(),
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    let close_w = 6u16.min(popup.width);
    hits.push(Rect::new(popup.x + popup.width.saturating_sub(close_w), popup.y, close_w, 1), UiAction::DiskConfirmCancel);
    if inner.width == 0 || inner.height < 4 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[y/↵]", label: if is_empty_trash { "清空废纸篓" } else if is_clean_junk { "立即清理" } else if is_perm { "永久删除" } else { "移到废纸篓" }, key_color: if is_perm { theme.red } else { theme.amber }, action: UiAction::DiskConfirmOk },
            ActionButton { key: "[n/Esc]", label: "取消", key_color: theme.blue, action: UiAction::DiskConfirmCancel },
        ]
    } else {
        [
            ActionButton { key: "[y/↵]", label: if is_empty_trash { "Empty Trash" } else if is_clean_junk { "Clean Now" } else if is_perm { "Delete Forever" } else { "Move to Trash" }, key_color: if is_perm { theme.red } else { theme.amber }, action: UiAction::DiskConfirmOk },
            ActionButton { key: "[n/Esc]", label: "Cancel", key_color: theme.blue, action: UiAction::DiskConfirmCancel },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(bar_h)])
        .split(inner);

    let sample = if is_empty_trash {
        "~/.Trash".to_string()
    } else if req.paths.len() == 1 {
        shorten_home_path(&req.paths[0])
    } else {
        format!("{} (+{} {})", shorten_home_path(&req.paths[0]), req.paths.len() - 1, if zh { "项" } else { "more" })
    };
    let note = match (zh, req.kind) {
        (true, DiskDeleteKind::EmptyTrash) => "废纸篓中的所有项目将被永久移除，无法恢复！",
        (true, DiskDeleteKind::CleanSystemJunk) => "仅移除所选的可重建缓存、日志与临时文件，不会触碰个人文档与应用配置；正在占用的文件会自动跳过。",
        (true, DiskDeleteKind::Permanent) => "永久删除会直接移除文件或整个文件夹，无法从废纸篓恢复！",
        (true, DiskDeleteKind::Trash) => "文件将被安全移至系统废纸篓，随时可放回原处。",
        (false, DiskDeleteKind::EmptyTrash) => "All items in Trash will be permanently erased and cannot be recovered!",
        (false, DiskDeleteKind::CleanSystemJunk) => "Only selected regenerable caches, logs & temp files will be removed (documents/settings untouched; busy files skipped).",
        (false, DiskDeleteKind::Permanent) => "Files and folders will be permanently removed and cannot be recovered from Trash!",
        (false, DiskDeleteKind::Trash) => "Items will be moved safely to Trash so you can restore them if needed.",
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(if zh { "目标: " } else { "Target:    " }, Style::default().fg(theme.text_muted)),
            Span::styled(sample, Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(vec![
            Span::styled(if zh { "预计释放: " } else { "Est. Size: " }, Style::default().fg(theme.text_muted)),
            Span::styled(
                format!("~{} ({})", format_bytes_human(req.total_bytes), if is_empty_trash { if zh { "全部" } else { "all" } } else { if zh { "选定项" } else { "selected" } }),
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    if req.skipped_protected > 0 {
        lines.push(Line::from(Span::styled(
            if zh { format!("已自动跳过 {} 个受保护系统路径", req.skipped_protected) } else { format!("Skipped {} protected system path(s)", req.skipped_protected) },
            Style::default().fg(theme.amber),
        )));
    }
    let has_tm = req.paths.iter().any(|p| p.starts_with("com.apple.TimeMachine."));
    if has_tm {
        lines.push(Line::from(Span::styled(
            if zh {
                "包含 Time Machine 本地快照：将弹出 macOS 管理员 / Touch ID 授权确认框。"
            } else {
                "Includes Time Machine snapshot(s): macOS will prompt for admin / Touch ID auth."
            },
            Style::default().fg(theme.teal),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(note, Style::default().fg(if is_perm { theme.red } else { theme.text_muted }))));

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[0]);
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}

//! Top-level dashboard layout dispatcher and shared card primitives.
//!
//! Layout modes are split by presentation form factor:
//! - [`chrome`]: header bar, health banner, and bottom shortcut bar
//! - [`desktop`]: 2x3 telemetry grid for standard terminals (`width >= 76`)
//! - [`mobile`]: stacked single-column layout (`width < 76`) with 1:1 data parity
//! - [`compact`]: ultra-dense HUD mode (`[m]` / `--compact`)

mod chrome;
mod compact;
mod desktop;
mod mobile;

use crate::state::{
    BluetoothSnapshot, IoDevicesSnapshot, LanDevice, SystemSnapshot, TelemetryHistory, WifiStatus,
};
use crate::ui::actions::{button_bar_rows, display_width, HitMap};
use crate::ui::i18n::Lang;
use crate::ui::theme::Theme;
use chrome::{
    desktop_footer_buttons, mobile_footer_buttons, render_footer, render_health_banner,
    render_top_bar,
};
use compact::render_compact_hud;
use desktop::{
    render_bluetooth_card, render_cpu_card, render_disk_card, render_fan_card, render_gpu_card,
    render_io_card, render_net_card, render_ram_card, render_wifi_card,
};
use mobile::render_mobile_dashboard;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;

pub(super) const FAN_SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusCard {
    None,
    Cpu,
    Gpu,
    Disk,
    Ram,
    Fan,
    Net,
    Wifi,
    Bluetooth,
    Io,
}

impl FocusCard {
    pub fn next(self) -> Self {
        match self {
            FocusCard::None | FocusCard::Io => FocusCard::Cpu,
            FocusCard::Cpu => FocusCard::Gpu,
            FocusCard::Gpu => FocusCard::Disk,
            FocusCard::Disk => FocusCard::Ram,
            FocusCard::Ram => FocusCard::Fan,
            FocusCard::Fan => FocusCard::Net,
            FocusCard::Net => FocusCard::Wifi,
            FocusCard::Wifi => FocusCard::Bluetooth,
            FocusCard::Bluetooth => FocusCard::Io,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            FocusCard::None | FocusCard::Cpu => FocusCard::Io,
            FocusCard::Gpu => FocusCard::Cpu,
            FocusCard::Disk => FocusCard::Gpu,
            FocusCard::Ram => FocusCard::Disk,
            FocusCard::Fan => FocusCard::Ram,
            FocusCard::Net => FocusCard::Fan,
            FocusCard::Wifi => FocusCard::Net,
            FocusCard::Bluetooth => FocusCard::Wifi,
            FocusCard::Io => FocusCard::Bluetooth,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DashboardPeripherals<'a> {
    pub wifi: Option<&'a WifiStatus>,
    pub lan_devices: &'a [LanDevice],
    pub bluetooth: Option<&'a BluetoothSnapshot>,
    pub io_devices: Option<&'a IoDevicesSnapshot>,
    pub scanning_wifi: bool,
    pub scanning_bt: bool,
    pub scanning_io: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Warn,
}

#[allow(clippy::too_many_arguments)]
pub fn render_dashboard(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    history: &TelemetryHistory,
    periph: &DashboardPeripherals<'_>,
    theme: &Theme,
    lang: Lang,
    focus: FocusCard,
    tick_count: u64,
    paused: bool,
    force_compact: bool,
    active_alert: Option<&str>,
    session_freed_bytes: u64,
    toast: Option<(&str, ToastKind)>,
    hits: &mut HitMap,
) {
    if theme.app_bg != Color::Reset {
        f.render_widget(Block::default().style(Style::default().bg(theme.app_bg)), area);
    }

    let is_narrow = area.width < 68;
    let max_footer_rows = if area.height >= 24 {
        4
    } else if area.height >= 16 {
        3
    } else {
        2
    };
    let footer_h = if area.height >= 12 {
        if area.width < 94 {
            let btns = mobile_footer_buttons(theme, paused, lang);
            button_bar_rows(area.width, &btns).min(max_footer_rows)
        } else {
            let btns = desktop_footer_buttons(theme, paused, lang);
            button_bar_rows(area.width, &btns).min(max_footer_rows)
        }
    } else {
        1
    };
    let show_health = area.height >= 20 && !force_compact;

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(if show_health { 1 } else { 0 }),
            Constraint::Min(8),
            Constraint::Length(footer_h),
        ])
        .split(area);

    render_top_bar(f, outer[0], snap, theme, lang, active_alert, hits);
    if show_health {
        render_health_banner(f, outer[1], snap, theme, lang, hits);
    }

    let body = outer[2];
    let footer = outer[3];

    if force_compact || body.height < 22 || body.width < 30 || (is_narrow && body.height < 35) {
        render_compact_hud(f, body, snap, periph, theme, lang, focus, hits);
        render_footer(f, footer, theme, lang, paused, toast, hits);
        return;
    }

    if is_narrow {
        render_mobile_dashboard(
            f,
            body,
            snap,
            history,
            periph,
            theme,
            lang,
            focus,
            tick_count,
            session_freed_bytes,
            hits,
        );
        render_footer(f, footer, theme, lang, paused, toast, hits);
        return;
    }

    if body.height >= 24 {
        if body.width >= 118 {
            // Widescreen 4-row dashboard: 3-column live peripheral tables row!
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .horizontal_margin(1)
                .constraints([
                    Constraint::Percentage(32),
                    Constraint::Percentage(20),
                    Constraint::Percentage(17),
                    Constraint::Percentage(31),
                ])
                .split(body);

            let row0 = split_two_cols(rows[0]);
            let row1 = split_two_cols(rows[1]);
            let row2 = split_two_cols(rows[2]);
            let row3 = split_three_cols(rows[3]);

            render_cpu_card(f, row0[0], snap, history, theme, lang, focus == FocusCard::Cpu, hits);
            render_gpu_card(f, row0[1], snap, history, theme, lang, focus == FocusCard::Gpu, hits);
            render_disk_card(f, row1[0], snap, theme, lang, focus == FocusCard::Disk, hits);
            render_ram_card(f, row1[1], snap, theme, lang, focus == FocusCard::Ram, session_freed_bytes, hits);
            render_fan_card(f, row2[0], snap, theme, lang, focus == FocusCard::Fan, tick_count, hits);
            render_net_card(f, row2[1], snap, history, theme, lang, focus == FocusCard::Net, hits);
            render_wifi_card(
                f, row3[0], snap, periph.wifi, periph.lan_devices, periph.scanning_wifi,
                theme, lang, focus == FocusCard::Wifi, hits,
            );
            render_bluetooth_card(
                f, row3[1], periph.bluetooth, periph.scanning_bt,
                theme, lang, focus == FocusCard::Bluetooth, hits,
            );
            render_io_card(
                f, row3[2], snap, periph.io_devices, periph.scanning_io,
                theme, lang, focus == FocusCard::Io, hits,
            );
        } else {
            // Standard/compact desktop dashboard (fits 68-117 cols × 24+ body rows!):
            // Shows ALL 9 live cards — zero hidden telemetry on smaller windows!
            let (c_top, c_mid, c_fan, c_periph, c_io) = if body.height >= 36 {
                (23, 17, 14, 21, 25)
            } else if body.height >= 28 {
                (23, 18, 15, 22, 22)
            } else {
                (22, 18, 16, 22, 22)
            };
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .horizontal_margin(1)
                .constraints([
                    Constraint::Percentage(c_top),
                    Constraint::Percentage(c_mid),
                    Constraint::Percentage(c_fan),
                    Constraint::Percentage(c_periph),
                    Constraint::Percentage(c_io),
                ])
                .split(body);

            let row0 = split_two_cols(rows[0]);
            let row1 = split_two_cols(rows[1]);
            let row2 = split_two_cols(rows[2]);
            let row3 = split_two_cols(rows[3]);

            render_cpu_card(f, row0[0], snap, history, theme, lang, focus == FocusCard::Cpu, hits);
            render_gpu_card(f, row0[1], snap, history, theme, lang, focus == FocusCard::Gpu, hits);
            render_disk_card(f, row1[0], snap, theme, lang, focus == FocusCard::Disk, hits);
            render_ram_card(f, row1[1], snap, theme, lang, focus == FocusCard::Ram, session_freed_bytes, hits);
            render_fan_card(f, row2[0], snap, theme, lang, focus == FocusCard::Fan, tick_count, hits);
            render_net_card(f, row2[1], snap, history, theme, lang, focus == FocusCard::Net, hits);
            render_wifi_card(
                f, row3[0], snap, periph.wifi, periph.lan_devices, periph.scanning_wifi,
                theme, lang, focus == FocusCard::Wifi, hits,
            );
            render_bluetooth_card(
                f, row3[1], periph.bluetooth, periph.scanning_bt,
                theme, lang, focus == FocusCard::Bluetooth, hits,
            );
            render_io_card(
                f, rows[4], snap, periph.io_devices, periph.scanning_io,
                theme, lang, focus == FocusCard::Io, hits,
            );
        }
    } else {
        // Ultra-short desktop (22..23 body rows): compact single-column HUD keeps ALL 10 domains visible!
        render_compact_hud(f, body, snap, periph, theme, lang, focus, hits);
    }

    render_footer(f, footer, theme, lang, paused, toast, hits);
}

fn gpu_fallback_badge(snap: &SystemSnapshot, lang: Lang) -> String {
    if snap.gpu.chip_name.contains("Headless") {
        if lang.is_zh() {
            "无独显".to_string()
        } else {
            "No GPU".to_string()
        }
    } else if snap.gpu.chip_name.contains("Apple") {
        "Apple GPU".to_string()
    } else {
        "GPU".to_string()
    }
}


fn split_two_cols(area: Rect) -> [Rect; 2] {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(50),
            Constraint::Length(1),
            Constraint::Percentage(50),
        ])
        .split(area);
    [chunks[0], chunks[2]]
}

fn split_three_cols(area: Rect) -> [Rect; 3] {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(33),
            Constraint::Length(1),
            Constraint::Percentage(34),
            Constraint::Length(1),
            Constraint::Percentage(33),
        ])
        .split(area);
    [chunks[0], chunks[2], chunks[4]]
}

pub(super) fn card_block<'a>(
    title: &'a str,
    right_badge: Option<Span<'a>>,
    theme: &Theme,
    focused: bool,
) -> Block<'a> {
    let border_color = if focused {
        theme.border_focus
    } else {
        theme.border
    };
    let title_color = if focused {
        theme.border_focus
    } else {
        theme.text_primary
    };
    let mut block = Block::default()
        .title(Span::styled(
            format!(" {} ", title),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(1));
    if let Some(badge) = right_badge {
        block = block.title_top(Line::from(badge).alignment(Alignment::Right));
    }
    block
}

pub(super) fn card_block_line<'a>(
    title: &'a str,
    right_badge: Option<Line<'a>>,
    theme: &Theme,
    focused: bool,
) -> Block<'a> {
    let border_color = if focused {
        theme.border_focus
    } else {
        theme.border
    };
    let title_color = if focused {
        theme.border_focus
    } else {
        theme.text_primary
    };
    let mut block = Block::default()
        .title(Span::styled(
            format!(" {} ", title),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.card_bg))
        .padding(Padding::horizontal(1));
    if let Some(badge) = right_badge {
        block = block.title_top(badge.alignment(Alignment::Right));
    }
    block
}

fn render_legend_row(
    f: &mut Frame,
    area: Rect,
    dot_color: Color,
    label: &str,
    pct: f32,
    theme: &Theme,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(8), Constraint::Length(5)])
        .split(area);

    let left = Line::from(vec![
        Span::styled("■ ", Style::default().fg(dot_color)),
        Span::styled(label, Style::default().fg(theme.text_primary)),
    ]);
    let right = Line::from(Span::styled(
        format!("{:>3.0}%", pct.round()),
        Style::default().fg(theme.text_primary),
    ));

    f.render_widget(Paragraph::new(left), cols[0]);
    f.render_widget(Paragraph::new(right).alignment(Alignment::Right), cols[1]);
}

pub(super) fn render_split_line(
    f: &mut Frame,
    area: Rect,
    left: &str,
    left_style: Style,
    right: &str,
    right_style: Style,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let right_len = display_width(right).min(area.width.saturating_sub(1));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(Paragraph::new(Span::styled(left, left_style)), cols[0]);
    f.render_widget(
        Paragraph::new(Span::styled(right, right_style)).alignment(Alignment::Right),
        cols[1],
    );
}

pub(super) fn render_split_line_right_spans(
    f: &mut Frame,
    area: Rect,
    left: &str,
    left_style: Style,
    right: Line<'_>,
    right_width: u16,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let right_len = right_width.min(area.width.saturating_sub(1));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(Paragraph::new(Span::styled(left, left_style)), cols[0]);
    f.render_widget(Paragraph::new(right).alignment(Alignment::Right), cols[1]);
}

pub(super) fn render_split_line_widget(
    f: &mut Frame,
    area: Rect,
    left: Line<'_>,
    right: &str,
    right_style: Style,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let right_len = display_width(right).min(area.width.saturating_sub(1));
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(1), Constraint::Length(right_len)])
        .split(area);

    f.render_widget(Paragraph::new(left), cols[0]);
    f.render_widget(
        Paragraph::new(Span::styled(right, right_style)).alignment(Alignment::Right),
        cols[1],
    );
}

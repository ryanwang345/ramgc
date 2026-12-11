//! Interactive modal dialogs for `vitals`.
//!
//! Each domain has its own self-contained submodule while sharing common framing,
//! scrim/shadow elevation, and responsive desktop/mobile geometry defined here:
//! - [`cpu`]: per-core CPU & battery/power details
//! - [`gpu`]: GPU pipeline & unified memory details
//! - [`ram`]: interactive RAM & process manager + inspector + confirm dialog
//! - [`disk`]: storage volumes & dev build-cache cleaner
//! - [`net`]: network interfaces & listening TCP ports
//! - [`fan`]: smart/manual fan speed controller
//! - [`info`]: global glossary/help (`[?]`) and OS/system overview (`[o]`)

mod cpu;
mod disk;
mod fan;
mod gpu;
mod info;
mod net;
mod ram;

pub use cpu::render_cpu_modal;
pub use disk::render_disk_modal;
pub use fan::render_fan_modal;
pub use gpu::render_gpu_modal;
pub use info::{render_help_modal, render_system_modal};
pub use net::render_net_modal;
pub use ram::{render_ram_modal, ConfirmSignalRequest, RamInspectTarget, RamModalContext};

use crate::ui::actions::{display_width, truncate_to_width, HitMap, UiAction};
use crate::ui::cards::ToastKind;
use crate::ui::stacked_chart::SegmentedBar;
use crate::ui::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph};
use ratatui::Frame;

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

/// On mobile/narrow terminals (`width < 68` or `height < 22`), use a full-screen sheet so zero
/// columns are wasted on margins/drop-shadows. On desktop, show a centered floating dialog.
pub fn modal_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    if area.width < 68 || area.height < 22 {
        area
    } else {
        centered_rect(percent_x, percent_y, area)
    }
}

/// Build an elevated modal frame with:
/// 1. Full-screen dimmed backdrop scrim (when floating on desktop)
/// 2. Crisp 1-cell drop shadow around the right/bottom edges (when floating)
/// 3. Distinct elevated `theme.modal_bg` surface + bright focus border + clickable `[×]`
/// 4. Safe title truncation so `[×]` never overlaps on narrow mobile screens
pub(super) fn modal_frame(
    f: &mut Frame,
    popup: Rect,
    title: String,
    theme: &Theme,
    hits: &mut HitMap,
) -> Rect {
    let full = f.area();
    let is_fullscreen = popup == full;
    if !is_fullscreen {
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
    let max_title_w = popup.width.saturating_sub(9);
    let safe_title = if display_width(&title) > max_title_w {
        format!(" {} ", truncate_to_width(title.trim(), max_title_w.saturating_sub(2)))
    } else {
        title
    };
    let pad = if popup.width < 46 { 0 } else { 1 };
    let block = Block::default()
        .title(Span::styled(
            safe_title,
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .title_top(Line::from(close_badge).alignment(Alignment::Right))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        .style(Style::default().bg(theme.modal_bg))
        .padding(Padding::horizontal(pad));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    // Top-right `[×]` hitbox on the modal border row (generous tap target on mobile)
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

fn render_bar_metric_row(
    f: &mut Frame,
    area: Rect,
    label: &str,
    ratio: f64,
    color: Color,
    val_text: &str,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let lbl_w = display_width(label).max(4);
    let val_w = (display_width(val_text) + 1).max(5);
    let parts = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(lbl_w),
            Constraint::Min(4),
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

fn shorten_home_path(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if let Some(rest) = path.strip_prefix(&home) {
            return format!("~{}", rest);
        }
    }
    path.to_string()
}

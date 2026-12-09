use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    // Global / Main Dashboard
    OpenCpu,
    OpenGpu,
    OpenRam,
    OpenDisk,
    OpenNet,
    OpenHelp,
    CycleTheme,
    ToggleCompact,
    TogglePause,
    Quit,
    CloseModal,

    // RAM Free Up Modal (100% user-driven)
    RamToggleCheck,
    RamTerm,
    RamKill,
    RamFreeze,
    RamResume,
    RamResumeAll,
    RamToggleSort,
    RamStartFilter,
    RamSelectRow(usize, bool), // (visible_index, clicked_checkbox)

    // Disk Detail Modal
    DiskRescan,
    DiskSelectRow(usize),

    // Net & Ports Modal
    NetTermPort,
    NetRefresh,
    NetSelectPort(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct ClickRegion {
    pub rect: Rect,
    pub action: UiAction,
}

/// Reusable hit-test registry cleared before each frame (zero heap churn after frame 1).
#[derive(Default)]
pub struct HitMap {
    regions: Vec<ClickRegion>,
    pub modal_bounds: Option<Rect>,
}

impl HitMap {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            regions: Vec::with_capacity(cap),
            modal_bounds: None,
        }
    }

    pub fn clear(&mut self) {
        self.regions.clear();
        self.modal_bounds = None;
    }

    pub fn push(&mut self, rect: Rect, action: UiAction) {
        if rect.width > 0 && rect.height > 0 {
            self.regions.push(ClickRegion { rect, action });
        }
    }

    /// Resolve a mouse click at `(col, row)`. Last-pushed region wins (topmost UI layer).
    pub fn hit_test(&self, col: u16, row: u16) -> Option<UiAction> {
        for r in self.regions.iter().rev() {
            if point_in_rect(col, row, r.rect) {
                return Some(r.action);
            }
        }
        // Clicking outside an open modal backdrop closes the modal cleanly
        if let Some(bounds) = self.modal_bounds {
            if !point_in_rect(col, row, bounds) {
                return Some(UiAction::CloseModal);
            }
        }
        None
    }
}

pub fn point_in_rect(col: u16, row: u16, rect: Rect) -> bool {
    col >= rect.x && col < rect.x + rect.width && row >= rect.y && row < rect.y + rect.height
}

pub struct ActionButton<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub key_color: Color,
    pub action: UiAction,
}

/// Render a horizontal strip of clickable `[key]Label` buttons and auto-register every hitbox.
pub fn render_button_bar(
    f: &mut Frame,
    area: Rect,
    buttons: &[ActionButton<'_>],
    label_color: Color,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let mut spans: Vec<Span<'_>> = Vec::with_capacity(buttons.len() * 3 + 1);
    let mut cursor_x = area.x;
    let max_x = area.x + area.width;

    // Leading 1-cell margin
    if cursor_x < max_x {
        spans.push(Span::raw(" "));
        cursor_x += 1;
    }

    for btn in buttons {
        let key_w = btn.key.chars().count() as u16;
        let lbl_w = btn.label.chars().count() as u16;
        let btn_w = key_w + lbl_w;
        if cursor_x + btn_w > max_x {
            break;
        }
        hits.push(Rect::new(cursor_x, area.y, btn_w, 1), btn.action);
        spans.push(Span::styled(
            btn.key,
            Style::default()
                .fg(btn.key_color)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(btn.label, Style::default().fg(label_color)));
        cursor_x += btn_w;

        if cursor_x < max_x {
            spans.push(Span::raw(" "));
            cursor_x += 1;
        }
    }

    f.render_widget(Paragraph::new(Line::from(spans)), area);
}
